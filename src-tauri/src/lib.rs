mod apps;
mod filesearch;
mod audio;
mod desktops;
mod backup;
mod gamemode;
mod gamedata;
mod games;
mod icons;
mod jumptasks;
mod media;
mod quick;
mod recycle;
mod settings;
mod shellapps;
mod stacks;
mod system;
mod taskbar;
mod temps;
mod tray;
mod wifi;

use serde::Deserialize;
use settings::Settings;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, SetWindowLongPtrW, SystemParametersInfoW,
    GWL_EXSTYLE, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    WS_EX_NOACTIVATE,
};

/// True when the dock replaces the Windows taskbar (vs. sitting alongside it).
static REPLACE_MODE: AtomicBool = AtomicBool::new(false);

/// Window height (logical px) while a panel (launcher, music, menu) is open.
const PANEL_H: f64 = 680.0;

/// Appends a line to %LOCALAPPDATA%\islands-dock\dock.log (kept under ~1 MB).
pub fn log(msg: &str) {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    let dir = std::path::PathBuf::from(base).join("islands-dock");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("dock.log");
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("dock.old.log"));
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(f, "{secs} {msg}");
    }
}

/// Lets the web side write errors into the same log.
#[tauri::command]
fn log_message(message: String) {
    log(&format!("ui: {message}"));
}

pub fn watchdog(pid: u32, dock_hwnd: isize) {
    taskbar::watchdog(pid, dock_hwnd);
}

pub fn restore_taskbar() {
    taskbar::restore(None);
}

/// Areas of the window (logical px, relative to the window) that should catch the mouse.
/// Everywhere else clicks pass straight through to whatever is behind the dock.
#[derive(Deserialize, Clone, Copy)]
struct HitRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Default)]
struct DockState {
    hit_rects: Mutex<Vec<HitRect>>,
    panel_open: Mutex<bool>,
}

fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    r
}

/// Pins the window to the bottom of the primary screen, full width: the very bottom when
/// replacing the taskbar (the dock reserves that strip itself), else above the taskbar.
fn place(win: &WebviewWindow, logical_h: f64) {
    let scale = win.scale_factor().unwrap_or(1.0);
    let r = if REPLACE_MODE.load(Ordering::Relaxed) {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        RECT { left: 0, top: 0, right: w, bottom: h }
    } else {
        work_area()
    };
    let h = (logical_h * scale).round() as i32;
    let _ = win.set_size(PhysicalSize::new((r.right - r.left) as u32, h as u32));
    let _ = win.set_position(PhysicalPosition::new(r.left, r.bottom - h));
}

/// The window is always tall enough for panels, open or not. Growing it when a panel opened and
/// shrinking it when one closed (e.g. the hover previews closing as you click an app) made the
/// whole dock flash for a frame, since WebView2 repaints a resized see-through window late.
/// The empty part above the dock lets clicks through, so the extra height costs nothing.
fn place_for_state(_app: &tauri::AppHandle, win: &WebviewWindow) {
    place(win, PANEL_H);
}

fn reserve_px(win: &WebviewWindow, s: &Settings) -> i32 {
    (s.reserve_height() * win.scale_factor().unwrap_or(1.0)).round() as i32
}

/// Stops a window from ever taking focus (used for the game-stats pill).
pub fn make_no_activate(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
    }
}

/// A "no-activate" window can be clicked without stealing focus from the app you're using,
/// which is what lets a click on the active app minimise it, like the real taskbar.
fn set_no_activate(win: &WebviewWindow, on: bool) {
    if let Ok(h) = win.hwnd() {
        let hwnd = HWND(h.0 as _);
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            let ex = if on { ex | flag } else { ex & !flag };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        }
    }
}

/// Turns taskbar replacement on or off. Runs on the main thread (the app-bar hooks need it).
fn apply_replace_mode(app: &tauri::AppHandle, on: bool) {
    let Some(win) = app.get_webview_window("main") else { return };
    REPLACE_MODE.store(on, Ordering::Relaxed);
    if on {
        if let Ok(h) = win.hwnd() {
            taskbar::take_over(HWND(h.0 as _), reserve_px(&win, &settings::current()));
        }
    } else {
        taskbar::restore(None);
    }
    place_for_state(app, &win);
}

