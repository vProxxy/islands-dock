//! Gaming mode: notices when a full-screen game is in front and shows a small stats pill in
//! a corner (GPU temperature and load via NVIDIA's NVML, plus the game's name). The pill is
//! its own always-on-top window that clicks pass straight through.
#![allow(unsafe_op_in_unsafe_fn)]

use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::Nvml;
use serde::Serialize;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::{Emitter, Manager, PhysicalPosition, WebviewWindow};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId};

/// Full-screen apps that aren't games (browsers playing video, system screens…).
const NOT_GAMES: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "explorer.exe",
    "vlc.exe", "mpv.exe", "mpc-hc64.exe", "potplayermini64.exe", "lockapp.exe", "searchhost.exe",
    "pickerhost.exe", "credentialuibroker.exe", "applicationframehost.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "textinputhost.exe", "powerpnt.exe", "screenclippinghost.exe",
    "snippingtool.exe", "plex.exe", "plex htpc.exe", "netflix.exe", "spotify.exe", "obs64.exe",
    "islands dock.exe", "islands-dock.exe",
];

#[derive(Serialize, Clone, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameModeState {
    active: bool,
    /// The game's friendly name (from its exe).
    name: String,
    exe: String,
}

static STATE: Mutex<Option<GameModeState>> = Mutex::new(None);

#[tauri::command]
pub fn game_mode_state() -> GameModeState {
    STATE.lock().unwrap().clone().unwrap_or_default()
}

/// If the window in front covers its whole screen and isn't on the not-a-game list,
/// returns its exe path.
unsafe fn fullscreen_game() -> Option<String> {
    let fg = GetForegroundWindow();
    if fg.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(fg, Some(&mut pid));
    if pid == std::process::id() {
        return None;
    }
    let mut class = [0u16; 64];
    let n = GetClassNameW(fg, &mut class) as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    if ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&class.as_str()) {
        return None;
    }
    let mut r = RECT::default();
    GetWindowRect(fg, &mut r).ok()?;
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        return None;
    }
    let m = mi.rcMonitor;
    if !(r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom) {
        return None;
    }
    let exe = crate::apps::process_exe(pid);
    let base = exe.rsplit('\\').next().unwrap_or("").to_lowercase();
    (!exe.is_empty() && !NOT_GAMES.contains(&base.as_str())).then_some(exe)
}

/// Puts the pill in the chosen corner of the primary screen.
fn place_pill(pill: &WebviewWindow, corner: &str) {
    let (Ok(Some(mon)), Ok(size)) = (pill.primary_monitor(), pill.outer_size()) else { return };
    let (mp, ms) = (mon.position(), mon.size());
    let margin = (16.0 * mon.scale_factor()).round() as i32;
    let (w, h) = (size.width as i32, size.height as i32);
    let x = if corner.ends_with("left") { mp.x + margin } else { mp.x + ms.width as i32 - w - margin };
    let y = if corner.starts_with("bottom") { mp.y + ms.height as i32 - h - margin } else { mp.y + margin };
    let _ = pill.set_position(PhysicalPosition::new(x, y));
}

/// One play session: from the moment a full-screen game shows up until its process exits
/// (alt-tabbing out doesn't end it).
struct Session {
    exe: String,
    /// The library game it belongs to, if any.
    id: Option<String>,
    name: String,
    started: std::time::Instant,
    /// Companion apps to close when the game ends.
    launched: Arc<Mutex<Vec<Launched>>>,
    /// Apps closed for the game, to open again afterwards.
    closed: Arc<Mutex<Vec<String>>>,
}

struct Launched {
    pid: Option<u32>,
    /// The program a shortcut points at, and which copies of it were already running.
    target: Option<String>,
    before: HashSet<u32>,
}

/// The exe a companion path really runs (a shortcut's target), if we can tell.
fn target_exe(path: &str) -> Option<String> {
    let lower = path.to_lowercase();
    if lower.ends_with(".exe") {
        Some(path.to_string())
    } else if lower.ends_with(".lnk") {
        crate::apps::shortcut_target(path).filter(|t| t.to_lowercase().ends_with(".exe"))
    } else {
        None
    }
}

