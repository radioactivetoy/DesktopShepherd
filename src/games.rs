//! The Games box: it finds the games installed through Steam, Epic Games, GOG Galaxy, Ubisoft
//! Connect, the EA app, Battle.net and the Xbox app, and lists them as icons.
//!
//! Nothing is asked of the stores and nothing is sent anywhere: the stores leave lists of what is
//! installed on this PC (small files in their folders, entries in the registry) and we only read
//! them. A store that is not installed is skipped; a store whose files look different from what
//! we expect gives an empty tab and never an error.
//!
//! How it fits the rest of the program:
//! - A game is a `DeskItem` whose path is `game:<store>:<id>`; the desktop reader (`desktop::scan`)
//!   adds them to the shared item list when a Games box exists (`scan_items`), so the boxes,
//!   quick search and the change detection treat them like any other item.
//! - Starting one goes through the store (`launch_target`, used by `desktop::open_item`), so
//!   friends, saves and updates keep working.
//! - Its icon comes from the game's program or from the store's own picture (`icon_source`,
//!   used by the icon loader thread), else a plain coloured tile.
//! - Reading is cheap and rare: `scan_items` only reads the stores again when something changed
//!   in their folders (a folder time stamp, a game's manifest file, the number of registry entries)
//!   or after ten minutes. Nothing runs when no box asks for games.

use crate::model::{Category, DeskItem};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Store {
    Steam,
    Epic,
    Gog,
    Ubisoft,
    Ea,
    Battlenet,
    Xbox,
}

/// In the order the tabs are shown.
pub const STORES: [Store; 7] = [Store::Steam, Store::Epic, Store::Gog, Store::Ubisoft, Store::Ea, Store::Battlenet, Store::Xbox];

