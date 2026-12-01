// Windows Settings pages the launcher can find by name, like Start-menu search does.
// Each opens with an "ms-settings:" link.

export type SettingsPage = { name: string; uri: string; keywords: string };

export const SETTINGS_PAGES: SettingsPage[] = [
  { name: "Settings", uri: "ms-settings:", keywords: "windows settings control panel options" },
  { name: "Display", uri: "ms-settings:display", keywords: "screen monitor resolution brightness scale hdr refresh rate" },
  { name: "Night light", uri: "ms-settings:nightlight", keywords: "blue light warm evening eye" },
  { name: "Graphics", uri: "ms-settings:display-advancedgraphics", keywords: "gpu graphics card hags performance" },
  { name: "Sound", uri: "ms-settings:sound", keywords: "audio volume speakers headphones microphone output input" },
  { name: "Bluetooth & devices", uri: "ms-settings:bluetooth", keywords: "pair headphones controller wireless devices" },
  { name: "Wi-Fi", uri: "ms-settings:network-wifi", keywords: "wifi wireless internet network wlan" },
  { name: "Network & internet", uri: "ms-settings:network", keywords: "ethernet internet connection proxy" },
  { name: "VPN", uri: "ms-settings:network-vpn", keywords: "virtual private network" },
  { name: "Mobile hotspot", uri: "ms-settings:network-mobilehotspot", keywords: "share internet tethering" },
  { name: "Airplane mode", uri: "ms-settings:network-airplanemode", keywords: "flight mode radios" },
  { name: "Installed apps", uri: "ms-settings:appsfeatures", keywords: "apps uninstall remove programs features" },
  { name: "Default apps", uri: "ms-settings:defaultapps", keywords: "browser open with file types associations" },
  { name: "Startup apps", uri: "ms-settings:startupapps", keywords: "startup boot sign in launch" },
  { name: "Storage", uri: "ms-settings:storagesense", keywords: "disk space drive cleanup free up" },
  { name: "Windows Update", uri: "ms-settings:windowsupdate", keywords: "updates upgrade patch" },
  { name: "Mouse", uri: "ms-settings:mousetouchpad", keywords: "cursor pointer scroll speed buttons" },
  { name: "Touchpad", uri: "ms-settings:devices-touchpad", keywords: "trackpad gestures" },
  { name: "Keyboard", uri: "ms-settings:keyboard", keywords: "typing keys" },
  { name: "Language & region", uri: "ms-settings:regionlanguage", keywords: "language keyboard layout input region locale" },
  { name: "Notifications", uri: "ms-settings:notifications", keywords: "alerts do not disturb focus" },
  { name: "Power & battery", uri: "ms-settings:powersleep", keywords: "sleep battery screen timeout energy power mode" },
  { name: "Background", uri: "ms-settings:personalization-background", keywords: "wallpaper desktop picture personalization personalize" },
  { name: "Colors", uri: "ms-settings:personalization-colors", keywords: "dark mode light mode accent colour color theme" },
  { name: "Themes", uri: "ms-settings:themes", keywords: "theme personalization personalize cursor icons" },
  { name: "Lock screen", uri: "ms-settings:lockscreen", keywords: "lock screen picture personalization" },
  { name: "Taskbar", uri: "ms-settings:taskbar", keywords: "taskbar tray system icons" },
  { name: "Privacy & security", uri: "ms-settings:privacy", keywords: "permissions privacy security" },
  { name: "Camera permissions", uri: "ms-settings:privacy-webcam", keywords: "camera webcam privacy" },
  { name: "Microphone permissions", uri: "ms-settings:privacy-microphone", keywords: "microphone mic privacy" },
  { name: "Location", uri: "ms-settings:privacy-location", keywords: "gps location privacy" },
  { name: "Windows Security", uri: "ms-settings:windowsdefender", keywords: "antivirus defender virus firewall security" },
  { name: "Date & time", uri: "ms-settings:dateandtime", keywords: "clock time zone date" },
  { name: "Gaming", uri: "ms-settings:gaming-gamebar", keywords: "game bar xbox gaming" },
  { name: "Game Mode", uri: "ms-settings:gaming-gamemode", keywords: "game mode gaming performance" },
  { name: "Your info", uri: "ms-settings:yourinfo", keywords: "account profile user picture microsoft account" },
  { name: "Sign-in options", uri: "ms-settings:signinoptions", keywords: "password pin windows hello fingerprint face login" },
  { name: "Printers & scanners", uri: "ms-settings:printers", keywords: "printer scanner print" },
  { name: "Multitasking", uri: "ms-settings:multitasking", keywords: "snap windows alt tab virtual desktops" },
  { name: "Accessibility", uri: "ms-settings:easeofaccess", keywords: "ease of access magnifier narrator contrast" },
  { name: "Text size", uri: "ms-settings:easeofaccess-display", keywords: "font size bigger text accessibility" },
  { name: "Clipboard", uri: "ms-settings:clipboard", keywords: "copy paste clipboard history" },
  { name: "Recovery", uri: "ms-settings:recovery", keywords: "reset restore reinstall advanced startup" },
  { name: "About", uri: "ms-settings:about", keywords: "pc name rename specs system info version" },
];

/** Settings pages whose name or keywords contain every word typed. Best matches first. */
export function matchSettings(query: string, limit = 5): SettingsPage[] {
  const q = query.trim().toLowerCase();
  if (q.length < 2) return [];
  const words = q.split(/\s+/);
  const scored: { page: SettingsPage; score: number }[] = [];
  for (const page of SETTINGS_PAGES) {
    const name = page.name.toLowerCase();
    const hay = name + " " + page.keywords;
    if (!words.every((w) => hay.includes(w))) continue;
    const score = name.startsWith(q) ? 0 : name.includes(q) ? 1 : 2;
    scored.push({ page, score });
  }
  return scored
    .sort((a, b) => a.score - b.score)
    .slice(0, limit)
    .map((s) => s.page);
}
