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
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SendInput, UnregisterHotKey, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SHAppBarMessage, SetWindowSubclass, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, FindWindowExW, GetClassNameW, GetForegroundWindow, GetMessageW, GetSystemMetrics,
    GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
    RegisterShellHookWindow, RegisterWindowMessageW, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    HC_ACTION, KBDLLHOOKSTRUCT, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, WH_KEYBOARD_LL, WM_APP, WM_HOTKEY, WM_KEYDOWN,
    WM_SYSKEYDOWN,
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
/// What the shell last told us: something full-screen is in front (this includes the desktop).
static SHELL_SAYS_FULL: AtomicBool = AtomicBool::new(false);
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

/// True when the window in front is the desktop itself (or the dock). Windows counts the
/// desktop as a "full-screen app", so without this check the dock vanished whenever every
/// window was minimised.
fn desktop_in_front() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return true;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == std::process::id() {
            return true;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str())
    }
}

/// Hides the dock while a real full-screen app is in front, and shows it again otherwise.
/// Called when the shell reports a full-screen change and on every enforcer tick, because the
/// shell sends no new notice when focus moves from the desktop straight to a game.
fn update_fullscreen() {
    let h = DOCK_HWND.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let full = SHELL_SAYS_FULL.load(Ordering::Relaxed) && HIDE_IN_FULLSCREEN.load(Ordering::Relaxed) && !desktop_in_front();
    if FULLSCREEN.swap(full, Ordering::Relaxed) != full {
        unsafe {
            let _ = ShowWindow(HWND(h as *mut _), if full { SW_HIDE } else { SW_SHOWNOACTIVATE });
        }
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
                SHELL_SAYS_FULL.store(lp.0 != 0, Ordering::Relaxed);
                update_fullscreen();
            }
            _ => {}
        }
        return LRESULT(0);
    }
    if msg == WM_HOTKEY {
        let id = wp.0.wrapping_sub(HOTKEY_BASE as usize);
        if let Some(&(_, _, action)) = HOTKEYS.get(id) {
            emit_hotkey(action);
            return LRESULT(0);
        }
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
    MAIN_HWND.store(dock.0 as isize, Ordering::Relaxed);
    unsafe {
        SHELLHOOK_MSG.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        let _ = RegisterShellHookWindow(dock);
        let _ = SetWindowSubclass(dock, Some(dock_subclass), 1, 0);
    }
}

// ---------- Taskbar shortcuts ----------
//
//   Win+1 … Win+9         open / switch to that pinned app
//   Win+Shift+1 … 9       open a new copy of that pinned app
//   Win+T                 move the keyboard onto the dock (arrows, Enter, Esc)
//
// Windows' own taskbar owns these keys even while it's hidden. We first try to register them
// as normal hotkeys; if Explorer already holds them, a low-level keyboard hook catches them
// before Explorer sees them (and lets every other key through untouched).

const HOTKEY_BASE: i32 = 0x1D00;

#[derive(Clone, Copy, PartialEq, Debug)]
enum HotkeyAction {
    /// Same as clicking pinned app N (0-based).
    Pin(u32),
    /// Open a new copy of pinned app N (like a middle-click).
    PinNew(u32),
    /// Win+T: keyboard focus on the dock.
    DockKeyboard,
}

/// Every shortcut: (needs Shift, key, what it does). The index is the hotkey id offset.
const HOTKEYS: [(bool, u8, HotkeyAction); 19] = {
    let mut out = [(false, 0u8, HotkeyAction::DockKeyboard); 19];
    let mut i = 0;
    while i < 9 {
        out[i] = (false, b'1' + i as u8, HotkeyAction::Pin(i as u32));
        out[9 + i] = (true, b'1' + i as u8, HotkeyAction::PinNew(i as u32));
        i += 1;
    }
    out[18] = (false, b'T', HotkeyAction::DockKeyboard);
    out
};

/// Which shortcut (if any) a Win+key press is, given the other modifiers held. Ctrl and Alt
/// combos are always left alone (Ctrl+Win+digit and friends belong to Windows / other apps).
fn match_hotkey(vk: u32, shift: bool, ctrl_or_alt: bool) -> Option<HotkeyAction> {
    if ctrl_or_alt {
        return None;
    }
    HOTKEYS.iter().find(|(s, k, _)| *s == shift && *k as u32 == vk).map(|h| h.2)
}