/// Grows the window to make room for a panel. `focus: false` (hover previews) leaves the
/// keyboard with the app you're using; menus and the launcher take focus so typing works.
#[tauri::command]
fn set_panel_open(
    app: tauri::AppHandle,
    window: WebviewWindow,
    state: tauri::State<DockState>,
    open: bool,
    focus: Option<bool>,
) {
    *state.panel_open.lock().unwrap() = open;
    place_for_state(&app, &window);
    let focus = open && focus.unwrap_or(true);
    set_no_activate(&window, !focus);
    if open {
        let _ = window.set_ignore_cursor_events(false);
    }
    if focus {
        let _ = window.set_focus();
    }
}

/// Set while Win+T has put the keyboard on the dock (keeps an auto-hidden dock up).
static KEYBOARD_MODE: AtomicBool = AtomicBool::new(false);
/// The window that had the keyboard before Win+T, so Esc can hand it back.
static KEYBOARD_PREV_FG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Win+T: lets the dock take the keyboard (`on`), or gives it back. The dock is normally a
/// "no-activate" window, so it has to switch that off to receive arrow keys. `restore` hands
/// the keyboard back to the window you were using (Esc); after Enter the app being opened takes it.
#[tauri::command]
fn dock_keyboard(window: WebviewWindow, on: bool, restore: Option<bool>) {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};
    let own = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    if on {
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        if !KEYBOARD_MODE.swap(true, Ordering::Relaxed) && fg != own {
            KEYBOARD_PREV_FG.store(fg, Ordering::Relaxed);
        }
        set_no_activate(&window, false);
        // Tauri's set_focus uses the "tap Alt first" trick, so Windows lets a background app take focus.
        let _ = window.set_focus();
    } else {
        if !KEYBOARD_MODE.swap(false, Ordering::Relaxed) {
            return;
        }
        set_no_activate(&window, true);
        let prev = KEYBOARD_PREV_FG.swap(0, Ordering::Relaxed);
        if restore.unwrap_or(false) && prev != 0 {
            let h = HWND(prev as *mut _);
            unsafe {
                if IsWindow(Some(h)).as_bool() {
                    let _ = SetForegroundWindow(h);
                }
            }
        }
    }
}

#[tauri::command]
fn set_hit_rects(state: tauri::State<DockState>, rects: Vec<HitRect>) {
    *state.hit_rects.lock().unwrap() = rects;
}

/// Stores new settings, applies the parts Rust owns, and tells every window.
#[tauri::command]
fn save_settings(app: tauri::AppHandle, settings: Settings) -> Result<Settings, String> {
    let old = settings::current();
    let new = settings::save(&app, settings)?;
    taskbar::HIDE_IN_FULLSCREEN.store(new.hide_in_fullscreen, Ordering::Relaxed);
    if old.pin_hotkeys != new.pin_hotkeys {
        let on = new.pin_hotkeys;
        let _ = app.run_on_main_thread(move || taskbar::set_pin_hotkeys(on));
    }

    if let Some(win) = app.get_webview_window("main") {
        if old.replace_taskbar != new.replace_taskbar {
            let handle = app.clone();
            let on = new.replace_taskbar;
            let _ = app.run_on_main_thread(move || apply_replace_mode(&handle, on));
        } else {
            if new.replace_taskbar {
                taskbar::set_reserve(reserve_px(&win, &new));
            }
            place_for_state(&app, &win);
        }
    }
    let _ = app.emit("settings-changed", &new);
    Ok(new)
}

/// Opens the settings window, or brings it forward if it's already open.
#[tauri::command]
async fn open_settings(app: tauri::AppHandle) -> Result<(), String> {
    log("open_settings called");
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&app, "settings", tauri::WebviewUrl::default())
        .title("Islands Dock settings")
        // Must match the dock window's args (tauri.conf.json): windows sharing a browser profile need the same ones.
        .additional_browser_args("--disable-features=CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection")
        .inner_size(1000.0, 760.0)
        .min_inner_size(760.0, 520.0)
        .center()
        .build()
        .map(|_| log("settings window opened"))
        .map_err(|e| {
            log(&format!("settings window failed: {e}"));
            e.to_string()
        })
}

