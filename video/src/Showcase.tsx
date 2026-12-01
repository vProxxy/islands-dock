// An 18-second showcase of Islands Dock: title, the dock assembling, magnify on hover,
// now playing, a whirlwind of themes, feature callouts, and the GitHub link.
// App icons are generic placeholders (no real brands) so the video can be shared publicly.
import { AbsoluteFill, interpolate, spring, useCurrentFrame, useVideoConfig, Easing } from "remotion";
import type { CSSProperties, ReactNode } from "react";

export const SHOWCASE_FRAMES = 540; // 18 s at 30 fps

// ---------- themes (same palettes as the app) ----------

type Theme = {
  name: string;
  wall: [string, string, string];
  island: string;
  island2: string;
  border: string;
  text: string;
  muted: string;
  pill: string;
  pillText: string;
  accent: string;
  onAccent: string;
  r: number; // roundness 0–1
  glow?: string;
  font: string;
  clockFont?: string;
};

const SG = "'Space Grotesk', sans-serif";
const THEMES: Theme[] = [
  { name: "Islands", wall: ["#0e1422", "#1d2a44", "#ff7a59"], island: "#1c2538", island2: "#2b3550", border: "rgba(255,255,255,0.06)", text: "#f4f1ea", muted: "#a7b0c2", pill: "#f4f1ea", pillText: "#1a1f2b", accent: "#ff7a59", onAccent: "#1a1f2b", r: 1, font: SG },
  { name: "Glass", wall: ["#2b4a7a", "#5a3d8a", "#ff9f6b"], island: "rgba(22,28,44,0.42)", island2: "rgba(255,255,255,0.16)", border: "rgba(255,255,255,0.28)", text: "#ffffff", muted: "#d6dbe6", pill: "rgba(255,255,255,0.85)", pillText: "#121826", accent: "#7cc4ff", onAccent: "#121826", r: 1, font: SG },
  { name: "Neon arcade", wall: ["#0c0618", "#2b0f4a", "#ff3cc8"], island: "#140a24", island2: "#2a1846", border: "rgba(255,60,200,0.6)", text: "#f7eaff", muted: "#b9a3d9", pill: "#19f0ff", pillText: "#0c0618", accent: "#ff3cc8", onAccent: "#0c0618", r: 0.55, glow: "0 0 26px rgba(255,60,200,0.55)", font: SG },
  { name: "Tactical", wall: ["#1b1d17", "#30342a", "#e0a526"], island: "#23261d", island2: "#353a2b", border: "#4a503b", text: "#e7e3d3", muted: "#a6a38f", pill: "#e0a526", pillText: "#1b1d17", accent: "#e0a526", onAccent: "#1b1d17", r: 0.06, font: "'Rajdhani', sans-serif" },
  { name: "Sunset glass", wall: ["#f08a4b", "#c94f78", "#ffd27a"], island: "rgba(90,30,60,0.28)", island2: "rgba(255,255,255,0.25)", border: "rgba(255,255,255,0.5)", text: "#ffffff", muted: "#ffe3ec", pill: "rgba(255,255,255,0.88)", pillText: "#5a2340", accent: "#ffd166", onAccent: "#5a2340", r: 1, font: SG },
  { name: "Terminal", wall: ["#050805", "#0f1f10", "#39ff14"], island: "#071007", island2: "#0f2410", border: "#1f5a22", text: "#7dff6a", muted: "#43b23c", pill: "#39ff14", pillText: "#050805", accent: "#39ff14", onAccent: "#050805", r: 0.04, glow: "0 0 20px rgba(57,255,20,0.3)", font: "'JetBrains Mono', monospace" },
  { name: "Vinyl sleeve", wall: ["#1a1210", "#3a2620", "#e4572e"], island: "#221714", island2: "#3a2822", border: "#3d2a22", text: "#f3e6d3", muted: "#b89f86", pill: "#efe0c6", pillText: "#221714", accent: "#e4572e", onAccent: "#fff4e6", r: 1, font: SG, clockFont: "'Fraunces', serif" },
  { name: "Blush", wall: ["#f6e3e3", "#efc6cf", "#e75480"], island: "#fff7f6", island2: "#f3dfe0", border: "#ecc9cd", text: "#3a1f2a", muted: "#7f5866", pill: "#3a1f2a", pillText: "#fff7f6", accent: "#e75480", onAccent: "#ffffff", r: 1, font: SG },
];

