// Gaming: the game library panel, and the stats pill shown in a corner during full-screen games.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  type Blocker,
  type Companion,
  type Game,
  type GameModeState,
  type GamePrefs,
  type GpuStats,
  type RunningApp,
  type SystemStats,
} from "./api";
import { Icon } from "./icons";
import { useSettings } from "./settings";

// ---------- game library ----------

let cachedGames: Game[] | null = null; // the list barely changes; keep it between openings
let cachedPrefs: Record<string, GamePrefs> = {};

function Cover({ g, icon }: { g: Game; icon?: string }) {
  const sources = useMemo(() => [g.art && convertFileSrc(g.art), g.artUrl].filter((s): s is string => !!s), [g]);
  const [i, setI] = useState(0);
  if (i < sources.length) {
    return <img className="game-cover" src={sources[i]} alt="" draggable={false} onError={() => setI(i + 1)} />;
  }
  // No cover art: the game's own icon on a tile, with its name.
  return (
    <span className="game-cover game-cover-blank">
      {icon ? <img src={icon} alt="" /> : <Icon name="gamepad" />}
      <span>{g.name}</span>
    </span>
  );
}

/** Set while a Windows file picker is open, so the dock doesn't close the panel when it loses focus. */
export const pickerOpen = { current: false };

async function withPicker<T>(f: () => Promise<T>): Promise<T> {
  pickerOpen.current = true;
  try {
    return await f();
  } finally {
    setTimeout(() => (pickerOpen.current = false), 300);
  }
}

const STORES = ["Steam", "Epic", "Ubisoft", "EA", "Battle.net", "Added by you"];
const NO_PREFS: GamePrefs = { favourite: false, hidden: false, open: [], close: [] };

/** "412 h", "45 min", or "" if never played. */
function playtime(minutes: number) {
  if (minutes <= 0) return "";
  if (minutes < 60) return `${minutes} min`;
  return `${Math.round(minutes / 60).toLocaleString("en-AU")} h`;
}

/** "today", "3 days ago", "last week"… or "" if unknown. */
function ago(unix: number) {
  if (!unix) return "";
  const days = Math.floor((Date.now() / 1000 - unix) / 86400);
  if (days <= 0) return "today";
  if (days === 1) return "yesterday";
  if (days < 7) return `${days} days ago`;
  if (days < 14) return "last week";
  if (days < 60) return `${Math.floor(days / 7)} weeks ago`;
  if (days < 365) return `${Math.floor(days / 30)} months ago`;
  return "over a year ago";
}

function tileMeta(g: Game) {
  const parts = [playtime(g.minutes), ago(g.lastPlayed) || g.store].filter(Boolean);
  return parts.join(" · ");
}

type Menu = { game: Game; x: number; y: number };