impl Store {
    /// What is saved in the layout.
    pub fn key(self) -> &'static str {
        match self {
            Store::Steam => "steam",
            Store::Epic => "epic",
            Store::Gog => "gog",
            Store::Ubisoft => "ubisoft",
            Store::Ea => "ea",
            Store::Battlenet => "battlenet",
            Store::Xbox => "xbox",
        }
    }

    pub fn from_key(key: &str) -> Option<Store> {
        STORES.iter().copied().find(|s| s.key() == key)
    }

    /// The store's name (brand names are not translated).
    pub fn label(self) -> &'static str {
        match self {
            Store::Steam => "Steam",
            Store::Epic => "Epic Games",
            Store::Gog => "GOG Galaxy",
            Store::Ubisoft => "Ubisoft Connect",
            Store::Ea => "EA app",
            Store::Battlenet => "Battle.net",
            Store::Xbox => "Xbox app and Microsoft Store",
        }
    }

    /// The short name for a tab and for the small label on an icon.
    pub fn short(self) -> &'static str {
        match self {
            Store::Steam => "Steam",
            Store::Epic => "Epic",
            Store::Gog => "GOG",
            Store::Ubisoft => "Ubisoft",
            Store::Ea => "EA",
            Store::Battlenet => "Battle.net",
            Store::Xbox => "Xbox",
        }
    }

    /// A new Games box starts with every store on except Battle.net (its list is the hardest to
    /// read, so the person turns it on if they want it).
    pub fn on_by_default(self) -> bool {
        self != Store::Battlenet
    }

    fn bit(self) -> u32 {
        1 << STORES.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// The stores a list of saved keys stands for, as a bit mask for `scan_items`.
pub fn mask_of(keys: &[String]) -> u32 {
    keys.iter().filter_map(|k| Store::from_key(k)).fold(0, |m, s| m | s.bit())
}

/// How a game is started.
#[derive(Clone, Debug, PartialEq)]
pub enum Launch {
    /// An address the store's own program handles (`steam://rungameid/220`...), or a
    /// `shell:AppsFolder\...` name for a game from the Xbox app.
    Uri(String),
    /// The game's program, started directly.
    Exe(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Game {
    pub store: Store,
    pub id: String,
    pub name: String,
    pub launch: Launch,
    /// A picture or program to take the icon from.
    pub icon: Option<PathBuf>,
    /// The game's own folder (when known).
    pub folder: Option<PathBuf>,
    /// Seconds since 1970 (when it was installed or last changed), for sorting by date.
    pub modified: u64,
}

const PREFIX: &str = "game:";

/// The path of a game's item in a box.
pub fn item_path(store: Store, id: &str) -> String {
    format!("{PREFIX}{}:{id}", store.key())
}

/// True for the path of a game found by a store (not for a program the person added by hand).
pub fn is_game_path(path: &str) -> bool {
    path.starts_with(PREFIX)
}

/// The store a game's item path belongs to.
pub fn store_of(path: &str) -> Option<Store> {
    let rest = path.strip_prefix(PREFIX)?;
    Store::from_key(rest.split(':').next()?)
}

fn to_item(g: &Game) -> DeskItem {
    DeskItem {
        path: item_path(g.store, &g.id),
        name: g.name.clone(),
        ext: String::new(),
        is_dir: false,
        category: Category::Apps,
        on_desktop: false,
        size: 0,
        modified: g.modified,
        hidden: false,
    }
}

// ---- what is known now ----------------------------------------------------------------------

struct State {
    at: Instant,
    mask: u32,
    stamp: u64,
    games: Vec<Game>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// The games by lower-case item path: for starting one and for its icon.
static KNOWN: Mutex<Option<HashMap<String, Game>>> = Mutex::new(None);
/// The folders whose changes mean "look again" (given to the folder watcher).
static WATCH: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// What was last written to the log (so a repeat is not written again).
static LOGGED: Mutex<String> = Mutex::new(String::new());

/// Looked at again at least this often, whatever the stamps say.
const REREAD_AFTER: Duration = Duration::from_secs(600);

/// The folders to watch for changes (non-recursive). Cheap: it is asked every few seconds.
pub fn watch_dirs() -> Vec<PathBuf> {
    WATCH.lock().map(|w| w.clone()).unwrap_or_default()
}

/// The games of the stores in `mask`, as items. Reads the stores only when something changed in
/// them since the last read (or after ten minutes); otherwise gives the last answer.
pub fn scan_items(mask: u32) -> Vec<DeskItem> {
    if mask == 0 {
        return Vec::new();
    }
    let stamp = std::panic::catch_unwind(|| stamp_of(mask)).unwrap_or(0);
    let cached: Option<Vec<Game>> = STATE.lock().ok().and_then(|s| s.as_ref().filter(|c| c.mask == mask && c.stamp == stamp && c.at.elapsed() < REREAD_AFTER).map(|c| c.games.clone()));
    let games = match cached {
        Some(g) => g,
        None => {
            let g = std::panic::catch_unwind(|| read_all(mask)).unwrap_or_default();
            if let Ok(mut s) = STATE.lock() {
                *s = Some(State { at: Instant::now(), mask, stamp, games: g.clone() });
            }
            publish(&g);
            g
        }
    };
    games.iter().map(to_item).collect()
}

fn publish(games: &[Game]) {
    if let Ok(mut k) = KNOWN.lock() {
        *k = Some(games.iter().map(|g| (item_path(g.store, &g.id).to_lowercase(), g.clone())).collect());
    }
    // One line in the log when the count of a store changes (it helps to see what was found).
    let line = STORES
        .iter()
        .filter_map(|s| {
            let n = games.iter().filter(|g| g.store == *s).count();
            (n > 0).then(|| format!("{} {n}", s.short()))
        })
        .collect::<Vec<_>>()
        .join(", ");
    if let Ok(mut last) = LOGGED.lock() {
        if *last != line {
            crate::storage::log_line(&format!("games found: {}", if line.is_empty() { "none" } else { &line }));
            *last = line;
        }
    }
}

fn game_of(path: &str) -> Option<Game> {
    KNOWN.lock().ok()?.as_ref()?.get(&path.to_lowercase()).cloned()
}

/// What to give Windows to start the game of this item path: an address or a program's path.
/// None when the game is not (or no longer) known.
pub fn launch_target(path: &str) -> Option<String> {
    Some(match game_of(path)?.launch {
        Launch::Uri(u) => u,
        Launch::Exe(p) => p.to_string_lossy().to_string(),
    })
}

/// The game's own folder, for "Open game folder".
pub fn folder_of(path: &str) -> Option<PathBuf> {
    game_of(path)?.folder
}

/// Where the icon of the game at this item path comes from: Some((file, name)) with the picture or
/// program to take it from (if any) and the game's name (for the plain tile when there is none).
pub fn icon_source(path: &str) -> Option<(Option<PathBuf>, String)> {
    let g = game_of(path)?;
    Some((g.icon, g.name))
}

// ---- reading the stores ---------------------------------------------------------------------

fn read_all(mask: u32) -> Vec<Game> {
    let mut all = Vec::new();
    let mut watch: Vec<PathBuf> = Vec::new();
    for store in STORES {
        if mask & store.bit() == 0 {
            continue;
        }
        let found = std::panic::catch_unwind(|| match store {
            Store::Steam => read_steam(),
            Store::Epic => read_epic(),
            Store::Gog => read_gog(),
            Store::Ubisoft => read_ubisoft(),
            Store::Ea => read_ea(),
            Store::Battlenet => read_battlenet(),
            Store::Xbox => read_xbox(),
        });
        if let Ok((games, dirs)) = found {
            all.extend(games);
            watch.extend(dirs);
        }
    }
    watch.sort();
    watch.dedup();
    if let Ok(mut w) = WATCH.lock() {
        *w = watch;
    }
    // The same game twice (a store listing it twice): one.
    let mut seen = std::collections::HashSet::new();
    all.retain(|g| seen.insert(item_path(g.store, &g.id).to_lowercase()));
    all
}

/// A cheap fingerprint of what the stores' folders and registry lists look like now: when it
/// changes, a game was installed, updated or removed.
fn stamp_of(mask: u32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    mask.hash(&mut h);
    let dirs = watch_dirs();
    for d in &dirs {
        modified_secs(d).hash(&mut h);
        // Steam: each game's manifest changes when it finishes installing or is updated.
        if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("steamapps")) {
            if let Ok(rd) = std::fs::read_dir(d) {
                for e in rd.flatten().take(5000) {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if n.starts_with("appmanifest_") {
                        (n, e.metadata().ok().map(|m| m.len()), e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs())).hash(&mut h);
                    }
                }
            }
        }
    }
    registry_stamp(mask).hash(&mut h);
    h.finish()
}

fn modified_secs(p: &Path) -> Option<u64> {
    std::fs::metadata(p).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

#[cfg(windows)]
fn registry_stamp(mask: u32) -> u64 {
    let mut total = 0u64;
    for (store, local_machine, path) in registry_lists() {
        if mask & store.bit() != 0 {
            total = total.wrapping_mul(31).wrapping_add(reg::count(local_machine, path));
        }
    }
    total
}

#[cfg(not(windows))]
fn registry_stamp(_mask: u32) -> u64 {
    0
}

/// The registry lists whose size tells that something was installed or removed.
#[cfg(windows)]
fn registry_lists() -> [(Store, bool, &'static str); 7] {
    [
        (Store::Gog, true, r"SOFTWARE\WOW6432Node\GOG.com\Games"),
        (Store::Ubisoft, true, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs"),
        (Store::Ea, true, r"SOFTWARE\WOW6432Node\EA Games"),
        (Store::Ea, true, r"SOFTWARE\EA Games"),
        (Store::Battlenet, true, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (Store::Battlenet, true, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (Store::Xbox, false, XBOX_PACKAGES),
    ]
}

type Found = (Vec<Game>, Vec<PathBuf>);

/// A text file read whole, at most 1 MB (manifests are small; anything bigger is not one).
fn read_text(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut s = String::new();
    std::fs::File::open(path).ok()?.take(1_000_000).read_to_string(&mut s).ok()?;
    Some(s)
}

// ---- Steam ----------------------------------------------------------------------------------

/// A parsed Valve text file (`libraryfolders.vdf`, `appmanifest_*.acf`): text or a list of named
/// values, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Vdf {
    Text(String),
    Map(Vec<(String, Vdf)>),
}

impl Vdf {
    /// The value named `key` (case does not matter).
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Map(v) => v.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v),
            Vdf::Text(_) => None,
        }
    }
    pub fn text(&self) -> Option<&str> {
        match self {
            Vdf::Text(s) => Some(s),
            Vdf::Map(_) => None,
        }
    }
    fn text_of(&self, key: &str) -> Option<&str> {
        self.get(key)?.text()
    }
}

/// Reads Valve's text format: `"key" "value"` and `"key" { ... }`. Returns the top level as a
/// map. Anything it can't follow gives None (never a panic): the nesting is limited and the
/// quotes may carry `\\`, `\"` and `\n`.
pub fn parse_vdf(text: &str) -> Option<Vdf> {
    #[derive(Debug, PartialEq)]
    enum Tok {
        Str(String),
        Open,
        Close,
    }
    let mut toks = Vec::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            '"' => {
                chars.next();
                let mut s = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            'n' => s.push('\n'),
                            't' => s.push('\t'),
                            other => s.push(other),
                        },
                        ch => s.push(ch),
                    }
                }
                toks.push(Tok::Str(s));
            }
            '{' => {
                chars.next();
                toks.push(Tok::Open);
            }
            '}' => {
                chars.next();
                toks.push(Tok::Close);
            }
            '/' => {
                // A comment up to the end of the line.
                while let Some(&c) = chars.peek() {
                    if c == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            c if c.is_whitespace() => {
                chars.next();
            }
            _ => return None,
        }
        if toks.len() > 400_000 {
            return None;
        }
    }
    fn map(toks: &[Tok], i: &mut usize, depth: usize) -> Option<Vec<(String, Vdf)>> {
        if depth > 24 {
            return None;
        }
        let mut out = Vec::new();
        while *i < toks.len() {
            match &toks[*i] {
                Tok::Close => return Some(out),
                Tok::Open => return None,
                Tok::Str(k) => {
                    *i += 1;
                    match toks.get(*i)? {
                        Tok::Str(v) => {
                            out.push((k.clone(), Vdf::Text(v.clone())));
                            *i += 1;
                        }
                        Tok::Open => {
                            *i += 1;
                            let inner = map(toks, i, depth + 1)?;
                            if toks.get(*i) != Some(&Tok::Close) {
                                return None;
                            }
                            *i += 1;
                            out.push((k.clone(), Vdf::Map(inner)));
                        }
                        Tok::Close => return None,
                    }
                }
            }
        }
        Some(out)
    }
    let mut i = 0;
    let top = map(&toks, &mut i, 0)?;
    (i == toks.len()).then_some(Vdf::Map(top))
}