// ---------- timeline (frames) ----------

const T = {
  title: 0,
  assemble: 62,
  magnify: 150,
  music: 252,
  themes: 322,
  themeEach: 15,
  features: 442,
  outro: 498,
};

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;

// ---------- layout ----------

const BAR = 76;
const DOCK_Y = 1080 - 70 - BAR; // top of the dock row
const X = { np: 206, launcher: 552, apps: 644, widgets: 1268, clock: 1514 };
const W = { np: 330, apps: 608, widgets: 230, clock: 200 };
const APP_STEP = 58;

const APPS: { name: string; color: string; glyph: Glyph; running?: boolean }[] = [
  { name: "Files", color: "#f2b134", glyph: "folder", running: true },
  { name: "Browser", color: "#3a86ff", glyph: "globe", running: true },
  { name: "Music", color: "#2a9d58", glyph: "note", running: true },
  { name: "Games", color: "#5b5fe0", glyph: "pad", running: true },
  { name: "Chat", color: "#8a5cf6", glyph: "chat", running: true },
  { name: "Code", color: "#1e88e5", glyph: "code" },
  { name: "Mail", color: "#e05252", glyph: "mail" },
  { name: "Photos", color: "#e07a3f", glyph: "photo" },
  { name: "Notes", color: "#d4a017", glyph: "lines" },
  { name: "Terminal", color: "#2f3440", glyph: "term", running: true },
];

type Glyph = "folder" | "globe" | "note" | "pad" | "chat" | "code" | "mail" | "photo" | "lines" | "term";

function GlyphIcon({ g }: { g: Glyph }) {
  const p = { fill: "none", stroke: "#fff", strokeWidth: 2.2, strokeLinecap: "round", strokeLinejoin: "round" } as const;
  const shapes: Record<Glyph, ReactNode> = {
    folder: <path {...p} d="M4 7h6l2 2h8v9H4z" />,
    globe: (
      <>
        <circle {...p} cx="12" cy="12" r="8" />
        <path {...p} d="M4 12h16M12 4c3 3 3 13 0 16M12 4c-3 3-3 13 0 16" />
      </>
    ),
    note: (
      <>
        <path {...p} d="M9 17V6l10-2v11" />
        <circle cx="7" cy="17" r="2.5" fill="#fff" />
        <circle cx="17" cy="15" r="2.5" fill="#fff" />
      </>
    ),
    pad: (
      <>
        <rect {...p} x="3" y="8" width="18" height="9" rx="4.5" />
        <path {...p} d="M8 11v3M6.5 12.5h3" />
        <circle cx="16" cy="11.5" r="1.2" fill="#fff" />
        <circle cx="17.5" cy="14" r="1.2" fill="#fff" />
      </>
    ),
    chat: <path {...p} d="M4 6h16v10H10l-4 3v-3H4z" />,
    code: <path {...p} d="M9 8l-4 4 4 4M15 8l4 4-4 4" />,
    mail: (
      <>
        <rect {...p} x="4" y="6" width="16" height="12" rx="2" />
        <path {...p} d="M4 8l8 5 8-5" />
      </>
    ),
    photo: (
      <>
        <rect {...p} x="4" y="5" width="16" height="14" rx="2" />
        <path {...p} d="M4 16l5-5 4 4 3-3 4 4" />
      </>
    ),
    lines: <path {...p} d="M6 7h12M6 12h12M6 17h8" />,
    term: <path {...p} d="M6 8l4 4-4 4M12 17h6" />,
  };
  return (
    <svg viewBox="0 0 24 24" width="60%" height="60%">
      {shapes[g]}
    </svg>
  );
}

// ---------- pieces ----------