export function GamesPanel({
  close,
  icons,
  wantIcons,
}: {
  close: () => void;
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
}) {
  const [games, setGames] = useState<Game[] | null>(cachedGames);
  const [prefs, setPrefs] = useState<Record<string, GamePrefs>>(cachedPrefs);
  const [q, setQ] = useState("");
  const [store, setStore] = useState<string | null>(null);
  const [showHidden, setShowHidden] = useState(false);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLDivElement>(null);

  const load = useCallback(() => {
    api.listGames().then((g) => {
      cachedGames = g;
      setGames(g);
      wantIcons(g.filter((x) => !x.art && !x.artUrl && x.icon).map((x) => x.icon!));
    });
    api.gamePrefs().then((p) => {
      cachedPrefs = p;
      setPrefs(p);
    });
  }, [wantIcons]);

  useEffect(() => {
    input.current?.focus();
    load();
    const un = listen("games-changed", load);
    return () => {
      un.then((f) => f());
    };
  }, [load]);

  const prefsOf = (id: string) => prefs[id] ?? NO_PREFS;
  const savePrefs = (id: string, p: GamePrefs) => {
    setPrefs((all) => ({ ...all, [id]: p })); // show it straight away
    api.setGamePrefs(id, p).then((all) => {
      cachedPrefs = all;
      setPrefs(all);
    });
  };

  const all = games ?? [];
  const hiddenCount = all.filter((g) => prefsOf(g.id).hidden).length;
  const storesHere = STORES.filter((s) => all.some((g) => g.store === s));
  const shown = useMemo(() => {
    const t = q.trim().toLowerCase();
    return all.filter(
      (g) =>
        (!t || g.name.toLowerCase().includes(t)) &&
        (!store || g.store === store) &&
        !!prefsOf(g.id).hidden === showHidden,
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games, prefs, q, store, showHidden]);
  const favourites = showHidden ? [] : shown.filter((g) => prefsOf(g.id).favourite);
  const rest = showHidden ? shown : shown.filter((g) => !prefsOf(g.id).favourite);

  const play = (g: Game) => {
    api.launch(g.launch);
    close();
  };

  const addGame = async () => {
    const id = await withPicker(() => api.addManualGame());
    if (id) {
      setStore(null);
      setShowHidden(false);
      load();
    }
  };

  const openMenu = (e: React.MouseEvent, g: Game) => {
    e.preventDefault();
    const box = panel.current?.getBoundingClientRect();
    if (!box) return;
    // Keep the menu inside the panel.
    const x = Math.min(e.clientX - box.left, box.width - 250);
    const y = Math.min(e.clientY - box.top, box.height - 330);
    setMenu({ game: g, x: Math.max(8, x), y: Math.max(8, y) });
  };

  const tile = (g: Game) => (
    <button
      key={g.id}
      className={"game-tile" + (menu?.game.id === g.id ? " menu-open" : "")}
      onClick={() => play(g)}
      onContextMenu={(e) => openMenu(e, g)}
      title={`${g.name} (${g.store})`}
    >
      <Cover g={g} icon={g.icon ? icons[g.icon] : undefined} />
      <span className="game-name">{g.name}</span>
      <span className="game-store">{tileMeta(g)}</span>
    </button>
  );

  const editingGame = editing ? all.find((g) => g.id === editing) : undefined;

  return (
    <div
      ref={panel}
      className="panel games-panel island"
      role="dialog"
      aria-label="Games"
      onClick={() => menu && setMenu(null)}
      onKeyDown={(e) => {
        if (e.key !== "Escape") return;
        // Escape steps back one level before it closes the panel.
        if (menu || editing) {
          e.stopPropagation();
          menu ? setMenu(null) : setEditing(null);
        }
      }}
    >
      {editingGame ? (
        <CompanionEditor
          game={editingGame}
          icon={editingGame.icon ? icons[editingGame.icon] : undefined}
          prefs={prefsOf(editingGame.id)}
          save={(p) => savePrefs(editingGame.id, p)}
          back={() => setEditing(null)}
          icons={icons}
          wantIcons={wantIcons}
        />
      ) : (
        <>
          <div className="games-head">
            <label className="search">
              <Icon name="search" />
              <span className="sr-only">Search games</span>
              <input
                ref={input}
                value={q}
                placeholder="Search your games"
                onChange={(e) => setQ(e.target.value)}
                onKeyDown={(e) => {
                  const first = favourites[0] ?? rest[0];
                  if (e.key === "Enter" && first) play(first);
                }}
              />
            </label>
            <span className="muted small games-count">{games ? `${shown.length} games` : "Finding games…"}</span>
            <button className="games-add" onClick={addGame}>
              <Icon name="plus" />
              Add game
            </button>
          </div>
          <div className="games-chips" role="group" aria-label="Show games from">
            <button className={"games-chip" + (store === null ? " on" : "")} onClick={() => setStore(null)}>
              All
            </button>
            {storesHere.map((s) => (
              <button key={s} className={"games-chip" + (store === s ? " on" : "")} onClick={() => setStore(store === s ? null : s)}>
                {s}
              </button>
            ))}
            {(hiddenCount > 0 || showHidden) && (
              <button className={"games-chip quiet" + (showHidden ? " on" : "")} onClick={() => setShowHidden(!showHidden)}>
                <Icon name={showHidden ? "eye" : "eyeOff"} />
                {showHidden ? "Back to your games" : `${hiddenCount} hidden`}
              </button>
            )}
          </div>
          <div className="games-scroll">
            {favourites.length > 0 && (
              <>
                <div className="games-section">
                  <Icon name="starFilled" />
                  Favourites
                </div>
                <div className="games-grid">{favourites.map(tile)}</div>
                <div className="games-section">{showHidden ? "Hidden" : "Everything else"}</div>
              </>
            )}
            {showHidden && <div className="games-section">Hidden games stay out of your library until you show them again.</div>}
            <div className="games-grid">{rest.map(tile)}</div>
            {games && shown.length === 0 && <span className="muted small">No games match.</span>}
          </div>
        </>
      )}

      {menu && (
        <GameMenu
          menu={menu}
          prefs={prefsOf(menu.game.id)}
          done={() => setMenu(null)}
          play={() => play(menu.game)}
          save={(p) => savePrefs(menu.game.id, p)}
          companions={() => setEditing(menu.game.id)}
          removed={load}
        />
      )}
    </div>
  );
}

function GameMenu({
  menu,
  prefs,
  done,
  play,
  save,
  companions,
  removed,
}: {
  menu: Menu;
  prefs: GamePrefs;
  done: () => void;
  play: () => void;
  save: (p: GamePrefs) => void;
  companions: () => void;
  removed: () => void;
}) {
  const g = menu.game;
  const count = prefs.open.length + prefs.close.length;
  const steamId = g.id.startsWith("steam:") ? g.id.slice(6) : null;
  const item = (icon: string, label: React.ReactNode, act: () => void, extra = "") => (
    <button
      className={"menu-item small-item game-menu-item " + extra}
      onClick={(e) => {
        e.stopPropagation();
        done();
        act();
      }}
    >
      <Icon name={icon} />
      {label}
    </button>
  );
  return (
    <div className="game-menu" style={{ left: menu.x, top: menu.y }} role="menu" onClick={(e) => e.stopPropagation()}>
      {item("play", "Play", play)}
      {item(prefs.favourite ? "starFilled" : "star", prefs.favourite ? "Remove from favourites" : "Add to favourites", () =>
        save({ ...prefs, favourite: !prefs.favourite }),
      )}
      {item(
        "apps",
        <>
          Companion apps…{count > 0 && <span className="game-menu-count">{count}</span>}
        </>,
        companions,
      )}
      {g.dir && item("folder", "Open install folder", () => api.launch(g.dir!))}
      {steamId && item("external", "Store page", () => api.launch(`steam://store/${steamId}`))}
      <div className="menu-sep" />
      {item(prefs.hidden ? "eye" : "eyeOff", prefs.hidden ? "Show in library" : "Hide from library", () =>
        save({ ...prefs, hidden: !prefs.hidden, favourite: prefs.hidden ? prefs.favourite : false }),
      )}
      {g.id.startsWith("manual:") &&
        item("trash", "Remove from library", () => api.removeManualGame(g.id).then(removed), "danger")}
    </div>
  );
}

function Switch({ on, label, set, hint }: { on: boolean; label: string; set: (v: boolean) => void; hint?: string }) {
  return (
    <button className={"companion-tag" + (on ? " on" : "")} aria-pressed={on} title={hint} onClick={() => set(!on)}>
      {label}
    </button>
  );
}

function CompanionEditor({
  game,
  icon,
  prefs,
  save,
  back,
  icons,
  wantIcons,
}: {
  game: Game;
  icon?: string;
  prefs: GamePrefs;
  save: (p: GamePrefs) => void;
  back: () => void;
  icons: Record<string, string>;
  wantIcons: (t: string[]) => void;
}) {
  const [running, setRunning] = useState<RunningApp[] | null>(null);

  // Icons for the apps listed here (and in the running-apps picker).
  useEffect(() => {
    wantIcons([...prefs.open.map((c) => c.path), ...prefs.close.map((b) => b.path), ...(running ?? []).map((r) => r.path)]);
  }, [prefs, running, wantIcons]);

  const setOpen = (i: number, c: Partial<Companion>) =>
    save({ ...prefs, open: prefs.open.map((x, j) => (j === i ? { ...x, ...c } : x)) });
  const setClose = (i: number, b: Partial<Blocker>) =>
    save({ ...prefs, close: prefs.close.map((x, j) => (j === i ? { ...x, ...b } : x)) });

  const addOpen = async () => {
    const picked = await withPicker(() => api.pickCompanion());
    if (picked && !prefs.open.some((c) => c.path.toLowerCase() === picked.path.toLowerCase())) {
      save({ ...prefs, open: [...prefs.open, { ...picked, admin: false, closeAfter: true }] });
    }
  };
  const addClose = (r: RunningApp) => {
    if (!prefs.close.some((b) => b.path.toLowerCase() === r.path.toLowerCase())) {
      save({ ...prefs, close: [...prefs.close, { path: r.path, name: r.name, reopen: true }] });
    }
    setRunning(null);
  };

  const appIcon = (path: string) =>
    icons[path] ? <img className="companion-icon" src={icons[path]} alt="" /> : <span className="companion-icon blank" />;

  return (
    <div className="companions">
      <div className="companions-head">
        <button className="round companions-back" aria-label="Back to your games" onClick={back}>
          <Icon name="back" />
        </button>
        <span className="companions-cover">
          <Cover g={game} icon={icon} />
        </span>
        <span className="companions-title">
          <span className="companions-name">{game.name}</span>
          <span className="muted small">Companion apps · {game.store}</span>
        </span>
      </div>

      <div className="companions-body">
        <div className="games-section">
          <Icon name="play" />
          Open while playing
        </div>
        {prefs.open.map((c, i) => (
          <div className="companion-row" key={c.path}>
            {appIcon(c.path)}
            <span className="companion-name" title={c.path}>
              {c.name}
            </span>
            <Switch
              on={c.admin}
              label="Admin"
              hint="Run as administrator. Windows asks for permission each time."
              set={(admin) => setOpen(i, { admin, closeAfter: admin ? false : c.closeAfter })}
            />
            {c.admin ? (
              <span className="companion-tag disabled" title="Windows doesn't let the dock close an app running as administrator.">
                Stays open
              </span>
            ) : (
              <Switch
                on={c.closeAfter}
                label="Close after"
                hint="Close it when you quit the game."
                set={(closeAfter) => setOpen(i, { closeAfter })}
              />
            )}
            <button
              className="round companion-remove"
              aria-label={`Remove ${c.name}`}
              onClick={() => save({ ...prefs, open: prefs.open.filter((_, j) => j !== i) })}
            >
              <Icon name="close" />
            </button>
          </div>
        ))}
        <button className="companion-add" onClick={addOpen}>
          <Icon name="plus" />
          Add an app, shortcut or script
        </button>

        <div className="games-section">
          <Icon name="stop" />
          Close while playing
        </div>
        {prefs.close.map((b, i) => (
          <div className="companion-row" key={b.path}>
            {appIcon(b.path)}
            <span className="companion-name" title={b.path}>
              {b.name}
            </span>
            <Switch on={b.reopen} label="Reopen after" hint="Open it again when you quit the game." set={(reopen) => setClose(i, { reopen })} />
            <button
              className="round companion-remove"
              aria-label={`Remove ${b.name}`}
              onClick={() => save({ ...prefs, close: prefs.close.filter((_, j) => j !== i) })}
            >
              <Icon name="close" />
            </button>
          </div>
        ))}
        {running ? (
          <div className="companion-picker">
            <div className="companion-picker-head">
              <span className="muted small">Running now, biggest memory users first</span>
              <button className="companion-tag" onClick={() => setRunning(null)}>
                Cancel
              </button>
            </div>
            {running.length === 0 && <span className="muted small">Looking…</span>}
            {running.map((r) => (
              <button className="companion-pick" key={r.path} onClick={() => addClose(r)} title={r.path}>
                {appIcon(r.path)}
                <span className="companion-name">{r.name}</span>
                <span className="muted small">{r.mb >= 1024 ? `${(r.mb / 1024).toFixed(1)} GB` : `${r.mb} MB`}</span>
              </button>
            ))}
          </div>
        ) : (
          <button
            className="companion-add"
            onClick={() => {
              setRunning([]);
              api.runningApps().then(setRunning);
            }}
          >
            <Icon name="plus" />
            Add a running app
          </button>
        )}
      </div>

      <p className="companions-note muted small">
        These run whenever {game.name} is on screen full screen, however you launched it, and undo when the game closes. Apps
        set to Admin show a Windows permission prompt.
      </p>
    </div>
  );
}

// ---------- in-game stats pill (its own window) ----------

function useEvery(fn: () => void, ms: number, on: boolean) {
  const ref = useRef(fn);
  ref.current = fn;
  useEffect(() => {
    if (!on) return;
    ref.current();
    const id = setInterval(() => ref.current(), ms);
    return () => clearInterval(id);
  }, [ms, on]);
}

export function GamePill() {
  const [settings] = useSettings(); // also applies the theme to this window
  const [mode, setMode] = useState<GameModeState>({ active: false, name: "", exe: "" });
  const [gpu, setGpu] = useState<GpuStats | null>(null);
  const [sys, setSys] = useState<SystemStats | null>(null);
  const [held, setHeld] = useState(0);
  const [now, setNow] = useState(new Date());
  const [note, setNote] = useState<string | null>(null);
  const noteTimer = useRef<number | undefined>(undefined);
  const active = useRef(false);

  useEffect(() => {
    api.gameModeState().then((m) => {
      active.current = m.active;
      setMode(m);
    });
    const subs = [
      listen<GameModeState>("game-mode", (e) => {
        if (e.payload.active && !active.current) setHeld(0); // new session, fresh count
        active.current = e.payload.active;
        setMode(e.payload);
      }),
      // Apps asking for attention while you play: count them instead of interrupting.
      listen("window-flash", () => {
        if (active.current) setHeld((n) => n + 1);
      }),
      // What the game's companion rules just did ("Siege · opened stats.cc · closed Docker").
      listen<string>("game-companions", (e) => {
        setNote(e.payload);
        clearTimeout(noteTimer.current);
        noteTimer.current = window.setTimeout(() => setNote(null), 8000);
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((f) => f()));
    };
  }, []);

  useEvery(
    () => {
      api.gpuStats().then(setGpu);
      api.systemStats().then(setSys);
      setNow(new Date());
    },
    2000,
    mode.active,
  );

  const right = settings.gamePillCorner.endsWith("right");
  const time = now.toLocaleTimeString("en-AU", { hour: "numeric", minute: "2-digit", hourCycle: settings.clock24h ? "h23" : "h12" });
  const ram = sys ? Math.round((sys.ramUsed / sys.ramTotal) * 100) : null;

  return (
    <div className={"pill-wrap" + (right ? " right" : "")}>
      {mode.active && note && (
        <div className="game-pill island pill-note">
          <span className="pill-note-dot" />
          <span>{note}</span>
        </div>
      )}
      {mode.active && !note && (
        <div className="game-pill island">
          <span className="pill-game">
            <Icon name="gamepad" />
            <span>{mode.name}</span>
          </span>
          {gpu && (
            <span className="pill-stat">
              <span className="pill-label">GPU</span>
              <span className={gpu.temp >= 83 ? "pill-hot" : ""}>{gpu.temp}°</span>
              <span className="pill-dim">{gpu.load}%</span>
            </span>
          )}
          {sys && (
            <span className="pill-stat">
              <span className="pill-label">CPU</span>
              {Math.round(sys.cpu)}%
            </span>
          )}
          {ram !== null && (
            <span className="pill-stat">
              <span className="pill-label">RAM</span>
              {ram}%
            </span>
          )}
          <span className="pill-stat pill-time">{time}</span>
          {held > 0 && (
            <span className="pill-held" title="Apps that wanted your attention while you played">
              <Icon name="bell" />
              {held}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
