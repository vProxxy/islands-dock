//! Everything installed (Start-menu shortcuts *and* Microsoft Store apps), pinning from the
//! launcher, jump lists (an app's recent files), and the power menu.
#![allow(unsafe_op_in_unsafe_fn)]

use crate::apps::{Pin, ResolvedPin};
use serde::Serialize;
use windows::core::{GUID, HSTRING, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::{
    ApplicationDocumentLists, BHID_EnumItems, FOLDERID_LocalAppData, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86,
    FOLDERID_RoamingAppData, FOLDERID_System, FOLDERID_SystemX86, FOLDERID_UserProgramFiles, FOLDERID_Windows,
    IApplicationDocumentLists, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, SHGetKnownFolderPath,
    ShellExecuteW, ADLT_FREQUENT, ADLT_RECENT, KF_FLAG_DEFAULT, SIGDN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Runs shell (COM) work on a thread that has COM set up.
fn on_sta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        f()
    })
    .join()
    .expect("shell thread")
}

unsafe fn display_name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    let p: PWSTR = item.GetDisplayName(kind).ok()?;
    let s = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

// ---------- known folders (Windows writes app IDs as "{folder-guid}\path\app.exe") ----------

fn guid_text(g: &GUID) -> String {
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

/// (`{GUID}`, folder path) for the folders Windows uses in default app IDs, longest path first.
fn known_folders() -> Vec<(String, String)> {
    let ids = [
        FOLDERID_ProgramFilesX86,
        FOLDERID_ProgramFilesX64,
        FOLDERID_System,
        FOLDERID_SystemX86,
        FOLDERID_Windows,
        FOLDERID_UserProgramFiles,
        FOLDERID_LocalAppData,
        FOLDERID_RoamingAppData,
    ];
    let mut out: Vec<(String, String)> = ids
        .iter()
        .filter_map(|id| unsafe {
            let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            Some((guid_text(id), s?))
        })
        .collect();
    out.sort_by_key(|(_, p)| std::cmp::Reverse(p.len()));
    out
}

/// "{6D809377-…}\Surfshark\Surfshark.exe" → "C:\Program Files\Surfshark\Surfshark.exe".
pub fn app_id_to_exe(id: &str) -> Option<String> {
    let path = if id.starts_with('{') {
        let end = id.find('}')?;
        let (guid, rest) = (&id[..=end], &id[end + 1..]);
        let folder = known_folders().into_iter().find(|(g, _)| g.eq_ignore_ascii_case(guid))?.1;
        format!("{folder}{rest}")
    } else if id.len() > 2 && id.as_bytes()[1] == b':' {
        id.to_string()
    } else {
        return None;
    };
    (path.to_lowercase().ends_with(".exe") && std::path::Path::new(&path).exists()).then_some(path)
}

/// The app ID Windows gives a program that doesn't pick its own (what jump lists are filed under).
pub(crate) fn default_app_id(exe: &str) -> String {
    if exe.to_lowercase().ends_with("\\explorer.exe") {
        return "Microsoft.Windows.Explorer".into();
    }
    let lower = exe.to_lowercase();
    for (guid, folder) in known_folders() {
        let f = folder.to_lowercase();
        if lower.starts_with(&f) && lower[f.len()..].starts_with('\\') {
            return format!("{guid}{}", &exe[folder.len()..]);
        }
    }
    exe.to_string()
}

// ---------- every installed app ----------

#[derive(Serialize)]
pub struct InstalledApp {
    pub name: String,
    /// Opens it: "shell:AppsFolder\<app id>".
    pub target: String,
    pub aumid: String,
}

/// Everything in the Start menu's "All apps" list, Store apps included.
pub fn list_all_apps() -> Option<Vec<InstalledApp>> {
    on_sta(|| unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None).ok()?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems).ok()?;
        let mut out = Vec::new();
        loop {
            let mut batch: [Option<IShellItem>; 32] = Default::default();
            let mut got = 0u32;
            let _ = items.Next(&mut batch, Some(&mut got));
            if got == 0 {
                break;
            }
            for item in batch.iter().take(got as usize).flatten() {
                let (Some(name), Some(aumid)) =
                    (display_name(item, SIGDN_NORMALDISPLAY), display_name(item, SIGDN_PARENTRELATIVEPARSING))
                else {
                    continue;
                };
                let lower = name.to_lowercase();
                if lower.contains("uninstall") || lower.contains("readme") || lower.ends_with(" help") || aumid.starts_with("http") {
                    continue;
                }
                out.push(InstalledApp { target: format!("shell:AppsFolder\\{aumid}"), name, aumid });
            }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        out.dedup_by_key(|a| a.name.to_lowercase());
        Some(out)
    })
}