/// The folders holding Steam games, from `libraryfolders.vdf` (both its old form, `"1" "D:\\Games"`,
/// and the new one, `"1" { "path" "D:\\Games" ... }`).
pub fn steam_library_paths(vdf: &Vdf) -> Vec<PathBuf> {
    let Some(Vdf::Map(root)) = vdf.get("libraryfolders") else { return Vec::new() };
    root.iter()
        .filter(|(k, _)| k.chars().all(|c| c.is_ascii_digit()))
        .filter_map(|(_, v)| match v {
            Vdf::Text(p) => Some(p.as_str()),
            Vdf::Map(_) => v.text_of("path"),
        })
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Steam's own helper packages that sit in the library like games but are not games.
fn steam_tool(appid: &str, name: &str) -> bool {
    const IDS: [&str; 7] = ["228980", "1070560", "1391110", "1628350", "1493710", "1826330", "2180100"];
    let n = name.to_lowercase();
    IDS.contains(&appid) || n.starts_with("proton ") || n.starts_with("steam linux runtime") || n.starts_with("steamworks") || n == "proton experimental" || n.starts_with("proton-")
}

/// One game from the text of its `appmanifest_<id>.acf`. None when it is not fully installed (a
/// download under way, or just queued), is a Steam helper, or lacks a name.
pub fn steam_game(acf: &str, modified: u64) -> Option<(Game, String)> {
    let v = parse_vdf(acf)?;
    let st = v.get("AppState")?;
    let appid = st.text_of("appid")?.trim().to_string();
    let name = st.text_of("name")?.trim().to_string();
    let flags: u64 = st.text_of("StateFlags").and_then(|f| f.trim().parse().ok()).unwrap_or(0);
    let installdir = st.text_of("installdir").unwrap_or("").to_string();
    // 4 = fully installed (other bits: an update is queued or under way; it still starts).
    if flags & 4 == 0 || appid.is_empty() || !appid.chars().all(|c| c.is_ascii_digit()) || name.is_empty() || steam_tool(&appid, &name) {
        return None;
    }
    let last: u64 = st.text_of("LastUpdated").and_then(|f| f.trim().parse().ok()).unwrap_or(modified);
    Some((
        Game { store: Store::Steam, launch: Launch::Uri(format!("steam://rungameid/{appid}")), id: appid, name, icon: None, folder: None, modified: last },
        installdir,
    ))
}

/// How good a file in Steam's picture cache is as a small icon (0 = not usable): the game's own
/// icon first, then its tall cover, then wide pictures (they are cut to a square).
pub fn steam_picture_score(file_name: &str) -> u8 {
    let n = file_name.to_lowercase();
    let Some(stem) = n.strip_suffix(".jpg").or_else(|| n.strip_suffix(".png")).or_else(|| n.strip_suffix(".jpeg")) else { return 0 };
    let hex = stem.len() == 40 && stem.chars().all(|c| c.is_ascii_hexdigit());
    if hex || stem.ends_with("_icon") || stem == "icon" {
        5
    } else if stem.contains("library_600x900") || stem.contains("library_capsule") {
        4
    } else if stem.contains("capsule_231x87") || stem.contains("header") || stem.contains("library_header") {
        2
    } else {
        0
    }
}

/// The best picture Steam kept for this game, if any (`appcache\librarycache`, in either of the
/// layouts Steam has used: files named after the game, or a folder per game, maybe with
/// sub-folders).
fn steam_picture(steam: &Path, appid: &str) -> Option<PathBuf> {
    let cache = steam.join("appcache").join("librarycache");
    let mut best: Option<(u8, PathBuf)> = None;
    let mut consider = |p: PathBuf, name: &str| {
        let s = steam_picture_score(name);
        if s > 0 && best.as_ref().is_none_or(|(b, _)| s > *b) {
            best = Some((s, p));
        }
    };
    // Old layout: "<appid>_icon.jpg", "<appid>_library_600x900.jpg" next to each other.
    let dir = cache.join(appid);
    let mut stack = vec![(dir, 0u8)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten().take(200) {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 2 {
                    stack.push((p, depth + 1));
                }
            } else {
                consider(p, &name);
            }
        }
    }
    for suffix in ["icon.jpg", "library_600x900.jpg"] {
        let p = cache.join(format!("{appid}_{suffix}"));
        if p.is_file() {
            consider(p, &format!("{appid}_{suffix}"));
        }
    }
    best.map(|(_, p)| p)
}

