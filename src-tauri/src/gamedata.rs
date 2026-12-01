//! Your own data about games, kept in games.json: favourites, hidden games, games you added
//! by hand, how long you've played each one, and companion apps (opened or closed while a
//! game runs). Also the process helpers that companion apps need.
#![allow(unsafe_op_in_unsafe_fn)]

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::Manager;
use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetProcessId, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileDialog, IFileOpenDialog, ShellExecuteExW, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, SW_SHOWNORMAL};

/// An app opened while a game runs.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Companion {
    pub path: String,
    pub name: String,
    /// Run as administrator (Windows asks first).
    pub admin: bool,
    /// Close it again when the game ends. Not possible for admin apps.
    pub close_after: bool,
}

/// An app closed while a game runs (to free memory), by its exe.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Blocker {
    pub path: String,
    pub name: String,
    /// Open it again when the game ends.
    pub reopen: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GamePrefs {
    pub favourite: bool,
    pub hidden: bool,
    pub open: Vec<Companion>,
    pub close: Vec<Blocker>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Played {
    /// Seconds the dock has seen this game running.
    pub seconds: u64,
    /// Unix seconds of the last session.
    pub last: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ManualGame {
    pub id: String,
    pub name: String,
    pub exe: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GameData {
    /// By game id ("steam:359550", "manual:…").
    pub prefs: HashMap<String, GamePrefs>,
    pub played: HashMap<String, Played>,
    pub manual: Vec<ManualGame>,
}

fn store() -> &'static Mutex<Option<GameData>> {
    static S: OnceLock<Mutex<Option<GameData>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

fn path(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("games.json"))
}

/// The saved data (read from disk the first time).
pub fn data(app: &tauri::AppHandle) -> GameData {
    let mut s = store().lock().unwrap();
    if s.is_none() {
        *s = Some(
            path(app)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default(),
        );
    }
    s.clone().unwrap_or_default()
}

/// Changes the saved data and writes it to disk.
pub fn update(app: &tauri::AppHandle, f: impl FnOnce(&mut GameData)) -> GameData {
    let mut d = data(app);
    f(&mut d);
    if let Some(p) = path(app) {
        if let Ok(t) = serde_json::to_string_pretty(&d) {
            let _ = std::fs::write(p, t);
        }
    }
    *store().lock().unwrap() = Some(d.clone());
    d
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[tauri::command]
pub fn game_prefs(app: tauri::AppHandle) -> HashMap<String, GamePrefs> {
    data(&app).prefs
}

#[tauri::command]
pub fn set_game_prefs(app: tauri::AppHandle, id: String, prefs: GamePrefs) -> HashMap<String, GamePrefs> {
    update(&app, |d| {
        let mut prefs = prefs;
        for c in &mut prefs.open {
            if c.admin {
                c.close_after = false; // Windows won't let the dock close an admin app
            }
        }
        d.prefs.insert(id, prefs);
    })
    .prefs
}

/// Asks for a game's exe and adds it to the library. Returns its id, or None if cancelled.
#[tauri::command]
pub async fn add_manual_game(app: tauri::AppHandle, window: tauri::WebviewWindow) -> Option<String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let exe = open_dialog(owner, "Add a game", &[("Games (*.exe)", "*.exe")])?;
    let id = format!("manual:{}", exe.to_lowercase());
    let name = crate::system::app_name(exe.clone());
    update(&app, |d| {
        if !d.manual.iter().any(|g| g.id == id) {
            d.manual.push(ManualGame { id: id.clone(), name, exe });
        }
    });
    Some(id)
}

#[tauri::command]
pub fn remove_manual_game(app: tauri::AppHandle, id: String) {
    update(&app, |d| {
        d.manual.retain(|g| g.id != id);
        d.prefs.remove(&id);
    });
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedApp {
    path: String,
    name: String,
}

/// Asks for an app, shortcut or script to open alongside a game.
#[tauri::command]
pub async fn pick_companion(window: tauri::WebviewWindow) -> Option<PickedApp> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let path = open_dialog(
        owner,
        "Open with this game",
        &[("Apps, shortcuts and scripts", "*.exe;*.lnk;*.bat;*.cmd;*.ps1;*.url"), ("All files", "*.*")],
    )?;
    Some(PickedApp { name: friendly_name(&path), path })
}

/// "Stats to LCD" for a shortcut, the program's own name for an exe.
pub fn friendly_name(path: &str) -> String {
    let p = std::path::Path::new(path);
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "exe" {
        crate::system::app_name(path.to_string())
    } else {
        p.file_stem().unwrap_or_default().to_string_lossy().to_string()
    }
}

fn open_dialog(owner: isize, title: &str, types: &[(&str, &str)]) -> Option<String> {
    let title = title.to_string();
    let types: Vec<(String, String)> = types.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    crate::backup::on_sta(move || unsafe {
        let dialog: IFileDialog =
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?.cast().ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST).ok()?;
        let wide: Vec<(HSTRING, HSTRING)> = types.iter().map(|(n, s)| (HSTRING::from(n), HSTRING::from(s))).collect();
        let specs: Vec<COMDLG_FILTERSPEC> = wide
            .iter()
            .map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) })
            .collect();
        let _ = dialog.SetFileTypes(&specs);
        let _ = dialog.SetTitle(&HSTRING::from(title));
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

// ---------- processes ----------

pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    /// Full exe path ("" when Windows won't say, e.g. for admin processes).
    pub exe: String,
}

