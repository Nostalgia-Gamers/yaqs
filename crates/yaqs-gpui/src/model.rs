//! What the user configures (saved to state.json) and the rows the table shows.
//! Ported from src/lib/types.ts, store.ts, rows.ts and format.ts.

use gpui_kit::{rgb, Hsla, SharedString};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use yaqs_core::poller::ServerResult;

// Persisted state. Field names match the Tauri app's export pack, so a pack
// exported from Settings loads here with --import.

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedServer {
    pub addr: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserved: Option<u32>,
    pub added_at: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    Name,
    Addr,
    Map,
    Players,
    Ping,
    Game,
    Updated,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Sort {
    pub key: SortKey,
    pub dir: i8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub interval: f64,
    /// Table columns in order: status, lock, vac, name, addr, map, players,
    /// ping, game, tags, updated.
    pub columns: Vec<String>,
    /// "compact" (28 px rows) or "comfortable" (36 px).
    pub density: String,
    pub sort: Sort,
    pub hide_empty: bool,
    pub hide_offline: bool,
    pub hide_full: bool,
    pub chart_open: bool,
    pub chart_window: u64,
    pub query_rate: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interval: 2.0,
            columns: ["status", "lock", "name", "addr", "map", "players", "ping", "game", "tags"].map(String::from).to_vec(),
            density: "compact".into(),
            sort: Sort { key: SortKey::Players, dir: -1 },
            hide_empty: false,
            hide_offline: false,
            hide_full: false,
            chart_open: false,
            chart_window: 3600,
            query_rate: 5.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum View {
    All,
    Favorites,
    Uncategorized,
    Category { id: String },
    Tag { name: String },
    /// Views this spike doesn't have (browse, buddies, alerts) load as All.
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub servers: Vec<SavedServer>,
    pub categories: Vec<Category>,
    pub tags: Vec<Tag>,
    pub buddies: Vec<String>,
    pub settings: Settings,
    pub view: View,
}

pub const SWATCHES: [&str; 8] = ["#4db8ff", "#0088ff", "#7fa8c9", "#ffb000", "#5ec4c4", "#c9d6e0", "#8c9eff", "#ff8a80"];

impl Default for State {
    fn default() -> Self {
        State {
            servers: vec![],
            categories: vec![
                Category { id: uid(), name: "My servers".into(), color: SWATCHES[0].into() },
                Category { id: uid(), name: "Other communities".into(), color: SWATCHES[2].into() },
            ],
            tags: vec![],
            buddies: vec![],
            settings: Settings::default(),
            view: View::All,
        }
    }
}

pub fn uid() -> String {
    std::iter::repeat_with(fastrand::alphanumeric).take(8).collect::<String>().to_lowercase()
}

impl State {
    pub fn load(path: &Path) -> State {
        let mut s: State = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if s.view == View::Other {
            s.view = View::All;
        }
        s
    }

    pub fn save(&self, path: &Path) {
        if let Ok(b) = serde_json::to_vec_pretty(self) {
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }

    /// Replaces servers, categories, tags and buddies with an export pack's.
    pub fn import_pack(&mut self, path: &Path) -> Result<usize, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let pack: State = serde_json::from_str(&text).map_err(|e| format!("not a YAQS export: {e}"))?;
        self.servers = pack.servers.into_iter().filter(|s| !s.addr.is_empty()).collect();
        if !pack.categories.is_empty() {
            self.categories = pack.categories;
        }
        self.tags = pack.tags;
        self.buddies = pack.buddies;
        // A full state (not just an export pack) brings its settings and view.
        if text.contains("\"settings\"") {
            self.settings = pack.settings;
        }
        self.view = if pack.view == View::Other { View::All } else { pack.view };
        Ok(self.servers.len())
    }

    pub fn tag_color(&self, name: &str) -> Hsla {
        self.tags.iter().find(|t| t.name == name).map(|t| hex(&t.color)).unwrap_or(rgb(0x99acbb).into())
    }

    pub fn view_title(&self) -> String {
        match &self.view {
            View::All | View::Other => "All servers".into(),
            View::Favorites => "Favorites".into(),
            View::Uncategorized => "Uncategorized".into(),
            View::Category { id } => self.categories.iter().find(|c| &c.id == id).map(|c| c.name.clone()).unwrap_or("Category".into()),
            View::Tag { name } => format!("Tagged {name}"),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("yaqs-gpui");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// "#4db8ff" to a color; grey when it doesn't parse.
pub fn hex(s: &str) -> Hsla {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map(|v| rgb(v).into()).unwrap_or(rgb(0x99acbb).into())
}

pub fn in_view(s: &SavedServer, view: &View) -> bool {
    match view {
        View::All | View::Other => true,
        View::Favorites => s.favorite,
        View::Uncategorized => s.category.is_none(),
        View::Category { id } => s.category.as_deref() == Some(id),
        View::Tag { name } => s.tags.contains(name),
    }
}

// Live data

#[derive(Clone, Copy)]
pub struct Sample {
    pub ts: u64,
    pub players: u32,
    pub ping: Option<u32>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Dir {
    Up,
    Down,
    Same,
}

const HISTORY: usize = 900; // samples per server kept for graphs (~30 min at 2 s)

#[derive(Default)]
pub struct Live {
    pub results: HashMap<String, Arc<ServerResult>>,
    pub samples: HashMap<String, VecDeque<Sample>>,
    pub changes: HashMap<String, (Instant, Dir)>,
    pub last_update: u64,
}

impl Live {
    pub fn apply(&mut self, batch: Vec<Arc<ServerResult>>) {
        let now = Instant::now();
        for r in batch {
            let h = self.samples.entry(r.addr.clone()).or_default();
            h.push_back(Sample {
                ts: r.ts,
                players: if r.online { r.info.as_ref().map_or(0, |i| i.players as u32) } else { 0 },
                ping: r.online.then_some(r.ping),
            });
            if h.len() > HISTORY {
                h.pop_front();
            }
            if let Some(prev) = self.results.get(&r.addr) {
                let p = |x: &ServerResult| x.info.as_ref().map(|i| (i.players, i.map.clone()));
                if prev.online != r.online || p(prev) != p(&r) {
                    let count = |x: &ServerResult| if x.online { x.info.as_ref().map_or(0, |i| i.players as i32) } else { -1 };
                    let (b, a) = (count(prev), count(&r));
                    let dir = if a > b { Dir::Up } else if a < b { Dir::Down } else { Dir::Same };
                    self.changes.insert(r.addr.clone(), (now, dir));
                }
            }
            self.results.insert(r.addr.clone(), r);
        }
        self.changes.retain(|_, (t, _)| now.duration_since(*t).as_secs_f32() < 2.0);
        self.last_update = yaqs_core::poller::now_ms();
    }

    pub fn humans(&self, addr: &str) -> Option<u32> {
        let r = self.results.get(addr)?;
        Some(if r.online { r.info.as_ref().map_or(0, |i| i.players.saturating_sub(i.bots) as u32) } else { 0 })
    }
}

// Rows

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Waiting,
    Online,
    Offline,
}

/// Everything one table row draws, computed once per update.
#[derive(Clone)]
pub struct Row {
    pub addr: SharedString,
    pub name: SharedString,
    pub real_name: Option<SharedString>,
    pub favorite: bool,
    pub status: Status,
    pub password: bool,
    pub vac: bool,
    pub country: Option<SharedString>,
    pub map: SharedString,
    pub humans: u32,
    pub bots: u32,
    pub max: u32,
    pub public_slots: u32,
    pub full: bool,
    pub ping: Option<u32>,
    pub game: SharedString,
    pub tags: Vec<(SharedString, Hsla)>,
    pub ts: u64,
    pub change: Option<(Instant, Dir)>,
}

pub fn row_name(s: &SavedServer, r: Option<&ServerResult>) -> String {
    s.alias
        .clone()
        .filter(|a| !a.is_empty())
        .or_else(|| r.and_then(|r| r.info.as_ref()).map(|i| i.name.clone()))
        .or_else(|| s.host.clone())
        .unwrap_or_else(|| s.addr.clone())
}

fn matches(s: &SavedServer, r: Option<&ServerResult>, name: &str, q: &str) -> bool {
    let has = |h: &str| h.to_lowercase().contains(q);
    has(name)
        || has(&s.addr)
        || s.host.as_deref().is_some_and(has)
        || s.notes.as_deref().is_some_and(has)
        || s.tags.iter().any(|t| has(t))
        || r.is_some_and(|r| {
            r.info.as_ref().is_some_and(|i| has(&i.name) || has(&i.map)) || r.players.iter().any(|p| has(&p.name))
        })
}

pub fn build_rows(state: &State, live: &Live, query: &str) -> Vec<Row> {
    let q = query.trim().to_lowercase();
    let st = &state.settings;
    let mut rows = Vec::new();
    for s in &state.servers {
        if !in_view(s, &state.view) {
            continue;
        }
        let r = live.results.get(&s.addr).map(|r| r.as_ref());
        let name = row_name(s, r);
        if !q.is_empty() && !matches(s, r, &name, &q) {
            continue;
        }
        if r.is_some_and(|r| !r.online) && st.hide_offline {
            continue;
        }
        let info = r.filter(|r| r.online).and_then(|r| r.info.as_ref());
        let reserved = s.reserved.unwrap_or(0);
        let (humans, bots, max) = info.map_or((0, 0, 0), |i| ((i.players.saturating_sub(i.bots)) as u32, i.bots as u32, i.max_players as u32));
        let public_slots = max.saturating_sub(reserved);
        let full = info.is_some() && humans + bots >= public_slots;
        if info.is_some() && ((st.hide_empty && humans == 0) || (st.hide_full && full)) {
            continue;
        }
        let real = r.and_then(|r| r.info.as_ref());
        rows.push(Row {
            addr: s.addr.clone().into(),
            real_name: s.alias.as_ref().filter(|a| !a.is_empty()).and(real.map(|i| i.name.clone().into())),
            name: name.into(),
            favorite: s.favorite,
            status: match r {
                None => Status::Waiting,
                Some(r) if r.online => Status::Online,
                Some(_) => Status::Offline,
            },
            password: real.is_some_and(|i| i.password),
            vac: real.is_some_and(|i| i.vac),
            country: r.and_then(|r| r.geo.as_ref()).map(|g| g.country_code.clone()).filter(|c| !c.is_empty()).map(Into::into),
            map: real.map(|i| i.map.clone()).unwrap_or_default().into(),
            humans,
            bots,
            max,
            public_slots,
            full,
            ping: r.filter(|r| r.online).map(|r| r.ping),
            game: real.map(|i| short_game(i.app_id, &i.folder, &i.game)).unwrap_or_default().into(),
            tags: s.tags.iter().map(|t| (t.clone().into(), state.tag_color(t))).collect(),
            ts: r.map_or(0, |r| r.ts),
            change: live.changes.get(&s.addr).copied(),
        });
    }
    let dir = st.sort.dir as i32;
    let players = |x: &Row| if x.status == Status::Online { (x.humans + x.bots) as i64 } else { -1 };
    let ping = |x: &Row| x.ping.map_or(99_999, |p| p as i64);
    let cmp = |a: &Row, b: &Row| -> Ordering {
        match st.sort.key {
            SortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortKey::Addr => compare_addr(&a.addr, &b.addr),
            SortKey::Map => a.map.cmp(&b.map),
            SortKey::Players => players(a).cmp(&players(b)),
            SortKey::Ping => ping(a).cmp(&ping(b)),
            SortKey::Game => a.game.cmp(&b.game),
            SortKey::Updated => a.ts.cmp(&b.ts),
        }
    };
    // Favourites float to the top, then the chosen sort, then name for stability.
    rows.sort_by(|a, b| {
        b.favorite
            .cmp(&a.favorite)
            .then_with(|| if dir < 0 { cmp(b, a) } else { cmp(a, b) })
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// Orders "ip:port" numerically: 10.0.0.2 before 10.0.0.10, then by port.
pub fn compare_addr(a: &str, b: &str) -> Ordering {
    fn split(s: &str) -> (String, Option<Vec<u32>>, u32) {
        let i = s.rfind(':').unwrap_or(s.len());
        let host = s[..i].trim_matches(|c| c == '[' || c == ']').to_string();
        let parts = host.contains('.').then(|| host.split('.').map(|p| p.parse().unwrap_or(0)).collect());
        let port = s.get(i + 1..).and_then(|p| p.parse().ok()).unwrap_or(0);
        (host, parts, port)
    }
    let (xh, xp, xport) = split(a);
    let (yh, yp, yport) = split(b);
    match (&xp, &yp) {
        (Some(x), Some(y)) => x.cmp(y).then(xport.cmp(&yport)),
        (Some(_), None) => Ordering::Less, // IPv4 before IPv6
        (None, Some(_)) => Ordering::Greater,
        (None, None) => xh.cmp(&yh).then(xport.cmp(&yport)),
    }
}

pub fn short_game(appid: u32, folder: &str, game: &str) -> String {
    let by_folder = |f: &str| -> Option<&'static str> {
        Some(match f {
            "cstrike" => "CS 1.6",
            "czero" => "CZ",
            "dod" => "DoD",
            "tfc" => "TFC",
            "valve" => "HL",
            "gearbox" => "Op4",
            "ricochet" => "Ricochet",
            "dmc" => "DMC",
            "ns" => "NS",
            "ts" => "TS",
            "svencoop" => "Sven",
            _ => return None,
        })
    };
    if appid < 200 {
        if let Some(g) = by_folder(folder) {
            return g.into();
        }
    }
    let by_app = match appid {
        10 => Some("CS 1.6"),
        80 => Some("CZ"),
        30 => Some("DoD"),
        20 => Some("TFC"),
        70 => Some("HL"),
        240 => Some("CS:S"),
        730 => Some("CS2"),
        440 => Some("TF2"),
        4000 => Some("GMod"),
        550 => Some("L4D2"),
        252490 => Some("Rust"),
        _ => None,
    };
    by_app
        .or_else(|| by_folder(folder))
        .map(String::from)
        .unwrap_or_else(|| if !game.is_empty() { game.into() } else if !folder.is_empty() { folder.into() } else { "—".into() })
}

pub fn duration(seconds: f32) -> String {
    let s = seconds.max(0.0) as u64;
    let (h, m) = (s / 3600, (s % 3600) / 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {:02}s", s % 60)
    } else {
        format!("{s}s")
    }
}

pub fn ago(ts: u64, now: u64) -> String {
    if ts == 0 {
        return "never".into();
    }
    let s = now.saturating_sub(ts) / 1000;
    match s {
        0..5 => "just now".into(),
        5..60 => format!("{s}s ago"),
        60..3600 => format!("{}m ago", s / 60),
        3600..86400 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

/// A server's rules (cvars) turned into the facts HLSW showed. From serverinfo.ts.
#[derive(Default)]
pub struct Facts {
    pub next_map: Option<String>,
    pub time_left: Option<String>,
    pub limits: Option<String>,
    pub friendly_fire: Option<String>,
    pub addons: Vec<String>,
    pub contact: Option<String>,
}

pub fn facts(rules: &[yaqs_core::a2s::Rule]) -> Facts {
    let r: HashMap<String, &str> = rules.iter().map(|x| (x.name.to_lowercase(), x.value.as_str())).collect();
    let first = |names: &[&str]| names.iter().find_map(|n| r.get(*n).map(|v| v.trim()).filter(|v| !v.is_empty()).map(String::from));
    let num = |n: &str| r.get(n).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let mut limits = vec![];
    let plural = |n: f64, one: &str, many: &str| format!("{n} {}", if n == 1. { one } else { many });
    if num("mp_timelimit") > 0. {
        limits.push(format!("{} min", num("mp_timelimit")));
    }
    if num("mp_maxrounds") > 0. {
        limits.push(plural(num("mp_maxrounds"), "round", "rounds"));
    }
    if num("mp_winlimit") > 0. {
        limits.push(plural(num("mp_winlimit"), "win", "wins"));
    }
    if num("mp_fraglimit") > 0. {
        limits.push(format!("{} frags", num("mp_fraglimit")));
    }
    let addons = [
        ("amxmodx_version", "AMX Mod X"),
        ("metamod_version", "Metamod"),
        ("reapi_version", "ReAPI"),
        ("reu_version", "ReUnion"),
        ("revoice_version", "ReVoice"),
        ("dp_version", "DProto"),
        ("sm_version", "SourceMod"),
        ("mm_version", "Metamod:Source"),
    ];
    Facts {
        next_map: first(&["amx_nextmap", "sm_nextmap", "mp_nextmap", "nextlevel", "cm_nextmap"]),
        time_left: first(&["amx_timeleft", "mp_timeleft", "sm_timeleft"]),
        limits: (!rules.is_empty()).then(|| if limits.is_empty() { "None".into() } else { limits.join(", ") }),
        friendly_fire: r.get("mp_friendlyfire").map(|v| if *v != "0" { "On".into() } else { "Off".into() }),
        addons: addons
            .iter()
            .filter_map(|(c, n)| r.get(*c).map(|v| format!("{n} {}", v.split_whitespace().next().unwrap_or(""))))
            .collect(),
        contact: first(&["sv_contact"]),
    }
}
