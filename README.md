# Islands Dock

A Windows 11 taskbar replacement: a row of floating "islands" at the bottom of the screen
for your apps, music, widgets, tray and clock. Built with [Tauri 2](https://tauri.app) (Rust)
and React.

![Islands Dock showcase: the dock assembling, magnify on hover, now playing, and a run through the themes](docs/showcase.gif)

[Watch the full-quality video (MP4)](docs/showcase.mp4) · made with [Remotion](https://www.remotion.dev); the source is in [`video/`](video/).

## Install

Download the installer from the [latest release](https://github.com/vProxxy/islands-dock/releases/latest)
and run it. It installs just for you (no admin prompt). The installer isn't code-signed, so
Windows may say "Windows protected your PC": click **More info → Run anyway**.

From 0.9.0 on, the dock **updates itself**: when a new release comes out, a card pops up above the
+ button offering to install it (you can also check in Settings → Behaviour).

## What it does

- **Replaces the Windows taskbar** — hides it, reserves the bottom of the screen so maximised
  windows stop above the dock, and hides itself for full-screen games. A watchdog process
  brings the taskbar back if the dock ever crashes.
- **Apps** — pinned and running apps with real icons, macOS-style magnify on hover, name labels,
  live window previews, attention badges for apps that flash, a bounce while an app starts,
  drag to reorder. Right-click shows the app's own actions (Steam's Library, a browser's new
  private window…) and recent files, plus pin/unpin, new window and close.
- **Taskbar shortcuts** — Win+1 … Win+9 open, switch to or minimise your pinned apps in order,
  Win+Shift+number opens a new copy, and Win+T walks the dock with the arrow keys, just like
  the Windows taskbar. Drag files from Explorer onto an app's icon to open them with that app.
  A slim show-desktop strip at the far right minimises everything (click again to bring it all
  back).
- **Folder stacks and Recycle Bin** — pin Downloads, Documents or any folder; clicking it fans
  out its newest files. The Recycle Bin sits at the end of your apps: drop files on it to
  delete them, right-click to empty it.
- **Launcher** — search every installed app (Store apps too), Windows settings pages and your
  files, pin from it, plus lock / sleep / restart / shut down.
- **Game library** — your Steam, Epic, Ubisoft, EA and Battle.net games with cover art, most
  recently played first, one click to play. Hours played and last played on every tile, store
  filters, favourites, hidden games, and any other game added by hand. Right-click a game to open
  its install folder or store page.
- **Companion apps** — per game, apps to open while you play (run as admin if they need it, closed
  again afterwards) and apps to close to free memory (opened again afterwards). They kick in
  whenever the game is full screen, however you launched it.
- **Gaming mode** — the dock gets out of the way of full-screen games. Optionally (off unless you
  turn it on in Settings → Gaming), a click-through pill in a corner shows the game, GPU
  temperature and load, CPU, RAM, the time, and how many apps wanted you while you played.
- **Now playing** — whatever Windows' media controls see (Spotify, browsers…), with album art on a
  spinning record and play/pause/skip.
- **Tray icons** — hosts the real notification-area icons (Steam, Discord, VPNs…) and passes clicks
  through, while Explorer's own tray keeps working.
- **System** — volume with a per-app mixer and a playback-device switcher (speakers, headset…),
  mic mute, quick settings (Bluetooth, Night light, Do not disturb), keyboard layout switcher,
  Wi-Fi, notifications, and dots for your virtual desktops.
- **Widgets** — weather (Open-Meteo, no account), CPU, RAM, temperature (GPU, plus CPU when
  LibreHardwareMonitor shares it), storage, calendar, sticky note, recent downloads.
- **Settings window** — themes (Islands, Cream, Glass, Light glass, Midnight, Forest, Plum,
  Graphite), accent colour, sizes and spacing, centred or left layout, auto-hide, start with
  Windows, backup and restore, and more. Changes apply live.

## Build

Needs Node.js, Rust (stable, MSVC) and the Visual Studio C++ build tools.

```powershell
npm install
npm run tauri dev     # run it while developing
npm run tauri build   # makes the installer in target\release\bundle\nsis
```

The installer is per-user (no admin prompt) and installs to `%LOCALAPPDATA%\Islands Dock`.

### Publishing a release

Bump `version` in `src-tauri/tauri.conf.json`, commit and push, write the release notes to a
Markdown file, then run:

```powershell
.\scripts\release.ps1 -NotesFile notes.md
```

It builds the installer, signs it for the updater, and creates the GitHub release with the
installer and `latest.json` (which installed docks check for updates). It needs the signing key at
`%USERPROFILE%\.tauri\islands-dock.key`. Keep a backup of that key: without it, installed docks
can't be updated automatically.

### The showcase video

```powershell
cd video
npm install
npm run studio   # preview and tweak in the browser
npm run render   # writes docs/showcase.mp4
npm run gif      # writes docs/showcase.gif
```

## If the taskbar doesn't come back

Quit from the dock's menu (right-click the + button), or run:

```powershell
& "$env:LOCALAPPDATA\Islands Dock\Islands Dock.exe" --restore-taskbar
```

Restarting Windows Explorer from Task Manager also brings it back.

## Where things live

| What | Where |
| --- | --- |
| Settings, pinned apps, sticky note | `%APPDATA%\com.paul.islandsdock\` |
| Log | `%LOCALAPPDATA%\islands-dock\dock.log` |
| Rust code | `src-tauri/src/` — `taskbar.rs` (replace + watchdog), `tray.rs`, `apps.rs`, `audio.rs`, `system.rs`, `media.rs` |
| Interface | `src/` — `App.tsx` (the dock), `extras.tsx` (widgets, volume, tray), `SettingsPage.tsx` |
