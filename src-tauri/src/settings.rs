//! Everything adjustable about the dock, stored in settings.json in the app's config folder.
//! The settings window edits these live; `save_settings` in lib.rs applies them.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{OnceLock, RwLock};
use tauri::Manager;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    // Behaviour
    pub launch_at_startup: bool,
    /// Check GitHub for new versions (on start and every few hours).
    pub auto_update: bool,
    pub replace_taskbar: bool,
    pub hide_in_fullscreen: bool,
    /// Slide the dock away until the mouse touches the bottom edge.
    pub auto_hide: bool,
    /// How long (ms) the mouse must rest on the bottom edge to bring a hidden dock back.
    pub reveal_delay: f64,
    // App icons
    // Gaming
    /// Show the stats pill while a full-screen game is in front.
    pub game_pill: bool,
    pub game_pill_corner: String, // "top-right" | "top-left" | "bottom-right" | "bottom-left"
    pub show_games_button: bool,
    /// Host tray icons ourselves and show them in the dock (takes effect on restart).
    pub tray_icons: bool,
    pub show_labels: bool,
    pub show_badges: bool,
    pub window_previews: bool,
    /// Win+1 … Win+9 open the pinned apps, in order.
    pub pin_hotkeys: bool,
    /// A thin strip at the right end of the dock that shows the desktop.
    pub show_desktop_button: bool,
    // Widgets
    pub widget_weather: bool,
    pub widget_cpu: bool,
    pub widget_ram: bool,
    pub widget_storage: bool,
    pub widget_date: bool,
    pub widget_note: bool,
    pub widget_downloads: bool,
    pub weather_place: String,
    pub weather_lat: f64,
    pub weather_lon: f64,
    pub temp_unit: String, // "c" | "f"
    // Look
    pub theme: String, // see THEMES in sanitized()
    pub accent: String,
    pub roundness: f64, // 0 = square corners, 100 = full pills
    pub spin_vinyl: bool,
    /// How big an app icon grows under the mouse, macOS-style. 1.0 = off.
    pub magnify: f64,
    // Size and spacing (logical px)
    pub bar_height: f64,
    pub icon_size: f64,
    pub bottom_gap: f64,
    pub side_gap: f64,
    pub island_gap: f64,
    // What shows on the dock, and where
    pub apps_position: String, // "center" | "left"
    pub show_running_apps: bool,
    pub show_now_playing: bool,
    pub show_system: bool,
    pub show_language: bool,
    pub show_clock: bool,
    // Clock
    pub clock24h: bool,
    pub clock_show_date: bool,
    pub clock_seconds: bool,
    /// The quick settings button (Bluetooth, Night light, Do not disturb) in the system island.
    pub show_quick_toggles: bool,
    /// A small microphone mute button in the system island.
    pub show_mic_button: bool,
    // Widgets added later
    pub widget_temp: bool,
    // Virtual desktop dots (only shown with 2+ desktops)
    pub show_desktops: bool,
    // Launcher
    pub search_files: bool,
    /// The Recycle Bin at the end of the apps island.
    pub show_recycle_bin: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            launch_at_startup: true,
            auto_update: true,
            replace_taskbar: true,
            hide_in_fullscreen: true,
            auto_hide: false,
            reveal_delay: 150.0,
            game_pill: false,
            game_pill_corner: "top-right".into(),
            show_games_button: true,
            tray_icons: true,
            show_labels: true,
            show_badges: true,
            window_previews: true,
            pin_hotkeys: true,
            show_desktop_button: true,
            widget_weather: true,
            widget_cpu: true,
            widget_ram: true,
            widget_storage: false,
            widget_date: false,
            widget_note: true,
            widget_downloads: true,
            weather_place: String::new(),
            weather_lat: 0.0,
            weather_lon: 0.0,
            temp_unit: "c".into(),
            theme: "dark".into(),
            accent: "#ff7a59".into(),
            roundness: 100.0,
            spin_vinyl: true,
            magnify: 1.6,
            bar_height: 76.0,
            icon_size: 46.0,
            bottom_gap: 10.0,
            side_gap: 24.0,
            island_gap: 14.0,
            apps_position: "center".into(),
            show_running_apps: true,
            show_now_playing: true,
            show_system: true,
            show_language: true,
            show_clock: true,
            clock24h: false,
            clock_show_date: true,
            clock_seconds: false,
            show_quick_toggles: true,
            show_mic_button: false,
            widget_temp: true,
            show_desktops: true,
            search_files: true,
            show_recycle_bin: true,
        }
    }
}