/// Every 30 ms: is the mouse over an island? If not, let clicks fall through the window.
/// Also runs auto-hide: slide the dock away when the mouse leaves it, back when it hits the bottom edge.
fn start_click_through(app: tauri::AppHandle) {
    // Supervisor: if the loop ever crashes, log it and start it again rather than leaving the
    // dock stuck (hidden, or not letting clicks through).
    std::thread::spawn(move || loop {
        let a = app.clone();
        if std::thread::spawn(move || click_through_loop(a)).join().is_err() {
            log("click-through loop crashed; restarting it");
        }
        std::thread::sleep(Duration::from_millis(500));
    });
}

fn click_through_loop(app: tauri::AppHandle) {
    {
        let mut ignoring: Option<bool> = None;
        let mut hidden = false;
        let mut edge_since: Option<std::time::Instant> = None;
        let mut away_since: Option<std::time::Instant> = None;
        let mut last_sync = std::time::Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(30));
            // Re-send the hidden/shown state now and then, so the dock's look can never get stuck
            // out of step with it (e.g. if an event was missed while the page was busy).
            if last_sync.elapsed() >= Duration::from_secs(1) {
                last_sync = std::time::Instant::now();
                let _ = app.emit("dock-hidden", hidden);
            }
            let Some(win) = app.get_webview_window("main") else { continue };
            let state = app.state::<DockState>();
            if taskbar::FULLSCREEN.load(Ordering::Relaxed) {
                continue; // dock is hidden for a full-screen game
            }
            let (Ok(pos), Ok(size), Ok(scale)) = (win.outer_position(), win.outer_size(), win.scale_factor()) else {
                continue;
            };
            let mut p = POINT::default();
            if unsafe { GetCursorPos(&mut p) }.is_err() {
                continue;
            }
            let panel_open = *state.panel_open.lock().unwrap();
            let (x, y) = ((p.x - pos.x) as f64 / scale, (p.y - pos.y) as f64 / scale);
            let over_island = state
                .hit_rects
                .lock()
                .unwrap()
                .iter()
                .any(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h);

            // Auto-hide.
            let s = settings::current();
            let want_hidden = if !s.auto_hide || panel_open || KEYBOARD_MODE.load(Ordering::Relaxed) {
                false
            } else if hidden {
                let at_edge = p.y >= pos.y + size.height as i32 - 2 && p.x >= pos.x && p.x < pos.x + size.width as i32;
                edge_since = if at_edge { edge_since.or(Some(std::time::Instant::now())) } else { None };
                !edge_since.is_some_and(|t| t.elapsed().as_millis() as f64 >= s.reveal_delay)
            } else {
                // Stay up while the mouse is anywhere in the dock's strip (including the gap under
                // it and the empty ends), not just over an island. Otherwise resting the mouse on
                // the bottom edge would hide the dock, then reveal it again, over and over.
                let strip_top =
                    pos.y + size.height as i32 - ((s.bar_height + s.bottom_gap + 12.0) * scale).round() as i32;
                let near = over_island || p.y >= strip_top;
                away_since = if near { None } else { away_since.or(Some(std::time::Instant::now())) };
                away_since.is_some_and(|t| t.elapsed().as_millis() >= 700)
            };
            if want_hidden != hidden {
                hidden = want_hidden;
                edge_since = None;
                away_since = None;
                log(if hidden { "auto-hide: hidden" } else { "auto-hide: shown" });
                let _ = app.emit("dock-hidden", hidden);
            }

            // Panels are islands too (their rects are sent with the rest), so even with one
            // open, clicks anywhere else go through to the app underneath.
            let want_ignore = hidden || !over_island;
            if ignoring != Some(want_ignore) {
                let _ = win.set_ignore_cursor_events(want_ignore);
                ignoring = Some(want_ignore);
            }
        }
    }
}

