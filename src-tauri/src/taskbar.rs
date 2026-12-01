//! Replacing the Windows taskbar safely.
//!
//! While the dock runs in "replace" mode it:
//!   1. turns on taskbar auto-hide (remembering whether it was on before),
//!   2. hides the taskbar windows outright, re-hiding them if Explorer brings them back,
//!   3. registers the dock as an "app bar" so maximised windows stop above it,
//!   4. starts a watchdog process that undoes all of this if the dock dies.
//!
//! Everything is undone by `restore()`, which the dock, the watchdog, and
//! `islands-dock.exe --restore-taskbar` all call.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use tauri::Emitter;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    VK_LWIN,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SHAppBarMessage, SetWindowSubclass, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetSystemMetrics, GetWindowRect, IsWindowVisible, RegisterShellHookWindow,
    RegisterWindowMessageW, SetWindowPos, ShowWindow,
    SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
    WM_APP,
};

// Shell app-bar messages and flags (shellapi.h).
const ABM_NEW: u32 = 0;
const ABM_REMOVE: u32 = 1;
const ABM_QUERYPOS: u32 = 2;
const ABM_SETPOS: u32 = 3;
const ABM_GETSTATE: u32 = 4;
const ABM_SETSTATE: u32 = 10;
const ABE_BOTTOM: u32 = 3;
const ABS_AUTOHIDE: isize = 1;
const ABN_POSCHANGED: u32 = 1;
const ABN_FULLSCREENAPP: u32 = 2;
const APPBAR_CALLBACK: u32 = WM_APP + 0x42;

static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);
static RESERVE_PX: AtomicIsize = AtomicIsize::new(0);
/// Set while a full-screen app (a game) is in front and the dock is hidden for it.
pub static FULLSCREEN: AtomicBool = AtomicBool::new(false);
/// The "Hide during full-screen games" setting.
pub static HIDE_IN_FULLSCREEN: AtomicBool = AtomicBool::new(true);
/// While "now" (unix ms) is before this, the real taskbar is allowed to show (tray peek).
static PEEK_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedState {
    original_auto_hide: bool,
}

fn state_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(base).join("islands-dock");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn state_file() -> PathBuf {
    state_dir().join("taskbar-state.json")
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn abd(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

/// Explorer's main taskbar plus one per extra monitor. Skips our own stand-in tray window
/// (tray.rs), which shares the "Shell_TrayWnd" name.
fn taskbars() -> Vec<HWND> {
    let mut out = Vec::new();
    let own_pid = std::process::id();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut prev = HWND::default();
        unsafe {
            while let Ok(h) = FindWindowExW(None, Some(prev), class, PCWSTR::null()) {
                if h.is_invalid() {
                    break;
                }
                let mut pid = 0u32;
                windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid));
                if pid != own_pid {
                    out.push(h);
                }
                prev = h;
            }
        }
    }
    out
}

fn auto_hide() -> bool {
    let mut d = abd(HWND::default());
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut d) as isize & ABS_AUTOHIDE != 0 }
}

fn set_auto_hide(on: bool) {
    let mut d = abd(HWND::default());
    d.lParam = LPARAM(if on { ABS_AUTOHIDE } else { 0 });
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
}

fn screen() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

/// Claims the bottom strip of the primary screen for the dock.
fn set_appbar_pos(hwnd: HWND, height: i32) {
    let (w, h) = screen();
    let mut d = abd(hwnd);
    d.uEdge = ABE_BOTTOM;
    d.rc = RECT { left: 0, top: h - height, right: w, bottom: h };
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut d);
        // QUERYPOS may nudge the bottom up (e.g. another app bar); keep our height from there.
        d.rc.top = d.rc.bottom - height;
        SHAppBarMessage(ABM_SETPOS, &mut d);
    }
}

