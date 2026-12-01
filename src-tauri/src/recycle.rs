//! The Recycle Bin on the dock: whether it has anything in it, its empty / full icons,
//! emptying it (with Windows' own "are you sure?"), and moving dropped files into it.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::Serialize;
use std::path::Path;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, SHEmptyRecycleBinW, SHQueryRecycleBinW,
    FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_WANTNUKEWARNING, SHQUERYRBINFO, SIID_RECYCLER, SIID_RECYCLERFULL,
};

/// Runs shell work on its own thread with COM set up (dialogs need it, and must not block
/// the main thread).
fn on_sta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        f()
    })
    .join()
    .ok()
}

fn hwnd_of(window: &tauri::WebviewWindow) -> isize {
    window.hwnd().map(|h| h.0 as isize).unwrap_or(0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecycleBinState {
    pub items: i64,
    pub bytes: i64,
}

/// How many things are in the Recycle Bin (across all drives) and how much space they take.
#[tauri::command]
pub async fn recycle_bin_state() -> Option<RecycleBinState> {
    unsafe {
        let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        SHQueryRecycleBinW(PCWSTR::null(), &mut info).ok()?;
        // Copy out of the (packed on 32-bit) struct before using the fields.
        let (items, bytes) = (info.i64NumItems, info.i64Size);
        Some(RecycleBinState { items, bytes })
    }
}

#[derive(Serialize)]
pub struct RecycleBinIcons {
    pub empty: Option<String>,
    pub full: Option<String>,
}

/// Windows' own Recycle Bin pictures, empty and full.
#[tauri::command]
pub async fn recycle_bin_icons(size: Option<i32>) -> RecycleBinIcons {
    let size = size.unwrap_or(96);
    on_sta(move || unsafe {
        let get = |id| {
            crate::icons::stock_icon_rgba(id, size).and_then(|(w, h, px)| crate::icons::to_png_data_url(w, h, &px))
        };
        RecycleBinIcons { empty: get(SIID_RECYCLER), full: get(SIID_RECYCLERFULL) }
    })
    .unwrap_or(RecycleBinIcons { empty: None, full: None })
}

/// Empties the Recycle Bin. Windows asks "Are you sure?" first; returns false if you said no
/// (or there was nothing to empty).
#[tauri::command]
pub async fn empty_recycle_bin(window: tauri::WebviewWindow) -> bool {
    let owner = hwnd_of(&window);
    on_sta(move || unsafe {
        let owner = (owner != 0).then(|| HWND(owner as *mut _));
        // Flags 0: confirmation, progress and sound all as Windows normally does them.
        SHEmptyRecycleBinW(owner, PCWSTR::null(), 0).is_ok()
    })
    .unwrap_or(false)
}

/// Paths that are safe to hand to the Recycle Bin: things that exist and aren't a whole drive.
fn recyclable(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|p| {
            let path = Path::new(p.as_str());
            path.is_absolute() && path.exists() && path.parent().is_some()
        })
        .cloned()
        .collect()
}

/// Moves files dropped onto the Recycle Bin into it, exactly like pressing Delete in File
/// Explorer: undo-able, and Windows' usual prompts apply. Nothing is ever deleted outright
/// without Windows warning first (e.g. a file too big for the bin, or on a USB stick).
#[tauri::command]
pub async fn recycle_files(window: tauri::WebviewWindow, paths: Vec<String>) -> Result<(), String> {
    move_to_recycle_bin(hwnd_of(&window), paths)
}

fn move_to_recycle_bin(owner: isize, paths: Vec<String>) -> Result<(), String> {
    let paths = recyclable(&paths);
    if paths.is_empty() {
        return Ok(());
    }
    crate::log(&format!("recycle: {} item(s)", paths.len()));
    on_sta(move || unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| e.to_string())?;
        op.SetOperationFlags(FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING)
            .map_err(|e| e.to_string())?;
        if owner != 0 {
            let _ = op.SetOwnerWindow(HWND(owner as *mut _));
        }
        for p in &paths {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p.as_str()), None)
                .map_err(|e| format!("{p}: {e}"))?;
            op.DeleteItem(&item, None).map_err(|e| format!("{p}: {e}"))?;
        }
        op.PerformOperations().map_err(|e| e.to_string())?;
        if op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false) {
            return Err("cancelled".to_string());
        }
        Ok(())
    })
    .unwrap_or_else(|| Err("the recycle thread stopped".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_non_drive_paths_are_recyclable() {
        let tmp = std::env::temp_dir();
        let got = recyclable(&[
            "C:\\".into(),
            "relative.txt".into(),
            tmp.join("islands-dock-definitely-missing.txt").to_string_lossy().into(),
            tmp.to_string_lossy().into(),
        ]);
        assert_eq!(got, vec![tmp.to_string_lossy().to_string()]);
    }

    /// Touches the real Recycle Bin (with a throwaway file only), so it only runs when asked:
    /// `cargo test --lib recycles_a_throwaway_file -- --ignored`
    #[test]
    #[ignore]
    fn recycles_a_throwaway_file() {
        let dir = std::env::temp_dir().join(format!("islands-dock-recycle-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("islands-dock-recycle-test.txt");
        std::fs::write(&file, "throwaway file from an Islands Dock test").unwrap();
        let before = tauri::async_runtime::block_on(recycle_bin_state()).unwrap().items;
        move_to_recycle_bin(0, vec![file.to_string_lossy().into()]).expect("recycled");
        assert!(!file.exists(), "file left its folder");
        let after = tauri::async_runtime::block_on(recycle_bin_state()).unwrap().items;
        assert_eq!(after, before + 1, "and is now in the Recycle Bin");
        let _ = std::fs::remove_dir(&dir); // the (now empty) temp folder
    }

    #[test]
    fn query_recycle_bin() {
        let s = tauri::async_runtime::block_on(recycle_bin_state()).expect("query works");
        assert!(s.items >= 0 && s.bytes >= 0);
    }
}
