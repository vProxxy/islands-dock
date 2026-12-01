// Typed wrappers around the Rust commands in src-tauri/src.
import { invoke } from "@tauri-apps/api/core";
import type { Settings } from "./settings";

export type Pin = {
  name: string;
  shortcut?: string;
  aumid?: string;
  exe?: string;
  matchExe: string[];
  matchClass?: string;
  matchTitle?: string;
  /** Set for a folder pin (a "stack"): clicking shows the folder's newest items. */
  folder?: string;
  /** Where to launch it from (and where its icon comes from). Missing if the app isn't installed. */
  target?: string;
};

export type WinInfo = {
  hwnd: number;
  title: string;
  exe: string;
  class: string;
  foreground: boolean;
  minimized: boolean;
};

export type NowPlaying = {
  title: string;
  artist: string;
  album: string;
  source: string;
  playing: boolean;
  position: number;
  duration: number;
};

export type StartApp = { name: string; target: string; aumid?: string | null };
export type JumpItem = { name: string; path: string };
/** An app's jump-list task (or an entry in one of the app's own categories, when category is set). */
export type JumpTask = {
  name: string;
  target: string;
  args: string;
  icon: string | null;
  category: string | null;
  file: string;
  index: number;
};
export type FileHit = { name: string; path: string; isDir: boolean };
export type Game = {
  id: string;
  name: string;
  store: string;
  launch: string;
  art: string | null;
  artUrl: string | null;
  icon: string | null;
  lastPlayed: number;
  /** The folder it's installed in. */
  dir: string | null;
  /** Minutes played (Steam's count, or what the dock has seen). */
  minutes: number;
};
/** An app opened while a game runs. */
export type Companion = { path: string; name: string; admin: boolean; closeAfter: boolean };
/** An app closed while a game runs. */
export type Blocker = { path: string; name: string; reopen: boolean };
export type GamePrefs = { favourite: boolean; hidden: boolean; open: Companion[]; close: Blocker[] };
export type RunningApp = { path: string; name: string; mb: number };
export type GameModeState = { active: boolean; name: string; exe: string };
export type GpuStats = { name: string; temp: number; load: number; memUsed: number; memTotal: number; power: number };
export type PowerAction = "lock" | "sleep" | "restart" | "shutdown" | "signout";

export type KeyboardState = { current: number; layouts: { id: number; tag: string }[] };
export type AudioOutput = { id: string; name: string; isDefault: boolean };
export type AudioState = {
  volume: number;
  muted: boolean;
  apps: { exe: string; volume: number; muted: boolean }[];
  outputs: AudioOutput[];
  mic: { name: string; muted: boolean } | null;
};
export type SystemStats = {
  cpu: number;
  ramUsed: number;
  ramTotal: number;
  drives: { root: string; total: number; free: number }[];
  /** °C, null when this PC has no readable CPU sensor. */
  cpuTemp: number | null;
  /** °C, null without an NVIDIA card. */
  gpuTemp: number | null;
};
export type DownloadItem = { name: string; path: string; modified: number; isDir: boolean; size: number };
export type ThumbSlot = { hwnd: number; x: number; y: number; w: number; h: number };
export type WifiNetwork = { ssid: string; signal: number; secured: boolean; connected: boolean; saved: boolean };
export type WifiState = {
  available: boolean;
  enabled: boolean;
  connected: string | null;
  signal: number;
  networks: WifiNetwork[];
  problem: string | null;
};
export type QuickState = { bluetooth: boolean | null; nightLight: boolean | null; dnd: boolean | null };
export type TrayItem = { id: string; tip: string; icon: string; exe: string; hidden: boolean };

export type HitRect = { x: number; y: number; w: number; h: number };

