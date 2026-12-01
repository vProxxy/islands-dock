// Widgets (weather, CPU, RAM, storage, date, sticky note, downloads) and the
// keyboard-layout and volume controls. Each widget is a compact item on the dock
// plus a panel that opens above it.
import { useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, type AudioState, type DownloadItem, type KeyboardState, type SystemStats, type TrayItem } from "./api";
import { Icon } from "./icons";
import type { Settings } from "./settings";

export type WidgetId = "weather" | "cpu" | "ram" | "storage" | "date" | "note" | "downloads";

export function enabledWidgets(s: Settings): WidgetId[] {
  const all: [WidgetId, boolean][] = [
    ["weather", s.widgetWeather],
    ["cpu", s.widgetCpu],
    ["ram", s.widgetRam],
    ["storage", s.widgetStorage],
    ["date", s.widgetDate],
    ["note", s.widgetNote],
    ["downloads", s.widgetDownloads],
  ];
  return all.filter(([, on]) => on).map(([id]) => id);
}

function useInterval(fn: () => void, ms: number, enabled = true) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!enabled) return;
    ref.current();
    const id = setInterval(() => ref.current(), ms);
    return () => clearInterval(id);
  }, [ms, enabled]);
}

const GB = 1024 ** 3;
const fmtGB = (b: number) => `${(b / GB).toFixed(b / GB >= 100 ? 0 : 1)} GB`;

// ---------- weather (Open-Meteo, no account needed) ----------

export type Weather = {
  temp: number;
  code: number;
  isDay: boolean;
  high: number;
  low: number;
  hours: { time: string; temp: number; code: number }[];
};

export function weatherIcon(code: number, isDay = true) {
  if (code === 0 || code === 1) return isDay ? "sun" : "moon";
  if (code <= 3) return "cloud-sun";
  if (code === 45 || code === 48) return "fog";
  if (code >= 95) return "storm";
  if ((code >= 71 && code <= 77) || code === 85 || code === 86) return "snow";
  return "rain";
}

export function weatherWords(code: number) {
  if (code === 0) return "Clear";
  if (code === 1) return "Mostly clear";
  if (code === 2) return "Partly cloudy";
  if (code === 3) return "Cloudy";
  if (code === 45 || code === 48) return "Fog";
  if (code >= 51 && code <= 57) return "Drizzle";
  if (code >= 61 && code <= 67) return "Rain";
  if (code >= 71 && code <= 77) return "Snow";
  if (code >= 80 && code <= 82) return "Showers";
  if (code === 85 || code === 86) return "Snow showers";
  if (code >= 95) return "Thunderstorm";
  return "—";
}

export function useWeather(s: Settings) {
  const [w, setW] = useState<Weather | null>(null);
  const has = s.widgetWeather && (s.weatherLat !== 0 || s.weatherLon !== 0);
  useInterval(
    () => {
      const unit = s.tempUnit === "f" ? "fahrenheit" : "celsius";
      const url =
        `https://api.open-meteo.com/v1/forecast?latitude=${s.weatherLat}&longitude=${s.weatherLon}` +
        `&current=temperature_2m,weather_code,is_day&hourly=temperature_2m,weather_code` +
        `&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=2&temperature_unit=${unit}`;
      fetch(url)
        .then((r) => r.json())
        .then((d) => {
          const nowIso = d.current.time as string;
          const start = (d.hourly.time as string[]).findIndex((t) => t >= nowIso);
          const hours = (d.hourly.time as string[]).slice(start + 1, start + 7).map((t, i) => ({
            time: t,
            temp: d.hourly.temperature_2m[start + 1 + i],
            code: d.hourly.weather_code[start + 1 + i],
          }));
          setW({
            temp: d.current.temperature_2m,
            code: d.current.weather_code,
            isDay: d.current.is_day === 1,
            high: d.daily.temperature_2m_max[0],
            low: d.daily.temperature_2m_min[0],
            hours,
          });
        })
        .catch(() => {});
    },
    15 * 60 * 1000,
    has,
  );
  // Refetch straight away when the place or unit changes.
  useEffect(() => setW(null), [s.weatherLat, s.weatherLon, s.tempUnit]);
  return has ? w : null;
}