function Wallpaper({ th, frame }: { th: Theme; frame: number }) {
  const drift = (s: number) => Math.sin(frame / s) * 60;
  return (
    <AbsoluteFill style={{ background: `linear-gradient(160deg, ${th.wall[0]} 0%, ${th.wall[1]} 100%)` }}>
      <div
        style={{
          position: "absolute",
          width: 900,
          height: 900,
          borderRadius: "50%",
          left: 1050 + drift(40),
          top: -250 + drift(55),
          background: th.wall[2],
          opacity: 0.35,
          filter: "blur(120px)",
        }}
      />
      <div
        style={{
          position: "absolute",
          width: 700,
          height: 700,
          borderRadius: "50%",
          left: -200 + drift(47),
          top: 420 + drift(36),
          background: th.wall[1],
          opacity: 0.6,
          filter: "blur(100px)",
        }}
      />
    </AbsoluteFill>
  );
}

function radius(th: Theme, h: number) {
  return (h / 2) * th.r + 4 * (1 - th.r);
}

function islandStyle(th: Theme, x: number, w: number, rise: number, extra: CSSProperties = {}): CSSProperties {
  return {
    position: "absolute",
    left: x,
    top: DOCK_Y + (1 - rise) * 220,
    width: w,
    height: BAR,
    borderRadius: radius(th, BAR),
    background: th.island,
    boxShadow: `inset 0 0 0 1px ${th.border}, 0 14px 40px rgba(0,0,0,0.35)${th.glow ? ", " + th.glow : ""}`,
    opacity: rise,
    boxSizing: "border-box",
    display: "flex",
    alignItems: "center",
    ...extra,
  };
}

function Vinyl({ size, angle, accent }: { size: number; angle: number; accent: string }) {
  return (
    <div
      style={{
        width: size,
        height: size,
        borderRadius: "50%",
        flex: "0 0 auto",
        background: "repeating-radial-gradient(circle, #0b0f18 0 2px, #161d2c 2px 4px)",
        transform: `rotate(${angle}deg)`,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
      }}
    >
      <div style={{ width: size * 0.38, height: size * 0.38, borderRadius: "50%", background: accent, position: "relative" }}>
        <div style={{ position: "absolute", left: "44%", top: "8%", width: "12%", height: "30%", background: "rgba(255,255,255,0.35)", borderRadius: 4 }} />
      </div>
    </div>
  );
}

function Ring({ pct, th }: { pct: number; th: Theme }) {
  return (
    <div
      style={{
        width: 34,
        height: 34,
        borderRadius: "50%",
        background: `conic-gradient(${th.accent} 0 ${pct}%, ${th.island2} ${pct}% 100%)`,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
      }}
    >
      <div style={{ width: 25, height: 25, borderRadius: "50%", background: th.island, fontSize: 11, fontWeight: 700, display: "flex", alignItems: "center", justifyContent: "center", color: th.text }}>
        {Math.round(pct)}
      </div>
    </div>
  );
}

function Cursor({ x, y, press }: { x: number; y: number; press: number }) {
  return (
    <svg width="40" height="40" viewBox="0 0 24 24" style={{ position: "absolute", left: x - 6, top: y - 3, transform: `scale(${1 - press * 0.15})`, filter: "drop-shadow(0 3px 6px rgba(0,0,0,0.5))" }}>
      <path d="M5 3l14 8-6 1.5L10 19z" fill="#fff" stroke="#111" strokeWidth="1.4" strokeLinejoin="round" />
    </svg>
  );
}

function Caption({ text, from, to, frame, font }: { text: string; from: number; to: number; frame: number; font: string }) {
  const fps = 30;
  const inP = spring({ frame: frame - from, fps, config: { damping: 16, stiffness: 140 } });
  const out = interpolate(frame, [to - 10, to], [1, 0], clamp);
  if (frame < from || frame > to) return null;
  return (
    <div
      style={{
        position: "absolute",
        top: 150,
        left: 0,
        right: 0,
        textAlign: "center",
        fontFamily: font,
        fontSize: 78,
        fontWeight: 700,
        letterSpacing: -2,
        color: "#fff",
        textShadow: "0 6px 30px rgba(0,0,0,0.45)",
        opacity: Math.min(inP, out),
        transform: `translateY(${(1 - inP) * 40}px)`,
      }}
    >
      {text}
    </div>
  );
}

