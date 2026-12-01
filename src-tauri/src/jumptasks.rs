//! An app's jump-list "Tasks" (a browser's "New InPrivate window", Steam's "Library" and
//! "Friends"...) and its own categories ("Recently closed", "Recently Played"...), the same
//! entries the Windows taskbar shows when you right-click an app.
//!
//! Apps hand these to Windows, which saves them in
//! `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations\<AppID hash>.customDestinations-ms`.
//! There's no API to read another app's list, so we read that file: a small header, then each
//! category followed by its entries. Every entry is a saved shortcut (an `IShellLink`), which
//! Windows loads back from the bytes for us.
#![allow(unsafe_op_in_unsafe_fn)]

use crate::shellapps::default_app_id;
use serde::Serialize;
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_IsDestListSeparator, PKEY_Title};
use windows::Win32::System::Com::StructuredStorage::{PropVariantToBoolean, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, IPersistStream, IStream, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STREAM_SEEK_CUR, STREAM_SEEK_SET,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCreateMemStream, SHDefExtractIconW, SHGetNameFromIDList, SHLoadIndirectString, ShellExecuteW, ShellLink,
    SIGDN_DESKTOPABSOLUTEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, SW_SHOWNORMAL};

#[derive(Serialize, Debug, Clone)]
pub struct JumpTask {
    pub name: String,
    /// What the shortcut runs (a program, file, or `shell:AppsFolder\<app>`).
    pub target: String,
    pub args: String,
    /// The entry's own icon, as a PNG data URL.
    pub icon: Option<String>,
    /// `None` for the app's Tasks, otherwise the name of the app's own category.
    pub category: Option<String>,
    /// Where it came from (file name + entry number), so `run_jump_task` can run the saved
    /// shortcut itself rather than a copy of some of its fields.
    pub file: String,
    pub index: usize,
}

// ---------- which file belongs to an app ----------

/// The file name Windows uses for an app's jump list: a CRC-64 (polynomial 0x92C64265D32139A4,
/// start value all ones) of the upper-cased app ID in UTF-16, in hex without leading zeros.
pub fn app_id_hash(id: &str) -> String {
    const POLY: u64 = 0x92C6_4265_D321_39A4;
    let mut table = [0u64; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut v = i as u64;
        for _ in 0..8 {
            v = if v & 1 != 0 { (v >> 1) ^ POLY } else { v >> 1 };
        }
        *slot = v;
    }
    let mut crc = u64::MAX;
    for unit in id.to_uppercase().encode_utf16() {
        for b in unit.to_le_bytes() {
            crc = table[((crc ^ b as u64) & 0xff) as usize] ^ (crc >> 8);
        }
    }
    format!("{crc:x}")
}

fn custom_destinations_dir() -> Option<std::path::PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(std::path::Path::new(&appdata).join(r"Microsoft\Windows\Recent\CustomDestinations"))
}

// ---------- reading the file ----------

const SHELL_LINK_CLSID: [u8; 16] = [0x01, 0x14, 0x02, 0x00, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const FOOTER: u32 = 0xBABF_FBAB;

fn u32_at(b: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(pos..pos + 4)?.try_into().ok()?))
}

