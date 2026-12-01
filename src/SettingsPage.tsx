// The settings window. Every change is saved straight away and the dock updates live.
import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getVersion } from "@tauri-apps/api/app";
import { checkUpdate, installUpdate } from "./updates";
import type { Update } from "@tauri-apps/plugin-updater";
import { listen } from "@tauri-apps/api/event";
import { api, folderPin, loadIcons, type Pin, type StartApp } from "./api";
import { AppIcon } from "./App";
import { Icon } from "./icons";
import { applySettings, DEFAULT_SETTINGS, saveSettings, THEMES, type Settings } from "./settings";

const ACCENTS = ["#ff7a59", "#f5c542", "#b6e36b", "#4fd1c5", "#7cc4ff", "#a78bfa", "#ff6b9a", "#f4f1ea"];

const SECTIONS = [
  ["look", "Look"],
  ["size", "Size & spacing"],
  ["items", "What's on the dock"],
  ["icons", "App icons"],
  ["pins", "Pinned apps"],
  ["widgets", "Widgets"],
  ["gaming", "Gaming"],
  ["clock", "Clock"],
  ["behaviour", "Behaviour"],
] as const;

/** "Check for updates now", and "Update now" right here when there is one. */
function UpdateCheck() {
  const [status, setStatus] = useState<string>("");
  const [version, setVersion] = useState("");
  const [found, setFound] = useState<Update | null>(null);
  const [installing, setInstalling] = useState(false);
  useEffect(() => {
    getVersion().then(setVersion);
  }, []);
  return (
    <Row label="Version" hint={`You're on ${version || "…"}`}>
      {status && <span className="s-hint">{status}</span>}
      {found ? (
        <button
          className="s-btn s-btn-accent"
          disabled={installing}
          onClick={() => {
            setInstalling(true);
            setStatus(`Downloading ${found.version}. The dock restarts on it in a moment.`);
            installUpdate(found).catch((e) => {
              setInstalling(false);
              setStatus(`Update failed: ${e}`);
            });
          }}
        >
          {installing ? "Updating…" : `Update to ${found.version}`}
        </button>
      ) : (
        <button
          className="s-btn"
          onClick={() => {
            setStatus("Checking…");
            checkUpdate()
              .then((u) => {
                setFound(u);
                setStatus(u ? `${u.version} is available` : "You're up to date");
              })
              .catch(() => setStatus("Couldn't reach GitHub"));
          }}
        >
          Check for updates
        </button>
      )}
    </Row>
  );
}

type Place = { name: string; admin1?: string; country?: string; latitude: number; longitude: number };