/// Gives the taskbar back and closes the dock.
#[tauri::command]
fn quit_dock(app: tauri::AppHandle) {
    taskbar::restore(None);
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Before anything slow (window, web view): get the Windows taskbar out of sight.
    taskbar::hide_early();
    tauri::Builder::default()
        // Only ever one dock. Launching it again (Start menu, or its own icon on the dock)
        // opens the settings window instead.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tauri::async_runtime::spawn(open_settings(app.clone()));
        }))
        .plugin(tauri_plugin_opener::init())
        // Updates come from the latest GitHub release, signed with our key (see scripts/release.ps1).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(DockState::default())
        .setup(|app| {
            // Any crash in a background thread gets written to dock.log instead of vanishing.
            std::panic::set_hook(Box::new(|info| log(&format!("panic: {info}"))));
            let s = settings::load(app.handle());
            taskbar::HIDE_IN_FULLSCREEN.store(s.hide_in_fullscreen, Ordering::Relaxed);
            let win = app.get_webview_window("main").expect("main window");
            set_no_activate(&win, true);
            taskbar::install_window_hooks(HWND(win.hwnd()?.0 as _), app.handle().clone());
            taskbar::set_pin_hotkeys(s.pin_hotkeys);
            // The window is created visible (tauri.conf.json): files dropped onto app icons only
            // reach us if WebView2's inner windows already exist when Tauri hooks up drag-and-drop.
            win.show()?;
            apply_replace_mode(app.handle(), s.replace_taskbar);
            start_click_through(app.handle().clone());
            if s.tray_icons {
                tray::start(app.handle().clone());
            }
            gamemode::create_pill(app.handle());
            gamemode::start(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            set_panel_open,
            set_hit_rects,
            save_settings,
            open_settings,
            settings::get_settings,
            apps::get_pins,
            apps::save_pins,
            apps::pin_from_shortcut,
            apps::launch,
            apps::list_windows,
            apps::focus_window,
            apps::minimize_window,
            apps::list_start_apps,
            icons::get_icons,
            media::now_playing,
            media::now_playing_art,
            media::media_control,
            taskbar::peek_tray,
            quit_dock,
            log_message,
            system::close_window,
            system::app_name,
            system::keyboard_state,
            system::set_keyboard_layout,
            system::system_stats,
            system::downloads_folder,
            system::list_downloads,
            system::get_note,
            system::save_note,
            system::show_thumbnails,
            system::hide_thumbnails,
            audio::audio_state,
            audio::set_volume,
            audio::set_app_volume,
            tray::tray_items,
            tray::tray_click,
            wifi::wifi_state,
            wifi::wifi_scan,
            wifi::wifi_connect,
            wifi::wifi_disconnect,
            wifi::wifi_set_enabled,
            shellapps::pin_from_app,
            shellapps::jump_list,
            shellapps::open_with,
            shellapps::power,
            stacks::list_folder,
            stacks::known_folder,
            stacks::pick_folder,
            stacks::toggle_desktop,
            stacks::open_files_with,
            games::list_games,
            gamedata::game_prefs,
            gamedata::set_game_prefs,
            gamedata::add_manual_game,
            gamedata::remove_manual_game,
            gamedata::pick_companion,
            gamedata::running_apps,
            gamemode::game_mode_state,
            gamemode::gpu_stats,
            quick::quick_state,
            quick::bluetooth_set_enabled,
            audio::set_default_output,
            audio::set_mic_muted,
            dock_keyboard,
            desktops::virtual_desktops,
            desktops::switch_desktop,
            jumptasks::jump_tasks,
            jumptasks::run_jump_task,
            filesearch::search_files,
            recycle::recycle_bin_state,
            recycle::recycle_bin_icons,
            recycle::empty_recycle_bin,
            recycle::recycle_files,
            backup::backup_settings,
            backup::restore_settings_backup,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, event| {
            if let tauri::RunEvent::Exit = event {
                taskbar::restore(None);
            }
        });
}