fn read_steam() -> Found {
    let Some(steam) = steam_dir() else { return Default::default() };
    let mut libs = vec![steam.clone()];
    if let Some(v) = read_text(&steam.join("steamapps").join("libraryfolders.vdf")).and_then(|t| parse_vdf(&t)) {
        for p in steam_library_paths(&v) {
            if !libs.iter().any(|l| l.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy())) {
                libs.push(p);
            }
        }
    }
    let (mut games, mut dirs) = (Vec::new(), Vec::new());
    for lib in libs {
        let apps = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else { continue };
        dirs.push(apps.clone());
        for e in rd.flatten().take(5000) {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let modified = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            let Some((mut g, installdir)) = read_text(&e.path()).and_then(|t| steam_game(&t, modified)) else { continue };
            // A manifest left behind after the game's folder was deleted by hand is not a game.
            let folder = apps.join("common").join(&installdir);
            if installdir.is_empty() || !folder.is_dir() {
                continue;
            }
            g.folder = Some(folder);
            g.icon = steam_picture(&steam, &g.id);
            games.push(g);
        }
    }
    (games, dirs)
}

fn steam_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(p) = reg::string(false, r"Software\Valve\Steam", "SteamPath").filter(|p| Path::new(p).is_dir()) {
        return Some(PathBuf::from(p));
    }
    let pf = std::env::var_os("ProgramFiles(x86)").or_else(|| std::env::var_os("ProgramFiles"))?;
    let p = PathBuf::from(pf).join("Steam");
    p.is_dir().then_some(p)
}

// ---- Epic Games -----------------------------------------------------------------------------

/// One game from the text of an Epic launcher manifest (`*.item`, JSON). None for what is not an
/// installed game: a half-finished install, add-ons, Unreal Engine and its tools.
pub fn epic_game(json: &str, modified: u64) -> Option<Game> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let (name, app, loc) = (text("DisplayName"), text("AppName"), text("InstallLocation"));
    if name.is_empty() || app.is_empty() || loc.is_empty() || v.get("bIsIncompleteInstall").and_then(|b| b.as_bool()).unwrap_or(false) {
        return None;
    }
    // An add-on of another game.
    let main = text("MainGameAppName");
    if !main.is_empty() && main != app {
        return None;
    }
    if app.starts_with("UE_") || app.contains("QuixelBridge") {
        return None;
    }
    let cats: Vec<String> = v.get("AppCategories").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|c| c.as_str()).map(|c| c.to_lowercase()).collect()).unwrap_or_default();
    if cats.iter().any(|c| matches!(c.as_str(), "engines" | "plugins" | "addons" | "digital_assets" | "assets")) {
        return None;
    }
    let (ns, item) = (text("CatalogNamespace"), text("CatalogItemId"));
    let uri = if !ns.is_empty() && !item.is_empty() {
        format!("com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true")
    } else {
        format!("com.epicgames.launcher://apps/{app}?action=launch&silent=true")
    };
    let exe = text("LaunchExecutable");
    let folder = PathBuf::from(&loc);
    let icon = (!exe.is_empty()).then(|| folder.join(exe.replace('/', "\\")));
    Some(Game { store: Store::Epic, id: app, name, launch: Launch::Uri(uri), icon, folder: Some(folder), modified })
}

fn read_epic() -> Found {
    let Some(pd) = std::env::var_os("ProgramData") else { return Default::default() };
    let dir = PathBuf::from(pd).join("Epic").join("EpicGamesLauncher").join("Data").join("Manifests");
    let Ok(rd) = std::fs::read_dir(&dir) else { return Default::default() };
    let mut games = Vec::new();
    for e in rd.flatten().take(2000) {
        let p = e.path();
        if p.extension().is_none_or(|x| !x.eq_ignore_ascii_case("item")) {
            continue;
        }
        let modified = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        if let Some(g) = read_text(&p).and_then(|t| epic_game(&t, modified)) {
            // A manifest left behind after the folder was deleted by hand.
            if g.folder.as_ref().is_some_and(|f| f.is_dir()) {
                games.push(g);
            }
        }
    }
    (games, vec![dir])
}

// ---- GOG Galaxy, Ubisoft Connect, the EA app, Battle.net (registry) ---------------------------

/// A game's program, found by looking at the programs in its folder (not deeper): the one named
/// like the folder if there is one, else the biggest that is not an uninstaller, a crash reporter
/// or a setup helper.
pub fn pick_exe(dir_name: &str, files: &[(String, u64)]) -> Option<String> {
    const SKIP: [&str; 12] = ["unins", "crash", "redist", "setup", "install", "vc_redist", "dxsetup", "dotnet", "report", "update", "helper", "cleanup"];
    let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let want = squash(dir_name);
    let ok: Vec<&(String, u64)> = files.iter().filter(|(n, _)| n.to_lowercase().ends_with(".exe") && !SKIP.iter().any(|s| n.to_lowercase().contains(s))).collect();
    if let Some((n, _)) = ok.iter().find(|(n, _)| {
        let stem = squash(n.trim_end_matches(".exe").trim_end_matches(".EXE"));
        !want.is_empty() && stem.len() >= 3 && (stem == want || want.contains(&stem) || stem.contains(&want))
    }) {
        return Some(n.clone());
    }
    ok.iter().max_by_key(|(_, size)| *size).map(|(n, _)| n.clone())
}

fn main_exe(dir: &Path) -> Option<PathBuf> {
    let files: Vec<(String, u64)> = std::fs::read_dir(dir).ok()?.flatten().take(300).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| (e.file_name().to_string_lossy().to_string(), e.metadata().map(|m| m.len()).unwrap_or(0))).collect();
    let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    pick_exe(&name, &files).map(|n| dir.join(n))
}

