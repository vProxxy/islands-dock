// Dock settings: shape (mirrors src-tauri/src/settings.rs), defaults, and how they reach the CSS.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type ThemeId =
  | "dark"
  | "light"
  | "glass"
  | "glass-light"
  | "midnight"
  | "forest"
  | "plum"
  | "graphite"
  | "vinyl"
  | "neon"
  | "tactical"
  | "glass-sunset"
  | "glass-aurora"
  | "terminal"
  | "coffee"
  | "blush";

/**
 * Theme picker data: name, the colours its preview card is drawn with, and the accent and
 * roundness that suit it (applied when you pick it; you can change them afterwards).
 */
export const THEMES: {
  id: ThemeId;
  name: string;
  bg: string;
  island: string;
  pill: string;
  accent: string;
  roundness: number;
  glass?: boolean;
  glow?: string;
}[] = [
  { id: "dark", name: "Islands", bg: "#0e1422", island: "#1c2538", pill: "#f4f1ea", accent: "#ff7a59", roundness: 100 },
  { id: "light", name: "Cream", bg: "#ece6da", island: "#fbf8f2", pill: "#1a1f2b", accent: "#ff7a59", roundness: 100 },
  { id: "glass", name: "Glass", bg: "#3d5a80", island: "rgba(22,28,44,0.42)", pill: "rgba(255,255,255,0.82)", accent: "#7cc4ff", roundness: 100, glass: true },
  { id: "glass-light", name: "Light glass", bg: "#8fb3d9", island: "rgba(255,255,255,0.5)", pill: "rgba(18,24,38,0.85)", accent: "#ff7a59", roundness: 100, glass: true },
  { id: "glass-sunset", name: "Sunset glass", bg: "#e07050", island: "rgba(90,30,60,0.28)", pill: "rgba(255,255,255,0.85)", accent: "#ffd166", roundness: 100, glass: true },
  { id: "glass-aurora", name: "Aurora glass", bg: "#1e4a6a", island: "rgba(120,255,220,0.12)", pill: "rgba(234,255,251,0.9)", accent: "#6ef3c5", roundness: 100, glass: true },
  { id: "midnight", name: "Midnight", bg: "#000000", island: "#101010", pill: "#f4f1ea", accent: "#ff7a59", roundness: 100 },
  { id: "forest", name: "Forest", bg: "#0b1510", island: "#16261d", pill: "#f1ead8", accent: "#b6e36b", roundness: 100 },
  { id: "plum", name: "Plum", bg: "#140c1b", island: "#24172f", pill: "#f6e9ef", accent: "#ff6b9a", roundness: 100 },
  { id: "graphite", name: "Graphite", bg: "#dfe2e6", island: "#f4f5f7", pill: "#16191f", accent: "#4f7cff", roundness: 100 },
  { id: "vinyl", name: "Vinyl sleeve", bg: "#1a1210", island: "#221714", pill: "#efe0c6", accent: "#e4572e", roundness: 100 },
  { id: "neon", name: "Neon arcade", bg: "#0c0618", island: "#140a24", pill: "#19f0ff", accent: "#ff3cc8", roundness: 55, glow: "0 0 10px rgba(255,60,200,0.7)" },
  { id: "tactical", name: "Tactical", bg: "#1b1d17", island: "#23261d", pill: "#e0a526", accent: "#e0a526", roundness: 6 },
  { id: "terminal", name: "Terminal", bg: "#050805", island: "#071007", pill: "#39ff14", accent: "#39ff14", roundness: 4, glow: "0 0 8px rgba(57,255,20,0.5)" },
  { id: "coffee", name: "Coffee", bg: "#2b1d14", island: "#3a2a1f", pill: "#f5e9dc", accent: "#d4a373", roundness: 80 },
  { id: "blush", name: "Blush", bg: "#f6e3e3", island: "#fff7f6", pill: "#3a1f2a", accent: "#e75480", roundness: 100 },
];

