//! Backing up the dock's settings and pinned apps to one JSON file, and restoring from it.
#![allow(unsafe_op_in_unsafe_fn)]

use crate::apps::Pin;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, SIGDN_FILESYSPATH,
};

/// Marks a file as ours, and lets a future version read older backups.
const FORMAT: u32 = 1;
/// Anything bigger than this can't be a dock backup.
const MAX_BYTES: u64 = 2_000_000;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Backup {
    islands_dock_backup: u32,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    saved_at: u64,
    settings: Settings,
    pins: Vec<Pin>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    pub settings: Settings,
    pub pins: usize,
}

pub(crate) fn on_sta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        f()
    })
    .join()
    .ok()
}

/// Shows Windows' Save or Open dialog for a backup file, starting in Documents.
/// Returns the chosen path, or None if cancelled.
fn file_dialog(owner: isize, save: bool) -> Option<String> {
    let docs = crate::stacks::known_folder("documents".into());
    on_sta(move || unsafe {
        let dialog: IFileDialog = if save {
            CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok()?
        } else {
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok()?
        };
        let opts = dialog.GetOptions().ok()?;
        let extra = if save { FOS_OVERWRITEPROMPT } else { FOS_FILEMUSTEXIST };
        dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | extra).ok()?;
        let name = HSTRING::from("Islands Dock backup (*.json)");
        let spec = HSTRING::from("*.json");
        let all_name = HSTRING::from("All files (*.*)");
        let all_spec = HSTRING::from("*.*");
        let types = [
            COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: PCWSTR(spec.as_ptr()) },
            COMDLG_FILTERSPEC { pszName: PCWSTR(all_name.as_ptr()), pszSpec: PCWSTR(all_spec.as_ptr()) },
        ];
        let _ = dialog.SetFileTypes(&types);
        let _ = dialog.SetDefaultExtension(&HSTRING::from("json"));
        if save {
            let _ = dialog.SetTitle(&HSTRING::from("Back up Islands Dock settings"));
            let _ = dialog.SetFileName(&HSTRING::from("Islands Dock backup.json"));
        } else {
            let _ = dialog.SetTitle(&HSTRING::from("Restore Islands Dock settings"));
        }
        if let Some(d) = &docs {
            if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(d.as_str()), None) {
                let _ = dialog.SetFolder(&folder);
            }
        }
        let owner = (owner != 0).then(|| HWND(owner as *mut _));
        dialog.Show(owner).ok()?; // errors when cancelled
        let item = dialog.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    })
    .flatten()
}

fn backup_json(app: &tauri::AppHandle) -> Result<String, String> {
    let pins = crate::apps::get_pins(app.clone())?.into_iter().map(|p| p.pin).collect();
    let backup = Backup {
        islands_dock_backup: FORMAT,
        app_version: app.package_info().version.to_string(),
        saved_at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        settings: crate::settings::current(),
        pins,
    };
    serde_json::to_string_pretty(&backup).map_err(|e| e.to_string())
}

/// Checks a file really is a dock backup and reads it.
fn parse_backup(text: &str) -> Result<Backup, String> {
    const NOT_OURS: &str = "That file isn't an Islands Dock backup.";
    let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| NOT_OURS)?;
    let format = value.get("islandsDockBackup").and_then(|v| v.as_u64()).ok_or(NOT_OURS)?;
    if format > FORMAT as u64 {
        return Err("That backup is from a newer version of Islands Dock. Update the dock, then try again.".into());
    }
    if !value.get("settings").is_some_and(|s| s.is_object()) || !value.get("pins").is_some_and(|p| p.is_array()) {
        return Err(NOT_OURS.into());
    }
    let backup: Backup = serde_json::from_value(value).map_err(|e| format!("That backup is damaged ({e})."))?;
    if backup.pins.iter().any(|p| p.name.trim().is_empty()) {
        return Err("That backup is damaged (a pinned app has no name).".into());
    }
    Ok(backup)
}

/// Saves settings + pinned apps to a file you pick. Returns where it went (None if cancelled).
#[tauri::command]
pub async fn backup_settings(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Result<Option<String>, String> {
    let json = backup_json(&app)?;
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let Some(path) = file_dialog(owner, true) else { return Ok(None) };
    std::fs::write(&path, json).map_err(|e| format!("Couldn't save the backup: {e}"))?;
    crate::log(&format!("backup saved to {path}"));
    Ok(Some(path))
}

/// Reads a backup file you pick and applies it, so the dock changes straight away.
/// None if cancelled.
#[tauri::command]
pub async fn restore_settings_backup(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<Restored>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let Some(path) = file_dialog(owner, false) else { return Ok(None) };
    let size = std::fs::metadata(&path).map_err(|e| format!("Couldn't open that file: {e}"))?.len();
    if size > MAX_BYTES {
        return Err("That file isn't an Islands Dock backup.".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|_| "That file isn't an Islands Dock backup.".to_string())?;
    let backup = parse_backup(&text)?;
    let pins = backup.pins.len();
    let settings = crate::save_settings(app.clone(), backup.settings)?;
    crate::apps::save_pins(app, backup.pins)?;
    crate::log(&format!("restored backup from {path}: {pins} pin(s)"));
    Ok(Some(Restored { settings, pins }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> String {
        serde_json::to_string(&Backup {
            islands_dock_backup: FORMAT,
            app_version: "0.11.0".into(),
            saved_at: 1,
            settings: Settings { icon_size: 40.0, theme: "plum".into(), ..Settings::default() },
            pins: serde_json::from_str(r#"[{"name":"File Explorer","exe":"C:\\Windows\\explorer.exe","matchClass":"CabinetWClass"}]"#)
                .unwrap(),
        })
        .unwrap()
    }

    #[test]
    fn round_trip() {
        let b = parse_backup(&sample()).expect("valid backup");
        assert_eq!(b.pins.len(), 1);
        assert_eq!(b.pins[0].name, "File Explorer");
        assert_eq!(b.settings.theme, "plum");
        assert_eq!(b.settings.icon_size, 40.0);
    }

    #[test]
    fn accepts_a_byte_order_mark() {
        assert!(parse_backup(&format!("\u{feff}{}", sample())).is_ok());
    }

    #[test]
    fn missing_settings_fall_back_to_defaults() {
        let b = parse_backup(r#"{"islandsDockBackup":1,"settings":{"theme":"forest"},"pins":[]}"#).unwrap();
        assert_eq!(b.settings.theme, "forest");
        assert_eq!(b.settings.bar_height, Settings::default().bar_height);
    }

    #[test]
    fn rejects_other_files() {
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"theme":"dark"}"#,                                          // a settings.json, not a backup
            r#"{"islandsDockBackup":1,"pins":[]}"#,                         // no settings
            r#"{"islandsDockBackup":1,"settings":{},"pins":{}}"#,           // pins not a list
            r#"{"islandsDockBackup":1,"settings":{},"pins":[{"exe":"x"}]}"#, // pin without a name
            r#"{"islandsDockBackup":1,"settings":{},"pins":[{"name":" "}]}"#,
            r#"{"islandsDockBackup":1,"settings":{"iconSize":"big"},"pins":[]}"#,
        ] {
            assert!(parse_backup(bad).is_err(), "should reject {bad:?}");
        }
        let Err(newer) = parse_backup(r#"{"islandsDockBackup":99,"settings":{},"pins":[]}"#) else {
            panic!("a newer backup should be refused")
        };
        assert!(newer.contains("newer version"));
    }
}