/// The "Taskbar shortcuts" setting (Win+1…9 and friends).
static PIN_HOTKEYS: AtomicBool = AtomicBool::new(false);
static HOTKEYS_REGISTERED: AtomicBool = AtomicBool::new(false);
static KEY_HOOK_STARTED: AtomicBool = AtomicBool::new(false);
/// The key currently held down through the hook (so key repeat doesn't fire again, and its
/// key-up gets swallowed too).
static HELD_KEY: AtomicU32 = AtomicU32::new(0);
/// The dock window, whether or not it's replacing the taskbar.
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

fn emit_hotkey(action: HotkeyAction) {
    if let Some(app) = APP.get() {
        let _ = match action {
            HotkeyAction::Pin(i) => app.emit("pin-hotkey", i),
            HotkeyAction::PinNew(i) => app.emit("pin-hotkey-new", i),
            HotkeyAction::DockKeyboard => app.emit("dock-keyboard", ()),
        };
    }
}

/// Turns the shortcuts on or off. Call on the main thread (hotkeys belong to the dock window's thread).
pub fn set_pin_hotkeys(on: bool) {
    PIN_HOTKEYS.store(on, Ordering::Relaxed);
    let h = MAIN_HWND.load(Ordering::Relaxed);
    if h == 0 {
        return;
    }
    let hwnd = HWND(h as *mut _);
    let unregister_all = || {
        for i in 0..HOTKEYS.len() {
            let _ = unsafe { UnregisterHotKey(Some(hwnd), HOTKEY_BASE + i as i32) };
        }
    };
    if !on {
        if HOTKEYS_REGISTERED.swap(false, Ordering::Relaxed) {
            unregister_all();
        }
        return; // a running hook just stops catching keys (it checks PIN_HOTKEYS)
    }
    if HOTKEYS_REGISTERED.load(Ordering::Relaxed) || KEY_HOOK_STARTED.load(Ordering::Relaxed) {
        return;
    }
    let all_ok = HOTKEYS.iter().enumerate().all(|(i, &(shift, k, _))| {
        let mods = if shift { MOD_WIN | MOD_SHIFT | MOD_NOREPEAT } else { MOD_WIN | MOD_NOREPEAT };
        unsafe { RegisterHotKey(Some(hwnd), HOTKEY_BASE + i as i32, mods, k as u32).is_ok() }
    });
    if all_ok {
        HOTKEYS_REGISTERED.store(true, Ordering::Relaxed);
        crate::log("pin hotkeys: registered Win+1..9, Win+Shift+1..9, Win+T");
        return;
    }
    unregister_all();
    crate::log("pin hotkeys: Windows holds the taskbar shortcuts, using a keyboard hook");
    start_key_hook();
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000 != 0 }
}

