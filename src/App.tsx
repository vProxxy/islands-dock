import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { useSettings, type Settings } from "./settings";
import {
  api,
  windowsForPin,
  SYSTEM_LINKS,
  type HitRect,
  type NowPlaying,
  type Pin,
  type StartApp,
  type WinInfo,
} from "./api";
import { Icon } from "./icons";
import {
  CalendarPanel,
  DownloadsPanel,
  enabledWidgets,
  KeyboardButton,
  NotePanel,
  SoundPanel,
  SystemPanel,
  TrayPanel,
  useAudio,
  useTray,
  useWifi,
  WifiPanel,
  wifiIcon,
  useStats,
  useWeather,
  WeatherPanel,
  WidgetItem,
  type WidgetId,
} from "./extras";

/** Which panel is open above the dock. Widgets use "widget:<id>". */
type Panel = null | "launcher" | "music" | "menu" | "appmenu" | "previews" | "sound" | "tray" | "wifi" | `widget:${WidgetId}`;

// ---------- small hooks ----------

function useInterval(fn: () => void, ms: number) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    ref.current();
    const id = setInterval(() => ref.current(), ms);
    return () => clearInterval(id);
  }, [ms]);
}

function useClock() {
  const [now, setNow] = useState(new Date());
  useInterval(() => setNow(new Date()), 1000);
  return now;
}

/** Icons are fetched once per target and kept for the session. */
function useIconCache() {
  const [icons, setIcons] = useState<Record<string, string>>({});
  const requested = useRef(new Set<string>());
  const want = useCallback((targets: (string | undefined)[]) => {
    const fresh = targets.filter((t): t is string => !!t && !requested.current.has(t));
    if (!fresh.length) return;
    fresh.forEach((t) => requested.current.add(t));
    api.getIcons(fresh).then((got) => setIcons((old) => ({ ...old, ...got })));
  }, []);
  return { icons, want };
}

/** Keeps the latest value of something in a ref, for use inside timers and event handlers. */
function useLatest<T>(value: T) {
  const ref = useRef(value);
  ref.current = value;
  return ref;
}

// ---------- pieces ----------

/** An app's icon, or its first letter in a circle. Without `size` it follows the dock's icon-size setting. */
export function AppIcon({ name, src, size }: { name: string; src?: string; size?: number }) {
  const style = size ? { width: size, height: size } : undefined;
  return src ? (
    <img className="app-img" src={src} alt="" style={style} draggable={false} />
  ) : (
    <span className="app-letter" style={style}>
      {name.slice(0, 1).toUpperCase()}
    </span>
  );
}

type DockEntry = {
  key: string;
  name: string;
  icon?: string;
  windows: WinInfo[];
  launchTarget?: string;
  pinIndex?: number; // set for pinned apps
  exe?: string; // set for running, unpinned apps
};

type DockButtonProps = {
  e: DockEntry;
  showLabel: boolean;
  attention: boolean;
  dragging: boolean;
  consumeDragClick: () => boolean;
  onHover: (e: DockEntry, el: HTMLElement) => void;
  onLeave: () => void;
  onMenu: (e: DockEntry, el: HTMLElement) => void;
  dragHandlers?: {
    onPointerDown: (ev: React.PointerEvent) => void;
    onPointerMove: (ev: React.PointerEvent) => void;
    onPointerUp: (ev: React.PointerEvent) => void;
  };
};

function DockButton({ e, showLabel, attention, dragging, consumeDragClick, onHover, onLeave, onMenu, dragHandlers }: DockButtonProps) {
  const running = e.windows.length > 0;
  const fg = e.windows.find((w) => w.foreground);

  const onClick = () => {
    if (consumeDragClick()) return;
    if (!running) {
      if (e.launchTarget) api.launch(e.launchTarget);
      return;
    }
    if (fg) {
      // Active app: cycle to its next window, or minimise if it only has one.
      const i = e.windows.indexOf(fg);
      if (e.windows.length > 1) api.focusWindow(e.windows[(i + 1) % e.windows.length].hwnd);
      else api.minimizeWindow(fg.hwnd);
    } else {
      api.focusWindow(e.windows[0].hwnd);
    }
  };
  // Middle-click always starts a new copy, like the Windows taskbar.
  const onAuxClick = (ev: React.MouseEvent) => {
    if (ev.button === 1 && e.launchTarget) api.launch(e.launchTarget);
  };

  return (
    <button
      className={"dock-app" + (attention ? " attention" : "") + (dragging ? " dragging" : "")}
      title={showLabel ? undefined : e.name}
      aria-label={e.name + (running ? `, ${e.windows.length} window${e.windows.length > 1 ? "s" : ""}` : "")}
      data-pin-index={e.pinIndex}
      onClick={onClick}
      onAuxClick={onAuxClick}
      onMouseEnter={(ev) => onHover(e, ev.currentTarget)}
      onMouseLeave={onLeave}
      onPointerDown={(ev) => {
        if (ev.button === 2) onMenu(e, ev.currentTarget);
        else dragHandlers?.onPointerDown(ev);
      }}
      onPointerMove={dragHandlers?.onPointerMove}
      onPointerUp={dragHandlers?.onPointerUp}
      onContextMenu={(ev) => ev.preventDefault()}
    >
      {showLabel && <span className="app-label">{e.name}</span>}
      <AppIcon name={e.name} src={e.icon} />
      <span className={"run-dot" + (fg ? " active" : running ? " running" : "")} />
    </button>
  );
}