fn from_buf(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Reads an "@dll,-123" / "@{package?ms-resource:...}" string. `None` if it can't be read
/// (e.g. the app has updated since and the old package is gone); other text comes back as is.
unsafe fn indirect(s: String) -> Option<String> {
    if !s.starts_with('@') {
        return Some(s);
    }
    let mut buf = [0u16; 512];
    SHLoadIndirectString(&HSTRING::from(s.as_str()), &mut buf, None).ok()?;
    Some(from_buf(&buf))
}

unsafe fn expand_env(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let mut buf = [0u16; 1024];
    let n = ExpandEnvironmentStringsW(&HSTRING::from(s), Some(&mut buf));
    if n == 0 || n as usize > buf.len() { s.to_string() } else { from_buf(&buf) }
}

unsafe fn icon_png(path: &str, index: i32) -> Option<String> {
    let path = expand_env(path);
    let mut large = HICON::default();
    SHDefExtractIconW(&HSTRING::from(path.as_str()), index, 0, Some(&mut large), None, 32).ok().ok()?;
    if large.is_invalid() {
        return None;
    }
    let png = crate::tray::icon_to_png(large);
    let _ = DestroyIcon(large);
    png
}

unsafe fn pidl_name(link: &IShellLinkW) -> String {
    let Ok(pidl) = link.GetIDList() else { return String::new() };
    if pidl.is_null() {
        return String::new();
    }
    let name = |kind| match SHGetNameFromIDList(pidl, kind) {
        Ok(p) => {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        }
        Err(_) => String::new(),
    };
    let out = name(SIGDN_DESKTOPABSOLUTEPARSING);
    CoTaskMemFree(Some(pidl as *const _));
    out
}

/// Turns one saved shortcut into a task. `None` for separators and entries without a usable name.
unsafe fn link_to_task(link: &IShellLinkW, category: &Option<String>, with_icon: bool) -> Option<JumpTask> {
    let store: Option<IPropertyStore> = link.cast().ok();
    if let Some(store) = &store {
        if let Ok(v) = store.GetValue(&PKEY_AppUserModel_IsDestListSeparator) {
            if PropVariantToBoolean(&v).map(|b| b.as_bool()).unwrap_or(false) {
                return None;
            }
        }
    }
    let title = store
        .as_ref()
        .and_then(|s| s.GetValue(&PKEY_Title).ok())
        .and_then(|v| PropVariantToStringAlloc(&v).ok())
        .map(|p: PWSTR| {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            s
        })
        .unwrap_or_default();

    let mut buf = vec![0u16; 4096];
    let mut target = if link.GetPath(&mut buf, std::ptr::null_mut(), 0).is_ok() { from_buf(&buf) } else { String::new() };
    if target.is_empty() {
        target = pidl_name(link);
    }
    // Store apps' entries point at the app in the Apps folder ("Package_id!App"), which Windows
    // reports as if it were a file on the desktop.
    let last = target.rsplit('\\').next().unwrap_or_default().to_string();
    if last.contains('!') && !std::path::Path::new(&target).exists() {
        target = format!("shell:AppsFolder\\{last}");
    }
    buf.fill(0);
    let args = if link.GetArguments(&mut buf).is_ok() { from_buf(&buf).trim().to_string() } else { String::new() };

    let mut name = indirect(title).unwrap_or_default();
    if name.trim().is_empty() {
        buf.fill(0);
        if link.GetDescription(&mut buf).is_ok() {
            name = indirect(from_buf(&buf)).unwrap_or_default();
        }
    }
    if name.trim().is_empty() || target.is_empty() {
        return None;
    }

    let icon = if with_icon {
        buf.fill(0);
        let mut index = 0i32;
        match link.GetIconLocation(&mut buf, &mut index) {
            Ok(()) if buf[0] != 0 => icon_png(&from_buf(&buf), index),
            _ if !target.starts_with("shell:") => icon_png(&target, 0),
            _ => None,
        }
    } else {
        None
    };
    Some(JumpTask { name: name.trim().to_string(), target, args, icon, category: category.clone(), file: String::new(), index: 0 })
}

/// Every saved shortcut in one `.customDestinations-ms` file, in file order, with the name of
/// its category (`None` = Tasks). Must run on a thread with COM set up.
unsafe fn read_links(bytes: &[u8]) -> Vec<(Option<String>, IShellLinkW)> {
    let mut out = Vec::new();
    let Some(stream): Option<IStream> = SHCreateMemStream(Some(bytes)) else { return out };
    let Some(categories) = u32_at(bytes, 4) else { return out };
    let mut pos = 12usize;
    for _ in 0..categories.min(64) {
        let Some(kind) = u32_at(bytes, pos) else { break };
        pos += 4;
        let (category, count) = match kind {
            // The app's own category, e.g. "Most visited".
            0 => {
                let Some(len) = bytes.get(pos..pos + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize) else { break };
                pos += 2;
                let Some(raw) = bytes.get(pos..pos + len * 2) else { break };
                let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                pos += len * 2;
                let Some(count) = u32_at(bytes, pos) else { break };
                pos += 4;
                let name = indirect(String::from_utf16_lossy(&units)).filter(|n| !n.trim().is_empty());
                (Some(name.unwrap_or_else(|| "More".into())), count)
            }
            // Windows' own "Recent" / "Frequent" list: nothing stored here.
            1 => {
                pos += 4;
                (None, 0)
            }
            // Tasks.
            2 => {
                let Some(count) = u32_at(bytes, pos) else { break };
                pos += 4;
                (None, count)
            }
            _ => break,
        };
        for _ in 0..count.min(256) {
            if bytes.get(pos..pos + 16) != Some(&SHELL_LINK_CLSID[..]) {
                // Something other than a shortcut: we can't tell how long it is, so stop here.
                return out;
            }
            pos += 16;
            let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return out };
            let Ok(persist) = link.cast::<IPersistStream>() else { return out };
            if stream.Seek(pos as i64, STREAM_SEEK_SET, None).is_err() || persist.Load(&stream).is_err() {
                return out;
            }
            let mut now = 0u64;
            if stream.Seek(0, STREAM_SEEK_CUR, Some(&mut now)).is_err() || (now as usize) <= pos {
                return out;
            }
            pos = now as usize;
            out.push((category.clone(), link));
        }
        if u32_at(bytes, pos) == Some(FOOTER) {
            pos += 4;
        }
    }
    out
}