/// A folder name from a registry path such as `C:/Games/Far Cry 6/` (either kind of slash).
pub fn last_folder_name(path: &str) -> String {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").trim().to_string()
}

#[cfg(windows)]
fn read_gog() -> Found {
    let mut games = Vec::new();
    for k in reg::subkeys(true, r"SOFTWARE\WOW6432Node\GOG.com\Games") {
        let (Some(name), Some(exe)) = (k.values.get("gamename"), k.values.get("exe")) else { continue };
        // Add-ons name the game they belong to.
        if k.values.get("dependson").is_some_and(|d| !d.trim().is_empty()) || name.trim().is_empty() || !Path::new(exe).is_file() {
            continue;
        }
        let folder = k.values.get("path").map(PathBuf::from).or_else(|| Path::new(exe).parent().map(|p| p.to_path_buf()));
        games.push(Game { store: Store::Gog, id: k.name.clone(), name: name.trim().to_string(), launch: Launch::Exe(PathBuf::from(exe)), icon: Some(PathBuf::from(exe)), folder, modified: 0 });
    }
    (games, Vec::new())
}

#[cfg(windows)]
fn read_ubisoft() -> Found {
    let mut games = Vec::new();
    for k in reg::subkeys(true, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs") {
        let Some(dir) = k.values.get("installdir").map(|d| d.replace('/', "\\")) else { continue };
        let folder = PathBuf::from(&dir);
        let name = last_folder_name(&dir);
        if name.is_empty() || !folder.is_dir() || !k.name.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let icon = main_exe(&folder);
        games.push(Game { store: Store::Ubisoft, id: k.name.clone(), name, launch: Launch::Uri(format!("uplay://launch/{}/0", k.name)), icon, folder: Some(folder), modified: 0 });
    }
    (games, Vec::new())
}

#[cfg(windows)]
fn read_ea() -> Found {
    let mut games = Vec::new();
    for path in [r"SOFTWARE\WOW6432Node\EA Games", r"SOFTWARE\EA Games"] {
        for k in reg::subkeys(true, path) {
            let Some(dir) = k.values.get("install dir").or_else(|| k.values.get("installdir")).map(|d| d.replace('/', "\\")) else { continue };
            let folder = PathBuf::from(&dir);
            if k.name.trim().is_empty() || !folder.is_dir() {
                continue;
            }
            let Some(exe) = main_exe(&folder) else { continue };
            games.push(Game { store: Store::Ea, id: k.name.clone(), name: k.name.trim().to_string(), launch: Launch::Exe(exe.clone()), icon: Some(exe), folder: Some(folder), modified: 0 });
        }
    }
    (games, Vec::new())
}

#[cfg(windows)]
fn read_battlenet() -> Found {
    let mut games = Vec::new();
    for path in [r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"] {
        for k in reg::subkeys(true, path) {
            let (Some(name), Some(publisher), Some(dir)) = (k.values.get("displayname"), k.values.get("publisher"), k.values.get("installlocation")) else { continue };
            if !publisher.to_lowercase().contains("blizzard") || name.to_lowercase().starts_with("battle.net") {
                continue;
            }
            let folder = PathBuf::from(dir.replace('/', "\\"));
            if !folder.is_dir() {
                continue;
            }
            let Some(exe) = main_exe(&folder) else { continue };
            games.push(Game { store: Store::Battlenet, id: k.name.clone(), name: name.trim().to_string(), launch: Launch::Exe(exe.clone()), icon: Some(exe), folder: Some(folder), modified: 0 });
        }
    }
    (games, Vec::new())
}

// ---- Xbox app and Microsoft Store -------------------------------------------------------------

#[cfg(windows)]
const XBOX_PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

/// The package family name of a package's full name (`Name_Version_Arch_ResourceId_PublisherId`):
/// `Name_PublisherId`. None for a language pack or anything else that is not a plain package.
pub fn package_family(full_name: &str) -> Option<String> {
    let parts: Vec<&str> = full_name.split('_').collect();
    if parts.len() != 5 || !parts[3].is_empty() || parts[0].is_empty() || parts[4].is_empty() {
        return None;
    }
    Some(format!("{}_{}", parts[0], parts[4]))
}

/// The value of `attr` on the first `<tag ...>` in an XML text (no real XML parsing: the files are
/// machine-written and we only want a few attributes).
pub fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    while let Some(at) = xml[from..].find(&open) {
        let start = from + at + open.len();
        // Not a longer tag name (`<Executable` is not `<ExecutableList`).
        if xml[start..].chars().next().is_some_and(|c| c.is_alphanumeric()) {
            from = start;
            continue;
        }
        let end = start + xml[start..].find('>')?;
        let head = &xml[start..end];
        let key = format!("{attr}=\"");
        let mut search = 0;
        while let Some(k) = head[search..].find(&key) {
            let k = search + k;
            if k == 0 || head[..k].ends_with(char::is_whitespace) {
                let rest = &head[k + key.len()..];
                return rest.find('"').map(|q| rest[..q].to_string());
            }
            search = k + key.len();
        }
        return None;
    }
    None
}

/// A game of the Xbox app from its `MicrosoftGame.config`: (display name or empty, program id,
/// tile picture, relative). Games of the Xbox app and Game Pass carry this file; most older Store
/// apps do not, which is why those can't be told from other apps.
pub fn xbox_config(xml: &str) -> (String, String, String) {
    let name = xml_attr(xml, "ShellVisuals", "DefaultDisplayName").filter(|n| !n.starts_with("ms-resource:")).unwrap_or_default();
    let id = xml_attr(xml, "Executable", "Id").filter(|i| !i.is_empty()).unwrap_or_else(|| "Game".to_string());
    let logo = ["Square150x150Logo", "Square44x44Logo", "StoreLogo"].iter().find_map(|a| xml_attr(xml, "ShellVisuals", a)).unwrap_or_default();
    (name, id, logo)
}

/// "ForzaHorizon5" -> "Forza Horizon 5": a readable name from a folder name.
pub fn spaced_name(folder: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = folder.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 {
            let p = chars[i - 1];
            if (c.is_uppercase() && (p.is_lowercase() || p.is_ascii_digit())) || (c.is_ascii_digit() && p.is_alphabetic()) {
                out.push(' ');
            }
        }
        out.push(if *c == '_' { ' ' } else { *c });
    }
    out.trim().to_string()
}