function Vinyl({ art, size, spinning }: { art: string | null; size: number; spinning: boolean }) {
  return (
    <div className={"vinyl" + (spinning ? " spin" : "")} style={{ width: size, height: size }} aria-hidden="true">
      <span className="vinyl-label" style={{ width: size * 0.38, height: size * 0.38 }}>
        {art && <img src={art} alt="" />}
        <span className="vinyl-hole" />
      </span>
    </div>
  );
}

function fmtTime(s: number) {
  if (!isFinite(s) || s <= 0) return "0:00";
  const m = Math.floor(s / 60);
  return `${m}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
}

function MusicPanel({ np, art, spin, style }: { np: NowPlaying; art: string | null; spin: boolean; style?: React.CSSProperties }) {
  const pct = np.duration > 0 ? Math.min(100, (np.position / np.duration) * 100) : 0;
  return (
    <div className="panel anchored music-panel island" role="dialog" aria-label="Now playing" style={style}>
      <div className="music-top">
        <Vinyl art={art} size={132} spinning={np.playing && spin} />
        <div className="music-text">
          <span className="muted small">Now playing</span>
          <span className="music-title">{np.title}</span>
          <span className="music-artist">{[np.artist, np.album].filter(Boolean).join(" — ")}</span>
        </div>
      </div>
      {np.duration > 0 && (
        <div className="progress-wrap">
          <div className="progress">
            <div className="progress-fill" style={{ width: `${pct}%` }} />
          </div>
          <div className="progress-times">
            <span>{fmtTime(np.position)}</span>
            <span>{fmtTime(np.duration)}</span>
          </div>
        </div>
      )}
      <div className="music-controls">
        <button className="round mid" aria-label="Previous" onClick={() => api.mediaControl("previous")}>
          <Icon name="prev" />
        </button>
        <button className="round big cream" aria-label={np.playing ? "Pause" : "Play"} onClick={() => api.mediaControl("toggle")}>
          <Icon name={np.playing ? "pause" : "play"} />
        </button>
        <button className="round mid" aria-label="Next" onClick={() => api.mediaControl("next")}>
          <Icon name="next" />
        </button>
      </div>
    </div>
  );
}

function LauncherPanel({
  icons,
  wantIcons,
  close,
}: {
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
  close: () => void;
}) {
  const [apps, setApps] = useState<StartApp[]>([]);
  const [q, setQ] = useState("");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api.listStartApps().then(setApps);
    input.current?.focus();
  }, []);

  const shown = useMemo(() => {
    const t = q.trim().toLowerCase();
    if (!t) return apps;
    // Names that start with the query come first.
    return apps
      .filter((a) => a.name.toLowerCase().includes(t))
      .sort((a, b) => Number(!a.name.toLowerCase().startsWith(t)) - Number(!b.name.toLowerCase().startsWith(t)));
  }, [apps, q]);

  useEffect(() => wantIcons(shown.slice(0, 48).map((a) => a.target)), [shown, wantIcons]);

  const open = (a: StartApp) => {
    api.launch(a.target);
    close();
  };

  return (
    <div className="panel launcher-panel island" role="dialog" aria-label="Launcher">
      <label className="search">
        <Icon name="search" />
        <span className="sr-only">Search apps</span>
        <input
          ref={input}
          value={q}
          placeholder="Search apps"
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && shown[0]) open(shown[0]);
          }}
        />
      </label>
      <div className="launcher-head">
        <span className="strong">{q ? "Results" : "All apps"}</span>
        <span className="muted small">{shown.length} apps</span>
        <button
          className="launcher-settings"
          onClick={() => {
            close();
            api.openSettings();
          }}
        >
          <Icon name="gear" /> Dock settings
        </button>
      </div>
      <div
        className="launcher-grid"
        onScroll={(e) => {
          // Fetch icons for whatever has scrolled into view.
          const el = e.currentTarget;
          const row = Math.floor(el.scrollTop / 96);
          wantIcons(shown.slice(row * 6, row * 6 + 48).map((a) => a.target));
        }}
      >
        {shown.map((a) => (
          <button key={a.target} className="launcher-app" onClick={() => open(a)} title={a.name}>
            <AppIcon name={a.name} src={icons[a.target]} size={52} />
            <span className="launcher-name">{a.name}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

/** Live window thumbnails for one app. Windows draws the thumbnails into the boxes we lay out. */
function PreviewPanel({
  entry,
  style,
  onEnter,
  onLeave,
  close,
}: {
  entry: DockEntry;
  style: React.CSSProperties;
  onEnter: () => void;
  onLeave: () => void;
  close: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const ids = entry.windows.map((w) => w.hwnd).join(",");
  const measure = useCallback(() => {
    const boxes = ref.current?.querySelectorAll<HTMLElement>("[data-thumb]") ?? [];
    api.showThumbnails(
      [...boxes].map((el) => {
        const r = el.getBoundingClientRect();
        return { hwnd: Number(el.dataset.thumb), x: r.left, y: r.top, w: r.width, h: r.height };
      }),
    );
  }, [ids]); // eslint-disable-line react-hooks/exhaustive-deps
  useLayoutEffect(measure, [measure, style.left]);
  useEffect(() => {
    window.addEventListener("resize", measure);
    return () => window.removeEventListener("resize", measure);
  }, [measure]);
  useEffect(() => () => void api.hideThumbnails(), []);

  return (
    <div
      ref={ref}
      className="panel anchored preview-panel island"
      role="dialog"
      aria-label={`${entry.name} windows`}
      style={style}
      onMouseEnter={onEnter}
      onMouseLeave={onLeave}
    >
      {entry.windows.map((w) => (
        <div key={w.hwnd} className={"preview-card" + (w.foreground ? " active" : "")}>
          <div className="preview-head">
            <span className="preview-title">{w.title}</span>
            <button
              className="preview-close"
              aria-label={`Close ${w.title}`}
              onClick={() => {
                api.closeWindow(w.hwnd);
                if (entry.windows.length === 1) close();
              }}
            >
              <Icon name="close" />
            </button>
          </div>
          <button
            className="preview-thumb"
            data-thumb={w.hwnd}
            aria-label={`Switch to ${w.title}`}
            onClick={() => {
              api.focusWindow(w.hwnd);
              close();
            }}
          />
        </div>
      ))}
    </div>
  );
}

/**
 * macOS-style magnification: each app icon grows based on how close the mouse is to it.
 * Sets a CSS variable (--s) on each button straight from mouse events, without re-rendering React.
 */
function useMagnify(magnify: number, iconSize: number) {
  const ref = useRef<HTMLDivElement>(null);
  const mouseX = useRef<number | null>(null);
  const [active, setActive] = useState(false);

  const apply = useCallback(() => {
    const els = ref.current?.querySelectorAll<HTMLElement>(".dock-app");
    if (!els) return;
    const range = iconSize * 2.6; // how far the swell reaches either side
    els.forEach((el) => {
      let s = 1;
      if (mouseX.current !== null && magnify > 1) {
        const r = el.getBoundingClientRect();
        const t = Math.max(0, 1 - Math.abs(mouseX.current - (r.left + r.width / 2)) / range);
        s = 1 + (magnify - 1) * (0.5 - 0.5 * Math.cos(Math.PI * t)); // smooth bell curve
      }
      el.style.setProperty("--s", s.toFixed(3));
    });
  }, [magnify, iconSize]);

  return {
    ref,
    active,
    onMouseMove: (e: React.MouseEvent) => {
      if (magnify <= 1) return;
      mouseX.current = e.clientX;
      if (!active) setActive(true);
      apply();
    },
    onMouseLeave: () => {
      mouseX.current = null;
      setActive(false);
      apply();
    },
  };
}

function useClockText(now: Date, s: Settings) {
  const time = now.toLocaleTimeString("en-AU", {
    hour: "numeric",
    minute: "2-digit",
    second: s.clockSeconds ? "2-digit" : undefined,
    hourCycle: s.clock24h ? "h23" : "h12",
  });
  const date = now.toLocaleDateString("en-AU", { weekday: "short", day: "numeric", month: "short" }).replace(",", "");
  return {
    time: time.replace(/\s?(am|pm)/i, ""),
    ampm: s.clock24h ? "" : now.getHours() < 12 ? "am" : "pm",
    date: s.clockShowDate ? date : "",
  };
}

/** Panel widths, so a panel opened from an icon can sit centred above it without running off-screen. */
const PANEL_W: Partial<Record<string, number>> = {
  appmenu: 280,
  sound: 400,
  wifi: 380,
  music: 460,
  "widget:downloads": 440,
  "widget:weather": 380,
};
const panelWidth = (p: string) => PANEL_W[p] ?? 340;

// ---------- the dock ----------

export default function App() {
  const [settings] = useSettings();
  const [pins, setPins] = useState<Pin[]>([]);
  const [wins, setWins] = useState<WinInfo[]>([]);
  const [np, setNp] = useState<NowPlaying | null>(null);
  const [art, setArt] = useState<string | null>(null);
  const [panel, setPanel] = useState<Panel>(null);
  const [anchorX, setAnchorX] = useState<number | null>(null);
  const [menuKey, setMenuKey] = useState<string | null>(null); // app the right-click menu / previews are for
  const [names, setNames] = useState<Record<string, string>>({}); // friendly names of unpinned apps
  const [attention, setAttention] = useState<Set<number>>(new Set());
  const [hidden, setHidden] = useState(false);
  const [dragKey, setDragKey] = useState<string | null>(null);
  const { icons, want } = useIconCache();
  const now = useClock();
  const mag = useMagnify(settings.magnify, settings.iconSize);
  const panelRef = useLatest(panel);
  const pinsRef = useLatest(pins);

  const widgets = enabledWidgets(settings);
  const weather = useWeather(settings);
  const { stats, history } = useStats(settings.widgetCpu || settings.widgetRam || settings.widgetStorage);
  const { audio, refresh: refreshAudio, setAudio } = useAudio(panel === "sound");
  const trayItems = useTray(settings.trayIcons);
  const { wifi, refresh: refreshWifi } = useWifi(panel === "wifi");

  // Load pinned apps, and reload whenever the settings window changes them.
  useEffect(() => {
    const load = () =>
      api.getPins().then((p) => {
        setPins(p);
        want(p.map((x) => x.target));
      });
    load();
    const un = listen("pins-changed", load);
    return () => {
      un.then((f) => f());
    };
  }, [want]);

  // Open windows: every second, and straight away when Windows says one opened or closed.
  const refreshWindows = useCallback(() => api.listWindows().then(setWins), []);
  useInterval(refreshWindows, 1000);
  useEffect(() => {
    let t: number | undefined;
    const subs = [
      listen("windows-changed", () => {
        window.clearTimeout(t);
        t = window.setTimeout(refreshWindows, 120);
      }),
      // Apps flashing for attention (new messages, finished downloads) get a badge until you look.
      listen<number>("window-flash", (e) => setAttention((s) => new Set(s).add(e.payload))),
      listen<number>("window-activated", (e) =>
        setAttention((s) => {
          if (!s.has(e.payload)) return s;
          const n = new Set(s);
          n.delete(e.payload);
          return n;
        }),
      ),
      listen<boolean>("dock-hidden", (e) => setHidden(e.payload)),
    ];
    return () => {
      subs.forEach((p) => p.then((f) => f()));
    };
  }, [refreshWindows]);

  const trackKey = useRef("");
  useInterval(() => {
    api.nowPlaying().then((n) => {
      setNp(n);
      const key = n ? `${n.title}|${n.artist}` : "";
      if (key !== trackKey.current) {
        trackKey.current = key;
        setArt(null);
        if (n) setTimeout(() => api.nowPlayingArt().then(setArt), 400);
      }
    });
  }, 1000);

  /** Opens a panel (or closes with null). `from` is the element it should sit above. */
  const openPanel = useCallback((p: Panel, from?: HTMLElement | null, focus = true) => {
    setPanel(p);
    if (from) {
      const r = from.getBoundingClientRect();
      setAnchorX(r.left + r.width / 2);
    } else if (p === null) {
      setAnchorX(null);
    }
    api.setPanelOpen(p !== null, focus);
  }, []);

  // Close panels on Escape or when you click into another app.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && openPanel(null);
    window.addEventListener("keydown", onKey);
    const un = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (!focused && panelRef.current !== "previews") openPanel(null);
    });
    return () => {
      window.removeEventListener("keydown", onKey);
      un.then((f) => f());
    };
  }, [openPanel, panelRef]);

  // Pinned apps first, then anything else that's open, grouped by program.
  const entries = useMemo(() => {
    const claimed = new Set<number>();
    const pinned: DockEntry[] = pins.map((p, i) => {
      const ws = windowsForPin(p, wins);
      ws.forEach((w) => claimed.add(w.hwnd));
      return { key: "pin:" + p.name, name: p.name, icon: p.target && icons[p.target], windows: ws, launchTarget: p.target, pinIndex: i };
    });
    const groups = new Map<string, WinInfo[]>();
    for (const w of settings.showRunningApps ? wins : []) {
      if (claimed.has(w.hwnd) || !w.exe) continue;
      const k = w.exe.toLowerCase();
      groups.set(k, [...(groups.get(k) ?? []), w]);
    }
    const others: DockEntry[] = [...groups.values()].map((ws) => ({
      key: "run:" + ws[0].exe.toLowerCase(),
      name: names[ws[0].exe] ?? ws[0].title,
      icon: icons[ws[0].exe],
      windows: ws,
      launchTarget: ws[0].exe,
      exe: ws[0].exe,
    }));
    return { pinned, others };
  }, [pins, wins, icons, names, settings.showRunningApps]);
  const allEntries = useMemo(() => [...entries.pinned, ...entries.others], [entries]);
  const menuEntry = allEntries.find((e) => e.key === menuKey) ?? null;

  useEffect(() => {
    want(entries.others.map((e) => e.exe));
    entries.others.forEach((e) => {
      if (e.exe && !(e.exe in names)) {
        setNames((n) => ({ ...n, [e.exe!]: n[e.exe!] ?? e.name }));
        api.appName(e.exe).then((name) => setNames((n) => ({ ...n, [e.exe!]: name })));
      }
    });
  }, [entries.others, names, want]);

  // ----- pinning -----
  const savePins = useCallback((next: Pin[]) => {
    setPins(next);
    api.savePins(next);
  }, []);
  const unpin = (e: DockEntry) => savePins(pins.filter((_, i) => i !== e.pinIndex));
  const pinRunning = (e: DockEntry) => {
    if (!e.exe) return;
    savePins([...pins, { name: e.name, exe: e.exe, matchExe: [], target: e.exe }]);
  };

  // ----- drag pinned apps to reorder -----
  const drag = useRef<{ index: number; startX: number; active: boolean } | null>(null);
  const justDragged = useRef(false);
  const consumeDragClick = useCallback(() => {
    const was = justDragged.current;
    justDragged.current = false;
    return was;
  }, []);
  const dragHandlersFor = (index: number) => ({
    onPointerDown: (ev: React.PointerEvent) => {
      if (ev.button !== 0) return;
      drag.current = { index, startX: ev.clientX, active: false };
      ev.currentTarget.setPointerCapture(ev.pointerId);
    },
    onPointerMove: (ev: React.PointerEvent) => {
      const d = drag.current;
      if (!d) return;
      if (!d.active) {
        if (Math.abs(ev.clientX - d.startX) < 8) return;
        d.active = true;
        setDragKey("pin:" + pinsRef.current[d.index].name);
        if (panelRef.current === "previews") openPanel(null);
      }
      // Whichever pinned icon the pointer is over is where this one goes.
      let target = d.index;
      document.querySelectorAll<HTMLElement>("[data-pin-index]").forEach((el) => {
        const r = el.getBoundingClientRect();
        if (ev.clientX >= r.left && ev.clientX <= r.right) target = Number(el.dataset.pinIndex);
      });
      if (target !== d.index) {
        const next = [...pinsRef.current];
        const [moved] = next.splice(d.index, 1);
        next.splice(target, 0, moved);
        setPins(next);
        d.index = target;
      }
    },
    onPointerUp: () => {
      const d = drag.current;
      drag.current = null;
      if (d?.active) {
        justDragged.current = true;
        setDragKey(null);
        api.savePins(pinsRef.current);
      }
    },
  });

  // ----- hover previews -----
  const hoverTimer = useRef<number | undefined>(undefined);
  const leaveTimer = useRef<number | undefined>(undefined);
  const onAppHover = (e: DockEntry, el: HTMLElement) => {
    window.clearTimeout(leaveTimer.current);
    window.clearTimeout(hoverTimer.current);
    const p = panelRef.current;
    if (!settings.windowPreviews || !e.windows.length || drag.current?.active) return;
    if (p && p !== "previews") return;
    hoverTimer.current = window.setTimeout(
      () => {
        setMenuKey(e.key);
        openPanel("previews", el, false);
      },
      p === "previews" ? 60 : 450,
    );
  };
  const onAppLeave = () => {
    window.clearTimeout(hoverTimer.current);
    if (panelRef.current === "previews") {
      leaveTimer.current = window.setTimeout(() => openPanel(null), 300);
    }
  };

  const onAppMenu = (e: DockEntry, el: HTMLElement) => {
    window.clearTimeout(hoverTimer.current);
    setMenuKey(e.key);
    openPanel(panel === "appmenu" && menuKey === e.key ? null : "appmenu", el);
  };

  // Tell Rust where the islands are so clicks anywhere else go through to the desktop.
  const lastRects = useRef("");
  const sendRects = useCallback(() => {
    // Magnified icons (and their name labels) rise above the apps island, so that space
    // has to catch the mouse too, or moving onto a big icon would "fall through" the dock.
    const rise = settings.iconSize * (settings.magnify - 1) + (settings.showLabels ? 34 : 0);
    const rects: HitRect[] = [...document.querySelectorAll(".island")].map((el) => {
      const r = el.getBoundingClientRect();
      const up = el.classList.contains("apps") ? rise : 0;
      return { x: r.left, y: r.top - up, w: r.width, h: r.height + up };
    });
    const s = JSON.stringify(rects);
    if (s !== lastRects.current) {
      lastRects.current = s;
      api.setHitRects(rects);
    }
  }, [settings.iconSize, settings.magnify, settings.showLabels]);
  useLayoutEffect(sendRects);
  useEffect(() => {
    window.addEventListener("resize", sendRects);
    return () => window.removeEventListener("resize", sendRects);
  }, [sendRects]);

  const { time, ampm, date } = useClockText(now, settings);
  const spin = settings.spinVinyl;
  const centered = settings.appsPosition === "center";
  const closeOnEmpty = (e: React.MouseEvent) => {
    if (e.target === e.currentTarget) openPanel(null);
  };
  const closePanel = useCallback(() => openPanel(null), [openPanel]);

  /** Places an anchored panel centred over the thing that opened it, kept on screen. */
  const anchoredStyle = (p: string, width = panelWidth(p)): React.CSSProperties => {
    const x = anchorX ?? window.innerWidth / 2;
    const half = width / 2;
    return { left: Math.min(Math.max(x, half + 16), window.innerWidth - half - 16), width };
  };

  const dockButton = (e: DockEntry) => (
    <DockButton
      key={e.key}
      e={e}
      showLabel={settings.showLabels && dragKey === null}
      attention={settings.showBadges && e.windows.some((w) => attention.has(w.hwnd) && !w.foreground)}
      dragging={dragKey === e.key}
      consumeDragClick={consumeDragClick}
      onHover={onAppHover}
      onLeave={onAppLeave}
      onMenu={onAppMenu}
      dragHandlers={e.pinIndex !== undefined ? dragHandlersFor(e.pinIndex) : undefined}
    />
  );

  const launcherAndApps = (
    <>
      <button
        className={"launcher-btn island" + (panel === "launcher" ? " open" : "")}
        aria-label={panel === "launcher" ? "Close launcher" : "Open launcher"}
        onClick={(e) => openPanel(panel === "launcher" ? null : "launcher", e.currentTarget)}
        // React to the right button going down; the contextmenu event isn't reliable in this window.
        onPointerDown={(e) => {
          if (e.button === 2) openPanel(panel === "menu" ? null : "menu", e.currentTarget);
        }}
        onContextMenu={(e) => e.preventDefault()}
      >
        <Icon name={panel === "launcher" ? "close" : "plus"} />
      </button>
      <div
        ref={mag.ref}
        className={"apps island" + (mag.active ? " magnifying" : "")}
        onMouseMove={mag.onMouseMove}
        onMouseLeave={mag.onMouseLeave}
      >
        {entries.pinned.map(dockButton)}
        {entries.others.length > 0 && <span className="apps-divider" aria-hidden="true" />}
        {entries.others.map(dockButton)}
      </div>
    </>
  );

  const nowPlaying = np && settings.showNowPlaying && (
    <div className="now-playing island">
      <button
        className="np-open"
        onClick={(e) => openPanel(panel === "music" ? null : "music", e.currentTarget)}
        aria-label="Show now playing"
      >
        <Vinyl art={art} size={settings.barHeight - 18} spinning={np.playing && spin} />
        <span className="np-text">
          <span className="np-title">{np.title}</span>
          <span className="np-artist">{np.artist}</span>
        </span>
      </button>
      <button className="round small-btn cream" aria-label={np.playing ? "Pause" : "Play"} onClick={() => api.mediaControl("toggle")}>
        <Icon name={np.playing ? "pause" : "play"} />
      </button>
    </div>
  );

  const widgetIsland = widgets.length > 0 && (
    <div className="widgets island">
      {widgets.map((id) => (
        <WidgetItem
          key={id}
          id={id}
          s={settings}
          weather={weather}
          stats={stats}
          now={now}
          onOpen={(wid, el) => openPanel(panel === `widget:${wid}` ? null : `widget:${wid}`, el)}
        />
      ))}
    </div>
  );

  const systemAndClock = (
    <>
      {widgetIsland}
      {settings.showSystem && (
        <div className="system island">
          <button
            className={"sys-btn" + (panel === "tray" ? " on" : "")}
            aria-label="Background apps (system tray)"
            onClick={(e) => (settings.trayIcons ? openPanel(panel === "tray" ? null : "tray", e.currentTarget) : api.peekTray())}
          >
            <Icon name="chevron" />
          </button>
          <button
            className={"sys-btn" + (panel === "wifi" ? " on" : "")}
            aria-label={wifi?.connected ? `Wi-Fi: ${wifi.connected}, ${wifi.signal}% signal` : "Wi-Fi"}
            onClick={(e) => openPanel(panel === "wifi" ? null : "wifi", e.currentTarget)}
          >
            <Icon name={wifiIcon(wifi)} />
          </button>
          <button
            className={"sys-btn" + (panel === "sound" ? " on" : "")}
            aria-label={`Volume ${audio ? Math.round(audio.volume * 100) : ""}${audio?.muted ? ", muted" : ""}. Scroll to change.`}
            onClick={(e) => openPanel(panel === "sound" ? null : "sound", e.currentTarget)}
            onWheel={(e) => {
              if (!audio) return;
              const v = Math.max(0, Math.min(1, audio.volume + (e.deltaY < 0 ? 0.02 : -0.02)));
              setAudio({ ...audio, volume: v });
              api.setVolume(v);
            }}
          >
            <Icon name={audio?.muted || audio?.volume === 0 ? "volume-x" : "volume"} />
          </button>
          {settings.showLanguage && <KeyboardButton />}
          <button className="sys-btn notif" aria-label="Notifications" onClick={() => api.launch(SYSTEM_LINKS.notifications)}>
            <Icon name="bell" />
          </button>
        </div>
      )}
      {settings.showClock && (
        <button
          className="clock island"
          onClick={(e) =>
            settings.widgetDate ? api.launch(SYSTEM_LINKS.notifications) : openPanel(panel === "widget:date" ? null : "widget:date", e.currentTarget)
          }
          aria-label={`${time} ${ampm} ${date}`}
        >
          <span className="clock-time">{time}</span>
          {(ampm || date) && (
            <span className="clock-side">
              {ampm && <span className="clock-ampm">{ampm}</span>}
              {date && <span className="clock-date">{date}</span>}
            </span>
          )}
        </button>
      )}
    </>
  );

  // ----- panels -----
  let panelEl: React.ReactNode = null;
  if (panel === "launcher") {
    panelEl = <LauncherPanel icons={icons} wantIcons={want} close={closePanel} />;
  } else if (panel === "music" && np) {
    panelEl = <MusicPanel np={np} art={art} spin={spin} style={anchoredStyle("music")} />;
  } else if (panel === "menu") {
    panelEl = (
      <div className="panel menu-panel island" role="menu" aria-label="Dock menu">
        <span className="menu-title">Islands Dock</span>
        <button
          className="menu-item"
          role="menuitem"
          onClick={() => {
            openPanel(null);
            api.openSettings();
          }}
        >
          Settings…
        </button>
        <button className="menu-item" role="menuitem" onClick={() => api.quitDock()}>
          Quit and bring back the Windows taskbar
        </button>
      </div>
    );
  } else if (panel === "appmenu" && menuEntry) {
    const e = menuEntry;
    panelEl = (
      <div className="panel anchored menu-panel island" role="menu" aria-label={`${e.name} options`} style={anchoredStyle("appmenu")}>
        <span className="menu-title">{e.name}</span>
        {e.windows.length > 1 &&
          e.windows.map((w) => (
            <button
              key={w.hwnd}
              className="menu-item small-item"
              role="menuitem"
              onClick={() => {
                api.focusWindow(w.hwnd);
                openPanel(null);
              }}
            >
              {w.title}
            </button>
          ))}
        {e.windows.length > 1 && <span className="menu-sep" />}
        {e.launchTarget && (
          <button
            className="menu-item"
            role="menuitem"
            onClick={() => {
              api.launch(e.launchTarget!);
              openPanel(null);
            }}
          >
            Open new window
          </button>
        )}
        {e.pinIndex !== undefined ? (
          <button
            className="menu-item"
            role="menuitem"
            onClick={() => {
              unpin(e);
              openPanel(null);
            }}
          >
            Unpin from dock
          </button>
        ) : (
          <button
            className="menu-item"
            role="menuitem"
            onClick={() => {
              pinRunning(e);
              openPanel(null);
            }}
          >
            Pin to dock
          </button>
        )}
        {e.windows.length > 0 && (
          <button
            className="menu-item danger"
            role="menuitem"
            onClick={() => {
              e.windows.forEach((w) => api.closeWindow(w.hwnd));
              openPanel(null);
            }}
          >
            {e.windows.length > 1 ? `Close all ${e.windows.length} windows` : "Close window"}
          </button>
        )}
      </div>
    );
  } else if (panel === "previews" && menuEntry && menuEntry.windows.length > 0) {
    const width = menuEntry.windows.length * 252 + 20;
    panelEl = (
      <PreviewPanel
        entry={menuEntry}
        style={anchoredStyle("previews", width)}
        onEnter={() => window.clearTimeout(leaveTimer.current)}
        onLeave={onAppLeave}
        close={closePanel}
      />
    );
  } else if (panel === "wifi") {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label="Wi-Fi" style={anchoredStyle("wifi")}>
        <WifiPanel wifi={wifi} refresh={refreshWifi} />
      </div>
    );
  } else if (panel === "tray") {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label="Background apps" style={anchoredStyle("tray")}>
        <TrayPanel items={trayItems} close={closePanel} />
      </div>
    );
  } else if (panel === "sound") {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label="Sound" style={anchoredStyle("sound")}>
        <SoundPanel audio={audio} refresh={refreshAudio} setAudio={setAudio} icons={icons} wantIcons={want} />
      </div>
    );
  } else if (panel?.startsWith("widget:")) {
    const id = panel.slice(7) as WidgetId;
    const body =
      id === "weather" ? (
        <WeatherPanel
          s={settings}
          weather={weather}
          openSettings={() => {
            openPanel(null);
            api.openSettings();
          }}
        />
      ) : id === "cpu" || id === "ram" || id === "storage" ? (
        <SystemPanel stats={stats} history={history} />
      ) : id === "date" ? (
        <CalendarPanel now={now} />
      ) : id === "note" ? (
        <NotePanel />
      ) : (
        <DownloadsPanel icons={icons} wantIcons={want} close={closePanel} />
      );
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label={id} style={anchoredStyle(panel)}>
        {body}
      </div>
    );
  }

  return (
    <div
      className={
        "root" + (centered ? " layout-center" : " layout-left") + (hidden ? " dock-hidden" : "") + (panel ? " panel-open" : "")
      }
      onMouseDown={closeOnEmpty}
    >
      {panelEl}

      {/* Three columns: the middle one is truly centred on the screen whatever the sides hold. */}
      <div className="dock" onMouseDown={closeOnEmpty}>
        <div className="dock-group dock-left" onMouseDown={closeOnEmpty}>
          {centered ? nowPlaying : launcherAndApps}
        </div>
        <div className="dock-group dock-center" onMouseDown={closeOnEmpty}>
          {centered ? launcherAndApps : nowPlaying}
        </div>
        <div className="dock-group dock-right" onMouseDown={closeOnEmpty}>
          {systemAndClock}
        </div>
      </div>
    </div>
  );
}