/// Lets the dock hear about full-screen apps and screen changes from the shell.
unsafe extern "system" fn dock_subclass(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == APPBAR_CALLBACK {
        match wp.0 as u32 {
            ABN_POSCHANGED => set_appbar_pos(hwnd, RESERVE_PX.load(Ordering::Relaxed) as i32),
            ABN_FULLSCREENAPP => {
                let full = lp.0 != 0 && HIDE_IN_FULLSCREEN.load(Ordering::Relaxed);
                FULLSCREEN.store(full, Ordering::Relaxed);
                let _ = ShowWindow(hwnd, if full { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
            _ => {}
        }
        return LRESULT(0);
    }
    let shell_msg = SHELLHOOK_MSG.load(Ordering::Relaxed);
    if shell_msg != 0 && msg == shell_msg {
        if let Some(app) = APP.get() {
            let target = lp.0 as isize;
            match wp.0 as u32 {
                // An app is asking for attention (it would flash orange on the Windows taskbar).
                HSHELL_FLASH => {
                    let _ = app.emit("window-flash", target);
                }
                HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => {
                    let _ = app.emit("window-activated", target);
                }
                HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_REDRAW => {
                    let _ = app.emit("windows-changed", target);
                }
                _ => {}
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

// Shell hook notification codes (winuser.h).
const HSHELL_WINDOWCREATED: u32 = 1;
const HSHELL_WINDOWDESTROYED: u32 = 2;
const HSHELL_WINDOWACTIVATED: u32 = 4;
const HSHELL_REDRAW: u32 = 6;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;
const HSHELL_FLASH: u32 = 0x8006;

static SHELLHOOK_MSG: AtomicU32 = AtomicU32::new(0);
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Hooks the dock window up to the shell: app-bar notifications (full-screen games) and
/// shell-hook messages (window opened/closed/flashing). Call once, on the main thread.
pub fn install_window_hooks(dock: HWND, app: tauri::AppHandle) {
    let _ = APP.set(app);
    unsafe {
        SHELLHOOK_MSG.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        let _ = RegisterShellHookWindow(dock);
        let _ = SetWindowSubclass(dock, Some(dock_subclass), 1, 0);
    }
}

/// Changes how much of the screen bottom the dock reserves (physical px).
pub fn set_reserve(reserve: i32) {
    let h = DOCK_HWND.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    RESERVE_PX.store(reserve as isize, Ordering::Relaxed);
    set_appbar_pos(HWND(h as *mut _), reserve);
}

/// Starts replace mode, reserving `reserve` physical px at the bottom.
/// Must be called on the window's own (main) thread.
pub fn take_over(dock: HWND, reserve: i32) {
    // Remember the user's own auto-hide setting — but only if we haven't already
    // (after a crash the current state is ours, not theirs).
    if !state_file().exists() {
        let saved = SavedState { original_auto_hide: auto_hide() };
        let _ = std::fs::write(state_file(), serde_json::to_string(&saved).unwrap_or_default());
    }
    set_auto_hide(true);
    for t in taskbars() {
        unsafe {
            let _ = ShowWindow(t, SW_HIDE);
        }
    }

    RESERVE_PX.store(reserve as isize, Ordering::Relaxed);
    DOCK_HWND.store(dock.0 as isize, Ordering::Relaxed);
    unsafe {
        let mut d = abd(dock);
        d.uCallbackMessage = APPBAR_CALLBACK;
        SHAppBarMessage(ABM_NEW, &mut d);
    }
    set_appbar_pos(dock, reserve);

    spawn_watchdog(dock);
    start_enforcer();
}

/// Explorer re-shows the taskbar now and then (restarts, Start menu). Hide it again.
fn start_enforcer() {
    std::thread::spawn(|| {
        let (_, screen_h) = screen();
        let mut peek_started_ms = 0u64;
        loop {
            std::thread::sleep(Duration::from_millis(400));
            if DOCK_HWND.load(Ordering::Relaxed) == 0 {
                return; // restored
            }
            let peeking = now_ms() < PEEK_UNTIL_MS.load(Ordering::Relaxed);
            if peeking {
                if peek_started_ms == 0 {
                    peek_started_ms = now_ms();
                }
                // End the peek early once the auto-hide taskbar has slid back down.
                let main = taskbars().into_iter().next();
                let collapsed = main.is_some_and(|t| {
                    let mut r = RECT::default();
                    unsafe { GetWindowRect(t, &mut r).is_ok() && r.top >= screen_h - 4 }
                });
                if collapsed && now_ms() - peek_started_ms > 2500 {
                    PEEK_UNTIL_MS.store(0, Ordering::Relaxed);
                }
                continue;
            }
            peek_started_ms = 0;
            keep_dock_at_bottom(screen_h);
            for t in taskbars() {
                unsafe {
                    if IsWindowVisible(t).as_bool() {
                        let _ = ShowWindow(t, SW_HIDE);
                    }
                }
            }
        }
    });
}

/// When the dock reserves its strip, Windows nudges the dock window up to fit the now-smaller
/// usable area. Pull it back down so it sits on the very bottom edge, inside its own strip.
fn keep_dock_at_bottom(screen_h: i32) {
    let h = DOCK_HWND.load(Ordering::Relaxed);
    if h == 0 || FULLSCREEN.load(Ordering::Relaxed) {
        return;
    }
    let hwnd = HWND(h as *mut _);
    let mut r = RECT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut r).is_ok() && r.bottom != screen_h {
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                screen_h - (r.bottom - r.top),
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                ..Default::default()
            },
        },
    }
}

/// Briefly brings back the real taskbar with its system-tray icons focused (Win+B),
/// so background apps like Steam or Surfshark can be reached.
#[tauri::command]
pub fn peek_tray() {
    PEEK_UNTIL_MS.store(now_ms() + 20_000, Ordering::Relaxed);
    for t in taskbars() {
        unsafe {
            let _ = ShowWindow(t, SW_SHOWNOACTIVATE);
        }
    }
    let b = VIRTUAL_KEY(b'B' as u16);
    let inputs = [key(VK_LWIN, false), key(b, false), key(b, true), key(VK_LWIN, true)];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Puts everything back the way the user had it. Safe to call more than once,
/// and from another process (the watchdog) after the dock has died.
pub fn restore(dock: Option<HWND>) {
    let dock = dock.or_else(|| {
        let h = DOCK_HWND.swap(0, Ordering::Relaxed);
        (h != 0).then(|| HWND(h as *mut _))
    });
    if let Some(h) = dock {
        let mut d = abd(h);
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut d);
        }
    }
    if let Ok(text) = std::fs::read_to_string(state_file()) {
        if let Ok(saved) = serde_json::from_str::<SavedState>(&text) {
            set_auto_hide(saved.original_auto_hide);
        }
        let _ = std::fs::remove_file(state_file());
    }
    for t in taskbars() {
        unsafe {
            let _ = ShowWindow(t, SW_SHOW);
        }
    }
}

/// Runs a copy of this exe that waits for the dock to exit, then restores the taskbar.
/// It's a copy so the original exe isn't locked while you rebuild it.
fn spawn_watchdog(dock: HWND) {
    let dir = state_dir();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("watchdog-") && name.ends_with(".exe") {
                let _ = std::fs::remove_file(e.path()); // fails harmlessly if still running
            }
        }
    }
    let Ok(me) = std::env::current_exe() else { return };
    let copy = dir.join(format!("watchdog-{}.exe", std::process::id()));
    if std::fs::copy(&me, &copy).is_err() {
        return;
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let _ = std::process::Command::new(copy)
        .args(["--watchdog", &std::process::id().to_string(), &(dock.0 as isize).to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Entry point for `--watchdog <dock pid> <dock window>`.
pub fn watchdog(pid: u32, dock_hwnd: isize) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
        }
    }
    restore(Some(HWND(dock_hwnd as *mut _)));
}