/// Every running process.
pub fn processes() -> Vec<Proc> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            out.push(Proc { pid: e.th32ProcessID, parent: e.th32ParentProcessID, exe: crate::apps::process_exe(e.th32ProcessID) });
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Pids whose exe is `exe` (any case).
pub fn pids_of(procs: &[Proc], exe: &str) -> HashSet<u32> {
    procs.iter().filter(|p| !p.exe.is_empty() && p.exe.eq_ignore_ascii_case(exe)).map(|p| p.pid).collect()
}

/// `roots` plus every process they started (and those started, and so on).
pub fn with_descendants(procs: &[Proc], roots: &HashSet<u32>) -> Vec<u32> {
    let mut all: Vec<u32> = roots.iter().copied().collect();
    let mut i = 0;
    while i < all.len() {
        let parent = all[i];
        for p in procs {
            if p.parent == parent && p.pid != parent && !all.contains(&p.pid) {
                all.push(p.pid);
            }
        }
        i += 1;
    }
    all
}

/// Ends processes. Returns how many actually ended.
pub fn kill(pids: &[u32]) -> usize {
    let mut n = 0;
    for &pid in pids {
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                if TerminateProcess(h, 0).is_ok() {
                    n += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    n
}

/// Opens a file the way double-clicking would ("runas" for admin). Returns the new process id
/// when Windows gives one back.
pub fn start(path: &str, admin: bool, background: bool) -> Result<Option<u32>, String> {
    let dir = std::path::Path::new(path).parent().filter(|d| d.is_dir()).map(|d| HSTRING::from(d.as_os_str()));
    let file = HSTRING::from(path);
    let verb = HSTRING::from(if admin { "runas" } else { "open" });
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpDirectory: dir.as_ref().map(|d| PCWSTR(d.as_ptr())).unwrap_or(PCWSTR::null()),
            // Companions open minimised and without taking focus, so they don't pop up over the game.
            nShow: if background { SW_SHOWMINNOACTIVE.0 } else { SW_SHOWNORMAL.0 },
            ..Default::default()
        };
        ShellExecuteExW(&mut info).map_err(|e| format!("couldn't open {path}: {e}"))?;
        if info.hProcess.is_invalid() {
            return Ok(None);
        }
        let pid = GetProcessId(info.hProcess);
        let _ = CloseHandle(info.hProcess);
        Ok((pid != 0).then_some(pid))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningApp {
    path: String,
    name: String,
    /// Memory in use, MB (all its processes together).
    mb: u64,
}

/// Apps running now, biggest memory users first (system programs left out). For picking
/// what to close while playing.
#[tauri::command]
pub async fn running_apps() -> Vec<RunningApp> {
    let own = std::process::id();
    let mut by_exe: HashMap<String, (String, u64)> = HashMap::new();
    for p in processes() {
        let lower = p.exe.to_lowercase();
        let file = lower.rsplit('\\').next().unwrap_or("");
        // Shared runtimes and helpers: closing them would break other apps (the dock included).
        const SHARED: &[&str] = &["msedgewebview2.exe", "steamwebhelper.exe", "conhost.exe", "dllhost.exe", "runtimebroker.exe"];
        if p.pid == own
            || p.exe.is_empty()
            || lower.starts_with(r"c:\windows\")
            || lower.contains("islands dock")
            || SHARED.contains(&file)
        {
            continue;
        }
        let bytes = unsafe {
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, false, p.pid)
                .ok()
                .map(|h| {
                    let mut m = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
                    let ok = GetProcessMemoryInfo(h, &mut m, m.cb).is_ok();
                    let _ = CloseHandle(h);
                    if ok { m.WorkingSetSize as u64 } else { 0 }
                })
                .unwrap_or(0)
        };
        by_exe.entry(lower).or_insert((p.exe.clone(), 0)).1 += bytes;
    }
    let mut out: Vec<RunningApp> = by_exe
        .into_values()
        .map(|(path, bytes)| RunningApp { name: crate::system::app_name(path.clone()), path, mb: bytes / 1_048_576 })
        .filter(|a| a.mb >= 20)
        .collect();
    out.sort_by(|a, b| b.mb.cmp(&a.mb));
    out.truncate(30);
    out
}