#[cfg(windows)]
fn read_xbox() -> Found {
    let mut games = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for k in reg::subkeys(false, XBOX_PACKAGES) {
        let Some(family) = package_family(&k.name) else { continue };
        let Some(root) = k.values.get("path").or_else(|| k.values.get("packagerootfolder")).map(PathBuf::from) else { continue };
        let Some(xml) = read_text(&root.join("MicrosoftGame.config")) else { continue };
        let (display, app_id, logo) = xbox_config(&xml);
        // "X:\XboxGames\Forza Horizon 5\Content": the folder above Content names the game.
        let folder_name = root.parent().filter(|_| root.file_name().is_some_and(|n| n.eq_ignore_ascii_case("content"))).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string());
        let name = if !display.is_empty() {
            display
        } else if let Some(f) = folder_name {
            f
        } else {
            spaced_name(k.name.split('_').next().unwrap_or("").rsplit('.').next().unwrap_or(""))
        };
        if name.is_empty() {
            continue;
        }
        if let Some(games_dir) = root.parent().and_then(|p| p.parent()).filter(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("xboxgames"))) {
            dirs.push(games_dir.to_path_buf());
        }
        let icon = (!logo.is_empty()).then(|| root.join(logo.replace('/', "\\")));
        games.push(Game { store: Store::Xbox, id: family.clone(), name, launch: Launch::Uri(format!("shell:AppsFolder\\{family}!{app_id}")), icon, folder: Some(root), modified: 0 });
    }
    (games, dirs)
}

#[cfg(not(windows))]
fn read_gog() -> Found {
    Default::default()
}
#[cfg(not(windows))]
fn read_ubisoft() -> Found {
    Default::default()
}
#[cfg(not(windows))]
fn read_ea() -> Found {
    Default::default()
}
#[cfg(not(windows))]
fn read_battlenet() -> Found {
    Default::default()
}
#[cfg(not(windows))]
fn read_xbox() -> Found {
    Default::default()
}

#[cfg(windows)]
mod reg {
    //! Small read-only helpers over the registry (nothing is ever written).
    use std::collections::HashMap;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::types::FromRegValue;
    use winreg::{RegKey, RegValue};

    pub struct Sub {
        pub name: String,
        /// Text and number values; the names are lower-case.
        pub values: HashMap<String, String>,
    }

    fn open(local_machine: bool, path: &str) -> Option<RegKey> {
        let root = RegKey::predef(if local_machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER });
        root.open_subkey_with_flags(path, KEY_READ).ok()
    }

    fn text_of(v: &RegValue) -> Option<String> {
        String::from_reg_value(v).ok().or_else(|| u32::from_reg_value(v).ok().map(|n| n.to_string()))
    }

    /// One text value.
    pub fn string(local_machine: bool, path: &str, name: &str) -> Option<String> {
        let k = open(local_machine, path)?;
        let v = k.get_raw_value(name).ok()?;
        text_of(&v)
    }

    /// How many entries a key has (a cheap way to notice installs and removals).
    pub fn count(local_machine: bool, path: &str) -> u64 {
        open(local_machine, path).and_then(|k| k.query_info().ok()).map(|i| i.sub_keys as u64).unwrap_or(0)
    }

    /// The entries of a key with their values (at most 3000 entries).
    pub fn subkeys(local_machine: bool, path: &str) -> Vec<Sub> {
        let Some(key) = open(local_machine, path) else { return Vec::new() };
        let mut out = Vec::new();
        for name in key.enum_keys().flatten().take(3000) {
            let Ok(sub) = key.open_subkey_with_flags(&name, KEY_READ) else { continue };
            let mut values = HashMap::new();
            for (n, v) in sub.enum_values().flatten().take(200) {
                if let Some(t) = text_of(&v) {
                    values.insert(n.to_lowercase(), t);
                }
            }
            out.push(Sub { name, values });
        }
        out
    }
}

// ---- icons ----------------------------------------------------------------------------------

/// A square icon from a picture: its middle part (wide and tall pictures are cut, not squeezed).
pub fn square_icon(img: &image::DynamicImage, size: u32) -> egui::ColorImage {
    use image::GenericImageView;
    let (w, h) = img.dimensions();
    let side = w.min(h).max(1);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let small = cropped.resize_exact(size, size, image::imageops::FilterType::Triangle).to_rgba8();
    egui::ColorImage::from_rgba_unmultiplied([size as usize, size as usize], small.as_raw())
}

