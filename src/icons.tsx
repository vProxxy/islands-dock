// Small stroke icons used across the dock.
const paths: Record<string, React.ReactNode> = {
  plus: (
    <>
      <line x1="12" y1="5" x2="12" y2="19" />
      <line x1="5" y1="12" x2="19" y2="12" />
    </>
  ),
  close: (
    <>
      <line x1="6" y1="6" x2="18" y2="18" />
      <line x1="18" y1="6" x2="6" y2="18" />
    </>
  ),
  chevron: <polyline points="6 15 12 9 18 15" />,
  gamepad: (
    <>
      <rect x="2.5" y="7" width="19" height="11" rx="5.5" />
      <path d="M7.5 10.5v4M5.5 12.5h4" />
      <circle cx="15.5" cy="11.5" r="0.9" fill="currentColor" />
      <circle cx="17.8" cy="13.8" r="0.9" fill="currentColor" />
    </>
  ),
  sun: (
    <>
      <circle cx="12" cy="12" r="4" />
      <path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" />
    </>
  ),
  moon: <path d="M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z" />,
  power: (
    <>
      <line x1="12" y1="3" x2="12" y2="12" />
      <path d="M6.3 7a8 8 0 1 0 11.4 0" />
    </>
  ),
  restart: (
    <>
      <path d="M20 12a8 8 0 1 1-2.3-5.7" />
      <polyline points="20 4 20 9 15 9" />
    </>
  ),
  signout: (
    <>
      <path d="M10 4H6a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h4" />
      <polyline points="15 8 19 12 15 16" />
      <line x1="19" y1="12" x2="9" y2="12" />
    </>
  ),
  "cloud-sun": (
    <>
      <path d="M12 3v1.5M5.6 5.6l1 1M3 12h1.5M17.4 5.6l-1 1" />
      <path d="M8.5 10.5a4 4 0 0 1 7-1.5" />
      <path d="M17.5 21H9a4 4 0 1 1 .8-7.9A5 5 0 0 1 19 15a3 3 0 0 1-1.5 6z" />
    </>
  ),
  rain: (
    <>
      <path d="M17.5 15H8a4 4 0 1 1 .8-7.9A5 5 0 0 1 18 9a3 3 0 0 1-.5 6z" />
      <path d="M9 18l-1 3M13 18l-1 3M17 18l-1 3" />
    </>
  ),
  storm: (
    <>
      <path d="M17.5 14H8a4 4 0 1 1 .8-7.9A5 5 0 0 1 18 8a3 3 0 0 1-.5 6z" />
      <polyline points="12 14 10 18 14 18 12 22" />
    </>
  ),
  snow: (
    <>
      <path d="M17.5 14H8a4 4 0 1 1 .8-7.9A5 5 0 0 1 18 8a3 3 0 0 1-.5 6z" />
      <path d="M9 18h.01M13 18h.01M17 18h.01M11 21h.01M15 21h.01" />
    </>
  ),
  fog: (
    <>
      <path d="M17.5 12H8a4 4 0 1 1 .8-7.9A5 5 0 0 1 18 6a3 3 0 0 1-.5 6z" />
      <path d="M4 16h16M6 20h12" />
    </>
  ),
  note: (
    <>
      <path d="M5 3h14a1 1 0 0 1 1 1v11l-6 6H5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1z" />
      <path d="M14 21v-5a1 1 0 0 1 1-1h5" />
      <path d="M8 8h8M8 12h5" />
    </>
  ),
  download: (
    <>
      <path d="M12 3v12" />
      <polyline points="7 10 12 15 17 10" />
      <path d="M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2" />
    </>
  ),
  "volume-x": (
    <>
      <polygon points="4 9 8 9 13 5 13 19 8 15 4 15" />
      <line x1="17" y1="9" x2="22" y2="14" />
      <line x1="22" y1="9" x2="17" y2="14" />
    </>
  ),
  gear: (
    <>
      <circle cx="12" cy="12" r="3" />
      <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
    </>
  ),
  up: <polyline points="15 18 9 12 15 6" />,
  down: <polyline points="9 18 15 12 9 6" />,
  search: (
    <>
      <circle cx="11" cy="11" r="7" />
      <line x1="16.5" y1="16.5" x2="21" y2="21" />
    </>
  ),
  wifi: (
    <>
      <path d="M2 8.5a15 15 0 0 1 20 0" />
      <path d="M5.5 12a10 10 0 0 1 13 0" />
      <path d="M9 15.5a5 5 0 0 1 6 0" />
      <circle cx="12" cy="19" r="1" />
    </>
  ),
  "wifi-2": (
    <>
      <path d="M5.5 12a10 10 0 0 1 13 0" />
      <path d="M9 15.5a5 5 0 0 1 6 0" />
      <circle cx="12" cy="19" r="1" />
    </>
  ),
  "wifi-1": (
    <>
      <path d="M9 15.5a5 5 0 0 1 6 0" />
      <circle cx="12" cy="19" r="1" />
    </>
  ),
  "wifi-off": (
    <>
      <path d="M2 8.5a15 15 0 0 1 20 0" opacity="0.35" />
      <path d="M5.5 12a10 10 0 0 1 13 0" opacity="0.35" />
      <path d="M9 15.5a5 5 0 0 1 6 0" opacity="0.35" />
      <circle cx="12" cy="19" r="1" />
      <line x1="3" y1="3" x2="21" y2="21" />
    </>
  ),
  lock: (
    <>
      <rect x="5" y="11" width="14" height="10" rx="2" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3" />
    </>
  ),
  volume: (
    <>
      <polygon points="4 9 8 9 13 5 13 19 8 15 4 15" />
      <path d="M16.5 8.5a5 5 0 0 1 0 7" />
    </>
  ),
  mic: (
    <>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5 11a7 7 0 0 0 14 0" />
      <line x1="12" y1="18" x2="12" y2="21" />
    </>
  ),
  "mic-off": (
    <>
      <rect x="9" y="3" width="6" height="11" rx="3" />
      <path d="M5 11a7 7 0 0 0 14 0" />
      <line x1="12" y1="18" x2="12" y2="21" />
      <line x1="3" y1="3" x2="21" y2="21" />
    </>
  ),
  bell: (
    <>
      <path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" />
      <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
    </>
  ),
  "bell-off": (
    <>
      <path d="M8.7 3.6A6 6 0 0 1 18 8c0 2.7.4 4.6 1 6" />
      <path d="M17 17H3s3-2 3-9c0-.6.1-1.2.3-1.8" />
      <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
      <line x1="3" y1="3" x2="21" y2="21" />
    </>
  ),
  bluetooth: <polyline points="7 7 17 17 12 22 12 2 17 7 7 17" />,
  toggles: (
    <>
      <rect x="3" y="5" width="18" height="6" rx="3" />
      <circle cx="15" cy="8" r="1.5" fill="currentColor" />
      <rect x="3" y="13" width="18" height="6" rx="3" />
      <circle cx="9" cy="16" r="1.5" fill="currentColor" />
    </>
  ),
  pause: (
    <>
      <line x1="8" y1="5" x2="8" y2="19" />
      <line x1="16" y1="5" x2="16" y2="19" />
    </>
  ),
  play: <polygon points="7 4 20 12 7 20" fill="currentColor" />,
  prev: (
    <>
      <polygon points="18 5 8 12 18 19" fill="currentColor" />
      <line x1="6" y1="5" x2="6" y2="19" />
    </>
  ),
  next: (
    <>
      <polygon points="6 5 16 12 6 19" fill="currentColor" />
      <line x1="18" y1="5" x2="18" y2="19" />
    </>
  ),
  star: <polygon points="12 3 14.8 8.8 21 9.6 16.5 14 17.6 20.3 12 17.3 6.4 20.3 7.5 14 3 9.6 9.2 8.8" />,
  starFilled: (
    <polygon points="12 3 14.8 8.8 21 9.6 16.5 14 17.6 20.3 12 17.3 6.4 20.3 7.5 14 3 9.6 9.2 8.8" fill="currentColor" />
  ),
  eyeOff: (
    <>
      <path d="M10.6 6.1A9.8 9.8 0 0 1 12 6c5 0 8.5 4.5 9.5 6a17 17 0 0 1-2.6 3.2M6.6 7.6A16 16 0 0 0 2.5 12c1 1.5 4.5 6 9.5 6a9 9 0 0 0 4.3-1.1" />
      <path d="M9.9 9.9a3 3 0 0 0 4.2 4.2" />
      <line x1="3" y1="3" x2="21" y2="21" />
    </>
  ),
  eye: (
    <>
      <path d="M2.5 12c1-1.5 4.5-6 9.5-6s8.5 4.5 9.5 6c-1 1.5-4.5 6-9.5 6s-8.5-4.5-9.5-6z" />
      <circle cx="12" cy="12" r="3" />
    </>
  ),
  folder: <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />,
  external: (
    <>
      <path d="M14 4h6v6" />
      <line x1="20" y1="4" x2="11" y2="13" />
      <path d="M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4" />
    </>
  ),
  apps: (
    <>
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5" />
    </>
  ),
  shield: <path d="M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6z" />,
  trash: (
    <>
      <path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3" />
    </>
  ),
  back: <polyline points="15 6 9 12 15 18" />,
  stop: <rect x="6" y="6" width="12" height="12" rx="2" />,
};

export function Icon({ name }: { name: keyof typeof paths | string }) {
  return (
    <svg
      className="icon"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.2"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {paths[name]}
    </svg>
  );
}