// ---------- the video ----------

export const Showcase = () => {
  const frame = useCurrentFrame();
  const { fps } = useVideoConfig();

  // Theme: Islands, then a quick-fire carousel, then back to Islands for the finale.
  const inCarousel = frame >= T.themes && frame < T.features;
  const themeIndex = inCarousel ? 1 + (Math.floor((frame - T.themes) / T.themeEach) % (THEMES.length - 1)) : 0;
  const th = THEMES[themeIndex];
  const sinceSwitch = inCarousel ? (frame - T.themes) % T.themeEach : 99;

  // --- title ---
  const logoIn = spring({ frame, fps, config: { damping: 12, stiffness: 110 } });
  const titleUp = interpolate(frame, [T.assemble - 8, T.assemble + 22], [0, 1], { ...clamp, easing: Easing.inOut(Easing.cubic) });
  const titleY = interpolate(titleUp, [0, 1], [380, 70]);
  const titleScale = interpolate(titleUp, [0, 1], [1, 0.42]);
  const titleFade = interpolate(frame, [T.magnify - 12, T.magnify], [1, 0], clamp);
  const word = "Islands Dock";

  // --- dock assembles ---
  const rise = (i: number) =>
    frame < T.assemble ? 0 : spring({ frame: frame - (T.assemble + 10 + i * 7), fps, config: { damping: 13, stiffness: 120 } });

  // --- cursor sweep + magnify ---
  const sweep = interpolate(frame, [T.magnify + 8, T.music - 16], [0, 1], { ...clamp, easing: Easing.inOut(Easing.sin) });
  const showCursor = frame >= T.magnify && frame < T.music + 40;
  const cursorX =
    frame < T.music - 10
      ? interpolate(sweep, [0, 1], [X.apps - 30, X.apps + W.apps + 20])
      : interpolate(frame, [T.music - 10, T.music + 6], [X.apps + W.apps + 20, X.np + 150], { ...clamp, easing: Easing.out(Easing.cubic) });
  const cursorY = frame < T.music - 10 ? DOCK_Y + 40 : interpolate(frame, [T.music - 10, T.music + 6], [DOCK_Y + 40, DOCK_Y + 36], clamp);
  const magnifying = frame >= T.magnify + 4 && frame < T.music - 12;
  const press = frame >= T.music + 6 && frame < T.music + 12 ? 1 : 0;

  // --- music panel ---
  const musicIn = frame < T.music + 8 ? 0 : spring({ frame: frame - (T.music + 8), fps, config: { damping: 14, stiffness: 150 } });
  const musicOut = interpolate(frame, [T.themes - 8, T.themes], [1, 0], clamp);
  const music = Math.min(musicIn, musicOut);
  const spinSpeed = frame >= T.music + 8 && frame < T.themes ? 5 : 2.2;
  const vinylAngle = frame * spinSpeed;

  // --- theme carousel ---
  const flash = inCarousel ? Math.max(0, 1 - sinceSwitch / 5) * 0.45 : 0;
  const nameIn = spring({ frame: sinceSwitch, fps, config: { damping: 11, stiffness: 180 } });

  // --- features ---
  const FEATURES = ["Real tray icons", "Live window previews", "Weather · CPU · RAM", "Per-app volume", "Auto-hide", "Replaces the taskbar"];

  // --- outro ---
  const outro = spring({ frame: frame - T.outro, fps, config: { damping: 15, stiffness: 100 } });
  const outroOn = frame >= T.outro;

  const appsMid = (i: number) => X.apps + 14 + i * APP_STEP + 26;
  const scaleFor = (i: number) => {
    if (!magnifying) return 1;
    const d = Math.abs(cursorX - appsMid(i)) / 150;
    const t = Math.max(0, 1 - d);
    return 1 + 0.75 * (0.5 - 0.5 * Math.cos(Math.PI * t));
  };
  const hovered = magnifying ? APPS.reduce((best, _, i) => (Math.abs(cursorX - appsMid(i)) < Math.abs(cursorX - appsMid(best)) ? i : best), 0) : -1;

  const cpu = 18 + Math.sin(frame / 9) * 10 + 6;
  const ram = 58 + Math.sin(frame / 23) * 4;

  return (
    <AbsoluteFill style={{ fontFamily: th.font, color: th.text, overflow: "hidden" }}>
      <Wallpaper th={th} frame={frame} />

      {/* Title (shrinks up and away as the dock arrives) */}
      {frame < T.magnify && (
        <div
          style={{
            position: "absolute",
            left: 0,
            right: 0,
            top: titleY,
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            gap: 26,
            transform: `scale(${titleScale})`,
            transformOrigin: "50% 0",
            opacity: titleFade,
          }}
        >
          <div
            style={{
              width: 150,
              height: 150,
              borderRadius: "50%",
              background: "#ff7a59",
              transform: `scale(${logoIn}) rotate(${(1 - logoIn) * -120}deg)`,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              boxShadow: "0 20px 60px rgba(255,122,89,0.45)",
            }}
          >
            <svg width="70" height="70" viewBox="0 0 24 24">
              <path d="M12 5v14M5 12h14" stroke="#1a1f2b" strokeWidth="2.6" strokeLinecap="round" />
            </svg>
          </div>
          <div style={{ display: "flex", fontSize: 150, fontWeight: 700, letterSpacing: -6, color: "#f4f1ea" }}>
            {word.split("").map((ch, i) => {
              const p = spring({ frame: frame - 8 - i * 2, fps, config: { damping: 14, stiffness: 160 } });
              return (
                <span key={i} style={{ display: "inline-block", whiteSpace: "pre", transform: `translateY(${(1 - p) * 90}px)`, opacity: p }}>
                  {ch}
                </span>
              );
            })}
          </div>
          <div
            style={{
              fontSize: 44,
              color: "#c9d0dc",
              opacity: interpolate(frame, [26, 40], [0, 1], clamp),
              transform: `translateY(${interpolate(frame, [26, 40], [20, 0], clamp)}px)`,
            }}
          >
            Your Windows taskbar, reimagined.
          </div>
        </div>
      )}

      <Caption text="Magnify on hover" from={T.magnify} to={T.music} frame={frame} font={SG} />
      <Caption text="Now playing, right on the dock" from={T.music} to={T.themes} frame={frame} font={SG} />
      <Caption text="Packed with features" from={T.features} to={T.outro} frame={frame} font={SG} />

      {/* Theme name during the carousel */}
      {inCarousel && (
        <div style={{ position: "absolute", left: 0, right: 0, top: 300, textAlign: "center" }}>
          <div style={{ fontSize: 34, fontWeight: 600, color: "rgba(255,255,255,0.8)", fontFamily: SG, letterSpacing: 6, textTransform: "uppercase" }}>
            16 themes
          </div>
          <div
            style={{
              fontFamily: th.clockFont ?? th.font,
              fontSize: 140,
              fontWeight: 700,
              letterSpacing: -4,
              color: th.name === "Blush" ? "#3a1f2a" : "#fff",
              textShadow: th.glow ?? "0 8px 40px rgba(0,0,0,0.4)",
              transform: `scale(${0.7 + nameIn * 0.3})`,
              opacity: nameIn,
            }}
          >
            {th.name}
          </div>
        </div>
      )}

      {/* Feature chips */}
      {frame >= T.features && frame < T.outro + 20 &&
        FEATURES.map((f, i) => {
          const p = spring({ frame: frame - (T.features + 6 + i * 4), fps, config: { damping: 12, stiffness: 170 } });
          const out = interpolate(frame, [T.outro, T.outro + 14], [1, 0], clamp);
          const col = i % 3;
          const row = Math.floor(i / 3);
          return (
            <div
              key={f}
              style={{
                position: "absolute",
                left: 960 + (col - 1) * 500 - 230,
                top: 330 + row * 130,
                width: 460,
                whiteSpace: "nowrap",
                height: 96,
                borderRadius: 48,
                background: th.island,
                boxShadow: `inset 0 0 0 1px ${th.border}, 0 16px 40px rgba(0,0,0,0.35)`,
                display: "flex",
                alignItems: "center",
                gap: 18,
                padding: "0 30px",
                boxSizing: "border-box",
                fontSize: 32,
                fontWeight: 600,
                color: th.text,
                transform: `scale(${p}) translateY(${(1 - p) * 60}px)`,
                opacity: Math.min(p, out),
              }}
            >
              <span style={{ width: 18, height: 18, borderRadius: "50%", background: th.accent, flex: "0 0 auto" }} />
              {f}
            </div>
          );
        })}

      {/* ---------- the dock ---------- */}
      {/* Now playing */}
      <div style={islandStyle(th, X.np, W.np, rise(0), { padding: "0 16px 0 10px", gap: 14 })}>
        <Vinyl size={58} angle={vinylAngle} accent={th.accent} />
        <div style={{ display: "flex", flexDirection: "column", gap: 3, flex: "1 1 auto", minWidth: 0 }}>
          <span style={{ fontSize: 17, fontWeight: 600 }}>Midnight Drive</span>
          <span style={{ fontSize: 14, color: th.muted }}>Islands FM</span>
        </div>
        <div style={{ width: 46, height: 46, borderRadius: "50%", background: th.pill, display: "flex", alignItems: "center", justifyContent: "center", flex: "0 0 auto" }}>
          <svg width="18" height="18" viewBox="0 0 24 24">
            <path d="M8 5v14M16 5v14" stroke={th.pillText} strokeWidth="3.2" strokeLinecap="round" />
          </svg>
        </div>
      </div>

      {/* Launcher */}
      <div
        style={{
          ...islandStyle(th, X.launcher, BAR, rise(1)),
          background: th.accent,
          justifyContent: "center",
          borderRadius: radius(th, BAR),
        }}
      >
        <svg width="30" height="30" viewBox="0 0 24 24">
          <path d="M12 5v14M5 12h14" stroke={th.onAccent} strokeWidth="2.6" strokeLinecap="round" />
        </svg>
      </div>

      {/* Apps */}
      <div style={islandStyle(th, X.apps, W.apps, rise(2), { padding: "0 14px", gap: 6, overflow: "visible" })}>
        {APPS.map((a, i) => {
          const s = scaleFor(i);
          return (
            <div key={a.name} style={{ width: 52, height: 64, position: "relative", display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "flex-end", paddingBottom: 4, boxSizing: "border-box" }}>
              {hovered === i && (
                <div
                  style={{
                    position: "absolute",
                    bottom: 46 * s + 24,
                    left: "50%",
                    transform: "translateX(-50%)",
                    padding: "6px 14px",
                    borderRadius: 12,
                    background: th.pill,
                    color: th.pillText,
                    fontSize: 15,
                    fontWeight: 600,
                    whiteSpace: "nowrap",
                  }}
                >
                  {a.name}
                </div>
              )}
              <div
                style={{
                  width: 46,
                  height: 46,
                  borderRadius: 6 + 17 * th.r,
                  background: a.color,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  transform: `scale(${s})`,
                  transformOrigin: "50% 100%",
                  boxShadow: "0 4px 10px rgba(0,0,0,0.25)",
                }}
              >
                <GlyphIcon g={a.glyph} />
              </div>
              <div style={{ marginTop: 5, width: i === 3 ? 18 : 6, height: 4, borderRadius: 2, background: i === 3 ? th.accent : a.running ? th.muted : "transparent" }} />
            </div>
          );
        })}
      </div>

      {/* Widgets */}
      <div style={islandStyle(th, X.widgets, W.widgets, rise(3), { padding: "0 18px", gap: 18, justifyContent: "space-between" })}>
        <span style={{ fontSize: 22, fontWeight: 700, display: "flex", alignItems: "center", gap: 8 }}>
          <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke={th.text} strokeWidth="2.2" strokeLinecap="round">
            <circle cx="12" cy="12" r="4" />
            <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
          </svg>
          22°
        </span>
        <Ring pct={cpu} th={th} />
        <Ring pct={ram} th={th} />
      </div>

      {/* Clock */}
      <div style={{ ...islandStyle(th, X.clock, W.clock, rise(4), { padding: "0 24px", gap: 12 }), background: th.pill, color: th.pillText }}>
        <span style={{ fontFamily: th.clockFont ?? th.font, fontSize: 36, fontWeight: 700, letterSpacing: -1.5 }}>7:42</span>
        <span style={{ display: "flex", flexDirection: "column", fontSize: 14, lineHeight: 1.2 }}>
          <span style={{ fontWeight: 600 }}>pm</span>
          <span style={{ opacity: 0.7 }}>Tue 1 Dec</span>
        </span>
      </div>

      {/* Music panel */}
      {music > 0.01 && (
        <div
          style={{
            position: "absolute",
            left: X.np,
            top: DOCK_Y - 250,
            width: 460,
            height: 226,
            borderRadius: 8 + 26 * th.r,
            background: th.island,
            boxShadow: `inset 0 0 0 1px ${th.border}, 0 30px 80px rgba(0,0,0,0.45)`,
            padding: 22,
            boxSizing: "border-box",
            display: "flex",
            flexDirection: "column",
            gap: 16,
            transform: `translateY(${(1 - music) * 30}px) scale(${0.92 + music * 0.08})`,
            transformOrigin: "20% 100%",
            opacity: music,
          }}
        >
          <div style={{ display: "flex", gap: 20, alignItems: "center" }}>
            <Vinyl size={120} angle={vinylAngle} accent={th.accent} />
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <span style={{ fontSize: 14, color: th.muted }}>Now playing</span>
              <span style={{ fontSize: 28, fontWeight: 700, letterSpacing: -0.5 }}>Midnight Drive</span>
              <span style={{ fontSize: 16, color: th.muted }}>Islands FM — Night Shift</span>
            </div>
          </div>
          <div style={{ height: 6, borderRadius: 3, background: th.island2, overflow: "hidden" }}>
            <div style={{ height: "100%", width: `${interpolate(frame, [T.music, T.themes], [38, 62], clamp)}%`, background: th.accent }} />
          </div>
        </div>
      )}

      {showCursor && <Cursor x={cursorX} y={cursorY} press={press} />}

      {/* Theme-switch flash */}
      {flash > 0 && <AbsoluteFill style={{ background: "#fff", opacity: flash }} />}

      {/* Outro */}
      {outroOn && (
        <AbsoluteFill style={{ background: `rgba(8,11,20,${0.78 * outro})`, display: "flex", alignItems: "center", justifyContent: "center", flexDirection: "column", gap: 30 }}>
          <div
            style={{
              width: 130,
              height: 130,
              borderRadius: "50%",
              background: "#ff7a59",
              transform: `scale(${outro})`,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              boxShadow: "0 20px 60px rgba(255,122,89,0.5)",
            }}
          >
            <svg width="60" height="60" viewBox="0 0 24 24">
              <path d="M12 5v14M5 12h14" stroke="#1a1f2b" strokeWidth="2.6" strokeLinecap="round" />
            </svg>
          </div>
          <div style={{ fontFamily: SG, fontSize: 120, fontWeight: 700, letterSpacing: -5, color: "#f4f1ea", opacity: outro, transform: `translateY(${(1 - outro) * 40}px)` }}>
            Islands Dock
          </div>
          <div style={{ fontFamily: SG, fontSize: 40, color: "#ff9a7d", opacity: interpolate(frame, [T.outro + 10, T.outro + 22], [0, 1], clamp) }}>
            github.com/vProxxy/islands-dock
          </div>
        </AbsoluteFill>
      )}
    </AbsoluteFill>
  );
};