fn start_session(app: &tauri::AppHandle, exe: &str) -> Session {
    let game = crate::games::game_for_exe(&crate::games::all_games(app), exe);
    let name = game.as_ref().map(|g| g.name.clone()).unwrap_or_else(|| crate::system::app_name(exe.to_string()));
    let id = game.map(|g| g.id);
    crate::log(&format!("game session: {name} started ({exe}, id {id:?})"));
    let session = Session {
        exe: exe.to_string(),
        id: id.clone(),
        name: name.clone(),
        started: std::time::Instant::now(),
        launched: Arc::new(Mutex::new(Vec::new())),
        closed: Arc::new(Mutex::new(Vec::new())),
    };
    let prefs = id.and_then(|id| crate::gamedata::data(app).prefs.get(&id).cloned()).unwrap_or_default();
    if prefs.open.is_empty() && prefs.close.is_empty() {
        return session;
    }
    let (launched, closed, app) = (session.launched.clone(), session.closed.clone(), app.clone());
    let game_window = unsafe { GetForegroundWindow() }.0 as isize;
    // Its own thread: an admin app waits on Windows' permission prompt.
    std::thread::spawn(move || {
        use crate::gamedata::{kill, pids_of, processes, start, with_descendants};
        let procs = processes();
        let mut closed_names = Vec::new();
        for b in &prefs.close {
            let pids = pids_of(&procs, &b.path);
            if pids.is_empty() {
                continue;
            }
            let n = kill(&with_descendants(&procs, &pids));
            crate::log(&format!("game session: closed {} ({n} process(es))", b.name));
            if n > 0 {
                closed_names.push(b.name.clone());
                if b.reopen {
                    closed.lock().unwrap().push(b.path.clone());
                }
            }
        }
        let mut opened_names = Vec::new();
        for c in &prefs.open {
            let target = target_exe(&c.path);
            let before = target.as_deref().map(|t| pids_of(&procs, t)).unwrap_or_default();
            if !before.is_empty() {
                crate::log(&format!("game session: {} already running", c.name));
                continue;
            }
            match start(&c.path, c.admin, true) {
                Ok(pid) => {
                    opened_names.push(c.name.clone());
                    if c.close_after && !c.admin {
                        launched.lock().unwrap().push(Launched { pid, target, before });
                    }
                }
                Err(e) => crate::log(&format!("game session: {e}")),
            }
        }
        // Some apps grab the front anyway: give it back to the game.
        if !opened_names.is_empty() {
            std::thread::sleep(Duration::from_millis(1500));
            let now_front = unsafe { GetForegroundWindow() }.0 as isize;
            if game_window != 0 && now_front != game_window {
                crate::apps::focus_window(game_window);
            }
        }
        let mut parts = vec![name];
        if !opened_names.is_empty() {
            parts.push(format!("opened {}", opened_names.join(", ")));
        }
        if !closed_names.is_empty() {
            parts.push(format!("closed {}", closed_names.join(", ")));
        }
        if parts.len() > 1 {
            let msg = parts.join(" · ");
            crate::log(&format!("game session: {msg}"));
            let _ = app.emit("game-companions", msg);
        }
    });
    session
}

fn end_session(app: &tauri::AppHandle, s: Session) {
    use crate::gamedata::{kill, pids_of, processes, start, with_descendants};
    let secs = s.started.elapsed().as_secs();
    crate::log(&format!("game session: {} ended after {} min", s.name, secs / 60));
    if let Some(id) = &s.id {
        crate::gamedata::update(app, |d| {
            let p = d.played.entry(id.clone()).or_default();
            p.seconds += secs;
            p.last = crate::gamedata::now();
        });
    }
    let procs = processes();
    for l in s.launched.lock().unwrap().iter() {
        let mut roots: HashSet<u32> = l.pid.into_iter().collect();
        if let Some(t) = &l.target {
            roots.extend(pids_of(&procs, t).difference(&l.before));
        }
        let n = kill(&with_descendants(&procs, &roots));
        crate::log(&format!("game session: closed a companion ({n} process(es))"));
    }
    for path in s.closed.lock().unwrap().iter() {
        if let Err(e) = start(path, false, false) {
            crate::log(&format!("game session: reopen failed: {e}"));
        }
    }
    let _ = app.emit("games-changed", ());
}