/// Builds a pin for an app picked in the launcher.
#[tauri::command]
pub fn pin_from_app(name: String, aumid: String) -> ResolvedPin {
    let exe = app_id_to_exe(&aumid);
    let pin = Pin {
        name,
        shortcut: None,
        aumid: Some(aumid.clone()),
        exe: exe.clone(),
        match_exe: Vec::new(),
        match_class: None,
        match_title: None,
        folder: None,
    };
    ResolvedPin { target: Some(format!("shell:AppsFolder\\{aumid}")), pin }
}

// ---------- jump lists ----------

#[derive(Serialize)]
pub struct JumpItem {
    name: String,
    /// File or folder path (opened with the app it came from).
    path: String,
}

unsafe fn read_list(lists: &IApplicationDocumentLists, kind: windows::Win32::UI::Shell::APPDOCLISTTYPE, out: &mut Vec<JumpItem>) {
    let Ok(arr) = lists.GetList::<IObjectArray>(kind, 12) else { return };
    let n = arr.GetCount().unwrap_or(0);
    for i in 0..n {
        let Ok(item) = arr.GetAt::<IShellItem>(i) else { continue };
        let (Some(name), Some(path)) = (display_name(&item, SIGDN_NORMALDISPLAY), display_name(&item, SIGDN_FILESYSPATH)) else {
            continue;
        };
        if !out.iter().any(|j| j.path.eq_ignore_ascii_case(&path)) {
            out.push(JumpItem { name, path });
        }
    }
}

/// An app's recent and frequent files/folders, as Windows records them for its jump list.
#[tauri::command]
pub async fn jump_list(aumid: Option<String>, exe: Option<String>) -> Vec<JumpItem> {
    let ids: Vec<String> = aumid
        .into_iter()
        .chain(exe.as_deref().map(default_app_id))
        .filter(|s| !s.is_empty())
        .collect();
    on_sta(move || unsafe {
        let mut out = Vec::new();
        for id in ids {
            let Ok(lists) = CoCreateInstance::<_, IApplicationDocumentLists>(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)
            else {
                continue;
            };
            if lists.SetAppID(&HSTRING::from(id.as_str())).is_err() {
                continue;
            }
            read_list(&lists, ADLT_RECENT, &mut out);
            read_list(&lists, ADLT_FREQUENT, &mut out);
            if !out.is_empty() {
                break;
            }
        }
        out.truncate(10);
        out
    })
}

/// Opens a jump-list item, with the app it belongs to when we know its exe.
#[tauri::command]
pub fn open_with(exe: Option<String>, path: String) -> Result<(), String> {
    let quoted = format!("\"{path}\"");
    let r = unsafe {
        match exe.filter(|e| std::path::Path::new(e).exists() && !e.to_lowercase().ends_with("\\explorer.exe")) {
            Some(e) => ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(e), &HSTRING::from(quoted), None, SW_SHOWNORMAL),
            None => ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(path.as_str()), None, None, SW_SHOWNORMAL),
        }
    };
    if r.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("couldn't open {path}"))
    }
}

// ---------- power ----------

/// action: "lock", "sleep", "restart", "shutdown" or "signout".
#[tauri::command]
pub fn power(action: String) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let shutdown = |arg: &str| {
        std::process::Command::new("shutdown.exe")
            .args([arg, "/t", "0"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    match action.as_str() {
        "lock" => unsafe { windows::Win32::System::Shutdown::LockWorkStation().map_err(|e| e.message().to_string()) },
        "sleep" => unsafe {
            if windows::Win32::System::Power::SetSuspendState(false, false, false) {
                Ok(())
            } else {
                Err("Windows wouldn't go to sleep".into())
            }
        },
        "restart" => shutdown("/r"),
        "shutdown" => shutdown("/s"),
        "signout" => std::process::Command::new("shutdown.exe")
            .arg("/l")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string()),
        _ => Err("unknown action".into()),
    }
}