/// The tasks and category entries in one file.
unsafe fn parse_file(file: &str, bytes: &[u8], with_icons: bool) -> Vec<JumpTask> {
    read_links(bytes)
        .iter()
        .enumerate()
        .filter_map(|(index, (category, link))| {
            let mut t = link_to_task(link, category, with_icons)?;
            t.file = file.to_string();
            t.index = index;
            Some(t)
        })
        .collect()
}

/// The tasks for an app, found by its app ID (or its exe's default ID); if neither has a file,
/// falls back to the list whose entries run that exe the most.
pub fn tasks_for(aumid: Option<&str>, exe: Option<&str>, with_icons: bool) -> Vec<JumpTask> {
    let Some(dir) = custom_destinations_dir() else { return Vec::new() };
    let ids: Vec<String> = aumid
        .map(str::to_string)
        .into_iter()
        .chain(exe.map(default_app_id))
        .filter(|s| !s.is_empty())
        .collect();
    for id in &ids {
        let file = format!("{}.customDestinations-ms", app_id_hash(id));
        if let Ok(bytes) = std::fs::read(dir.join(&file)) {
            let tasks = unsafe { parse_file(&file, &bytes, with_icons) };
            if !tasks.is_empty() {
                return tasks;
            }
        }
    }
    let Some(exe) = exe.filter(|e| !e.is_empty()) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut best: Option<(usize, String, Vec<u8>)> = None;
    for e in entries.flatten() {
        let file = e.file_name().to_string_lossy().to_string();
        if !file.to_lowercase().ends_with(".customdestinations-ms") {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        let hits = unsafe { parse_file(&file, &bytes, false) }.iter().filter(|t| t.target.eq_ignore_ascii_case(exe)).count();
        if hits > 0 && best.as_ref().is_none_or(|(n, _, _)| hits > *n) {
            best = Some((hits, file, bytes));
        }
    }
    best.map(|(_, file, bytes)| unsafe { parse_file(&file, &bytes, with_icons) }).unwrap_or_default()
}

/// The app's jump-list tasks and categories, for its right-click menu.
#[tauri::command]
pub async fn jump_tasks(aumid: Option<String>, exe: Option<String>) -> Vec<JumpTask> {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let mut tasks = tasks_for(aumid.as_deref(), exe.as_deref(), true);
        // Keep the menu a sensible size: up to 10 tasks, and 5 entries per category.
        let mut per: Vec<(Option<String>, usize)> = Vec::new();
        tasks.retain(|t| {
            let limit = if t.category.is_none() { 10 } else { 5 };
            match per.iter_mut().find(|(c, _)| *c == t.category) {
                Some((_, n)) if *n >= limit => false,
                Some((_, n)) => {
                    *n += 1;
                    true
                }
                None => {
                    per.push((t.category.clone(), 1));
                    true
                }
            }
        });
        tasks
    })
    .join()
    .unwrap_or_default()
}