/// Watches for full-screen games once a second: tracks play sessions (playtime, companion
/// apps) and shows/hides the pill.
pub fn start(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<String> = None;
        let mut session: Option<Session> = None;
        let mut tick: u64 = 0;
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            tick += 1;
            let s = crate::settings::current();
            let fullscreen = unsafe { fullscreen_game() };

            match (&fullscreen, &session) {
                (Some(exe), None) => session = Some(start_session(&app, exe)),
                (None, Some(cur)) if tick % 3 == 0 => {
                    if crate::gamedata::pids_of(&crate::gamedata::processes(), &cur.exe).is_empty() {
                        if let Some(done) = session.take() {
                            end_session(&app, done);
                        }
                    }
                }
                _ => {}
            }

            let game = if s.game_pill { fullscreen } else { None };
            if game == last {
                continue;
            }
            last = game.clone();
            let state = match &game {
                Some(exe) => GameModeState {
                    active: true,
                    name: session
                        .as_ref()
                        .filter(|x| x.exe.eq_ignore_ascii_case(exe))
                        .map(|x| x.name.clone())
                        .unwrap_or_else(|| crate::system::app_name(exe.clone())),
                    exe: exe.clone(),
                },
                None => GameModeState::default(),
            };
            *STATE.lock().unwrap() = Some(state.clone());
            let _ = app.emit("game-mode", &state);
            if let Some(pill) = app.get_webview_window("gamepill") {
                if state.active {
                    place_pill(&pill, &s.game_pill_corner);
                    let _ = pill.show();
                    let _ = pill.set_ignore_cursor_events(true);
                } else {
                    let _ = pill.hide();
                }
            }
        }
    });
}

// ---------- GPU stats (NVIDIA) ----------

fn nvml() -> Option<&'static Nvml> {
    static N: OnceLock<Option<Nvml>> = OnceLock::new();
    N.get_or_init(|| Nvml::init().ok()).as_ref()
}

/// Just the GPU temperature in °C (for the TEMP widget). None without an NVIDIA card.
pub fn gpu_temp() -> Option<f64> {
    let d = nvml()?.device_by_index(0).ok()?;
    d.temperature(TemperatureSensor::Gpu).ok().map(f64::from).filter(|&t| t > 0.0)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuStats {
    name: String,
    /// °C
    temp: u32,
    /// 0–100
    load: u32,
    mem_used: u64,
    mem_total: u64,
    /// Watts
    power: f64,
}

/// GPU temperature, load, memory and power. Nothing on PCs without an NVIDIA card.
#[tauri::command]
pub fn gpu_stats() -> Option<GpuStats> {
    let n = nvml()?;
    let d = n.device_by_index(0).ok()?;
    let mem = d.memory_info().ok();
    Some(GpuStats {
        name: d.name().unwrap_or_default(),
        temp: d.temperature(TemperatureSensor::Gpu).unwrap_or(0),
        load: d.utilization_rates().map(|u| u.gpu).unwrap_or(0),
        mem_used: mem.as_ref().map(|m| m.used).unwrap_or(0),
        mem_total: mem.as_ref().map(|m| m.total).unwrap_or(0),
        power: d.power_usage().map(|mw| mw as f64 / 1000.0).unwrap_or(0.0),
    })
}

/// Creates the (hidden) pill window. Call once at startup.
pub fn create_pill(app: &tauri::AppHandle) {
    let built = tauri::WebviewWindowBuilder::new(app, "gamepill", tauri::WebviewUrl::default())
        .title("Islands Dock game stats")
        .inner_size(640.0, 64.0)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .shadow(false)
        .focused(false)
        .visible(false)
        // Must match the dock window's args (tauri.conf.json).
        .additional_browser_args("--disable-features=CalculateNativeWinOcclusion,msWebOOUI,msPdfOOUI,msSmartScreenProtection")
        .build();
    match built {
        Ok(w) => {
            let _ = w.set_ignore_cursor_events(true);
            if let Ok(h) = w.hwnd() {
                crate::make_no_activate(HWND(h.0 as _));
            }
        }
        Err(e) => crate::log(&format!("game pill window failed: {e}")),
    }
}
