//! Taskbar extras: folder stacks on the dock, the show-desktop corner, and opening files
//! dropped onto an app's icon with that app.
#![allow(unsafe_op_in_unsafe_fn)]

use crate::system::{list_dir, DownloadItem};
use std::path::Path;
use std::sync::Mutex;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, FileOpenDialog, IApplicationActivationManager, IFileOpenDialog,
    ILCreateFromPathW, ILFree, SHCreateShellItemArrayFromIDLists, SHGetKnownFolderPath, ShellExecuteW,
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos,
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, KF_FLAG_DEFAULT, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, ShowWindowAsync, SW_MINIMIZE, SW_SHOWNOACTIVATE, SW_SHOWNORMAL,
};

/// Runs shell (COM) work on its own thread with COM set up.
fn on_sta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        f()
    })
    .join()
    .ok()
}

// ---------- folder stacks ----------

/// The newest things in a pinned folder, for its stack panel.
#[tauri::command]
pub fn list_folder(path: String, limit: Option<usize>) -> Vec<DownloadItem> {
    list_dir(Path::new(&path), limit.unwrap_or(15))
}

/// Where one of the user's standard folders lives ("downloads", "documents", "desktop",
/// "pictures", "music" or "videos"). These can be moved (e.g. into OneDrive), so ask Windows.
#[tauri::command]
pub fn known_folder(name: String) -> Option<String> {
    let id = match name.as_str() {
        "downloads" => FOLDERID_Downloads,
        "documents" => FOLDERID_Documents,
        "desktop" => FOLDERID_Desktop,
        "pictures" => FOLDERID_Pictures,
        "music" => FOLDERID_Music,
        "videos" => FOLDERID_Videos,
        _ => return None,
    };
    unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

/// Windows' own "Select folder" dialog. None if cancelled.
#[tauri::command]
pub async fn pick_folder() -> Option<String> {
    on_sta(|| unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from("Pin a folder to the dock"));
        dialog.Show(None).ok()?; // errors when cancelled
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    })
    .flatten()
}

// ---------- show desktop ----------

/// Windows minimised by the last "show desktop" click, front-most first.
static HIDDEN_FOR_DESKTOP: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// Minimises every app window, or puts back the ones it minimised — like Windows'
/// show-desktop button. (Windows' own toggle does nothing while its taskbar is hidden,
/// so the dock does it itself.)
#[tauri::command]
pub fn toggle_desktop() {
    let mut saved = HIDDEN_FOR_DESKTOP.lock().unwrap();
    unsafe {
        // Second click: bring back what we hid, if any of it is still minimised.
        let still_hidden: Vec<isize> = saved.iter().copied().filter(|&h| IsIconic(HWND(h as *mut _)).as_bool()).collect();
        if !still_hidden.is_empty() {
            // Back-most first, so the window that was in front ends up in front again.
            for &h in still_hidden.iter().rev() {
                let _ = ShowWindowAsync(HWND(h as *mut _), SW_SHOWNOACTIVATE);
            }
            crate::apps::focus_window(still_hidden[0]);
            saved.clear();
            return;
        }
        // First click: minimise everything showing (the list is in front-to-back order).
        let shown: Vec<isize> = crate::apps::list_windows().into_iter().filter(|w| !w.minimized).map(|w| w.hwnd).collect();
        for &h in &shown {
            let _ = ShowWindowAsync(HWND(h as *mut _), SW_MINIMIZE);
        }
        *saved = shown;
    }
}

// ---------- drop files onto an app ----------

fn shell_open(file: &str, params: Option<&str>) -> bool {
    let dir = Path::new(file).parent().filter(|d| d.is_dir()).map(|d| HSTRING::from(d.as_os_str()));
    let params = params.map(HSTRING::from);
    let r = unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &HSTRING::from(file),
            params.as_ref().map(|p| PCWSTR(p.as_ptr())).unwrap_or(PCWSTR::null()),
            dir.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null()),
            SW_SHOWNORMAL,
        )
    };
    r.0 as isize > 32
}

/// Hands files to a Microsoft Store app (which has no exe we can run directly).
fn activate_store_app_for_files(aumid: String, paths: Vec<String>) -> bool {
    on_sta(move || unsafe {
        let pidls: Vec<*mut ITEMIDLIST> =
            paths.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.as_str()))).filter(|p| !p.is_null()).collect();
        if pidls.is_empty() {
            return false;
        }
        let consts: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| *p as *const _).collect();
        let ok = (|| {
            let items = SHCreateShellItemArrayFromIDLists(&consts).ok()?;
            let mgr: IApplicationActivationManager =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL).ok()?;
            mgr.ActivateForFile(&HSTRING::from(aumid.as_str()), &items, &HSTRING::from("open")).ok()
        })()
        .is_some();
        for p in pidls {
            ILFree(Some(p));
        }
        ok
    })
    .unwrap_or(false)
}

/// Opens files dropped onto an app's dock icon with that app. Tries, in order: the app's exe,
/// its shortcut, its Store app ID; if none of those work each file opens in its default app.
#[tauri::command]
pub async fn open_files_with(
    exe: Option<String>,
    target: Option<String>,
    aumid: Option<String>,
    paths: Vec<String>,
) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let args = paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" ");
    crate::log(&format!("drop: {} file(s) onto exe={exe:?} target={target:?} aumid={aumid:?}", paths.len()));

    // File Explorer would just open a new window; open the files themselves instead.
    let is_explorer = |e: &str| e.to_lowercase().ends_with("\\explorer.exe");
    if let Some(e) = exe.as_deref().filter(|e| Path::new(e).exists() && !is_explorer(e)) {
        if shell_open(e, Some(&args)) {
            return Ok(());
        }
    }
    if let Some(t) = target.as_deref().filter(|t| t.to_lowercase().ends_with(".lnk") && Path::new(t).exists()) {
        if shell_open(t, Some(&args)) {
            return Ok(());
        }
    }
    if let Some(a) = aumid {
        if activate_store_app_for_files(a, paths.clone()) {
            return Ok(());
        }
    }
    let mut failed = Vec::new();
    for p in &paths {
        if !shell_open(p, None) {
            failed.push(p.clone());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("couldn't open {}", failed.join(", ")))
    }
}