export type Settings = {
  launchAtStartup: boolean;
  autoUpdate: boolean;
  replaceTaskbar: boolean;
  hideInFullscreen: boolean;
  autoHide: boolean;
  revealDelay: number;
  gamePill: boolean;
  gamePillCorner: "top-right" | "top-left" | "bottom-right" | "bottom-left";
  showGamesButton: boolean;
  trayIcons: boolean;
  showLabels: boolean;
  showBadges: boolean;
  windowPreviews: boolean;
  pinHotkeys: boolean;
  showDesktopButton: boolean;
  widgetWeather: boolean;
  widgetCpu: boolean;
  widgetRam: boolean;
  widgetStorage: boolean;
  widgetDate: boolean;
  widgetNote: boolean;
  widgetDownloads: boolean;
  weatherPlace: string;
  weatherLat: number;
  weatherLon: number;
  tempUnit: "c" | "f";
  theme: ThemeId;
  accent: string;
  roundness: number;
  spinVinyl: boolean;
  magnify: number;
  barHeight: number;
  iconSize: number;
  bottomGap: number;
  sideGap: number;
  islandGap: number;
  appsPosition: "center" | "left";
  showRunningApps: boolean;
  showNowPlaying: boolean;
  showSystem: boolean;
  showLanguage: boolean;
  showClock: boolean;
  clock24h: boolean;
  clockShowDate: boolean;
  clockSeconds: boolean;
  showQuickToggles: boolean;
  showMicButton: boolean;
  widgetTemp: boolean;
  showDesktops: boolean;
  searchFiles: boolean;
  showRecycleBin: boolean;
};

export const DEFAULT_SETTINGS: Settings = {
  launchAtStartup: true,
  autoUpdate: true,
  replaceTaskbar: true,
  hideInFullscreen: true,
  autoHide: false,
  revealDelay: 150,
  gamePill: false,
  gamePillCorner: "top-right",
  showGamesButton: true,
  trayIcons: true,
  showLabels: true,
  showBadges: true,
  windowPreviews: true,
  pinHotkeys: true,
  showDesktopButton: true,
  widgetWeather: true,
  widgetCpu: true,
  widgetRam: true,
  widgetStorage: false,
  widgetDate: false,
  widgetNote: true,
  widgetDownloads: true,
  weatherPlace: "",
  weatherLat: 0,
  weatherLon: 0,
  tempUnit: "c",
  theme: "dark",
  accent: "#ff7a59",
  roundness: 100,
  spinVinyl: true,
  magnify: 1.6,
  barHeight: 76,
  iconSize: 46,
  bottomGap: 10,
  sideGap: 24,
  islandGap: 14,
  appsPosition: "center",
  showRunningApps: true,
  showNowPlaying: true,
  showSystem: true,
  showLanguage: true,
  showClock: true,
  clock24h: false,
  clockShowDate: true,
  clockSeconds: false,
  showQuickToggles: true,
  showMicButton: false,
  widgetTemp: true,
  showDesktops: true,
  searchFiles: true,
  showRecycleBin: true,
};

export const saveSettings = (settings: Settings) => invoke<Settings>("save_settings", { settings });

/** Dark or light text, whichever reads better on the accent colour. */
function textOn(hex: string) {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex);
  if (!m) return "#1a1f2b";
  const n = parseInt(m[1], 16);
  const lin = (c: number) => {
    const v = c / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const L = 0.2126 * lin(n >> 16) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
  return L > 0.22 ? "#1a1f2b" : "#ffffff";
}

/** Pushes settings into CSS variables on <html>, so every island resizes and recolours at once. */
export function applySettings(s: Settings) {
  const r = document.documentElement;
  r.dataset.theme = s.theme;
  const set = (k: string, v: string) => r.style.setProperty(k, v);
  set("--accent", s.accent);
  set("--on-accent", textOn(s.accent));
  set("--bar", `${s.barHeight}px`);
  set("--icon", `${s.iconSize}px`);
  set("--radius-scale", String(s.roundness / 100));
  set("--bottom-gap", `${s.bottomGap}px`);
  set("--gap", `${s.sideGap}px`);
  set("--island-gap", `${s.islandGap}px`);
}

/** Current settings, kept up to date when they change in any window. */
export function useSettings() {
  const [s, setS] = useState<Settings>(DEFAULT_SETTINGS);
  useEffect(() => {
    invoke<Settings>("get_settings").then((v) => setS({ ...DEFAULT_SETTINGS, ...v }));
    const un = listen<Settings>("settings-changed", (e) => setS({ ...DEFAULT_SETTINGS, ...e.payload }));
    return () => {
      un.then((f) => f());
    };
  }, []);
  useEffect(() => applySettings(s), [s]);
  return [s, setS] as const;
}
