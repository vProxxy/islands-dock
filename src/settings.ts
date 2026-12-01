// Dock settings: shape (mirrors src-tauri/src/settings.rs), defaults, and how they reach the CSS.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type ThemeId = "dark" | "light" | "glass" | "glass-light" | "midnight" | "forest" | "plum" | "graphite";

/** Theme picker data: name, plus the colours its preview card is drawn with. */
export const THEMES: { id: ThemeId; name: string; bg: string; island: string; pill: string; glass?: boolean }[] = [
  { id: "dark", name: "Islands", bg: "#0e1422", island: "#1c2538", pill: "#f4f1ea" },
  { id: "light", name: "Cream", bg: "#ece6da", island: "#fbf8f2", pill: "#1a1f2b" },
  { id: "glass", name: "Glass", bg: "#3d5a80", island: "rgba(22,28,44,0.42)", pill: "rgba(255,255,255,0.82)", glass: true },
  { id: "glass-light", name: "Light glass", bg: "#8fb3d9", island: "rgba(255,255,255,0.5)", pill: "rgba(18,24,38,0.85)", glass: true },
  { id: "midnight", name: "Midnight", bg: "#000000", island: "#101010", pill: "#f4f1ea" },
  { id: "forest", name: "Forest", bg: "#0b1510", island: "#16261d", pill: "#f1ead8" },
  { id: "plum", name: "Plum", bg: "#140c1b", island: "#24172f", pill: "#f6e9ef" },
  { id: "graphite", name: "Graphite", bg: "#dfe2e6", island: "#f4f5f7", pill: "#16191f" },
];

export type Settings = {
  launchAtStartup: boolean;
  replaceTaskbar: boolean;
  hideInFullscreen: boolean;
  autoHide: boolean;
  revealDelay: number;
  trayIcons: boolean;
  showLabels: boolean;
  showBadges: boolean;
  windowPreviews: boolean;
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
};

export const DEFAULT_SETTINGS: Settings = {
  launchAtStartup: true,
  replaceTaskbar: true,
  hideInFullscreen: true,
  autoHide: false,
  revealDelay: 150,
  trayIcons: true,
  showLabels: true,
  showBadges: true,
  windowPreviews: true,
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
