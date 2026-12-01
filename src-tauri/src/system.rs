//! System bits the dock shows or controls: window actions, app names, keyboard layouts,
//! CPU/RAM/disk stats, the Downloads folder, the sticky note, and live window thumbnails.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Globalization::LCIDToLocaleName;
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY,
    DWM_TNP_VISIBLE,
};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, GetLogicalDriveStringsW,
    VerQueryValueW,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_CLOSE, WM_INPUTLANGCHANGEREQUEST,
};

// ---------- windows and apps ----------

/// Politely asks a window to close (same as clicking its X).
#[tauri::command]
pub fn close_window(hwnd: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// The friendly name an exe gives itself ("Spotify", "Google Chrome"), else its file name.
#[tauri::command]
pub fn app_name(exe: String) -> String {
    let fallback = || {
        std::path::Path::new(&exe).file_stem().unwrap_or_default().to_string_lossy().to_string()
    };
    unsafe {
        let path = HSTRING::from(exe.as_str());
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return fallback();
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _).is_err() {
            return fallback();
        }
        // Language/codepage of the first translation, then its FileDescription.
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(data.as_ptr() as *const _, w!(r"\VarFileInfo\Translation"), &mut ptr, &mut len).as_bool()
            || len < 4
        {
            return fallback();
        }
        let tr = std::slice::from_raw_parts(ptr as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", tr[0], tr[1]));
        if VerQueryValueW(data.as_ptr() as *const _, &key, &mut ptr, &mut len).as_bool() && len > 1 {
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize - 1));
            let s = s.trim();
            if !s.is_empty() {
                return s.to_string();
            }
        }
        fallback()
    }
}

// ---------- keyboard layout ----------

#[derive(Serialize)]
pub struct KeyboardLayout {
    id: isize,
    /// e.g. "en-US"
    tag: String,
}

#[derive(Serialize)]
pub struct KeyboardState {
    current: isize,
    layouts: Vec<KeyboardLayout>,
}

fn layout_tag(hkl: HKL) -> String {
    let langid = (hkl.0 as usize & 0xFFFF) as u32;
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(langid, Some(&mut buf), 0) };
    if n > 1 {
        String::from_utf16_lossy(&buf[..n as usize - 1])
    } else {
        format!("{langid:04x}")
    }
}

/// The installed keyboard layouts and the one the app you're using has active.
#[tauri::command]
pub fn keyboard_state() -> KeyboardState {
    unsafe {
        let n = GetKeyboardLayoutList(None);
        let mut list = vec![HKL::default(); n.max(0) as usize];
        GetKeyboardLayoutList(Some(&mut list));
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        KeyboardState {
            current: GetKeyboardLayout(tid).0 as isize,
            layouts: list.into_iter().map(|h| KeyboardLayout { id: h.0 as isize, tag: layout_tag(h) }).collect(),
        }
    }
}

/// Switches the app you're using to another keyboard layout.
#[tauri::command]
pub fn set_keyboard_layout(id: isize) {
    unsafe {
        let fg = GetForegroundWindow();
        let _ = PostMessageW(Some(fg), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(id));
    }
}

// ---------- CPU, RAM, disks ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    root: String,
    total: u64,
    free: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStats {
    /// 0–100, averaged since the previous call.
    cpu: f64,
    ram_used: u64,
    ram_total: u64,
    drives: Vec<Drive>,
    /// °C; null when no CPU temperature source works on this PC (see `temps`).
    cpu_temp: Option<f64>,
    /// °C; null without an NVIDIA card.
    gpu_temp: Option<f64>,
}

static LAST_CPU: Mutex<Option<(u64, u64)>> = Mutex::new(None);

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// `temps`: also report temperatures (only read while the TEMP widget is on).
#[tauri::command]
pub fn system_stats(temps: Option<bool>) -> SystemStats {
    // Cached by a background thread, so this never waits on WMI or the GPU driver.
    let t = if temps.unwrap_or(false) { crate::temps::latest() } else { crate::temps::Temps::default() };
    unsafe {
        // CPU: share of time not idle since last time we looked.
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let mut cpu = 0.0;
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            let (idle, total) = (ft(idle), ft(kernel) + ft(user)); // kernel time includes idle
            let mut last = LAST_CPU.lock().unwrap();
            if let Some((li, lt)) = *last {
                let (di, dt) = (idle.saturating_sub(li), total.saturating_sub(lt));
                if dt > 0 {
                    cpu = (1.0 - di as f64 / dt as f64).clamp(0.0, 1.0) * 100.0;
                }
            }
            *last = Some((idle, total));
        }

        let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let _ = GlobalMemoryStatusEx(&mut mem);

        let mut drives = Vec::new();
        let mut buf = [0u16; 256];
        let n = GetLogicalDriveStringsW(Some(&mut buf)) as usize;
        for root in String::from_utf16_lossy(&buf[..n.min(buf.len())]).split('\0').filter(|s| !s.is_empty()) {
            let h = HSTRING::from(root);
            if GetDriveTypeW(&h) != 3 {
                continue; // fixed disks only
            }
            let (mut total, mut free) = (0u64, 0u64);
            if GetDiskFreeSpaceExW(&h, None, Some(&mut total), Some(&mut free)).is_ok() {
                drives.push(Drive { root: root.to_string(), total, free });
            }
        }

        SystemStats {
            cpu,
            ram_used: mem.ullTotalPhys - mem.ullAvailPhys,
            ram_total: mem.ullTotalPhys,
            drives,
            cpu_temp: t.cpu,
            gpu_temp: t.gpu,
        }
    }
}