// ---------- CPU / RAM / storage ----------

export function useStats(enabled: boolean) {
  const [stats, setStats] = useState<SystemStats | null>(null);
  const [history, setHistory] = useState<number[]>([]);
  useInterval(
    () =>
      api.systemStats().then((s) => {
        setStats(s);
        setHistory((h) => [...h.slice(-59), s.cpu]);
      }),
    2000,
    enabled,
  );
  return { stats, history };
}

function Ring({ pct, label }: { pct: number; label: string }) {
  const p = Math.max(0, Math.min(100, pct));
  return (
    <span className="ring" style={{ ["--p" as string]: `${p}%` }} aria-hidden="true">
      <span className="ring-inner">{label}</span>
    </span>
  );
}

// ---------- the compact widget items on the dock ----------

export function WidgetItem({
  id,
  s,
  weather,
  stats,
  now,
  onOpen,
}: {
  id: WidgetId;
  s: Settings;
  weather: Weather | null;
  stats: SystemStats | null;
  now: Date;
  onOpen: (id: WidgetId, el: HTMLElement) => void;
}) {
  const open = (e: React.MouseEvent<HTMLButtonElement>) => onOpen(id, e.currentTarget);
  switch (id) {
    case "weather":
      return (
        <button className="widget" onClick={open} aria-label="Weather">
          {weather ? (
            <>
              <Icon name={weatherIcon(weather.code, weather.isDay)} />
              <span className="widget-big">{Math.round(weather.temp)}°</span>
            </>
          ) : (
            <>
              <Icon name="cloud-sun" />
              <span className="widget-small">{s.weatherPlace ? "…" : "Set city"}</span>
            </>
          )}
        </button>
      );
    case "cpu":
      return (
        <button className="widget" onClick={open} aria-label={`CPU ${Math.round(stats?.cpu ?? 0)}%`}>
          <Ring pct={stats?.cpu ?? 0} label={`${Math.round(stats?.cpu ?? 0)}`} />
          <span className="widget-small">CPU</span>
        </button>
      );
    case "ram": {
      const pct = stats ? (stats.ramUsed / stats.ramTotal) * 100 : 0;
      return (
        <button className="widget" onClick={open} aria-label={`RAM ${Math.round(pct)}%`}>
          <Ring pct={pct} label={`${Math.round(pct)}`} />
          <span className="widget-small">RAM</span>
        </button>
      );
    }
    case "storage": {
      const c = stats?.drives[0];
      const pct = c ? ((c.total - c.free) / c.total) * 100 : 0;
      return (
        <button className="widget" onClick={open} aria-label={`Storage ${Math.round(pct)}% used`}>
          <Ring pct={pct} label={`${Math.round(pct)}`} />
          <span className="widget-small">{c ? c.root.replace("\\", "") : "Disk"}</span>
        </button>
      );
    }
    case "date":
      return (
        <button className="widget date-widget" onClick={open} aria-label="Calendar">
          <span className="widget-small">{now.toLocaleDateString("en-AU", { weekday: "short" })}</span>
          <span className="widget-big">{now.getDate()}</span>
        </button>
      );
    case "note":
      return (
        <button className="widget" onClick={open} aria-label="Sticky note">
          <Icon name="note" />
        </button>
      );
    case "downloads":
      return (
        <button className="widget" onClick={open} aria-label="Downloads">
          <Icon name="download" />
        </button>
      );
  }
}

// ---------- widget panels ----------

