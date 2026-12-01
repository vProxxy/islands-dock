//! The game library: installed games from Steam, Epic, Ubisoft Connect, the EA app and
//! Battle.net, with cover art where the store keeps it locally (Steam does).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::Manager;
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    /// Unique per store, e.g. "steam:359550".
    pub id: String,
    pub name: String,
    /// "Steam" | "Epic" | "Ubisoft" | "EA" | "Battle.net"
    store: String,
    /// What to open to play it: a store link (steam://…) or the game's exe.
    launch: String,
    /// A local portrait cover image, if the store keeps one.
    art: Option<String>,
    /// Steam's online cover, used if there's no local one.
    art_url: Option<String>,
    /// Something to take an icon from when there's no cover (usually the game's exe).
    icon: Option<String>,
    /// Unix seconds, 0 if unknown. Newest first.
    pub last_played: u64,
    /// The folder it's installed in (to match a running game to it, and to open).
    pub dir: Option<String>,
    /// Minutes played: Steam's own count, or what the dock has seen.
    pub minutes: u64,
}

// ---------- Steam ----------

/// Tiny reader for Steam's "key" "value" text files (VDF/ACF): every quoted pair on a line.
fn vdf_pairs(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('"').collect();
            // ["", key, ws, value, ""] for a `"key"  "value"` line
            (parts.len() >= 5).then(|| (parts[1].to_string(), parts[3].replace("\\\\", "\\")))
        })
        .collect()
}

pub fn steam_path() -> Option<PathBuf> {
    let p: String = CURRENT_USER.open(r"Software\Valve\Steam").ok()?.get_string("SteamPath").ok()?;
    let p = PathBuf::from(p.replace('/', "\\"));
    p.exists().then_some(p)
}

/// The portrait cover in a game's art folder. Older games keep it at the top as
/// library_600x900.jpg; newer ones put it one folder down, sometimes as library_capsule.jpg.
fn steam_cover(dir: &Path) -> Option<String> {
    let mut folders = vec![dir.to_path_buf()];
    if let Ok(entries) = std::fs::read_dir(dir) {
        folders.extend(entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    for name in ["library_600x900.jpg", "library_capsule.jpg"] {
        if let Some(found) = folders.iter().map(|f| f.join(name)).find(|p| p.exists()) {
            return Some(found.to_string_lossy().to_string());
        }
    }
    None
}

fn steam_games() -> Vec<Game> {
    let Some(steam) = steam_path() else { return Vec::new() };
    let mut libraries = vec![steam.clone()];
    if let Ok(text) = std::fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")) {
        for (k, v) in vdf_pairs(&text) {
            let p = PathBuf::from(&v);
            if k == "path" && !libraries.iter().any(|l| l.to_string_lossy().eq_ignore_ascii_case(&v)) {
                libraries.push(p);
            }
        }
    }
    let art_dir = steam.join(r"appcache\librarycache");
    let mut out = Vec::new();
    for lib in libraries {
        let Ok(entries) = std::fs::read_dir(lib.join("steamapps")) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let pairs = vdf_pairs(&text);
            let get = |k: &str| pairs.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
            let (Some(appid), Some(title)) = (get("appid"), get("name")) else { continue };
            let lower = title.to_lowercase();
            // Tools, runtimes and redistributables aren't games.
            if appid == "228980"
                || ["redistributable", "steamworks", "sdk", "dedicated server", "soundtrack", "proton", "steam linux runtime", "steamvr"]
                    .iter()
                    .any(|w| lower.contains(w))
            {
                continue;
            }
            let installed = get("StateFlags").and_then(|s| s.parse::<u32>().ok()).map(|f| f & 4 != 0).unwrap_or(true);
            if !installed {
                continue;
            }
            out.push(Game {
                id: format!("steam:{appid}"),
                name: title,
                store: "Steam".into(),
                launch: format!("steam://rungameid/{appid}"),
                art: steam_cover(&art_dir.join(&appid)),
                art_url: Some(format!(
                    "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/{appid}/library_600x900.jpg"
                )),
                icon: get("installdir").map(|d| lib.join(r"steamapps\common").join(d).to_string_lossy().to_string()),
                last_played: get("LastPlayed").and_then(|s| s.parse().ok()).unwrap_or(0),
                dir: get("installdir").map(|d| lib.join(r"steamapps\common").join(d).to_string_lossy().to_string()),
                minutes: 0,
            });
        }
    }
    out
}