/// The plain tile of a game without a picture: a rounded square in a colour taken from its name,
/// with a small game controller drawn on it.
pub fn tile_icon(name: &str, size: u32) -> egui::ColorImage {
    let mut hsh: u32 = 2166136261;
    for b in name.bytes() {
        hsh = (hsh ^ b as u32).wrapping_mul(16777619);
    }
    let c = egui::ecolor::Hsva::new((hsh % 360) as f32 / 360.0, 0.5, 0.55, 1.0);
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let n = size.max(8) as usize;
    let mut px = vec![egui::Color32::TRANSPARENT; n * n];
    // Signed distance to a rounded rectangle centred on (cx, cy), in pixels.
    let sdf = |x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, rad: f32| {
        let (dx, dy) = ((x - cx).abs() - (hw - rad), (y - cy).abs() - (hh - rad));
        (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() + dx.max(dy).min(0.0) - rad
    };
    let s = n as f32;
    for yy in 0..n {
        for xx in 0..n {
            let (x, y) = ((xx as f32 + 0.5) / s, (yy as f32 + 0.5) / s);
            // The tile.
            let a = (0.5 - sdf(x, y, 0.5, 0.5, 0.5, 0.5, 0.16) * s).clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            // The controller: a body, a cross on the left, two buttons on the right.
            let body = sdf(x, y, 0.5, 0.54, 0.31, 0.16, 0.14);
            let cross = sdf(x, y, 0.36, 0.54, 0.09, 0.027, 0.01).min(sdf(x, y, 0.36, 0.54, 0.027, 0.09, 0.01));
            let b1 = sdf(x, y, 0.62, 0.58, 0.04, 0.04, 0.04);
            let b2 = sdf(x, y, 0.70, 0.49, 0.04, 0.04, 0.04);
            let ink = (0.5 - body * s).clamp(0.0, 1.0);
            let holes = (0.5 - cross.min(b1).min(b2) * s).clamp(0.0, 1.0);
            let white = (ink * (1.0 - holes)).clamp(0.0, 1.0) * 0.92;
            let mix = |t: u8| (t as f32 * (1.0 - white) + 255.0 * white).round() as u8;
            px[yy * n + xx] = egui::Color32::from_rgba_unmultiplied(mix(r), mix(g), mix(b), (a * 255.0) as u8);
        }
    }
    egui::ColorImage { size: [n, n], pixels: px }
}

// ---- tests ----------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_has_a_path_that_tells_its_store() {
        let p = item_path(Store::Steam, "220");
        assert_eq!(p, "game:steam:220");
        assert!(is_game_path(&p));
        assert!(!is_game_path("C:\\Games\\a.exe"));
        assert_eq!(store_of(&p), Some(Store::Steam));
        assert_eq!(store_of("game:epic:Fortnite"), Some(Store::Epic));
        assert_eq!(store_of("game:nothing:1"), None);
        for s in STORES {
            assert_eq!(Store::from_key(s.key()), Some(s));
        }
    }

    #[test]
    fn a_mask_holds_the_stores_named() {
        let keys: Vec<String> = ["steam", "xbox", "bogus"].iter().map(|s| s.to_string()).collect();
        let m = mask_of(&keys);
        assert!(m & Store::Steam.bit() != 0 && m & Store::Xbox.bit() != 0);
        assert!(m & Store::Epic.bit() == 0);
        assert_eq!(mask_of(&[]), 0);
        assert!(!Store::Battlenet.on_by_default() && Store::Steam.on_by_default());
    }

    const LIBS_NEW: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"1"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
	}
}"#;

    #[test]
    fn steam_libraries_are_read_in_the_new_and_the_old_form() {
        let v = parse_vdf(LIBS_NEW).unwrap();
        let libs = steam_library_paths(&v);
        assert_eq!(libs, vec![PathBuf::from("C:\\Program Files (x86)\\Steam"), PathBuf::from("D:\\SteamLibrary")]);
        let old = parse_vdf("\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"1\"\t\"E:\\\\Games\"\n}").unwrap();
        assert_eq!(steam_library_paths(&old), vec![PathBuf::from("E:\\Games")]);
    }

    #[test]
    fn the_valve_format_survives_bad_input() {
        assert!(parse_vdf("").is_some());
        assert!(parse_vdf("\"a\" {").is_none());
        assert!(parse_vdf("\"a\" { \"b\" }").is_none());
        assert!(parse_vdf("} }").is_none());
        assert!(parse_vdf("garbage").is_none());
        // Comments and a byte order mark are fine; a very deep nest is refused, not followed.
        assert!(parse_vdf("\u{feff}// hi\n\"a\" \"b\"").is_some());
        let deep = "\"a\" {".repeat(100) + &"}".repeat(100);
        assert!(parse_vdf(&deep).is_none());
        let v = parse_vdf("\"k\" \"a\\\\b\\\"c\"").unwrap();
        assert_eq!(v.get("K").and_then(|x| x.text()), Some("a\\b\"c"));
    }

    fn acf(appid: &str, name: &str, flags: &str) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{appid}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"Some Game\"\n\t\"LastUpdated\"\t\t\"1700000000\"\n}}")
    }

    #[test]
    fn a_steam_game_must_be_installed_and_not_a_helper() {
        let (g, dir) = steam_game(&acf("570", "Dota 2", "4"), 5).unwrap();
        assert_eq!((g.id.as_str(), g.name.as_str(), g.modified, dir.as_str()), ("570", "Dota 2", 1_700_000_000, "Some Game"));
        assert_eq!(g.launch, Launch::Uri("steam://rungameid/570".into()));
        // Installed and an update waiting (flags 6) still counts; a download under way (1026) does not.
        assert!(steam_game(&acf("570", "Dota 2", "6"), 5).is_some());
        assert!(steam_game(&acf("570", "Dota 2", "1026"), 5).is_none());
        assert!(steam_game(&acf("228980", "Steamworks Common Redistributables", "4"), 5).is_none());
        assert!(steam_game(&acf("1493710", "Proton Experimental", "4"), 5).is_none());
        assert!(steam_game(&acf("123", "Proton 8.0", "4"), 5).is_none());
        assert!(steam_game(&acf("abc", "Bad id", "4"), 5).is_none());
        assert!(steam_game("not a manifest", 5).is_none());
    }

    #[test]
    fn steam_pictures_are_ranked() {
        assert_eq!(steam_picture_score("0123456789abcdef0123456789abcdef01234567.jpg"), 5);
        assert_eq!(steam_picture_score("570_icon.jpg"), 5);
        assert_eq!(steam_picture_score("library_600x900.jpg"), 4);
        assert_eq!(steam_picture_score("570_library_600x900.jpg"), 4);
        assert_eq!(steam_picture_score("header.jpg"), 2);
        assert_eq!(steam_picture_score("logo.png"), 0);
        assert_eq!(steam_picture_score("notes.txt"), 0);
    }

    #[test]
    fn an_epic_game_is_read_from_its_manifest() {
        let j = r#"{"FormatVersion":0,"bIsIncompleteInstall":false,"LaunchExecutable":"FortniteGame/Binaries/Win64/FortniteClient-Win64-Shipping.exe",
            "InstallLocation":"C:\\Program Files\\Epic Games\\Fortnite","DisplayName":"Fortnite","AppName":"Fortnite","CatalogNamespace":"fn","CatalogItemId":"4fe75bbc","MainGameAppName":"Fortnite","AppCategories":["public","games","applications"]}"#;
        let g = epic_game(j, 7).unwrap();
        assert_eq!((g.id.as_str(), g.name.as_str(), g.modified), ("Fortnite", "Fortnite", 7));
        assert_eq!(g.launch, Launch::Uri("com.epicgames.launcher://apps/fn%3A4fe75bbc%3AFortnite?action=launch&silent=true".into()));
        assert!(g.icon.unwrap().to_string_lossy().ends_with("FortniteClient-Win64-Shipping.exe"));
        // Without the catalogue ids the app name alone is used.
        let j2 = r#"{"InstallLocation":"D:\\G\\X","DisplayName":"X","AppName":"abc123"}"#;
        assert_eq!(epic_game(j2, 0).unwrap().launch, Launch::Uri("com.epicgames.launcher://apps/abc123?action=launch&silent=true".into()));
    }

    #[test]
    fn epic_leaves_out_what_is_not_an_installed_game() {
        let base = |extra: &str| format!(r#"{{"InstallLocation":"D:\\G\\X","DisplayName":"X","AppName":"a1"{extra}}}"#);
        assert!(epic_game(&base(""), 0).is_some());
        assert!(epic_game(&base(r#","bIsIncompleteInstall":true"#), 0).is_none());
        assert!(epic_game(&base(r#","MainGameAppName":"other""#), 0).is_none());
        assert!(epic_game(&base(r#","MainGameAppName":"a1""#), 0).is_some());
        assert!(epic_game(&base(r#","AppCategories":["public","engines"]"#), 0).is_none());
        assert!(epic_game(r#"{"InstallLocation":"D:\\G","DisplayName":"Eng","AppName":"UE_5.3"}"#, 0).is_none());
        assert!(epic_game(r#"{"DisplayName":"No place","AppName":"a"}"#, 0).is_none());
        assert!(epic_game("[1,2]", 0).is_none());
        assert!(epic_game("", 0).is_none());
    }

    #[test]
    fn the_games_program_is_picked_from_the_folder() {
        let f = |v: &[(&str, u64)]| v.iter().map(|(n, s)| (n.to_string(), *s)).collect::<Vec<_>>();
        // Named like the folder wins over a bigger one.
        assert_eq!(pick_exe("Far Cry 6", &f(&[("FarCry6.exe", 10), ("Other.exe", 99), ("unins000.exe", 500)])).as_deref(), Some("FarCry6.exe"));
        // Otherwise the biggest that is not a helper.
        assert_eq!(pick_exe("Game", &f(&[("a.exe", 10), ("b.exe", 99), ("CrashReporter.exe", 500), ("readme.txt", 900)])).as_deref(), Some("b.exe"));
        assert_eq!(pick_exe("Game", &f(&[("unins000.exe", 5), ("vcredist.exe", 5)])), None);
        assert_eq!(pick_exe("Game", &[]), None);
    }

    #[test]
    fn folder_names_are_taken_from_registry_paths() {
        assert_eq!(last_folder_name("C:/Games/Far Cry 6/"), "Far Cry 6");
        assert_eq!(last_folder_name("C:\\Games\\Anno 1800"), "Anno 1800");
        assert_eq!(last_folder_name(""), "");
    }

    #[test]
    fn xbox_packages_are_told_by_their_full_name() {
        assert_eq!(package_family("Microsoft.ForzaHorizon5_1.0.0.0_x64__8wekyb3d8bbwe").as_deref(), Some("Microsoft.ForzaHorizon5_8wekyb3d8bbwe"));
        // A language pack has a resource id; a short name is not a package.
        assert_eq!(package_family("Microsoft.ForzaHorizon5_1.0.0.0_neutral_split.language-en_8wekyb3d8bbwe"), None);
        assert_eq!(package_family("nonsense"), None);
        assert_eq!(package_family("_1_x64__abc"), None);
    }

    #[test]
    fn the_xbox_games_file_gives_name_program_and_picture() {
        let xml = r#"<?xml version="1.0"?><Game configVersion="1"><Identity Name="Microsoft.ForzaHorizon5" Publisher="CN=X" Version="1.0.0.0"/>
            <ShellVisuals DefaultDisplayName="Forza Horizon 5" PublisherDisplayName="Xbox" Square150x150Logo="Logo.png" Square44x44Logo="Small.png" StoreLogo="Store.png"/>
            <ExecutableList><Executable Name="ForzaHorizon5.exe" TargetDeviceFamily="PC" Id="Game"/></ExecutableList></Game>"#;
        assert_eq!(xbox_config(xml), ("Forza Horizon 5".into(), "Game".into(), "Logo.png".into()));
        let res = r#"<Game><ShellVisuals DefaultDisplayName="ms-resource:GameName" StoreLogo="s.png"/><ExecutableList><Executable Name="a.exe" Id="Main"/></ExecutableList></Game>"#;
        assert_eq!(xbox_config(res), (String::new(), "Main".into(), "s.png".into()));
        assert_eq!(xbox_config("<nothing/>"), (String::new(), "Game".into(), String::new()));
        // A longer tag name is not the tag.
        assert_eq!(xml_attr("<ExecutableList Id=\"no\"><Executable Id=\"yes\"/>", "Executable", "Id").as_deref(), Some("yes"));
        // The attribute must be a whole word.
        assert_eq!(xml_attr("<A XId=\"no\" Id=\"yes\">", "A", "Id").as_deref(), Some("yes"));
    }

    #[test]
    fn names_are_made_readable() {
        assert_eq!(spaced_name("ForzaHorizon5"), "Forza Horizon 5");
        assert_eq!(spaced_name("Halo_Infinite"), "Halo Infinite");
        assert_eq!(spaced_name(""), "");
    }

    #[test]
    fn a_game_item_is_a_plain_non_desktop_item() {
        let g = Game { store: Store::Gog, id: "1207658930".into(), name: "The Witcher 3".into(), launch: Launch::Exe("C:\\G\\w3.exe".into()), icon: None, folder: None, modified: 42 };
        let it = to_item(&g);
        assert_eq!((it.path.as_str(), it.name.as_str(), it.modified, it.on_desktop, it.is_dir), ("game:gog:1207658930", "The Witcher 3", 42, false, false));
    }

    #[test]
    fn icons_are_square_and_the_tile_is_a_picture() {
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(200, 100, image::Rgba([10, 200, 30, 255])));
        let sq = square_icon(&img, 48);
        assert_eq!(sq.size, [48, 48]);
        let tile = tile_icon("Some Game", 64);
        assert_eq!(tile.size, [64, 64]);
        // The corners are clear (rounded), the middle is filled.
        assert_eq!(tile.pixels[0].a(), 0);
        assert!(tile.pixels[32 * 64 + 8].a() > 200);
        // The same name always gives the same colour.
        assert_eq!(tile_icon("Some Game", 16).pixels, tile_icon("Some Game", 16).pixels);
    }
}
