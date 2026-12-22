import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useSettings, type Settings } from "./settings";
import {
  api,
  loadIcons,
  windowsForPin,
  SYSTEM_LINKS,
  type Desktops,
  type HitRect,
  type FileHit,
  type JumpItem,
  type JumpTask,
  type NowPlaying,
  type Pin,
  type PowerAction,
  type RecycleBinState,
  type StartApp,
  type WinInfo,
} from "./api";
import { installUpdate, useUpdate } from "./updates";
import { GamesPanel, pickerOpen } from "./gaming";
import { QuickPanel } from "./quick";
import { Icon } from "./icons";
import { matchSettings, type SettingsPage } from "./launcherSearch";
import {
  CalendarPanel,
  DownloadsPanel,
  enabledWidgets,
  FolderPanel,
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
type Panel =
  | null
  | "launcher"
  | "music"
  | "menu"
  | "appmenu"
  | "previews"
  | "sound"
  | "tray"
  | "wifi"
  | "update"
  | "games"
  | "stack"
  | "quick"
  | "recyclemenu"
  | `widget:${WidgetId}`;

const DISMISSED_UPDATE_KEY = "islands-dismissed-update";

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

/** Icons are fetched once per target (retried a few times if Windows wasn't ready) and kept for the session. */
function useIconCache() {
  const [icons, setIcons] = useState<Record<string, string>>({});
  const requested = useRef(new Set<string>());
  const want = useCallback((targets: (string | undefined)[]) => {
    const fresh = targets.filter((t): t is string => !!t && !requested.current.has(t));
    if (!fresh.length) return;
    fresh.forEach((t) => requested.current.add(t));
    loadIcons(fresh, 96, (got) => setIcons((old) => ({ ...old, ...got })));
  }, []);
  return { icons, want };
}

const RECYCLE_KEY = "recycle-bin";

/** The Recycle Bin's state (checked every few seconds) and Windows' empty / full pictures of it. */
function useRecycleBin(enabled: boolean) {
  const [state, setState] = useState<RecycleBinState | null>(null);
  const [icons, setIcons] = useState<{ empty: string | null; full: string | null }>({ empty: null, full: null });
  const refresh = useCallback(() => {
    api.recycleBinState().then(setState).catch(() => {});
  }, []);
  useInterval(() => {
    if (enabled) refresh();
  }, 3000);
  useEffect(() => {
    if (enabled) refresh();
  }, [enabled, refresh]);
  useEffect(() => {
    if (!enabled || (icons.empty && icons.full)) return;
    let tries = 0;
    let t: number | undefined;
    const get = () =>
      api.recycleBinIcons().then((got) => {
        setIcons(got);
        if ((!got.empty || !got.full) && ++tries < 3) t = window.setTimeout(get, 3000);
      });
    get();
    return () => window.clearTimeout(t);
  }, [enabled]); // eslint-disable-line react-hooks/exhaustive-deps
  return { state, icons, refresh };
}

function RecycleBinButton({
  full,
  icon,
  showLabel,
  dropTarget,
  menuOpen,
  onMenu,
}: {
  full: boolean;
  icon: string | null;
  showLabel: boolean;
  dropTarget: boolean;
  menuOpen: boolean;
  onMenu: (el: HTMLElement) => void;
}) {
  return (
    <button
      className={"dock-app recycle-bin" + (dropTarget ? " drop-target" : "") + (menuOpen ? " stack-open" : "")}
      title={showLabel ? undefined : "Recycle Bin"}
      aria-label={full ? "Recycle Bin, has items" : "Recycle Bin, empty"}
      data-entry-key={RECYCLE_KEY}
      onClick={() => api.launch("shell:RecycleBinFolder").catch((err) => api.logMessage(`open recycle bin failed: ${err}`))}
      onPointerDown={(ev) => {
        if (ev.button === 2) onMenu(ev.currentTarget);
      }}
      onContextMenu={(ev) => ev.preventDefault()}
    >
      {showLabel && <span className="app-label">Recycle Bin</span>}
      <AppIcon name="Recycle Bin" src={icon ?? undefined} />
      <span className="run-dot" />
    </button>
  );
}

function fmtBytes(n: number) {
  if (n < 1024 * 1024) return `${Math.max(1, Math.round(n / 1024))} KB`;
  if (n < 1024 ** 3) return `${Math.round(n / 1024 ** 2)} MB`;
  return `${(n / 1024 ** 3).toFixed(1)} GB`;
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
  aumid?: string; // the app's Windows ID, when the pin has one (for jump lists)
  programPath?: string; // the app's exe, when known (opens jump-list items with it)
  folder?: string; // set for a folder stack
};

/**
 * What clicking an app (or pressing Win+its number) does, like the Windows taskbar:
 * launch it if it isn't running, bring it forward if it is, and if it's already in front,
 * cycle to its next window or minimise it.
 */
function activateApp(e: DockEntry) {
  if (!e.windows.length) {
    if (e.launchTarget) api.launch(e.launchTarget);
    return;
  }
  // A minimised window can still be Windows' "foreground" window; that doesn't count as in front.
  const fg = e.windows.find((w) => w.foreground && !w.minimized);
  if (fg) {
    const i = e.windows.indexOf(fg);
    if (e.windows.length > 1) api.focusWindow(e.windows[(i + 1) % e.windows.length].hwnd);
    else api.minimizeWindow(fg.hwnd);
  } else {
    api.focusWindow(e.windows[0].hwnd);
  }
}

type DockButtonProps = {
  e: DockEntry;
  showLabel: boolean;
  attention: boolean;
  dragging: boolean;
  dropTarget: boolean;
  open: boolean;
  /** Just launched and waiting for its first window: the icon bounces. */
  launching: boolean;
  /** Highlighted by the keyboard (Win+T). */
  kbFocus: boolean;
  onActivate: (e: DockEntry, el: HTMLElement) => void;
  onLaunchNew: (e: DockEntry) => void;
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

function DockButton({
  e,
  showLabel,
  attention,
  dragging,
  dropTarget,
  open,
  launching,
  kbFocus,
  onActivate,
  onLaunchNew,
  consumeDragClick,
  onHover,
  onLeave,
  onMenu,
  dragHandlers,
}: DockButtonProps) {
  const running = e.windows.length > 0;
  const fg = e.windows.find((w) => w.foreground);

  // Middle-click always starts a new copy, like the Windows taskbar.
  const onAuxClick = (ev: React.MouseEvent) => {
    if (ev.button === 1) onLaunchNew(e);
  };

  return (
    <button
      className={
        "dock-app" +
        (attention ? " attention" : "") +
        (dragging ? " dragging" : "") +
        (dropTarget ? " drop-target" : "") +
        (e.folder ? " folder-stack" : "") +
        (open ? " stack-open" : "") +
        (launching ? " launching" : "") +
        (kbFocus ? " kb-focus" : "")
      }
      title={showLabel ? undefined : e.name}
      aria-label={
        e.name + (e.folder ? ", folder" : running ? `, ${e.windows.length} window${e.windows.length > 1 ? "s" : ""}` : "")
      }
      aria-expanded={e.folder ? open : undefined}
      data-pin-index={e.pinIndex}
      data-entry-key={e.key}
      onClick={(ev) => {
        if (!consumeDragClick()) onActivate(e, ev.currentTarget);
      }}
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

const POWER: { action: PowerAction; label: string; icon: string; confirm?: boolean }[] = [
  { action: "lock", label: "Lock", icon: "lock" },
  { action: "sleep", label: "Sleep", icon: "moon" },
  { action: "signout", label: "Sign out", icon: "signout", confirm: true },
  { action: "restart", label: "Restart", icon: "restart", confirm: true },
  { action: "shutdown", label: "Shut down", icon: "power", confirm: true },
];

/** Lock / sleep / sign out / restart / shut down. The last three need a second click. */
function PowerRow({ close }: { close: () => void }) {
  const [armed, setArmed] = useState<PowerAction | null>(null);
  useEffect(() => {
    if (!armed) return;
    const t = setTimeout(() => setArmed(null), 3000);
    return () => clearTimeout(t);
  }, [armed]);
  return (
    <div className="power-row">
      {armed && <span className="power-hint">Click again to {POWER.find((p) => p.action === armed)!.label.toLowerCase()}</span>}
      {POWER.map((p) => (
        <button
          key={p.action}
          className={"power-btn" + (armed === p.action ? " armed" : "")}
          aria-label={armed === p.action ? `Confirm ${p.label}` : p.label}
          title={p.label}
          onClick={() => {
            if (p.confirm && armed !== p.action) {
              setArmed(p.action);
              return;
            }
            close();
            api.power(p.action);
          }}
        >
          <Icon name={p.icon} />
        </button>
      ))}
    </div>
  );
}

/** One thing the launcher can open: an app, a Windows Settings page, or a file. */
type LauncherResult =
  | { kind: "app"; app: StartApp }
  | { kind: "setting"; page: SettingsPage }
  | { kind: "file"; file: FileHit };

/** While searching, matching apps show two rows at first so settings and files stay in view. */
const SEARCH_APP_CAP = 12;

/** "C:\Users\paul\Documents\Work" → "Documents\Work": the folder a file is in, without the user-folder part. */
function fileFolder(path: string) {
  const dir = path.replace(/[\\/][^\\/]*$/, "");
  return dir.replace(/^[a-z]:\\users\\[^\\]+\\?/i, "") || dir;
}

function LauncherPanel({
  icons,
  wantIcons,
  close,
  pinnedNames,
  onPin,
  onLaunch,
  searchFiles,
}: {
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
  close: () => void;
  pinnedNames: Set<string>;
  onPin: (a: StartApp) => void;
  onLaunch: (a: StartApp) => void;
  searchFiles: boolean;
}) {
  const [apps, setApps] = useState<StartApp[]>([]);
  const [q, setQ] = useState("");
  const [files, setFiles] = useState<FileHit[]>([]);
  const [allApps, setAllApps] = useState(false);
  const [sel, setSel] = useState(0);
  const [menu, setMenu] = useState<{ app: StartApp; x: number; y: number } | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const fileReq = useRef(0);

  useEffect(() => {
    api.listStartApps().then(setApps);
    input.current?.focus();
  }, []);

  // Open the search index's connection now, so the first file search is quick.
  useEffect(() => {
    if (searchFiles) api.searchFiles("").catch(() => {});
  }, [searchFiles]);

  const term = q.trim();
  const searching = term.length > 0;

  const shown = useMemo(() => {
    const t = term.toLowerCase();
    if (!t) return apps;
    // Names that start with the query come first.
    return apps
      .filter((a) => a.name.toLowerCase().includes(t))
      .sort((a, b) => Number(!a.name.toLowerCase().startsWith(t)) - Number(!b.name.toLowerCase().startsWith(t)));
  }, [apps, term]);

  const settingsHits = useMemo(() => matchSettings(term), [term]);

  // Files: wait until typing pauses, and ignore answers to older searches.
  useEffect(() => {
    const id = ++fileReq.current;
    if (!searchFiles || term.length < 2) {
      setFiles([]);
      return;
    }
    const timer = setTimeout(() => {
      api
        .searchFiles(term, 8)
        .then((hits) => {
          if (id === fileReq.current) setFiles(hits);
        })
        .catch(() => {});
    }, 200);
    return () => clearTimeout(timer);
  }, [term, searchFiles]);

  // A new search starts back at the top result with the short app list.
  useEffect(() => {
    setSel(0);
    setAllApps(false);
  }, [term]);

  const appsShown = searching && !allApps ? shown.slice(0, SEARCH_APP_CAP) : shown;
  const results: LauncherResult[] = [
    ...appsShown.map((app) => ({ kind: "app" as const, app })),
    ...(searching ? settingsHits : []).map((page) => ({ kind: "setting" as const, page })),
    ...(searching ? files : []).map((file) => ({ kind: "file" as const, file })),
  ];
  const current = Math.min(sel, Math.max(0, results.length - 1));

  useEffect(() => wantIcons(shown.slice(0, 48).map((a) => a.target)), [shown, wantIcons]);
  useEffect(() => wantIcons(files.map((f) => f.path)), [files, wantIcons]);

  const openResult = (r: LauncherResult) => {
    if (r.kind === "app") {
      api.launch(r.app.target);
      onLaunch(r.app);
    }
    else if (r.kind === "setting") api.launch(r.page.uri);
    else api.launch(r.file.path);
    close();
  };

  const move = (by: number) => {
    if (!results.length) return;
    const next = Math.max(0, Math.min(results.length - 1, current + by));
    setSel(next);
    panelRef.current?.querySelector(`[data-result="${next}"]`)?.scrollIntoView({ block: "nearest" });
  };

  const isSel = (i: number) => searching && i === current;
  const appButton = (a: StartApp, i: number) => (
    <button
      key={a.target}
      className={"launcher-app" + (isSel(i) ? " selected" : "")}
      data-result={i}
      onClick={() => openResult({ kind: "app", app: a })}
      title={a.name}
      onPointerDown={(e) => {
        if (e.button !== 2) return;
        const box = panelRef.current!.getBoundingClientRect();
        setMenu({ app: a, x: e.clientX - box.left, y: e.clientY - box.top });
      }}
      onContextMenu={(e) => e.preventDefault()}
    >
      <AppIcon name={a.name} src={icons[a.target]} size={52} />
      <span className="launcher-name">{a.name}</span>
    </button>
  );

  const settingsStart = appsShown.length;
  const filesStart = settingsStart + (searching ? settingsHits.length : 0);

  return (
    <div
      ref={panelRef}
      className="panel launcher-panel island"
      role="dialog"
      aria-label="Launcher"
      onMouseDown={(e) => {
        if (menu && !(e.target as HTMLElement).closest(".launcher-menu")) setMenu(null);
      }}
    >
      <label className="search">
        <Icon name="search" />
        <span className="sr-only">{searchFiles ? "Search apps, settings and files" : "Search apps and settings"}</span>
        <input
          ref={input}
          value={q}
          placeholder={searchFiles ? "Search apps, settings and files" : "Search apps and settings"}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && results[current]) {
              e.preventDefault();
              openResult(results[current]);
            } else if (e.key === "ArrowDown" && searching) {
              e.preventDefault();
              move(1);
            } else if (e.key === "ArrowUp" && searching) {
              e.preventDefault();
              move(-1);
            }
          }}
        />
      </label>
      <div className="launcher-head">
        <span className="strong">{searching ? "Results" : "All apps"}</span>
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
        className="launcher-scroll"
        onScroll={(e) => {
          // Fetch icons for whatever has scrolled into view.
          const el = e.currentTarget;
          const row = Math.floor(el.scrollTop / 96);
          wantIcons(appsShown.slice(row * 6, row * 6 + 48).map((a) => a.target));
        }}
      >
        {searching && appsShown.length > 0 && (
          <div className="launcher-section">
            <span>Apps</span>
            {shown.length > appsShown.length && (
              <button className="launcher-more" onClick={() => setAllApps(true)}>
                Show all {shown.length}
              </button>
            )}
          </div>
        )}
        {appsShown.length > 0 && <div className="launcher-grid">{appsShown.map(appButton)}</div>}

        {searching && settingsHits.length > 0 && (
          <>
            <div className="launcher-section">
              <span>Settings</span>
            </div>
            {settingsHits.map((p, j) => (
              <button
                key={p.uri}
                className={"launcher-row" + (isSel(settingsStart + j) ? " selected" : "")}
                data-result={settingsStart + j}
                onClick={() => openResult({ kind: "setting", page: p })}
              >
                <span className="launcher-row-icon">
                  <Icon name="gear" />
                </span>
                <span className="launcher-row-text">
                  <span className="launcher-row-name">{p.name}</span>
                  <span className="launcher-row-sub">Windows Settings</span>
                </span>
              </button>
            ))}
          </>
        )}

        {searching && files.length > 0 && (
          <>
            <div className="launcher-section">
              <span>Files</span>
            </div>
            {files.map((f, j) => (
              <button
                key={f.path}
                className={"launcher-row" + (isSel(filesStart + j) ? " selected" : "")}
                data-result={filesStart + j}
                title={f.path}
                onClick={() => openResult({ kind: "file", file: f })}
              >
                <AppIcon name={f.name} src={icons[f.path]} size={32} />
                <span className="launcher-row-text">
                  <span className="launcher-row-name">{f.name}</span>
                  <span className="launcher-row-sub">
                    {f.isDir ? "Folder in " : ""}
                    {fileFolder(f.path)}
                  </span>
                </span>
              </button>
            ))}
          </>
        )}

        {searching && results.length === 0 && <p className="launcher-empty muted">Nothing found for "{term}"</p>}
      </div>
      <PowerRow close={close} />
      {menu && (
        <div className="launcher-menu" role="menu" style={{ left: menu.x, top: menu.y }}>
          <button
            className="menu-item"
            role="menuitem"
            onClick={() => {
              openResult({ kind: "app", app: menu.app });
              setMenu(null);
            }}
          >
            Open
          </button>
          {pinnedNames.has(menu.app.name.toLowerCase()) ? (
            <span className="menu-item muted">Already on the dock</span>
          ) : (
            <button
              className="menu-item"
              role="menuitem"
              onClick={() => {
                onPin(menu.app);
                setMenu(null);
              }}
            >
              Pin to dock
            </button>
          )}
        </div>
      )}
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
  recyclemenu: 240,
  sound: 400,
  wifi: 380,
  update: 380,
  music: 460,
  "widget:downloads": 440,
  "widget:weather": 380,
  stack: 440,
  quick: 380,
};
const panelWidth = (p: string) => PANEL_W[p] ?? 340;

/** An app's jump-list entries as [heading, entries]: its Tasks first, then its own categories. */
function groupTasks(tasks: JumpTask[]): [string, JumpTask[]][] {
  const groups = new Map<string, JumpTask[]>();
  for (const t of tasks.filter((t) => !t.category)) groups.set("Tasks", [...(groups.get("Tasks") ?? []), t]);
  for (const t of tasks.filter((t) => t.category)) {
    const key = t.category!;
    groups.set(key, [...(groups.get(key) ?? []), t]);
  }
  return [...groups.entries()];
}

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
  const { stats, history } = useStats(
    settings.widgetCpu || settings.widgetRam || settings.widgetTemp || settings.widgetStorage,
    settings.widgetTemp,
  );
  const { audio, refresh: refreshAudio, setAudio } = useAudio(panel === "sound");
  const trayItems = useTray(settings.trayIcons);
  const update = useUpdate(settings.autoUpdate);
  const [updating, setUpdating] = useState(false);
  const [jump, setJump] = useState<JumpItem[]>([]);
  const [tasks, setTasks] = useState<JumpTask[]>([]);
  const { wifi, refresh: refreshWifi } = useWifi(panel === "wifi");
  const bin = useRecycleBin(settings.showRecycleBin);
  const binFull = (bin.state?.items ?? 0) > 0;
  const refreshBinRef = useLatest(bin.refresh);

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

  // Virtual desktops (for the dots): checked every 2 seconds while the setting is on.
  const [desktops, setDesktops] = useState<Desktops | null>(null);
  useInterval(() => {
    if (settings.showDesktops) api.virtualDesktops().then(setDesktops, () => setDesktops(null));
  }, 2000);

  const trackKey = useRef("");
  const askingNowPlaying = useRef(false);
  useInterval(() => {
    // If Windows is slow to answer, wait for it rather than piling up more questions.
    if (askingNowPlaying.current) return;
    askingNowPlaying.current = true;
    api
      .nowPlaying()
      .then((n) => {
        setNp(n);
        const key = n ? `${n.title}|${n.artist}` : "";
        if (key !== trackKey.current) {
          trackKey.current = key;
          setArt(null);
          if (n) setTimeout(() => api.nowPlayingArt().then(setArt), 400);
        }
      })
      .finally(() => (askingNowPlaying.current = false));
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
      if (!focused && panelRef.current !== "previews" && !pickerOpen.current) openPanel(null);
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
      return {
        key: "pin:" + p.name,
        name: p.name,
        icon: p.target && icons[p.target],
        windows: ws,
        launchTarget: p.target,
        pinIndex: i,
        aumid: p.aumid,
        programPath: ws[0]?.exe || (p.exe && !p.exe.includes("%") ? p.exe : undefined),
        folder: p.folder ? p.target ?? p.folder : undefined,
      };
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
      programPath: ws[0].exe,
    }));
    return { pinned, others };
  }, [pins, wins, icons, names, settings.showRunningApps]);
  const allEntries = useMemo(() => [...entries.pinned, ...entries.others], [entries]);
  const menuEntry = allEntries.find((e) => e.key === menuKey) ?? null;
  const entriesRef = useLatest(entries);
  const allEntriesRef = useLatest(allEntries);
  const menuKeyRef = useLatest(menuKey);

  // ----- launch bounce: an app that's starting up bounces until its first window shows -----
  const [bouncing, setBouncing] = useState<Record<string, number>>({});
  const startBounce = useCallback((key: string) => {
    const started = Date.now();
    setBouncing((b) => ({ ...b, [key]: started }));
    // Give up after 8 seconds (some apps never show a window, or show it under another name).
    window.setTimeout(() => {
      setBouncing((b) => {
        if (b[key] !== started) return b;
        const { [key]: _, ...rest } = b;
        return rest;
      });
    }, 8000);
  }, []);
  // Stop as soon as the app has a window (or it's gone from the dock).
  useEffect(() => {
    setBouncing((b) => {
      const done = Object.keys(b).filter((k) => {
        const e = allEntries.find((x) => x.key === k);
        return !e || e.windows.length > 0;
      });
      if (!done.length) return b;
      const next = { ...b };
      done.forEach((k) => delete next[k]);
      return next;
    });
  }, [allEntries]);
  /** Starts an app's launch bounce, if launching it now means starting it up. */
  const bounceIfStarting = useCallback(
    (e: DockEntry) => {
      if (!e.folder && !e.windows.length && e.launchTarget) startBounce(e.key);
    },
    [startBounce],
  );

  /** A click on a dock icon: folders open their stack, apps launch / switch / minimise. */
  const activate = useCallback(
    (e: DockEntry, el?: HTMLElement | null) => {
      window.clearTimeout(hoverTimer.current);
      if (e.folder) {
        const isOpen = panelRef.current === "stack" && menuKeyRef.current === e.key;
        setMenuKey(e.key);
        openPanel(isOpen ? null : "stack", el ?? document.querySelector<HTMLElement>(`[data-entry-key="${CSS.escape(e.key)}"]`));
        return;
      }
      if (panelRef.current === "previews" || panelRef.current === "stack") openPanel(null);
      bounceIfStarting(e);
      activateApp(e);
    },
    [openPanel, panelRef, menuKeyRef, bounceIfStarting],
  );

  /** Middle-click / Win+Shift+number: always start a new copy. */
  const launchNew = useCallback(
    (e: DockEntry) => {
      if (!e.launchTarget) return;
      bounceIfStarting(e);
      api.launch(e.launchTarget);
    },
    [bounceIfStarting],
  );

  /** Something opened from the launcher: if it's pinned and not running yet, bounce its icon. */
  const onLauncherLaunch = useCallback(
    (a: StartApp) => {
      const name = a.name.toLowerCase();
      const e = entriesRef.current.pinned.find((p) => p.launchTarget === a.target || p.name.toLowerCase() === name);
      if (e) bounceIfStarting(e);
    },
    [entriesRef, bounceIfStarting],
  );

  // Win+Shift+1 … 9: a new copy of that pinned app.
  useEffect(() => {
    const un = listen<number>("pin-hotkey-new", (ev) => {
      const e = entriesRef.current.pinned[ev.payload];
      if (e) launchNew(e);
    });
    return () => {
      un.then((f) => f());
    };
  }, [entriesRef, launchNew]);

  // ----- Win+T: keyboard on the dock. Arrows / Tab move, Enter opens, Esc leaves. -----
  const [kbIndex, setKbIndex] = useState<number | null>(null);
  const kbIndexRef = useLatest(kbIndex);
  const leaveKeyboard = useCallback((restore: boolean) => {
    setKbIndex(null);
    (document.activeElement as HTMLElement | null)?.blur();
    api.dockKeyboard(false, restore);
  }, []);
  useEffect(() => {
    const un = listen("dock-keyboard", () => {
      const n = allEntriesRef.current.length;
      if (!n) return;
      if (kbIndexRef.current === null) {
        if (panelRef.current) openPanel(null);
        setKbIndex(0);
        api.dockKeyboard(true);
      } else {
        setKbIndex((kbIndexRef.current + 1) % n);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [allEntriesRef, kbIndexRef, panelRef, openPanel]);
  useEffect(() => {
    if (kbIndex === null) return;
    const onKey = (ev: KeyboardEvent) => {
      const list = allEntriesRef.current;
      const n = list.length;
      const i = Math.min(kbIndexRef.current ?? 0, n - 1);
      const move = (to: number) => setKbIndex(((to % n) + n) % n);
      if (ev.key === "ArrowRight" || ev.key === "ArrowDown" || (ev.key === "Tab" && !ev.shiftKey)) move(i + 1);
      else if (ev.key === "ArrowLeft" || ev.key === "ArrowUp" || (ev.key === "Tab" && ev.shiftKey)) move(i - 1);
      else if (ev.key === "Home") move(0);
      else if (ev.key === "End") move(n - 1);
      else if (ev.key === "Escape") leaveKeyboard(true);
      else if (ev.key === "Enter") {
        const e = list[i];
        leaveKeyboard(false);
        if (e) activate(e);
      } else return;
      ev.preventDefault();
      ev.stopPropagation();
    };
    window.addEventListener("keydown", onKey, true);
    // Clicking into another app ends keyboard mode too.
    const un = getCurrentWindow().onFocusChanged(({ payload: focused }) => {
      if (!focused && kbIndexRef.current !== null) leaveKeyboard(false);
    });
    return () => {
      window.removeEventListener("keydown", onKey, true);
      un.then((f) => f());
    };
  }, [kbIndex === null, allEntriesRef, kbIndexRef, leaveKeyboard, activate]); // eslint-disable-line react-hooks/exhaustive-deps
  const kbKey = kbIndex === null ? null : allEntries[Math.min(kbIndex, allEntries.length - 1)]?.key ?? null;
  // Keep the highlighted icon focused, so screen readers say its name too.
  useEffect(() => {
    if (kbKey) document.querySelector<HTMLElement>(`[data-entry-key="${CSS.escape(kbKey)}"]`)?.focus({ preventScroll: true });
  }, [kbKey]);

  // Win+1 … Win+9: the same as clicking that pinned app. Rust catches the keys.
  useEffect(() => {
    const un = listen<number>("pin-hotkey", async (ev) => {
      const e = entriesRef.current.pinned[ev.payload];
      if (!e) return;
      if (e.folder) return activate(e);
      // Use a fresh look at the open windows, so "already in front → minimise" is right.
      const fresh = await api.listWindows();
      setWins(fresh);
      const pin = pinsRef.current[ev.payload];
      activate({ ...e, windows: pin ? windowsForPin(pin, fresh) : e.windows });
    });
    return () => {
      un.then((f) => f());
    };
  }, [activate, entriesRef, pinsRef]);

  // Files dragged from Explorer onto an app's icon open in that app; onto the Recycle Bin, they go in it.
  const [dropKey, setDropKey] = useState<string | null>(null);
  useEffect(() => {
    const targetAt = (pos: { x: number; y: number }): DockEntry | typeof RECYCLE_KEY | null => {
      const scale = window.devicePixelRatio || 1;
      const el = document.elementFromPoint(pos.x / scale, pos.y / scale)?.closest<HTMLElement>("[data-entry-key]");
      if (el?.dataset.entryKey === RECYCLE_KEY) return RECYCLE_KEY;
      const e = el && allEntriesRef.current.find((x) => x.key === el.dataset.entryKey);
      return e && !e.folder && (e.programPath || e.launchTarget || e.aumid) ? e : null;
    };
    const keyOf = (t: ReturnType<typeof targetAt>) => (t === RECYCLE_KEY ? RECYCLE_KEY : (t?.key ?? null));
    const un = getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === "enter" || p.type === "over") {
        setDropKey(keyOf(targetAt(p.position)));
      } else if (p.type === "leave") {
        setDropKey(null);
      } else if (p.type === "drop") {
        setDropKey(null);
        const t = targetAt(p.position);
        if (!t || !p.paths.length) return;
        if (t === RECYCLE_KEY) {
          api
            .recycleFiles(p.paths)
            .catch((err) => api.logMessage(`recycle failed: ${err}`))
            .finally(() => refreshBinRef.current());
          return;
        }
        api
          .openFilesWith(t.programPath, t.launchTarget, t.aumid, p.paths)
          .catch((err) => api.logMessage(`drop onto ${t.name} failed: ${err}`));
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [allEntriesRef, refreshBinRef]);

  useEffect(() => {
    want(entries.others.map((e) => e.exe));
    entries.others.forEach((e) => {
      if (e.exe && !(e.exe in names)) {
        setNames((n) => ({ ...n, [e.exe!]: n[e.exe!] ?? e.name }));
        api.appName(e.exe).then((name) => setNames((n) => ({ ...n, [e.exe!]: name })));
      }
    });
  }, [entries.others, names, want]);

  // When a new version turns up, pop the update card up above the + button (once per version).
  useEffect(() => {
    if (!update || panelRef.current) return;
    let dismissed: string | null = null;
    try {
      dismissed = localStorage.getItem(DISMISSED_UPDATE_KEY);
    } catch {
      /* storage unavailable: just show it */
    }
    if (dismissed === update.version) return;
    openPanel("update", document.querySelector<HTMLElement>(".launcher-btn"), false);
  }, [update]); // eslint-disable-line react-hooks/exhaustive-deps

  const startUpdate = () => {
    if (!update) return;
    setUpdating(true);
    installUpdate(update).catch((e) => {
      setUpdating(false);
      api.logMessage(`update failed: ${e}`);
    });
  };

  // Jump list (the app's tasks, its own categories, and recent files) for the app whose
  // right-click menu is open.
  useEffect(() => {
    setJump([]);
    setTasks([]);
    if (panel !== "appmenu" || !menuEntry) return;
    const e = menuEntry;
    let live = true;
    api.jumpList(e.aumid, e.programPath).then((items) => {
      if (!live) return;
      setJump(items);
      want(items.map((i) => i.path));
    });
    api.jumpTasks(e.aumid, e.programPath).then((items) => {
      if (!live) return;
      setTasks(items);
      want(items.filter((t) => !t.icon).map((t) => t.target));
    });
    return () => {
      live = false;
    };
  }, [panel, menuKey]); // eslint-disable-line react-hooks/exhaustive-deps

  // ----- pinning -----
  const savePins = useCallback((next: Pin[]) => {
    setPins(next);
    api.savePins(next);
  }, []);
  const pinFromLauncher = async (a: StartApp) => {
    const pin = a.aumid ? await api.pinFromApp(a.name, a.aumid) : await api.pinFromShortcut(a.target);
    savePins([...pinsRef.current, pin]);
    want([pin.target]);
  };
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
      dropTarget={dropKey === e.key}
      open={panel === "stack" && menuKey === e.key}
      launching={e.key in bouncing}
      kbFocus={kbKey === e.key}
      onActivate={activate}
      onLaunchNew={launchNew}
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
        {update && panel !== "launcher" && <span className="update-dot" aria-label="Update available" />}
      </button>
      {settings.showGamesButton && (
        <button
          className={"games-btn island" + (panel === "games" ? " open" : "")}
          aria-label={panel === "games" ? "Close games" : "Games"}
          title="Games"
          onClick={(e) => openPanel(panel === "games" ? null : "games", e.currentTarget)}
        >
          <Icon name="gamepad" />
        </button>
      )}
      <div
        ref={mag.ref}
        className={"apps island" + (mag.active ? " magnifying" : "")}
        onMouseMove={mag.onMouseMove}
        onMouseLeave={mag.onMouseLeave}
      >
        {entries.pinned.map(dockButton)}
        {entries.others.length > 0 && <span className="apps-divider" aria-hidden="true" />}
        {entries.others.map(dockButton)}
        {settings.showRecycleBin && (
          <>
            {allEntries.length > 0 && <span className="apps-divider" aria-hidden="true" />}
            <RecycleBinButton
              full={binFull}
              icon={binFull ? bin.icons.full : bin.icons.empty}
              showLabel={settings.showLabels && dragKey === null}
              dropTarget={dropKey === RECYCLE_KEY}
              menuOpen={panel === "recyclemenu"}
              onMenu={(el) => {
                window.clearTimeout(hoverTimer.current);
                bin.refresh();
                openPanel(panel === "recyclemenu" ? null : "recyclemenu", el);
              }}
            />
          </>
        )}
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

  const desktopDots = settings.showDesktops && desktops && desktops.count > 1 && (
    <div className="desktops island" role="group" aria-label="Virtual desktops">
      {Array.from({ length: desktops.count }, (_, i) => {
        const on = i === desktops.current;
        return (
          <button
            key={i}
            className={"desk-dot" + (on ? " on" : "")}
            aria-label={`Desktop ${i + 1}${on ? " (you're here)" : ""}`}
            aria-pressed={on}
            title={`Desktop ${i + 1}`}
            onClick={() => {
              if (on) return;
              setDesktops({ ...desktops, current: i });
              api.switchDesktop(i).catch((err) => api.logMessage(`switch desktop failed: ${err}`));
            }}
          >
            <span />
          </button>
        );
      })}
    </div>
  );

  const systemAndClock = (
    <>
      {desktopDots}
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
          {settings.showQuickToggles && (
            <button
              className={"sys-btn" + (panel === "quick" ? " on" : "")}
              aria-label="Quick settings"
              title="Quick settings"
              onClick={(e) => openPanel(panel === "quick" ? null : "quick", e.currentTarget)}
            >
              <Icon name="toggles" />
            </button>
          )}
          {settings.showMicButton && audio?.mic && (
            <button
              className={"sys-btn mic-btn" + (audio.mic.muted ? " mic-muted" : "")}
              aria-label={audio.mic.muted ? "Microphone muted. Click to unmute." : "Microphone on. Click to mute."}
              aria-pressed={audio.mic.muted}
              title={audio.mic.muted ? "Microphone muted" : "Mute microphone"}
              onClick={() => {
                const mic = audio.mic;
                if (!mic) return;
                setAudio({ ...audio, mic: { ...mic, muted: !mic.muted } });
                api.setMicMuted(!mic.muted).finally(refreshAudio);
              }}
            >
              <Icon name={audio.mic.muted ? "mic-off" : "mic"} />
            </button>
          )}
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
      {settings.showDesktopButton && (
        <button
          className="show-desktop island"
          aria-label="Show desktop"
          title="Show desktop"
          onClick={() => {
            openPanel(null);
            api.toggleDesktop().catch((err) => api.logMessage(`show desktop failed: ${err}`));
          }}
        />
      )}
    </>
  );

  // ----- panels -----
  let panelEl: React.ReactNode = null;
  if (panel === "launcher") {
    panelEl = (
      <LauncherPanel
        icons={icons}
        wantIcons={want}
        close={closePanel}
        pinnedNames={new Set(pins.map((p) => p.name.toLowerCase()))}
        onPin={pinFromLauncher}
        onLaunch={onLauncherLaunch}
        searchFiles={settings.searchFiles}
      />
    );
  } else if (panel === "music" && np) {
    panelEl = <MusicPanel np={np} art={art} spin={spin} style={anchoredStyle("music")} />;
  } else if (panel === "menu") {
    panelEl = (
      <div className="panel menu-panel island" role="menu" aria-label="Dock menu">
        <span className="menu-title">Islands Dock</span>
        {update && (
          <button
            className="menu-item update-item"
            role="menuitem"
            disabled={updating}
            onClick={startUpdate}
          >
            {updating ? `Updating to ${update.version}…` : `Update to ${update.version}`}
          </button>
        )}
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
        {groupTasks(tasks).map(([heading, items]) => (
          <Fragment key={heading}>
            <span className="menu-subtitle">{heading}</span>
            {items.map((t) => (
              <button
                key={`${t.file}#${t.index}`}
                className="menu-item small-item jump-item"
                role="menuitem"
                title={t.name}
                onClick={() => {
                  api.runJumpTask(t).catch((err) => api.logMessage(`jump task failed: ${err}`));
                  openPanel(null);
                }}
              >
                {t.icon || icons[t.target] ? <img src={t.icon ?? icons[t.target]} alt="" /> : <span className="jump-blank" />}
                <span>{t.name}</span>
              </button>
            ))}
            <span className="menu-sep" />
          </Fragment>
        ))}
        {jump.length > 0 && (
          <>
            <span className="menu-subtitle">Recent</span>
            {jump.map((j) => (
              <button
                key={j.path}
                className="menu-item small-item jump-item"
                role="menuitem"
                title={j.path}
                onClick={() => {
                  api.openWith(e.programPath, j.path);
                  openPanel(null);
                }}
              >
                {icons[j.path] ? <img src={icons[j.path]} alt="" /> : <span className="jump-blank" />}
                <span>{j.name}</span>
              </button>
            ))}
            <span className="menu-sep" />
          </>
        )}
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
            {e.folder ? "Open in Explorer" : "Open new window"}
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
  } else if (panel === "recyclemenu") {
    const items = bin.state?.items ?? 0;
    panelEl = (
      <div className="panel anchored menu-panel island" role="menu" aria-label="Recycle Bin options" style={anchoredStyle("recyclemenu")}>
        <span className="menu-title">Recycle Bin</span>
        <span className="menu-subtitle">
          {items > 0 ? `${items} item${items === 1 ? "" : "s"}, ${fmtBytes(bin.state?.bytes ?? 0)}` : "Empty"}
        </span>
        <button
          className="menu-item"
          role="menuitem"
          onClick={() => {
            openPanel(null);
            api.launch("shell:RecycleBinFolder").catch((err) => api.logMessage(`open recycle bin failed: ${err}`));
          }}
        >
          Open
        </button>
        <button
          className="menu-item danger"
          role="menuitem"
          disabled={items === 0}
          onClick={() => {
            openPanel(null);
            // Windows asks "Are you sure?" itself.
            api
              .emptyRecycleBin()
              .catch((err) => api.logMessage(`empty recycle bin failed: ${err}`))
              .finally(bin.refresh);
          }}
        >
          Empty Recycle Bin
        </button>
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
  } else if (panel === "stack" && menuEntry?.folder) {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label={menuEntry.name} style={anchoredStyle("stack")}>
        <FolderPanel folder={menuEntry.folder} name={menuEntry.name} icons={icons} wantIcons={want} close={closePanel} />
      </div>
    );
  } else if (panel === "games") {
    panelEl = <GamesPanel close={closePanel} icons={icons} wantIcons={want} />;
  } else if (panel === "update" && update) {
    const firstLine = (update.body ?? "")
      .split("\n")
      .map((l) => l.replace(/[*#`>_-]/g, "").trim())
      .find((l) => l.length > 0);
    panelEl = (
      <div className="panel anchored widget-panel island update-card" role="dialog" aria-label="Update available" style={anchoredStyle("update")}>
        <div className="widget-panel-body">
          <div className="update-head">
            <span className="update-badge" aria-hidden="true">
              <Icon name="download" />
            </span>
            <span className="update-text">
              <span className="strong">Update available</span>
              <span className="muted small">
                Islands Dock {update.version} is ready (you have {update.currentVersion})
              </span>
            </span>
          </div>
          {firstLine && <span className="small update-notes">{firstLine}</span>}
          <div className="update-actions">
            <button
              className="pill-btn"
              disabled={updating}
              onClick={() => {
                try {
                  localStorage.setItem(DISMISSED_UPDATE_KEY, update.version);
                } catch {
                  /* fine: it'll just ask again next time */
                }
                openPanel(null);
              }}
            >
              Later
            </button>
            <button className="pill-btn accent" disabled={updating} onClick={startUpdate}>
              {updating ? "Updating…" : "Update now"}
            </button>
          </div>
          {updating && <span className="muted small">Downloading. The dock will restart on the new version in a moment.</span>}
        </div>
      </div>
    );
  } else if (panel === "wifi") {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label="Wi-Fi" style={anchoredStyle("wifi")}>
        <WifiPanel wifi={wifi} refresh={refreshWifi} />
      </div>
    );
  } else if (panel === "quick") {
    panelEl = (
      <div className="panel anchored widget-panel island" role="dialog" aria-label="Quick settings" style={anchoredStyle("quick")}>
        <QuickPanel close={closePanel} />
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
      ) : id === "cpu" || id === "ram" || id === "temp" || id === "storage" ? (
        <SystemPanel stats={stats} history={history} tempUnit={settings.tempUnit} />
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