// ---------- Epic ----------

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicManifest {
    display_name: Option<String>,
    install_location: Option<String>,
    launch_executable: Option<String>,
    catalog_namespace: Option<String>,
    catalog_item_id: Option<String>,
    app_name: Option<String>,
    #[serde(default)]
    app_categories: Vec<String>,
    #[serde(default, rename = "bIsIncompleteInstall")]
    incomplete: bool,
}

fn epic_games() -> Vec<Game> {
    let Ok(entries) = std::fs::read_dir(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests") else { return Vec::new() };
    entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "item"))
        .filter_map(|e| serde_json::from_str::<EpicManifest>(&std::fs::read_to_string(e.path()).ok()?).ok())
        .filter(|m| !m.incomplete && m.app_categories.iter().any(|c| c == "games"))
        .filter_map(|m| {
            let (ns, item, app) = (m.catalog_namespace?, m.catalog_item_id?, m.app_name?);
            let exe = match (&m.install_location, &m.launch_executable) {
                (Some(dir), Some(exe)) => Some(Path::new(dir).join(exe).to_string_lossy().to_string()),
                _ => None,
            };
            Some(Game {
                id: format!("epic:{app}"),
                name: m.display_name.unwrap_or_else(|| app.clone()),
                store: "Epic".into(),
                launch: format!("com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true"),
                art: None,
                art_url: None,
                icon: exe,
                last_played: 0,
                dir: m.install_location.clone(),
                minutes: 0,
            })
        })
        .collect()
}

// ---------- Ubisoft, EA, Battle.net (from Windows' installed-programs list) ----------

struct Installed {
    name: String,
    icon: Option<String>,
    uninstall: String,
    key: String,
    location: Option<String>,
}