// ---------- Downloads ----------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub name: String,
    pub path: String,
    /// Unix ms.
    pub modified: u64,
    pub is_dir: bool,
    pub size: u64,
}

fn downloads_dir() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

#[tauri::command]
pub fn downloads_folder() -> Option<String> {
    downloads_dir().map(|p| p.to_string_lossy().to_string())
}

/// Most recent things in Downloads, newest first (half-finished downloads left out).
#[tauri::command]
pub fn list_downloads(limit: Option<usize>) -> Vec<DownloadItem> {
    let Some(dir) = downloads_dir() else { return Vec::new() };
    list_dir(&dir, limit.unwrap_or(16))
}

/// The newest `limit` things in a folder, newest first. Hidden files, desktop.ini and
/// half-finished downloads are left out.
pub fn list_dir(dir: &std::path::Path, limit: usize) -> Vec<DownloadItem> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut items: Vec<DownloadItem> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let lower = name.to_lowercase();
            if name.starts_with('.')
                || lower == "desktop.ini"
                || [".crdownload", ".part", ".tmp", ".partial"].iter().any(|x| lower.ends_with(x))
            {
                return None;
            }
            let meta = e.metadata().ok()?;
            let modified = meta
                .modified()
                .ok()?
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis() as u64;
            Some(DownloadItem {
                name,
                path: e.path().to_string_lossy().to_string(),
                modified,
                is_dir: meta.is_dir(),
                size: meta.len(),
            })
        })
        .collect();
    items.sort_by(|a, b| b.modified.cmp(&a.modified));
    items.truncate(limit);
    items
}

// ---------- sticky note ----------

fn note_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("note.txt"))
}

#[tauri::command]
pub fn get_note(app: tauri::AppHandle) -> String {
    note_path(&app).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

#[tauri::command]
pub fn save_note(app: tauri::AppHandle, text: String) -> Result<(), String> {
    let p = note_path(&app).ok_or("no config folder")?;
    std::fs::write(p, text).map_err(|e| e.to_string())
}

// ---------- live window thumbnails (hover previews) ----------

/// Where to draw one window's live thumbnail, in logical px inside the dock window.
#[derive(Deserialize)]
pub struct ThumbSlot {
    hwnd: isize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

static THUMBS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

fn clear_thumbs() {
    for t in THUMBS.lock().unwrap().drain(..) {
        unsafe {
            let _ = DwmUnregisterThumbnail(t);
        }
    }
}

/// Shows live previews of `slots` windows, drawn by Windows itself on top of the dock.
#[tauri::command]
pub fn show_thumbnails(window: tauri::WebviewWindow, slots: Vec<ThumbSlot>) {
    clear_thumbs();
    let Ok(dock) = window.hwnd() else { return };
    let dock = HWND(dock.0 as _);
    let scale = window.scale_factor().unwrap_or(1.0);
    let mut out = THUMBS.lock().unwrap();
    for s in slots {
        unsafe {
            let Ok(thumb) = DwmRegisterThumbnail(dock, HWND(s.hwnd as *mut _)) else { continue };
            // Fit the window's shape inside the slot, centred.
            let (sw, sh) = (s.w * scale, s.h * scale);
            let (mut dw, mut dh) = (sw, sh);
            if let Ok(src) = DwmQueryThumbnailSourceSize(thumb) {
                if src.cx > 0 && src.cy > 0 {
                    let k = (sw / src.cx as f64).min(sh / src.cy as f64);
                    dw = src.cx as f64 * k;
                    dh = src.cy as f64 * k;
                }
            }
            let left = s.x * scale + (sw - dw) / 2.0;
            let top = s.y * scale + (sh - dh) / 2.0;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: left.round() as i32,
                    top: top.round() as i32,
                    right: (left + dw).round() as i32,
                    bottom: (top + dh).round() as i32,
                },
                opacity: 255,
                fVisible: true.into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            let _ = DwmUpdateThumbnailProperties(thumb, &props);
            out.push(thumb);
        }
    }
}

#[tauri::command]
pub fn hide_thumbnails() {
    clear_thumbs();
}