/// Runs a task the way Explorer does: it opens the app's saved shortcut itself, so the target,
/// arguments, start folder and app ID all come along exactly as the app wrote them.
#[tauri::command]
pub async fn run_jump_task(file: String, index: usize, name: String) -> Result<(), String> {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let lnk = save_task_link(&file, index, &name)?;
        let r = ShellExecuteW(None, &HSTRING::from("open"), &lnk, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        if r.0 as isize > 32 { Ok(()) } else { Err(format!("couldn't run {name}")) }
    })
    .join()
    .unwrap_or_else(|_| Err("crashed".into()))
}

/// Writes entry `index` of a jump-list file out as a normal shortcut (.lnk) in the temp folder.
unsafe fn save_task_link(file: &str, index: usize, name: &str) -> Result<HSTRING, String> {
    if file.contains(['\\', '/']) || !file.to_lowercase().ends_with(".customdestinations-ms") {
        return Err("not a jump list".to_string());
    }
    let dir = custom_destinations_dir().ok_or("no app data folder")?;
    let bytes = std::fs::read(dir.join(file)).map_err(|e| e.to_string())?;
    let links = read_links(&bytes);
    let (category, link) = links.get(index).ok_or("that item is gone")?;
    // The app may have rewritten its list since the menu opened: make sure it's the same entry.
    if link_to_task(link, category, false).map(|t| t.name).as_deref() != Some(name) {
        return Err("that item has changed".to_string());
    }
    let tmp = std::env::temp_dir().join("IslandsDock");
    let _ = std::fs::create_dir_all(&tmp);
    let lnk = HSTRING::from(tmp.join("jump-task.lnk").as_os_str());
    link.cast::<IPersistFile>().and_then(|p| p.Save(&lnk, false)).map_err(|e| e.to_string())?;
    Ok(lnk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_matches_windows() {
        // Explorer's well-known jump-list file.
        assert_eq!(app_id_hash("Microsoft.Windows.Explorer"), "f01b4d95cf55d32a");
    }

    /// Prints what this PC's jump lists hold for some apps (never runs anything).
    /// `cargo test --lib jumptasks::tests::print_installed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_installed() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let pf = std::env::var("ProgramFiles").unwrap();
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap();
        let apps: [(&str, Option<&str>, Option<String>); 7] = [
            ("Discord", Some("com.squirrel.Discord.Discord"), None),
            ("Steam", Some(r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\Steam\Steam.exe"), Some(format!(r"{pf86}\Steam\steam.exe"))),
            ("Spotify", Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"), None),
            ("Helium", Some("Helium"), Some(format!(r"{pf}\imput\Helium\Application\chrome.exe"))),
            ("Edge", Some("MSEdge"), None),
            ("Calculator", Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), None),
            ("Helium by exe only", None, Some(format!(r"{pf}\imput\Helium\Application\chrome.exe"))),
        ];
        for (name, aumid, exe) in apps {
            let tasks = tasks_for(aumid, exe.as_deref(), true);
            println!("## {name} ({}): {} entries", aumid.map(app_id_hash).unwrap_or_default(), tasks.len());
            for t in &tasks {
                println!(
                    "   [{}] {} -> {} {}  ({}#{}, icon: {})",
                    t.category.as_deref().unwrap_or("Tasks"),
                    t.name,
                    t.target,
                    t.args,
                    t.file,
                    t.index,
                    t.icon.is_some()
                );
            }
            // The shortcut we'd run must round-trip (saved, NOT opened).
            if let Some(t) = tasks.last() {
                let lnk = unsafe { save_task_link(&t.file, t.index, &t.name) }.unwrap();
                let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
                unsafe { link.cast::<IPersistFile>().unwrap().Load(&lnk, windows::Win32::System::Com::STGM_READ) }.unwrap();
                let back = unsafe { link_to_task(&link, &t.category, false) }.unwrap();
                assert_eq!((&back.name, &back.target, &back.args), (&t.name, &t.target, &t.args));
                println!("   saved {} -> {lnk} OK", t.name);
            }
        }
    }
}