export function WeatherPanel({ s, weather, openSettings }: { s: Settings; weather: Weather | null; openSettings: () => void }) {
  if (!weather) {
    return (
      <div className="widget-panel-body">
        <span className="strong">Weather</span>
        <span className="muted small">
          {s.weatherPlace ? `Loading weather for ${s.weatherPlace}…` : "Pick your city in settings to see the weather."}
        </span>
        {!s.weatherPlace && (
          <button className="pill-btn" onClick={openSettings}>
            Open settings
          </button>
        )}
      </div>
    );
  }
  return (
    <div className="widget-panel-body">
      <span className="muted small">{s.weatherPlace}</span>
      <div className="weather-now">
        <span className="weather-icon-big">
          <Icon name={weatherIcon(weather.code, weather.isDay)} />
        </span>
        <span className="weather-temp">{Math.round(weather.temp)}°</span>
        <span className="weather-desc">
          <span>{weatherWords(weather.code)}</span>
          <span className="muted small">
            H {Math.round(weather.high)}° · L {Math.round(weather.low)}°
          </span>
        </span>
      </div>
      <div className="weather-hours">
        {weather.hours.map((h) => (
          <div key={h.time} className="weather-hour">
            <span className="muted small">{new Date(h.time).toLocaleTimeString("en-AU", { hour: "numeric" })}</span>
            <Icon name={weatherIcon(h.code)} />
            <span>{Math.round(h.temp)}°</span>
          </div>
        ))}
      </div>
    </div>
  );
}

function Spark({ values }: { values: number[] }) {
  const pts = values.map((v, i) => `${(i / 59) * 100},${100 - v}`).join(" ");
  return (
    <svg className="spark" viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label="CPU over the last two minutes">
      <polyline points={pts} fill="none" stroke="var(--accent)" strokeWidth="3" vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

function Bar({ pct }: { pct: number }) {
  return (
    <div className="bar-track">
      <div className="bar-fill" style={{ width: `${Math.max(0, Math.min(100, pct))}%` }} />
    </div>
  );
}

export function SystemPanel({ stats, history }: { stats: SystemStats | null; history: number[] }) {
  if (!stats) return <div className="widget-panel-body muted">Reading…</div>;
  const ramPct = (stats.ramUsed / stats.ramTotal) * 100;
  return (
    <div className="widget-panel-body">
      <div className="stat-row">
        <span className="strong">CPU</span>
        <span>{Math.round(stats.cpu)}%</span>
      </div>
      <Spark values={history} />
      <div className="stat-row">
        <span className="strong">Memory</span>
        <span>
          {fmtGB(stats.ramUsed)} of {fmtGB(stats.ramTotal)}
        </span>
      </div>
      <Bar pct={ramPct} />
      {stats.drives.map((d) => (
        <div key={d.root} className="stat-block">
          <div className="stat-row">
            <span className="strong">{d.root.replace("\\", "")}</span>
            <span className="muted small">{fmtGB(d.free)} free of {fmtGB(d.total)}</span>
          </div>
          <Bar pct={((d.total - d.free) / d.total) * 100} />
        </div>
      ))}
    </div>
  );
}

export function CalendarPanel({ now }: { now: Date }) {
  const [offset, setOffset] = useState(0);
  const month = new Date(now.getFullYear(), now.getMonth() + offset, 1);
  const startDay = (month.getDay() + 6) % 7; // weeks start Monday
  const days = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
  const cells = [...Array(startDay).fill(null), ...Array.from({ length: days }, (_, i) => i + 1)];
  const isThisMonth = offset === 0;
  return (
    <div className="widget-panel-body">
      <div className="cal-head">
        <button className="round-icon" aria-label="Previous month" onClick={() => setOffset(offset - 1)}>
          <Icon name="up" />
        </button>
        <span className="strong">{month.toLocaleDateString("en-AU", { month: "long", year: "numeric" })}</span>
        <button className="round-icon" aria-label="Next month" onClick={() => setOffset(offset + 1)}>
          <Icon name="down" />
        </button>
      </div>
      <div className="cal-grid">
        {["M", "T", "W", "T", "F", "S", "S"].map((d, i) => (
          <span key={i} className="cal-dow">
            {d}
          </span>
        ))}
        {cells.map((d, i) => (
          <span key={i} className={"cal-day" + (isThisMonth && d === now.getDate() ? " today" : "")}>
            {d ?? ""}
          </span>
        ))}
      </div>
    </div>
  );
}

export function NotePanel() {
  const [text, setText] = useState<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const area = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    api.getNote().then((t) => {
      setText(t);
      setTimeout(() => area.current?.focus(), 50);
    });
  }, []);
  if (text === null) return <div className="widget-panel-body" />;
  return (
    <div className="widget-panel-body note-body">
      <label className="sr-only" htmlFor="sticky">
        Sticky note
      </label>
      <textarea
        id="sticky"
        ref={area}
        className="note-area"
        value={text}
        placeholder="Jot something down…"
        onChange={(e) => {
          const t = e.target.value;
          setText(t);
          window.clearTimeout(timer.current);
          timer.current = window.setTimeout(() => api.saveNote(t), 300);
        }}
      />
    </div>
  );
}