unsafe extern "system" fn key_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && PIN_HOTKEYS.load(Ordering::Relaxed) {
        let kb = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let vk = kb.vkCode;
        // Key presses sent by other programs (macro tools) count too. The blank key we send
        // below isn't one of our keys, so it can't loop back in here.
        let msg = wp.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        if down {
            if key_down(VK_LWIN) || key_down(VK_RWIN) {
                let ctrl_or_alt = key_down(VK_CONTROL) || key_down(VK_MENU);
                if let Some(action) = match_hotkey(vk, key_down(VK_SHIFT), ctrl_or_alt) {
                    if HELD_KEY.swap(vk, Ordering::Relaxed) != vk {
                        emit_hotkey(action);
                        // Releasing Win after a swallowed key would open the Start menu, because
                        // Windows thinks Win was pressed on its own. A harmless unassigned key stops that.
                        let blank = VIRTUAL_KEY(0xE8);
                        let inputs = [key(blank, false), key(blank, true)];
                        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
                    }
                    return LRESULT(1);
                }
            }
        } else if vk != 0 && HELD_KEY.load(Ordering::Relaxed) == vk {
            HELD_KEY.store(0, Ordering::Relaxed);
            return LRESULT(1); // the matching key-up of a swallowed press
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

#[cfg(test)]
mod hotkey_tests {
    use super::*;

    #[test]
    fn matches_the_right_shortcuts() {
        assert_eq!(match_hotkey(b'1' as u32, false, false), Some(HotkeyAction::Pin(0)));
        assert_eq!(match_hotkey(b'9' as u32, false, false), Some(HotkeyAction::Pin(8)));
        assert_eq!(match_hotkey(b'3' as u32, true, false), Some(HotkeyAction::PinNew(2)));
        assert_eq!(match_hotkey(b'T' as u32, false, false), Some(HotkeyAction::DockKeyboard));
        // Left alone: Win+Shift+T, Win+0, Ctrl/Alt combos, other letters.
        assert_eq!(match_hotkey(b'T' as u32, true, false), None);
        assert_eq!(match_hotkey(b'0' as u32, false, false), None);
        assert_eq!(match_hotkey(b'1' as u32, false, true), None);
        assert_eq!(match_hotkey(b'1' as u32, true, true), None);
        assert_eq!(match_hotkey(b'D' as u32, false, false), None);
    }

    #[test]
    fn shortcuts_are_unique() {
        for (i, a) in HOTKEYS.iter().enumerate() {
            for b in &HOTKEYS[i + 1..] {
                assert!(!(a.0 == b.0 && a.1 == b.1), "duplicate shortcut");
            }
        }
    }
}

/// Low-level keyboard hooks run on the thread that set them, which needs a message loop.
fn start_key_hook() {
    if KEY_HOOK_STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(|| unsafe {
        let module = GetModuleHandleW(None).ok();
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_hook), module.map(|m| m.into()), 0) {
            Ok(_) => {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            Err(e) => {
                crate::log(&format!("pin hotkeys: keyboard hook failed: {e}"));
                KEY_HOOK_STARTED.store(false, Ordering::Relaxed);
            }
        }
    });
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

/// Set once `take_over` has run, so the early hider knows when replace mode was later turned off.
static TOOK_OVER: AtomicBool = AtomicBool::new(false);

/// Runs first thing at launch, before the dock's window and web view exist (they take a
/// second or two at sign-in). If replace mode is on, the Windows taskbar is hidden straight
/// away and kept hidden every 50 ms for the first 30 s, while Explorer is still starting up
/// and likes to re-show it. A watchdog is started at once too, so a crash during start-up
/// still gives the taskbar back.
pub fn hide_early() {
    let replace = std::env::var("APPDATA")
        .ok()
        .map(|d| PathBuf::from(d).join("com.paul.islandsdock").join("settings.json"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .map(|v| v.get("replaceTaskbar").and_then(|b| b.as_bool()).unwrap_or(true))
        .unwrap_or(true); // first run: replace mode is on by default
    if !replace {
        return;
    }
    // Launching the dock again only opens settings in the running one. That second copy must
    // not start a watchdog, which would bring the taskbar back as soon as the copy quits.
    unsafe {
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;
        let first = CreateMutexW(None, false, w!("Local\\IslandsDockRunning")).is_ok()
            && GetLastError() != ERROR_ALREADY_EXISTS;
        if !first {
            return;
        }
        // The handle stays open for the life of the process, which is what keeps the name taken.
    }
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
    spawn_watchdog(HWND::default());
    std::thread::spawn(|| {
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(30) {
            // Replace mode was switched off in settings: leave the taskbar alone.
            if TOOK_OVER.load(Ordering::Relaxed) && DOCK_HWND.load(Ordering::Relaxed) == 0 {
                return;
            }
            if now_ms() >= PEEK_UNTIL_MS.load(Ordering::Relaxed) {
                for t in taskbars() {
                    unsafe {
                        if IsWindowVisible(t).as_bool() {
                            let _ = ShowWindow(t, SW_HIDE);
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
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
    TOOK_OVER.store(true, Ordering::Relaxed);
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
            update_fullscreen();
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

pub(crate) fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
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
    // The early watchdog (no window yet) and the full one each get their own copy.
    let suffix = if dock.is_invalid() { "early" } else { "dock" };
    let copy = dir.join(format!("watchdog-{}-{suffix}.exe", std::process::id()));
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
    // 0 = started by `hide_early`, before the dock had a window.
    restore((dock_hwnd != 0).then(|| HWND(dock_hwnd as *mut _)));
}