export const api = {
  getPins: () => invoke<Pin[]>("get_pins"),
  launch: (target: string) => invoke<void>("launch", { target }),
  listWindows: () => invoke<WinInfo[]>("list_windows"),
  focusWindow: (hwnd: number) => invoke<void>("focus_window", { hwnd }),
  minimizeWindow: (hwnd: number) => invoke<void>("minimize_window", { hwnd }),
  listStartApps: () => invoke<StartApp[]>("list_start_apps"),
  getIcons: (targets: string[], size = 96) =>
    invoke<Record<string, string>>("get_icons", { targets, size }),
  nowPlaying: () => invoke<NowPlaying | null>("now_playing"),
  nowPlayingArt: () => invoke<string | null>("now_playing_art"),
  mediaControl: (action: "toggle" | "next" | "previous") =>
    invoke<void>("media_control", { action }),
  setPanelOpen: (open: boolean, focus = true) => invoke<void>("set_panel_open", { open, focus }),
  setHitRects: (rects: HitRect[]) => invoke<void>("set_hit_rects", { rects }),
  peekTray: () => invoke<void>("peek_tray"),
  openSettings: () => invoke<void>("open_settings"),
  savePins: (pins: Pin[]) => invoke<void>("save_pins", { pins }),
  pinFromShortcut: (path: string) => invoke<Pin>("pin_from_shortcut", { path }),
  closeWindow: (hwnd: number) => invoke<void>("close_window", { hwnd }),
  appName: (exe: string) => invoke<string>("app_name", { exe }),
  keyboardState: () => invoke<KeyboardState>("keyboard_state"),
  setKeyboardLayout: (id: number) => invoke<void>("set_keyboard_layout", { id }),
  systemStats: (temps = false) => invoke<SystemStats>("system_stats", { temps }),
  downloadsFolder: () => invoke<string | null>("downloads_folder"),
  listDownloads: (limit = 16) => invoke<DownloadItem[]>("list_downloads", { limit }),
  getNote: () => invoke<string>("get_note"),
  saveNote: (text: string) => invoke<void>("save_note", { text }),
  showThumbnails: (slots: ThumbSlot[]) => invoke<void>("show_thumbnails", { slots }),
  hideThumbnails: () => invoke<void>("hide_thumbnails"),
  pinFromApp: (name: string, aumid: string) => invoke<Pin>("pin_from_app", { name, aumid }),
  jumpList: (aumid?: string, exe?: string) => invoke<JumpItem[]>("jump_list", { aumid, exe }),
  openWith: (exe: string | undefined, path: string) => invoke<void>("open_with", { exe, path }),
  jumpTasks: (aumid?: string, exe?: string) => invoke<JumpTask[]>("jump_tasks", { aumid, exe }),
  runJumpTask: (t: JumpTask) => invoke<void>("run_jump_task", { file: t.file, index: t.index, name: t.name }),
  power: (action: PowerAction) => invoke<void>("power", { action }),
  logMessage: (message: string) => invoke<void>("log_message", { message }),
  listGames: () => invoke<Game[]>("list_games"),
  gamePrefs: () => invoke<Record<string, GamePrefs>>("game_prefs"),
  setGamePrefs: (id: string, prefs: GamePrefs) => invoke<Record<string, GamePrefs>>("set_game_prefs", { id, prefs }),
  addManualGame: () => invoke<string | null>("add_manual_game"),
  removeManualGame: (id: string) => invoke<void>("remove_manual_game", { id }),
  pickCompanion: () => invoke<{ path: string; name: string } | null>("pick_companion"),
  runningApps: () => invoke<RunningApp[]>("running_apps"),
  gameModeState: () => invoke<GameModeState>("game_mode_state"),
  gpuStats: () => invoke<GpuStats | null>("gpu_stats"),
  wifiState: () => invoke<WifiState>("wifi_state"),
  wifiScan: () => invoke<void>("wifi_scan"),
  wifiConnect: (ssid: string, password?: string) => invoke<void>("wifi_connect", { ssid, password }),
  wifiDisconnect: () => invoke<void>("wifi_disconnect"),
  wifiSetEnabled: (enabled: boolean) => invoke<void>("wifi_set_enabled", { enabled }),
  trayItems: () => invoke<TrayItem[]>("tray_items"),
  trayClick: (id: string, button: "left" | "double" | "right") => invoke<void>("tray_click", { id, button }),
  audioState: () => invoke<AudioState | null>("audio_state"),
  setVolume: (volume?: number, muted?: boolean) => invoke<void>("set_volume", { volume, muted }),
  setAppVolume: (exe: string, volume?: number, muted?: boolean) => invoke<void>("set_app_volume", { exe, volume, muted }),
  setDefaultOutput: (id: string) => invoke<void>("set_default_output", { id }),
  setMicMuted: (muted: boolean) => invoke<void>("set_mic_muted", { muted }),
  quitDock: () => invoke<void>("quit_dock"),
  listFolder: (path: string, limit = 15) => invoke<DownloadItem[]>("list_folder", { path, limit }),
  knownFolder: (name: "downloads" | "documents" | "desktop" | "pictures" | "music" | "videos") =>
    invoke<string | null>("known_folder", { name }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  toggleDesktop: () => invoke<void>("toggle_desktop"),
  openFilesWith: (exe: string | undefined, target: string | undefined, aumid: string | undefined, paths: string[]) =>
    invoke<void>("open_files_with", { exe, target, aumid, paths }),

  quickState: () => invoke<QuickState>("quick_state"),
  bluetoothSetEnabled: (enabled: boolean) => invoke<void>("bluetooth_set_enabled", { enabled }),
  dockKeyboard: (on: boolean, restore = false) => invoke<void>("dock_keyboard", { on, restore }),
  virtualDesktops: () => invoke<Desktops>("virtual_desktops"),
  switchDesktop: (index: number) => invoke<void>("switch_desktop", { index }),
  /** Files and folders from the Windows Search index. An empty query just warms the connection up. */
  searchFiles: (query: string, limit?: number) => invoke<FileHit[]>("search_files", { query, limit }),
  recycleBinState: () => invoke<RecycleBinState | null>("recycle_bin_state"),
  recycleBinIcons: (size = 96) => invoke<{ empty: string | null; full: string | null }>("recycle_bin_icons", { size }),
  /** Shows Windows' "Are you sure?" first. True if it was emptied. */
  emptyRecycleBin: () => invoke<boolean>("empty_recycle_bin"),
  /** Moves files to the Recycle Bin, like pressing Delete in File Explorer. */
  recycleFiles: (paths: string[]) => invoke<void>("recycle_files", { paths }),
  /** Where the backup was saved, or null if the Save dialog was cancelled. */
  backupSettings: () => invoke<string | null>("backup_settings"),
  /** Null if the Open dialog was cancelled; throws a friendly message if the file isn't a backup. */
  restoreSettingsBackup: () => invoke<{ settings: Settings; pins: number } | null>("restore_settings_backup"),
};

export type RecycleBinState = { items: number; bytes: number };

/** How long to wait before asking again for icons Windows didn't have ready (ms). */
const ICON_RETRY_DELAYS = [1500, 5000, 15000];

/**
 * Fetches icons and hands over whatever came back. Windows sometimes isn't ready to give an
 * icon (just after sign-in, or when lots are asked for at once), so missing ones are asked
 * for again a few times, a little later each time.
 */
export function loadIcons(targets: string[], size: number, onGot: (got: Record<string, string>) => void, attempt = 0) {
  if (!targets.length) return;
  api
    .getIcons(targets, size)
    .catch(() => ({}) as Record<string, string>)
    .then((got) => {
      if (Object.keys(got).length) onGot(got);
      const missing = targets.filter((t) => !got[t]);
      if (missing.length && attempt < ICON_RETRY_DELAYS.length) {
        window.setTimeout(() => loadIcons(missing, size, onGot, attempt + 1), ICON_RETRY_DELAYS[attempt]);
      }
    });
}

/** Virtual desktops: how many, and which one you're on (null if Windows doesn't say). */
export type Desktops = { count: number; current: number | null };

/** A pin for a folder, named after it. */
export function folderPin(path: string): Pin {
  const name = path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
  return { name, folder: path, matchExe: [], target: path };
}

const base = (p: string) => p.split("\\").pop()!.toLowerCase();

/** Which open windows belong to a pinned app. */
export function windowsForPin(pin: Pin, wins: WinInfo[]): WinInfo[] {
  if (pin.folder) return [];
  if (pin.matchClass) return wins.filter((w) => w.class === pin.matchClass);
  const exes = new Set(pin.matchExe.map((e) => e.toLowerCase()));
  if (pin.exe) exes.add(base(pin.exe));
  return wins.filter(
    (w) =>
      exes.has(base(w.exe)) ||
      (pin.matchTitle !== undefined &&
        w.title === pin.matchTitle &&
        base(w.exe) === "applicationframehost.exe"),
  );
}

/** Windows' own quick-settings and notification panels. */
export const SYSTEM_LINKS = {
  quickSettings: "ms-actioncenter:controlcenter/&showFooter=true",
  wifiSettings: "ms-settings:network-wifi",
  locationSettings: "ms-settings:privacy-location",
  notifications: "ms-actioncenter:",
  bluetoothSettings: "ms-settings:bluetooth",
  nightLightSettings: "ms-settings:nightlight",
  notificationSettings: "ms-settings:notifications",
};
