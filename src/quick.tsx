// Quick settings panel: Bluetooth on/off, and the state of Night light and Do not disturb.
// Windows has no public way to switch Night light or Do not disturb, so those tiles show
// whether they're on and open the right Settings page to change them.
import { useEffect, useState } from "react";
import { api, SYSTEM_LINKS, type QuickState } from "./api";
import { Icon } from "./icons";

function Tile({
  icon,
  label,
  on,
  sub,
  onClick,
  title,
}: {
  icon: string;
  label: string;
  on: boolean | null;
  sub: string;
  onClick: () => void;
  title: string;
}) {
  return (
    <button
      className={"quick-tile" + (on ? " on" : "")}
      aria-pressed={on ?? undefined}
      title={title}
      onClick={onClick}
    >
      <Icon name={icon} />
      <span className="quick-tile-label">{label}</span>
      <span className="quick-tile-sub">{sub}</span>
    </button>
  );
}

const word = (v: boolean | null) => (v === null ? "Unknown" : v ? "On" : "Off");

export function QuickPanel({ close }: { close: () => void }) {
  const [st, setSt] = useState<QuickState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const refresh = () => api.quickState().then(setSt).catch(() => {});

  // Fresh look every time the panel opens.
  useEffect(() => {
    refresh();
  }, []);

  const open = (link: string) => {
    close();
    api.launch(link);
  };

  if (!st) return <div className="widget-panel-body muted">Checking…</div>;

  const toggleBluetooth = () => {
    if (st.bluetooth === null) return open(SYSTEM_LINKS.bluetoothSettings);
    const next = !st.bluetooth;
    setError(null);
    setBusy(true);
    setSt({ ...st, bluetooth: next });
    api
      .bluetoothSetEnabled(next)
      .catch((e) => setError(String(e)))
      .finally(() => {
        setBusy(false);
        setTimeout(refresh, 800);
      });
  };

  return (
    <div className="widget-panel-body">
      <span className="strong">Quick settings</span>
      <div className="quick-grid">
        <Tile
          icon="bluetooth"
          label="Bluetooth"
          on={st.bluetooth}
          sub={st.bluetooth === null ? "Not found" : busy ? "Switching…" : word(st.bluetooth)}
          title={st.bluetooth === null ? "Open Bluetooth settings" : "Turn Bluetooth on or off"}
          onClick={toggleBluetooth}
        />
        <Tile
          icon="moon"
          label="Night light"
          on={st.nightLight}
          sub={word(st.nightLight)}
          title="Open Night light settings"
          onClick={() => open(SYSTEM_LINKS.nightLightSettings)}
        />
        <Tile
          icon={st.dnd ? "bell-off" : "bell"}
          label="Do not disturb"
          on={st.dnd}
          sub={word(st.dnd)}
          title="Open notification settings"
          onClick={() => open(SYSTEM_LINKS.notificationSettings)}
        />
      </div>
      {error && <span className="small wifi-error">{error}</span>}
      <span className="muted small">Night light and Do not disturb open Settings to change them.</span>
      <button className="pill-btn" onClick={() => open(SYSTEM_LINKS.quickSettings)}>
        All settings
      </button>
    </div>
  );
}
