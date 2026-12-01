// Gaming: the game library panel, and the stats pill shown in a corner during full-screen games.
import { useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { api, type Game, type GameModeState, type GpuStats, type SystemStats } from "./api";
import { Icon } from "./icons";
import { useSettings } from "./settings";

// ---------- game library ----------

let cachedGames: Game[] | null = null; // the list barely changes; keep it between openings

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
  const [q, setQ] = useState("");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    input.current?.focus();
    api.listGames().then((g) => {
      cachedGames = g;
      setGames(g);
      wantIcons(g.filter((x) => !x.art && !x.artUrl && x.icon).map((x) => x.icon!));
    });
  }, [wantIcons]);

  const shown = useMemo(() => {
    const t = q.trim().toLowerCase();
    return (games ?? []).filter((g) => !t || g.name.toLowerCase().includes(t));
  }, [games, q]);

  const play = (g: Game) => {
    api.launch(g.launch);
    close();
  };

  return (
    <div className="panel games-panel island" role="dialog" aria-label="Games">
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
              if (e.key === "Enter" && shown[0]) play(shown[0]);
            }}
          />
        </label>
        <span className="muted small games-count">{games ? `${shown.length} games` : "Finding games…"}</span>
      </div>
      <div className="games-grid">
        {shown.map((g) => (
          <button key={g.id} className="game-tile" onClick={() => play(g)} title={`${g.name} (${g.store})`}>
            <Cover g={g} icon={g.icon ? icons[g.icon] : undefined} />
            <span className="game-name">{g.name}</span>
            <span className="game-store">{g.store}</span>
          </button>
        ))}
        {games && shown.length === 0 && <span className="muted small">No games match.</span>}
      </div>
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
      {mode.active && (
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