export function DownloadsPanel({
  icons,
  wantIcons,
  close,
}: {
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
  close: () => void;
}) {
  const [items, setItems] = useState<DownloadItem[] | null>(null);
  useEffect(() => {
    api.listDownloads(12).then((d) => {
      setItems(d);
      wantIcons(d.map((x) => x.path));
    });
  }, [wantIcons]);
  const open = (path: string) => {
    api.launch(path);
    close();
  };
  return (
    <div className="widget-panel-body">
      <div className="stat-row">
        <span className="strong">Downloads</span>
        <button
          className="pill-btn"
          onClick={() =>
            api.downloadsFolder().then((f) => {
              if (f) open(f);
            })
          }
        >
          Open folder
        </button>
      </div>
      {items && items.length === 0 && <span className="muted small">Nothing here yet.</span>}
      <div className="dl-grid">
        {(items ?? []).map((d) => (
          <button key={d.path} className="dl-item" onClick={() => open(d.path)} title={d.name}>
            {icons[d.path] ? <img src={icons[d.path]} alt="" /> : <span className="dl-blank" />}
            <span className="dl-name">{d.name}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

// ---------- tray icons ----------

export function useTray(enabled: boolean) {
  const [items, setItems] = useState<TrayItem[]>([]);
  useEffect(() => {
    if (!enabled) return;
    let t: number | undefined;
    const load = () => api.trayItems().then(setItems);
    load();
    // Icons change often (tooltips, status); batch updates.
    const un = listen("tray-changed", () => {
      window.clearTimeout(t);
      t = window.setTimeout(load, 150);
    });
    return () => {
      un.then((f) => f());
    };
  }, [enabled]);
  return items;
}

export function TrayPanel({ items, close }: { items: TrayItem[]; close: () => void }) {
  return (
    <div className="widget-panel-body">
      <div className="stat-row">
        <span className="strong">Background apps</span>
        <button
          className="pill-btn"
          onClick={() => {
            close();
            api.peekTray();
          }}
        >
          Windows tray
        </button>
      </div>
      {items.length === 0 && <span className="muted small">No tray icons yet. Apps add theirs within a few seconds of the dock starting.</span>}
      <div className="tray-grid">
        {items.map((it) => (
          <button
            key={it.id}
            className="tray-item"
            title={it.tip}
            aria-label={it.tip || "Tray icon"}
            onClick={() => {
              api.trayClick(it.id, "left");
            }}
            onDoubleClick={() => {
              api.trayClick(it.id, "double");
              close();
            }}
            onPointerDown={(e) => {
              if (e.button === 2) api.trayClick(it.id, "right");
            }}
            onContextMenu={(e) => e.preventDefault()}
          >
            <img src={it.icon} alt="" />
          </button>
        ))}
      </div>
      <span className="muted small">Click, double-click or right-click an icon, same as the Windows tray.</span>
    </div>
  );
}

// ---------- keyboard layout ----------

const LANG3: Record<string, string> = { en: "ENG", fr: "FRA", de: "DEU", es: "ESP", it: "ITA", ja: "JPN", zh: "CHN", ko: "KOR", pt: "POR" };

export function KeyboardButton() {
  const [kb, setKb] = useState<KeyboardState | null>(null);
  const refresh = () => api.keyboardState().then(setKb);
  useInterval(refresh, 1500);
  if (!kb || !kb.layouts.length) return null;
  const cur = kb.layouts.find((l) => l.id === kb.current) ?? kb.layouts[0];
  const [lang, region = ""] = cur.tag.split("-");
  const cycle = () => {
    const i = kb.layouts.findIndex((l) => l.id === cur.id);
    const next = kb.layouts[(i + 1) % kb.layouts.length];
    api.setKeyboardLayout(next.id).then(() => setTimeout(refresh, 250));
  };
  return (
    <button
      className="sys-lang"
      onClick={cycle}
      aria-label={`Keyboard layout ${cur.tag}${kb.layouts.length > 1 ? ", click to switch" : ""}`}
      title={kb.layouts.length > 1 ? `Switch to ${kb.layouts.map((l) => l.tag).join(" / ")}` : cur.tag}
    >
      <span>{LANG3[lang] ?? lang.toUpperCase()}</span>
      {kb.layouts.length > 1 && <span className="sys-lang-region">{region}</span>}
    </button>
  );
}

// ---------- volume ----------

export function useAudio(polling: boolean) {
  const [audio, setAudio] = useState<AudioState | null>(null);
  const refresh = () => api.audioState().then(setAudio);
  useInterval(refresh, polling ? 1000 : 4000);
  return { audio, refresh, setAudio };
}

export function SoundPanel({
  audio,
  refresh,
  setAudio,
  icons,
  wantIcons,
}: {
  audio: AudioState | null;
  refresh: () => void;
  setAudio: (a: AudioState) => void;
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
}) {
  const [names, setNames] = useState<Record<string, string>>({});
  const apps = useMemo(() => audio?.apps ?? [], [audio]);
  useEffect(() => {
    wantIcons(apps.map((a) => a.exe));
    apps.forEach((a) => {
      if (!names[a.exe]) api.appName(a.exe).then((n) => setNames((o) => ({ ...o, [a.exe]: n })));
    });
  }, [apps, names, wantIcons]);
  if (!audio) return <div className="widget-panel-body muted">No sound device found.</div>;

  const setMaster = (v: number) => {
    setAudio({ ...audio, volume: v });
    api.setVolume(v);
  };
  return (
    <div className="widget-panel-body">
      <div className="stat-row">
        <span className="strong">Sound</span>
        <span className="muted small">{Math.round(audio.volume * 100)}</span>
      </div>
      <div className="vol-row master">
        <button
          className="round-icon"
          aria-label={audio.muted ? "Unmute" : "Mute"}
          onClick={() => api.setVolume(undefined, !audio.muted).then(refresh)}
        >
          <Icon name={audio.muted ? "volume-x" : "volume"} />
        </button>
        <input
          type="range"
          min={0}
          max={100}
          value={Math.round(audio.volume * 100)}
          aria-label="Volume"
          onChange={(e) => setMaster(Number(e.target.value) / 100)}
        />
      </div>
      {apps.length > 0 && <span className="muted small">Apps</span>}
      {apps.map((a) => (
        <div key={a.exe} className="vol-row">
          <button
            className={"vol-app" + (a.muted ? " muted" : "")}
            aria-label={`${a.muted ? "Unmute" : "Mute"} ${names[a.exe] ?? a.exe}`}
            title={names[a.exe]}
            onClick={() => api.setAppVolume(a.exe, undefined, !a.muted).then(refresh)}
          >
            {icons[a.exe] ? <img src={icons[a.exe]} alt="" /> : <Icon name="volume" />}
          </button>
          <span className="vol-name">{names[a.exe] ?? ""}</span>
          <input
            type="range"
            min={0}
            max={100}
            value={Math.round(a.volume * 100)}
            aria-label={`${names[a.exe] ?? "App"} volume`}
            onChange={(e) => {
              const v = Number(e.target.value) / 100;
              setAudio({ ...audio, apps: apps.map((x) => (x.exe === a.exe ? { ...x, volume: v } : x)) });
              api.setAppVolume(a.exe, v);
            }}
          />
        </div>
      ))}
    </div>
  );
}
