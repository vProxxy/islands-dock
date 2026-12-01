//! Pinned apps, launching, the list of open windows, and Start-menu apps for the launcher.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::{Emitter, Manager};
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, TRUE};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumWindows, PeekMessageW, MSG, PM_NOREMOVE, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
    WS_EX_TOOLWINDOW,
};

/// One pinned app as stored in pins.json.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub name: String,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub aumid: Option<String>,
    #[serde(default)]
    pub exe: Option<String>,
    /// Extra process names (e.g. "Spotify.exe") that count as this app running.
    #[serde(default)]
    pub match_exe: Vec<String>,
    /// Window class that counts as this app running (File Explorer windows are "CabinetWClass").
    #[serde(default)]
    pub match_class: Option<String>,
    /// Window title that counts as this app running (Settings runs inside ApplicationFrameHost).
    #[serde(default)]
    pub match_title: Option<String>,
    /// Set for a folder pin (a "stack"): clicking shows the folder's newest items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// A pin plus what the UI needs: where to launch it from and where to get its icon.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPin {
    #[serde(flatten)]
    pub pin: Pin,
    pub target: Option<String>,
}

const DEFAULT_PINS: &str = include_str!("default_pins.json");

fn pins_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("pins.json"))
}

/// Replaces %NAME% with that environment variable (e.g. %APPDATA%), so pins.json can use
/// paths that work on anyone's PC.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else { break };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match std::env::var(name) {
            Ok(v) if !name.is_empty() => out.push_str(&v),
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

fn resolve_target(p: &Pin) -> Option<String> {
    if let Some(f) = &p.folder {
        let f = expand_env(f);
        return Path::new(&f).is_dir().then_some(f);
    }
    if let Some(s) = p.shortcut.as_deref().map(expand_env) {
        if Path::new(&s).exists() {
            return Some(s);
        }
    }
    if let Some(a) = &p.aumid {
        return Some(format!("shell:AppsFolder\\{a}"));
    }
    p.exe.as_deref().map(expand_env).filter(|e| Path::new(e).exists())
}

/// Reads pins.json from the app's config folder, creating it from the defaults the first time.
#[tauri::command]
pub fn get_pins(app: tauri::AppHandle) -> Result<Vec<ResolvedPin>, String> {
    let path = pins_path(&app)?;
    if !path.exists() {
        std::fs::write(&path, DEFAULT_PINS).map_err(|e| e.to_string())?;
    }
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let pins: Vec<Pin> = serde_json::from_str(&text).map_err(|e| format!("pins.json: {e}"))?;
    Ok(pins
        .into_iter()
        .map(|pin| ResolvedPin { target: resolve_target(&pin), pin })
        .collect())
}

/// Replaces the pinned apps (order matters) and tells the dock to reload them.
#[tauri::command]
pub fn save_pins(app: tauri::AppHandle, pins: Vec<Pin>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&pins).map_err(|e| e.to_string())?;
    std::fs::write(pins_path(&app)?, text).map_err(|e| e.to_string())?;
    let _ = app.emit("pins-changed", ());
    Ok(())
}

/// Finds the program a .lnk shortcut points at (so the dock can tell when it's running).
pub(crate) fn shortcut_target(path: &str) -> Option<String> {
    let path = path.to_string();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_str()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let s = wide_to_string(&buf);
        (!s.is_empty()).then_some(s)
    })
    .join()
    .ok()
    .flatten()
}

/// Builds a pin for a Start-menu shortcut picked in settings.
#[tauri::command]
pub fn pin_from_shortcut(path: String) -> ResolvedPin {
    let name = Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().to_string();
    let exe = shortcut_target(&path).filter(|t| t.to_lowercase().ends_with(".exe"));
    let pin = Pin {
        name,
        shortcut: Some(path),
        aumid: None,
        exe,
        match_exe: Vec::new(),
        match_class: None,
        match_title: None,
        folder: None,
    };
    ResolvedPin { target: resolve_target(&pin), pin }
}

/// Opens a shortcut, exe, `shell:AppsFolder\...` id, or `ms-…:` link the same way double-clicking would.
#[tauri::command]
pub fn launch(target: String) -> Result<(), String> {
    let dir = Path::new(&target)
        .parent()
        .filter(|d| d.is_dir())
        .map(|d| HSTRING::from(d.as_os_str()));
    let file = HSTRING::from(target.as_str());
    let r = unsafe {
        match &dir {
            Some(d) => ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), d, SW_SHOWNORMAL),
            None => ShellExecuteW(None, w!("open"), &file, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL),
        }
    };
    // ShellExecute returns a value > 32 on success.
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("couldn't open {target} (code {})", r.0 as isize))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    pub exe: String,
    pub class: String,
    pub foreground: bool,
    pub minimized: bool,
}