/** City search for the weather widget (Open-Meteo's free geocoder). */
function WeatherPlace({ s, update }: { s: Settings; update: (p: Partial<Settings>) => void }) {
  const [q, setQ] = useState("");
  const [results, setResults] = useState<Place[] | null>(null);
  const search = () => {
    if (!q.trim()) return;
    fetch(`https://geocoding-api.open-meteo.com/v1/search?count=6&name=${encodeURIComponent(q.trim())}`)
      .then((r) => r.json())
      .then((d) => setResults(d.results ?? []))
      .catch(() => setResults([]));
  };
  return (
    <div className="s-row s-place">
      <div className="s-row-text">
        <span className="s-label">Weather location</span>
        <span className="s-hint">{s.weatherPlace ? `Showing ${s.weatherPlace}` : "Not set yet"}</span>
      </div>
      <div className="s-place-control">
        <form
          className="s-search small"
          onSubmit={(e) => {
            e.preventDefault();
            search();
          }}
        >
          <label className="sr-only" htmlFor="place">
            City
          </label>
          <input id="place" value={q} placeholder="Type a city" onChange={(e) => setQ(e.target.value)} />
          <button className="s-btn" type="submit">
            Find
          </button>
        </form>
        {results && results.length === 0 && <span className="s-hint">No places found.</span>}
        {results && results.length > 0 && (
          <div className="s-place-results">
            {results.map((p) => {
              const label = [p.name, p.admin1, p.country].filter(Boolean).join(", ");
              return (
                <button
                  key={`${p.latitude},${p.longitude}`}
                  className="s-place-result"
                  onClick={() => {
                    update({ weatherPlace: p.name, weatherLat: p.latitude, weatherLon: p.longitude });
                    setResults(null);
                    setQ("");
                  }}
                >
                  {label}
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

/** "Back up settings…" / "Restore from backup…" with the result next to them. */
function BackupRow({ onRestored }: { onRestored: (s: Settings) => void }) {
  const [status, setStatus] = useState("");
  const [busy, setBusy] = useState(false);
  const run = async (job: () => Promise<string | null>) => {
    setBusy(true);
    setStatus("");
    try {
      const msg = await job();
      if (msg) setStatus(msg);
    } catch (e) {
      setStatus(typeof e === "string" ? e : "Something went wrong. Try again.");
    } finally {
      setBusy(false);
    }
  };
  const backup = () =>
    run(async () => {
      const path = await api.backupSettings();
      return path ? `Saved to ${path.split("\\").pop()}` : null;
    });
  const restore = () =>
    run(async () => {
      const r = await api.restoreSettingsBackup();
      if (!r) return null;
      onRestored({ ...DEFAULT_SETTINGS, ...r.settings });
      return `Restored your settings and ${r.pins} pinned item${r.pins === 1 ? "" : "s"}`;
    });
  return (
    // The result replaces the description, so the buttons never get squeezed.
    <Row label="Backup" hint={status || "Save your settings and pinned apps to a file, or bring them back from one."}>
      <span className="sr-only" role="status">
        {status}
      </span>
      <button className="s-btn" disabled={busy} onClick={backup}>
        Back up settings…
      </button>
      <button className="s-btn" disabled={busy} onClick={restore}>
        Restore from backup…
      </button>
    </Row>
  );
}

// ---------- controls ----------

function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="s-row">
      <div className="s-row-text">
        <span className="s-label">{label}</span>
        {hint && <span className="s-hint">{hint}</span>}
      </div>
      <div className="s-row-control">{children}</div>
    </div>
  );
}

function Toggle({ label, hint, checked, onChange }: { label: string; hint?: string; checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <label className="s-row s-toggle-row">
      <span className="s-row-text">
        <span className="s-label">{label}</span>
        {hint && <span className="s-hint">{hint}</span>}
      </span>
      <input type="checkbox" className="s-switch" checked={checked} onChange={(e) => onChange(e.target.checked)} />
    </label>
  );
}

function Slider({
  label,
  hint,
  value,
  min,
  max,
  step = 1,
  unit = "px",
  onChange,
}: {
  label: string;
  hint?: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  onChange: (v: number) => void;
}) {
  return (
    <Row label={label} hint={hint}>
      <input
        type="range"
        className="s-range"
        min={min}
        max={max}
        step={step}
        value={value}
        aria-label={label}
        onChange={(e) => onChange(Number(e.target.value))}
      />
      <span className="s-value">
        {value}
        {unit}
      </span>
    </Row>
  );
}

function Segmented<T extends string>({ value, options, onChange, label }: { value: T; options: [T, string][]; onChange: (v: T) => void; label: string }) {
  return (
    <div className="s-seg" role="radiogroup" aria-label={label}>
      {options.map(([v, text]) => (
        <button key={v} role="radio" aria-checked={value === v} className={value === v ? "on" : ""} onClick={() => onChange(v)}>
          {text}
        </button>
      ))}
    </div>
  );
}

// ---------- pinned apps ----------

const FOLDER_CHOICES = [
  ["downloads", "Downloads"],
  ["documents", "Documents"],
  ["desktop", "Desktop"],
  ["pictures", "Pictures"],
] as const;

function PinsEditor() {
  const [pins, setPins] = useState<Pin[]>([]);
  const [icons, setIcons] = useState<Record<string, string>>({});
  const [adding, setAdding] = useState(false);
  const [addingFolder, setAddingFolder] = useState(false);
  const [startApps, setStartApps] = useState<StartApp[]>([]);
  const [q, setQ] = useState("");

  // Ask for each icon once (loadIcons retries the ones Windows wasn't ready with).
  const requested = useRef(new Set<string>());
  const want = (targets: string[]) => {
    const fresh = targets.filter((t) => !requested.current.has(t));
    fresh.forEach((t) => requested.current.add(t));
    loadIcons(fresh, 64, (got) => setIcons((o) => ({ ...o, ...got })));
  };

  useEffect(() => {
    const load = () => api.getPins().then(setPins);
    load();
    // e.g. after restoring a backup
    const un = listen("pins-changed", load);
    return () => {
      un.then((f) => f());
    };
  }, []);
  useEffect(() => {
    want(pins.map((p) => p.target).filter((t): t is string => !!t));
  }, [pins]); // eslint-disable-line react-hooks/exhaustive-deps

  const commit = (next: Pin[]) => {
    setPins(next);
    api.savePins(next);
  };
  const move = (i: number, by: number) => {
    const j = i + by;
    if (j < 0 || j >= pins.length) return;
    const next = [...pins];
    [next[i], next[j]] = [next[j], next[i]];
    commit(next);
  };

  const openAdd = () => {
    setAdding(true);
    if (!startApps.length) api.listStartApps().then(setStartApps);
  };
  const candidates = useMemo(() => {
    const t = q.trim().toLowerCase();
    const pinned = new Set(pins.map((p) => p.name.toLowerCase()));
    return startApps.filter((a) => !pinned.has(a.name.toLowerCase()) && (!t || a.name.toLowerCase().includes(t))).slice(0, 40);
  }, [startApps, q, pins]);
  useEffect(() => {
    if (adding) want(candidates.map((a) => a.target));
  }, [adding, candidates]); // eslint-disable-line react-hooks/exhaustive-deps

  const add = async (a: StartApp) => {
    const pin = await api.pinFromShortcut(a.target);
    commit([...pins, pin]);
  };
  const addFolder = (path: string) => {
    setAddingFolder(false);
    if (pins.some((p) => p.folder?.toLowerCase() === path.toLowerCase())) return;
    commit([...pins, folderPin(path)]);
  };

  return (
    <div className="s-card">
      <ul className="s-pins">
        {pins.map((p, i) => (
          <li key={p.name + i} className="s-pin">
            <AppIcon name={p.name} src={p.target ? icons[p.target] : undefined} size={36} />
            <span className="s-pin-name">
              {p.name}
              {p.folder && p.target && <span className="s-hint"> — folder</span>}
              {!p.target && <span className="s-hint"> — not found on this PC</span>}
            </span>
            <button className="s-icon-btn" aria-label={`Move ${p.name} left`} disabled={i === 0} onClick={() => move(i, -1)}>
              <Icon name="up" />
            </button>
            <button className="s-icon-btn" aria-label={`Move ${p.name} right`} disabled={i === pins.length - 1} onClick={() => move(i, 1)}>
              <Icon name="down" />
            </button>
            <button className="s-icon-btn danger" aria-label={`Unpin ${p.name}`} onClick={() => commit(pins.filter((_, k) => k !== i))}>
              <Icon name="close" />
            </button>
          </li>
        ))}
      </ul>
      {addingFolder && (
        <div className="s-add" role="group" aria-label="Pin a folder">
          <span className="s-hint">Clicking a folder on the dock shows its newest files.</span>
          <div className="s-actions">
            {FOLDER_CHOICES.map(([id, label]) => (
              <button key={id} className="s-btn" onClick={() => api.knownFolder(id).then((p) => p && addFolder(p))}>
                {label}
              </button>
            ))}
            <button className="s-btn" onClick={() => api.pickFolder().then((p) => p && addFolder(p))}>
              Choose a folder…
            </button>
            <button className="s-btn danger" onClick={() => setAddingFolder(false)}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {!adding ? (
        !addingFolder && (
          <div className="s-actions">
            <button className="s-btn" onClick={openAdd}>
              <Icon name="plus" /> Pin an app
            </button>
            <button className="s-btn" onClick={() => setAddingFolder(true)}>
              <Icon name="plus" /> Pin a folder
            </button>
          </div>
        )
      ) : (
        <div className="s-add">
          <label className="s-search">
            <Icon name="search" />
            <span className="sr-only">Search apps to pin</span>
            <input autoFocus value={q} placeholder="Search your apps" onChange={(e) => setQ(e.target.value)} />
            <button className="s-icon-btn" aria-label="Close" onClick={() => setAdding(false)}>
              <Icon name="close" />
            </button>
          </label>
          <div className="s-add-grid">
            {candidates.map((a) => (
              <button key={a.target} className="s-add-app" onClick={() => add(a)} title={`Pin ${a.name}`}>
                <AppIcon name={a.name} src={icons[a.target]} size={40} />
                <span>{a.name}</span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}

// ---------- page ----------

export default function SettingsPage() {
  const [s, setS] = useState<Settings | null>(null);
  const timer = useRef<number | undefined>(undefined);

  useEffect(() => {
    invoke<Settings>("get_settings").then((v) => setS({ ...DEFAULT_SETTINGS, ...v }));
  }, []);
  useEffect(() => {
    if (s) applySettings(s);
  }, [s]);

  if (!s) return <div className="settings" />;

  const update = (patch: Partial<Settings>) => {
    const next = { ...s, ...patch };
    setS(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => saveSettings(next), 80);
  };

  return (
    <div className="settings">
      <nav className="s-nav" aria-label="Settings sections">
        <div className="s-brand">
          <span className="s-brand-dot" />
          Islands Dock
        </div>
        {SECTIONS.map(([id, name]) => (
          <a key={id} href={`#${id}`} className="s-nav-link">
            {name}
          </a>
        ))}
      </nav>

      <main className="s-main">
        <section id="look">
          <h2>Look</h2>
          <div className="s-card">
            <div className="s-themes-row">
              <span className="s-label">Theme</span>
              <div className="s-themes" role="radiogroup" aria-label="Theme">
                {THEMES.map((t) => (
                  <button
                    key={t.id}
                    role="radio"
                    aria-checked={s.theme === t.id}
                    className={"s-theme" + (s.theme === t.id ? " on" : "")}
                    onClick={() => update({ theme: t.id, accent: t.accent, roundness: t.roundness })}
                  >
                    <span className={"s-theme-preview" + (t.glass ? " glass" : "")} style={{ background: t.bg }} aria-hidden="true">
                      <span
                        className="s-theme-island"
                        style={{
                          background: t.island,
                          borderRadius: 2 + (t.roundness / 100) * 9,
                          boxShadow: t.glow ? `inset 0 0 0 1px rgba(255,255,255,0.18), ${t.glow}` : undefined,
                        }}
                      >
                        <span className="s-theme-dot" style={{ background: t.accent }} />
                        <span className="s-theme-app" />
                        <span className="s-theme-app" />
                        <span className="s-theme-app" />
                      </span>
                      <span className="s-theme-pill" style={{ background: t.pill, borderRadius: 2 + (t.roundness / 100) * 9 }} />
                    </span>
                    <span className="s-theme-name">{t.name}</span>
                  </button>
                ))}
              </div>
            </div>
            <Row label="Accent colour" hint="The launcher button, active-app bar, progress and record label.">
              <div className="s-swatches">
                {ACCENTS.map((c) => (
                  <button
                    key={c}
                    className={"s-swatch" + (s.accent.toLowerCase() === c ? " on" : "")}
                    style={{ background: c }}
                    aria-label={`Accent ${c}`}
                    aria-pressed={s.accent.toLowerCase() === c}
                    onClick={() => update({ accent: c })}
                  />
                ))}
                <label className="s-swatch custom" title="Pick any colour">
                  <span className="sr-only">Custom accent colour</span>
                  <input type="color" value={s.accent} onChange={(e) => update({ accent: e.target.value })} />
                </label>
              </div>
            </Row>
            <Slider label="Roundness" hint="0% gives square-ish corners, 100% full pills." value={s.roundness} min={0} max={100} unit="%" onChange={(roundness) => update({ roundness })} />
            <Slider
              label="Magnify on hover"
              hint="Icons swell under your mouse, like the macOS dock. 0% turns it off."
              value={Math.round((s.magnify - 1) * 100)}
              min={0}
              max={120}
              step={5}
              unit="%"
              onChange={(v) => update({ magnify: 1 + v / 100 })}
            />
            <Toggle label="Spin the record" hint="The vinyl turns while music plays." checked={s.spinVinyl} onChange={(spinVinyl) => update({ spinVinyl })} />
          </div>
        </section>

        <section id="size">
          <h2>Size &amp; spacing</h2>
          <div className="s-card">
            <Slider label="Dock height" value={s.barHeight} min={56} max={110} onChange={(barHeight) => update({ barHeight, iconSize: Math.min(s.iconSize, barHeight - 14) })} />
            <Slider label="Icon size" value={s.iconSize} min={24} max={s.barHeight - 14} onChange={(iconSize) => update({ iconSize })} />
            <Slider label="Gap below the dock" value={s.bottomGap} min={0} max={60} onChange={(bottomGap) => update({ bottomGap })} />
            <Slider label="Gap at the sides" value={s.sideGap} min={0} max={200} onChange={(sideGap) => update({ sideGap })} />
            <Slider label="Space between islands" value={s.islandGap} min={0} max={48} onChange={(islandGap) => update({ islandGap })} />
          </div>
        </section>

        <section id="items">
          <h2>What's on the dock</h2>
          <div className="s-card">
            <Row label="Apps position" hint="Centre puts the launcher and your apps in the middle of the screen.">
              <Segmented
                label="Apps position"
                value={s.appsPosition}
                options={[
                  ["left", "Left"],
                  ["center", "Centre"],
                ]}
                onChange={(appsPosition) => update({ appsPosition })}
              />
            </Row>
            <Toggle label="Open apps that aren't pinned" hint="Shown after a divider, like the Windows taskbar." checked={s.showRunningApps} onChange={(showRunningApps) => update({ showRunningApps })} />
            <Toggle label="Now playing" checked={s.showNowPlaying} onChange={(showNowPlaying) => update({ showNowPlaying })} />
            <Toggle label="System icons" hint="Tray, Wi-Fi, volume and notifications." checked={s.showSystem} onChange={(showSystem) => update({ showSystem })} />
            <Toggle
              label="Microphone button"
              hint="A small mic button next to the volume. Click it to mute or unmute your microphone; it turns solid when muted."
              checked={s.showMicButton}
              onChange={(showMicButton) => update({ showMicButton })}
            />
            <Toggle
              label="Keyboard layout"
              hint="Shows ENG / US or AU. Click it on the dock to switch."
              checked={s.showLanguage}
              onChange={(showLanguage) => update({ showLanguage })}
            />
            <Toggle
              label="Quick settings button"
              hint="Switch Bluetooth on or off, and see whether Night light and Do not disturb are on."
              checked={s.showQuickToggles}
              onChange={(showQuickToggles) => update({ showQuickToggles })}
            />
            <Toggle
              label="Tray icons in the dock"
              hint="The ^ button shows Steam, Discord, Surfshark and other tray icons. Off: it peeks at the Windows tray instead. Takes effect after restarting the dock."
              checked={s.trayIcons}
              onChange={(trayIcons) => update({ trayIcons })}
            />
            <Toggle label="Clock" checked={s.showClock} onChange={(showClock) => update({ showClock })} />
            <Toggle
              label="Show desktop button"
              hint="A slim strip at the far right of the dock. Click it to minimise everything; click again to bring it all back."
              checked={s.showDesktopButton}
              onChange={(showDesktopButton) => update({ showDesktopButton })}
            />
            <Toggle
              label="Virtual desktop dots"
              hint="When you have more than one desktop (Task View), dots show which one you're on. Click a dot to jump to that desktop."
              checked={s.showDesktops}
              onChange={(showDesktops) => update({ showDesktops })}
            />
            <Toggle
              label="Recycle Bin"
              hint="At the end of your apps. Drop files on it to delete them; right-click to empty it."
              checked={s.showRecycleBin}
              onChange={(showRecycleBin) => update({ showRecycleBin })}
            />
          </div>
        </section>

        <section id="icons">
          <h2>App icons</h2>
          <div className="s-card">
            <Toggle label="Show the app's name on hover" checked={s.showLabels} onChange={(showLabels) => update({ showLabels })} />
            <Toggle
              label="Window previews on hover"
              hint="Live thumbnails of an app's open windows. Click one to switch to it."
              checked={s.windowPreviews}
              onChange={(windowPreviews) => update({ windowPreviews })}
            />
            <Toggle
              label="Attention badges"
              hint="A dot and a bounce when an app wants you, like a new Discord message."
              checked={s.showBadges}
              onChange={(showBadges) => update({ showBadges })}
            />
            <Toggle
              label="Taskbar shortcuts (Win+1 to Win+9, Win+T)"
              hint="Like the Windows taskbar: Win+1 is your first pinned app, Win+2 the second, and so on. Add Shift (Win+Shift+1) to open a new copy. Win+T moves the keyboard onto the dock: arrows to move, Enter to open, Esc to leave."
              checked={s.pinHotkeys}
              onChange={(pinHotkeys) => update({ pinHotkeys })}
            />
            <Row label="Tips">
              <span className="s-hint s-tip">
                Drag icons to reorder · right-click for pin, new window and close · drop files on an app to open them with it
              </span>
            </Row>
          </div>
        </section>

        <section id="pins">
          <h2>Pinned apps</h2>
          <PinsEditor />
        </section>

        <section id="widgets">
          <h2>Widgets</h2>
          <div className="s-card">
            <Toggle label="Weather" checked={s.widgetWeather} onChange={(widgetWeather) => update({ widgetWeather })} />
            {s.widgetWeather && <WeatherPlace s={s} update={update} />}
            {s.widgetWeather && (
              <Row label="Temperature">
                <Segmented
                  label="Temperature unit"
                  value={s.tempUnit}
                  options={[
                    ["c", "°C"],
                    ["f", "°F"],
                  ]}
                  onChange={(tempUnit) => update({ tempUnit })}
                />
              </Row>
            )}
            <Toggle label="CPU" checked={s.widgetCpu} onChange={(widgetCpu) => update({ widgetCpu })} />
            <Toggle label="Memory (RAM)" checked={s.widgetRam} onChange={(widgetRam) => update({ widgetRam })} />
            <Toggle label="Temperature" hint="How hot your processor and graphics card are." checked={s.widgetTemp} onChange={(widgetTemp) => update({ widgetTemp })} />
            <Toggle label="Storage" hint="How full your C: drive is." checked={s.widgetStorage} onChange={(widgetStorage) => update({ widgetStorage })} />
            <Toggle label="Date" hint="Opens a calendar." checked={s.widgetDate} onChange={(widgetDate) => update({ widgetDate })} />
            <Toggle label="Sticky note" checked={s.widgetNote} onChange={(widgetNote) => update({ widgetNote })} />
            <Toggle label="Downloads" hint="Your latest downloads, one click to open." checked={s.widgetDownloads} onChange={(widgetDownloads) => update({ widgetDownloads })} />
          </div>
        </section>

        <section id="gaming">
          <h2>Gaming</h2>
          <div className="s-card">
            <Toggle
              label="Games button on the dock"
              hint="Your installed Steam, Epic, Ubisoft, EA and Battle.net games with cover art, most recently played first."
              checked={s.showGamesButton}
              onChange={(showGamesButton) => update({ showGamesButton })}
            />
            <Toggle
              label="Stats pill during full-screen games"
              hint="Game name, GPU temperature and load, CPU, RAM, the time, and how many apps wanted you while you played. Clicks go straight through it."
              checked={s.gamePill}
              onChange={(gamePill) => update({ gamePill })}
            />
            {s.gamePill && (
              <Row label="Pill position">
                <Segmented
                  label="Pill position"
                  value={s.gamePillCorner}
                  options={[
                    ["top-left", "Top left"],
                    ["top-right", "Top right"],
                    ["bottom-left", "Bottom left"],
                    ["bottom-right", "Bottom right"],
                  ]}
                  onChange={(gamePillCorner) => update({ gamePillCorner })}
                />
              </Row>
            )}
          </div>
        </section>

        <section id="clock">
          <h2>Clock</h2>
          <div className="s-card">
            <Toggle label="24-hour time" checked={s.clock24h} onChange={(clock24h) => update({ clock24h })} />
            <Toggle label="Show the date" checked={s.clockShowDate} onChange={(clockShowDate) => update({ clockShowDate })} />
            <Toggle label="Show seconds" checked={s.clockSeconds} onChange={(clockSeconds) => update({ clockSeconds })} />
          </div>
        </section>

        <section id="behaviour">
          <h2>Behaviour</h2>
          <div className="s-card">
            <Toggle
              label="Start with Windows"
              hint="Opens the dock automatically when you sign in."
              checked={s.launchAtStartup}
              onChange={(launchAtStartup) => update({ launchAtStartup })}
            />
            <Toggle
              label="Update automatically"
              hint="Checks GitHub for new versions now and then. When one's ready, the + button gets a dot and its right-click menu offers the update."
              checked={s.autoUpdate}
              onChange={(autoUpdate) => update({ autoUpdate })}
            />
            <UpdateCheck />
            <Toggle
              label="Replace the Windows taskbar"
              hint="Hides the taskbar and keeps maximised windows above the dock. Off: the dock sits above the taskbar instead."
              checked={s.replaceTaskbar}
              onChange={(replaceTaskbar) => update({ replaceTaskbar })}
            />
            <Toggle
              label="Auto-hide the dock"
              hint="Slides away when you're not using it. Push the mouse to the bottom edge to bring it back. Windows then get the full screen."
              checked={s.autoHide}
              onChange={(autoHide) => update({ autoHide })}
            />
            {s.autoHide && (
              <Slider
                label="Reveal delay"
                hint="How long the mouse rests on the edge before the dock appears."
                value={s.revealDelay}
                min={0}
                max={1000}
                step={50}
                unit="ms"
                onChange={(revealDelay) => update({ revealDelay })}
              />
            )}
            <Toggle
              label="Hide during full-screen games"
              hint={s.replaceTaskbar ? undefined : "Only works while the dock replaces the taskbar."}
              checked={s.hideInFullscreen}
              onChange={(hideInFullscreen) => update({ hideInFullscreen })}
            />
            <Toggle
              label="Find files in the launcher"
              hint="When you type in the launcher, also show matching files and folders from your user folder, like Start-menu search."
              checked={s.searchFiles}
              onChange={(searchFiles) => update({ searchFiles })}
            />
            <BackupRow
              onRestored={(next) => {
                window.clearTimeout(timer.current); // don't let a pending change overwrite the restore
                setS(next);
              }}
            />
            <div className="s-actions">
              <button
                className="s-btn"
                onClick={() =>
                  update({ ...DEFAULT_SETTINGS, launchAtStartup: s.launchAtStartup, replaceTaskbar: s.replaceTaskbar, hideInFullscreen: s.hideInFullscreen })
                }
              >
                Reset look &amp; layout to defaults
              </button>
              <button className="s-btn danger" onClick={() => api.quitDock()}>
                Quit the dock and bring back the taskbar
              </button>
            </div>
          </div>
        </section>
      </main>
    </div>
  );
}