impl Settings {
    /// Keeps hand-edited or out-of-range values sensible.
    fn sanitized(mut self) -> Self {
        self.bar_height = self.bar_height.clamp(56.0, 110.0);
        self.icon_size = self.icon_size.clamp(24.0, self.bar_height - 14.0);
        self.bottom_gap = self.bottom_gap.clamp(0.0, 60.0);
        self.side_gap = self.side_gap.clamp(0.0, 200.0);
        self.island_gap = self.island_gap.clamp(0.0, 48.0);
        self.roundness = self.roundness.clamp(0.0, 100.0);
        self.magnify = self.magnify.clamp(1.0, 2.2);
        self.reveal_delay = self.reveal_delay.clamp(0.0, 2000.0);
        if self.temp_unit != "f" {
            self.temp_unit = "c".into();
        }
        const THEMES: [&str; 16] = [
            "dark", "light", "glass", "glass-light", "midnight", "forest", "plum", "graphite", "vinyl", "neon",
            "tactical", "glass-sunset", "glass-aurora", "terminal", "coffee", "blush",
        ];
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = "dark".into();
        }
        if !["top-right", "top-left", "bottom-right", "bottom-left"].contains(&self.game_pill_corner.as_str()) {
            self.game_pill_corner = "top-right".into();
        }
        if self.apps_position != "left" {
            self.apps_position = "center".into();
        }
        self
    }

    /// Screen strip (logical px) reserved so maximised windows stop above the dock.
    /// An auto-hiding dock reserves (almost) nothing: windows go full height.
    pub fn reserve_height(&self) -> f64 {
        if self.auto_hide {
            1.0
        } else {
            self.bar_height + self.bottom_gap + 12.0
        }
    }
}

fn store() -> &'static RwLock<Settings> {
    static S: OnceLock<RwLock<Settings>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(Settings::default()))
}

pub fn current() -> Settings {
    store().read().unwrap().clone()
}

fn path(app: &tauri::AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("settings.json"))
}

/// Reads settings.json (writing defaults the first time) into memory.
pub fn load(app: &tauri::AppHandle) -> Settings {
    let s = path(app)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str::<Settings>(&t).ok())
        .unwrap_or_default()
        .sanitized();
    let _ = save(app, s.clone());
    s
}

/// Saves to disk and memory. Returns the cleaned-up settings actually stored.
pub fn save(app: &tauri::AppHandle, s: Settings) -> Result<Settings, String> {
    let s = s.sanitized();
    if let Some(p) = path(app) {
        let text = serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?;
        std::fs::write(p, text).map_err(|e| e.to_string())?;
    }
    *store().write().unwrap() = s.clone();
    set_launch_at_startup(s.launch_at_startup);
    Ok(s)
}

const RUN_KEY: windows::core::PCWSTR = windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: windows::core::PCWSTR = windows::core::w!("IslandsDock");

/// Adds or removes the dock from Windows' per-user startup list.
/// Skipped in dev builds, which can't run without the dev server.
fn set_launch_at_startup(on: bool) {
    use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, REG_SZ};
    if cfg!(debug_assertions) {
        return;
    }
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(cmd.as_ptr() as *const _),
                (cmd.len() * 2) as u32,
            );
            // Windows holds back startup apps for several seconds after sign-in. Turn that
            // wait off so the dock (and the hidden taskbar) are there as soon as possible.
            let zero = 0u32;
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                windows::core::w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize"),
                windows::core::w!("StartupDelayInMSec"),
                REG_DWORD.0,
                Some(&zero as *const u32 as *const _),
                4,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

#[tauri::command]
pub fn get_settings() -> Settings {
    current()
}
