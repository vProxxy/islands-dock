// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // Started by the dock itself: wait for it to exit, then bring the taskbar back.
        Some("--watchdog") => {
            let pid = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let hwnd = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
            islands_dock_lib::watchdog(pid, hwnd);
        }
        // Manual escape hatch: `islands-dock.exe --restore-taskbar`.
        Some("--restore-taskbar") => islands_dock_lib::restore_taskbar(),
        _ => islands_dock_lib::run(),
    }
}