fn installed_programs() -> Vec<Installed> {
    let mut out = Vec::new();
    let roots = [
        (LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    ];
    for (hive, path) in roots {
        let Ok(root) = hive.open(path) else { continue };
        let Ok(keys) = root.keys() else { continue };
        for key in keys {
            let Ok(k) = root.open(&key) else { continue };
            let Ok(name) = k.get_string("DisplayName") else { continue };
            out.push(Installed {
                name,
                icon: k.get_string("DisplayIcon").ok().map(|s| clean_icon_path(&s)),
                uninstall: k.get_string("UninstallString").unwrap_or_default(),
                key,
                location: k
                    .get_string("InstallLocation")
                    .ok()
                    .map(|s| s.trim().trim_matches('"').to_string())
                    .filter(|s| !s.is_empty()),
            });
        }
    }
    out
}

/// `"C:\x\game.exe",0` → `C:\x\game.exe`
fn clean_icon_path(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    let s = s.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map(|(p, _)| p).unwrap_or(s);
    s.trim().trim_matches('"').to_string()
}

fn tidy_name(s: &str) -> String {
    s.replace(['™', '®'], "").trim().to_string()
}

fn store_games() -> Vec<Game> {
    let mut out = Vec::new();
    for p in installed_programs() {
        let exe = p.icon.clone().filter(|i| i.to_lowercase().ends_with(".exe") && Path::new(i).exists());
        let dir = p
            .location
            .clone()
            .or_else(|| exe.as_ref().and_then(|e| Path::new(e).parent()).map(|d| d.to_string_lossy().to_string()));
        if let Some(id) = p.key.strip_prefix("Uplay Install ") {
            out.push(Game {
                id: format!("ubisoft:{id}"),
                name: tidy_name(&p.name),
                store: "Ubisoft".into(),
                launch: format!("uplay://launch/{id}/0"),
                art: None,
                art_url: None,
                icon: exe,
                last_played: 0,
                dir: dir.clone(),
                minutes: 0,
            });
        } else if p.uninstall.contains("EAInstaller") {
            let Some(exe) = exe else { continue };
            out.push(Game {
                id: format!("ea:{}", p.key),
                name: tidy_name(&p.name),
                store: "EA".into(),
                launch: exe.clone(),
                art: None,
                art_url: None,
                icon: Some(exe),
                last_played: 0,
                dir: dir.clone(),
                minutes: 0,
            });
        } else if p.uninstall.contains("Blizzard Uninstaller") && !p.uninstall.contains("--uid=battle.net") {
            let Some(exe) = exe else { continue };
            out.push(Game {
                id: format!("bnet:{}", p.key),
                name: tidy_name(&p.name),
                store: "Battle.net".into(),
                launch: exe.clone(),
                art: None,
                art_url: None,
                icon: Some(exe),
                last_played: 0,
                dir: dir.clone(),
                minutes: 0,
            });
        }
    }
    out
}

/// Minutes played per Steam app id, from the signed-in account's localconfig.vdf (the most
/// recently used one if several accounts have signed in on this PC).
fn steam_playtime() -> std::collections::HashMap<String, u64> {
    let mut out = std::collections::HashMap::new();
    let Some(steam) = steam_path() else { return out };
    let Ok(users) = std::fs::read_dir(steam.join("userdata")) else { return out };
    let newest = users
        .flatten()
        .map(|u| u.path().join(r"config\localconfig.vdf"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max_by_key(|(t, _)| *t);
    let Some((_, file)) = newest else { return out };
    let Ok(text) = std::fs::read_to_string(file) else { return out };
    // Each app is a block opened by a line holding just its id: "359550" … "Playtime" "8123".
    let mut current: Option<String> = None;
    for line in text.lines() {
        let t = line.trim();
        let parts: Vec<&str> = t.split('"').collect();
        if parts.len() == 3 && parts[1].chars().all(|c| c.is_ascii_digit()) && !parts[1].is_empty() {
            current = Some(parts[1].to_string());
        } else if parts.len() >= 5 && parts[1] == "Playtime" {
            if let (Some(id), Ok(m)) = (&current, parts[3].parse::<u64>()) {
                out.insert(id.clone(), m);
            }
        }
    }
    out
}

/// Every game: installed ones from the stores plus the ones you added, with the dock's own
/// playtime and last-played times folded in. Hidden ones are included (the panel filters).
pub fn all_games(app: &tauri::AppHandle) -> Vec<Game> {
    let mut games: Vec<Game> = steam_games();
    for g in epic_games().into_iter().chain(store_games()) {
        // A game installed through Steam may also be listed by its publisher's own installer.
        if !games.iter().any(|x| x.name.eq_ignore_ascii_case(&g.name)) {
            games.push(g);
        }
    }
    let data = crate::gamedata::data(app);
    for m in &data.manual {
        games.push(Game {
            id: m.id.clone(),
            name: m.name.clone(),
            store: "Added by you".into(),
            launch: m.exe.clone(),
            art: None,
            art_url: None,
            icon: Some(m.exe.clone()),
            last_played: 0,
            dir: Path::new(&m.exe).parent().map(|d| d.to_string_lossy().to_string()),
            minutes: 0,
        });
    }
    let steam_minutes = steam_playtime();
    for g in &mut games {
        if let Some(id) = g.id.strip_prefix("steam:") {
            g.minutes = steam_minutes.get(id).copied().unwrap_or(0);
        }
        if let Some(p) = data.played.get(&g.id) {
            g.last_played = g.last_played.max(p.last);
            if !g.id.starts_with("steam:") {
                g.minutes = p.seconds / 60;
            }
        }
    }
    games.sort_by(|a, b| b.last_played.cmp(&a.last_played).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    games
}

/// The library game a running exe belongs to: the one whose install folder holds it.
pub fn game_for_exe(games: &[Game], exe: &str) -> Option<Game> {
    let exe = exe.to_lowercase();
    games
        .iter()
        .filter_map(|g| {
            let dir = g.dir.as_ref()?.trim_end_matches('\\').to_lowercase();
            (!dir.is_empty() && exe.starts_with(&format!("{dir}\\"))).then_some((dir.len(), g))
        })
        .max_by_key(|(len, _)| *len) // the most specific folder wins
        .map(|(_, g)| g.clone())
}

/// Every installed game we can find, most recently played first, then A–Z.
#[tauri::command]
pub async fn list_games(app: tauri::AppHandle) -> Vec<Game> {
    // Let the page show Steam's local cover images.
    if let Some(steam) = steam_path() {
        let _ = app.asset_protocol_scope().allow_directory(steam.join(r"appcache\librarycache"), true);
    }
    all_games(&app)
}