fn wide_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub(crate) unsafe fn process_exe(pid: u32) -> String {
    let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return String::new();
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
    let _ = CloseHandle(h);
    if ok.is_ok() {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

struct EnumState {
    out: Vec<WinInfo>,
    fg: HWND,
    own_pid: u32,
}

unsafe extern "system" fn enum_cb(hwnd: HWND, l: LPARAM) -> BOOL {
    let st = &mut *(l.0 as *mut EnumState);
    if !IsWindowVisible(hwnd).as_bool() {
        return TRUE;
    }
    if let Ok(owner) = GetWindow(hwnd, GW_OWNER) {
        if !owner.is_invalid() {
            return TRUE;
        }
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 {
        return TRUE;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut _ as *mut _,
        std::mem::size_of::<u32>() as u32,
    );
    if cloaked != 0 || GetWindowTextLengthW(hwnd) == 0 {
        return TRUE;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == st.own_pid {
        return TRUE;
    }
    let mut title = [0u16; 512];
    GetWindowTextW(hwnd, &mut title);
    let mut class = [0u16; 256];
    GetClassNameW(hwnd, &mut class);
    st.out.push(WinInfo {
        hwnd: hwnd.0 as isize,
        title: wide_to_string(&title),
        exe: process_exe(pid),
        class: wide_to_string(&class),
        foreground: hwnd == st.fg,
        minimized: IsIconic(hwnd).as_bool(),
    });
    TRUE
}

/// Every normal app window that would show on the Windows taskbar.
#[tauri::command]
pub fn list_windows() -> Vec<WinInfo> {
    let mut st = EnumState {
        out: Vec::new(),
        fg: unsafe { GetForegroundWindow() },
        own_pid: std::process::id(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut st as *mut _ as isize));
    }
    st.out
}

/// Brings a window to the front (restoring it if minimised).
#[tauri::command]
pub fn focus_window(hwnd: isize) {
    let h = HWND(hwnd as *mut _);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
        // Windows only lets the app that got the last key or click change the front window.
        // After a Win+number press caught by the keyboard hook that's not us, so borrow the
        // front app's input state for a moment, which lifts the restriction.
        let fg = GetForegroundWindow();
        if fg != h && !fg.is_invalid() {
            let mut msg = MSG::default();
            let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE); // gives this thread an input queue
            let me = GetCurrentThreadId();
            let theirs = GetWindowThreadProcessId(fg, None);
            if theirs != 0 && theirs != me && AttachThreadInput(me, theirs, true).as_bool() {
                let _ = BringWindowToTop(h);
                let _ = SetForegroundWindow(h);
                let _ = AttachThreadInput(me, theirs, false);
            }
        }
    }
}

#[tauri::command]
pub fn minimize_window(hwnd: isize) {
    unsafe {
        let _ = ShowWindow(HWND(hwnd as *mut _), SW_MINIMIZE);
    }
}

#[derive(Serialize)]
pub struct StartApp {
    pub name: String,
    pub target: String,
    /// The app's ID in Windows' "All apps" list (for pinning); missing for plain shortcuts.
    pub aumid: Option<String>,
}

fn collect_lnks(dir: &Path, out: &mut Vec<StartApp>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_lnks(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            let name = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if lower.contains("uninstall") || lower.contains("readme") || lower.contains("help") {
                continue;
            }
            out.push(StartApp { name, target: p.to_string_lossy().to_string(), aumid: None });
        }
    }
}

/// Every installed app, alphabetical: Windows' "All apps" list (which includes Microsoft Store
/// apps), falling back to the Start menu's shortcut folders if that can't be read.
#[tauri::command]
pub async fn list_start_apps() -> Vec<StartApp> {
    if let Some(all) = crate::shellapps::list_all_apps().filter(|a| !a.is_empty()) {
        return all
            .into_iter()
            .map(|a| StartApp { name: a.name, target: a.target, aumid: Some(a.aumid) })
            .collect();
    }
    let mut out = Vec::new();
    for var in ["ProgramData", "APPDATA"] {
        if let Ok(base) = std::env::var(var) {
            collect_lnks(&Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"), &mut out);
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out.dedup_by_key(|a| a.name.to_lowercase());
    out
}
