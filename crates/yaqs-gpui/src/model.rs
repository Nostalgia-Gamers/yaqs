//! What the user configures (saved to state.json) and the rows the table shows.
//! Ported from src/lib/types.ts, store.ts, rows.ts, live.ts and format.ts.

use crate::i18n::t;
use gpui_kit::{rgb, Hsla, SharedString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use yaqs_core::poller::ServerResult;

// Persisted state. Field names match the export pack and what the Tauri app kept
// in localStorage, so files move between every version of YAQS.

fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(skip_serializing_if = "is_false")]
    pub favorite: bool,
    /// Slots kept for admins/VIPs; the server is full when the rest are taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserved: Option<u32>,
    pub added_at: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    #[serde(default = "default_color")]
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    #[serde(default = "default_color")]
    pub color: String,
}

fn default_color() -> String {
    SWATCHES[0].into()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlertKind {
    Offline,
    Online,
    Players,
    Map,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertRule {
    pub id: String,
    pub kind: AlertKind,
    /// "all", "cat:<id>" or "srv:<addr>"
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<u32>,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowseFilter {
    pub appid: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gamedir: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub not_empty: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub not_full: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub no_password: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl BrowseFilter {
    pub fn to_master(&self) -> yaqs_core::master::Filter {
        yaqs_core::master::Filter {
            appid: self.appid,
            name: self.name.clone(),
            map: self.map.clone(),
            gamedir: self.gamedir.clone(),
            not_empty: self.not_empty,
            not_full: self.not_full,
            no_password: self.no_password,
            limit: self.limit,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub filter: BrowseFilter,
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sort {
    pub key: SortKey,
    pub dir: i8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub interval: f64,
    /// "compact" (28 px rows) or "comfortable" (36 px).
    pub density: String,
    /// The table columns that show: status, lock, vac, name, addr, map,
    /// players, ping, game, tags, updated.
    pub columns: Vec<String>,
    pub sort: Sort,
    pub hide_empty: bool,
    pub hide_offline: bool,
    pub hide_full: bool,
    pub notify: bool,
    pub sound: bool,
    pub steam_key: String,
    /// "auto", "es-AR" or "en"
    pub lang: String,
    pub chart_open: bool,
    /// Seconds.
    pub chart_window: u64,
    /// "auto", "stable" or "beta"
    pub update_channel: String,
    /// Most queries per second to one IP; 0 = no limit.
    pub query_rate: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            interval: 2.0,
            density: "compact".into(),
            columns: ["status", "lock", "name", "addr", "map", "players", "ping", "game", "tags"].map(String::from).to_vec(),
            sort: Sort { key: SortKey::Players, dir: -1 },
            hide_empty: false,
            hide_offline: false,
            hide_full: false,
            notify: false,
            sound: false,
            steam_key: String::new(),
            lang: "auto".into(),
            chart_open: false,
            chart_window: 3600,
            update_channel: "auto".into(),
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
    Category {
        id: String,
    },
    Tag {
        name: String,
    },
    Browse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        search: Option<String>,
    },
    Buddies,
    Alerts,
}

impl View {
    /// Whether the view is a list of saved servers (table or wall).
    pub fn is_list(&self) -> bool {
        !matches!(self, View::Browse { .. } | View::Buddies | View::Alerts)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub version: u32,
    pub servers: Vec<SavedServer>,
    pub categories: Vec<Category>,
    pub tags: Vec<Tag>,
    pub buddies: Vec<String>,
    pub alerts: Vec<AlertRule>,
    pub saved_searches: Vec<SavedSearch>,
    pub settings: Settings,
    pub view: View,
    pub wall: bool,
}

pub const SWATCHES: [&str; 8] = ["#4db8ff", "#0088ff", "#7fa8c9", "#ffb000", "#5ec4c4", "#c9d6e0", "#8c9eff", "#ff8a80"];

impl Default for State {
    fn default() -> Self {
        let mine = uid();
        let rule = |kind| AlertRule { id: uid(), kind, scope: format!("cat:{mine}"), threshold: None, enabled: true };
        State {
            version: 3,
            servers: vec![],
            alerts: vec![rule(AlertKind::Offline), rule(AlertKind::Online)],
            categories: vec![
                Category { id: mine, name: t().default_mine.into(), color: SWATCHES[0].into() },
                Category { id: uid(), name: t().default_others.into(), color: SWATCHES[2].into() },
            ],
            tags: vec![],
            buddies: vec![],
            saved_searches: vec![],
            settings: Settings::default(),
            view: View::All,
            wall: false,
        }
    }
}

pub fn uid() -> String {
    std::iter::repeat_with(fastrand::alphanumeric).take(8).collect::<String>().to_lowercase()
}

/// The entries of a JSON list that parse, or None when it isn't a list. One
/// bad entry never costs the rest.
fn list<T: serde::de::DeserializeOwned>(v: Option<&Value>) -> Option<Vec<T>> {
    Some(v?.as_array()?.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect())
}

fn servers_from(v: Option<&Value>) -> Vec<SavedServer> {
    list::<SavedServer>(v).unwrap_or_default().into_iter().filter(|s| !s.addr.is_empty()).collect()
}

#[derive(Debug, PartialEq)]
pub enum ImportError {
    NotJson,
    NotYaqs,
}

impl State {
    /// Fills in anything missing or malformed, so older or hand-edited data
    /// still loads.
    pub fn from_value(raw: &Value) -> State {
        let d = State::default();
        if !raw.is_object() {
            return d;
        }
        let mut settings = serde_json::to_value(&d.settings).expect("settings serialize");
        if let (Some(into), Some(from)) = (settings.as_object_mut(), raw["settings"].as_object()) {
            for (k, v) in from {
                let Some(old) = into.get(k).cloned() else { continue };
                into.insert(k.clone(), v.clone());
                if serde_json::from_value::<Settings>(Value::Object(into.clone())).is_err() {
                    into.insert(k.clone(), old);
                }
            }
        }
        State {
            version: 3,
            servers: servers_from(raw.get("servers")),
            categories: list(raw.get("categories")).unwrap_or(d.categories),
            tags: list(raw.get("tags")).unwrap_or_default(),
            buddies: list(raw.get("buddies")).unwrap_or_default(),
            alerts: list(raw.get("alerts")).unwrap_or(d.alerts),
            saved_searches: list(raw.get("savedSearches")).unwrap_or_default(),
            settings: serde_json::from_value(settings).unwrap_or_default(),
            view: serde_json::from_value(raw["view"].clone()).unwrap_or(View::All),
            wall: raw["wall"].as_bool().unwrap_or(false),
        }
    }

    /// The saved state, or None when there is none yet. A file that isn't JSON
    /// is set aside as state.json.bad rather than overwritten by the next save.
    pub fn load(path: &Path) -> Option<State> {
        let bytes = std::fs::read(path).ok()?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) if v.is_object() => Some(State::from_value(&v)),
            _ => {
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                None
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)
    }

    // Import / export (same format as the web version, so packs move between them)

    pub fn export_pack(&self) -> String {
        let pack = serde_json::json!({
            "yaqs": 1,
            "servers": self.servers,
            "categories": self.categories,
            "tags": self.tags,
            "buddies": self.buddies,
            "alerts": self.alerts,
            "savedSearches": self.saved_searches,
        });
        serde_json::to_string_pretty(&pack).expect("a pack serializes")
    }

    /// Merges a pack: categories match by name, servers already saved keep
    /// their settings. With `replace` the pack takes the list's place. Returns
    /// how many servers were added (or loaded).
    pub fn import_pack(&mut self, text: &str, replace: bool) -> Result<usize, ImportError> {
        let pack: Value = serde_json::from_str(text).map_err(|_| ImportError::NotJson)?;
        if !pack["servers"].is_array() {
            return Err(ImportError::NotYaqs);
        }
        if replace {
            let settings = self.settings.clone();
            *self = State { settings, view: View::All, ..State::from_value(&pack) };
            return Ok(self.servers.len());
        }
        let mut ids: HashMap<String, String> = HashMap::new();
        for c in list::<Category>(pack.get("categories")).unwrap_or_default() {
            let name = c.name.to_lowercase();
            if let Some(mine) = self.categories.iter().find(|x| x.name.to_lowercase() == name) {
                ids.insert(c.id, mine.id.clone());
                continue;
            }
            let id = if !c.id.is_empty() && !self.categories.iter().any(|x| x.id == c.id) { c.id.clone() } else { uid() };
            ids.insert(c.id, id.clone());
            self.categories.push(Category { id, name: c.name, color: c.color });
        }
        for tag in list::<Tag>(pack.get("tags")).unwrap_or_default() {
            let name = self.ensure_tag(&tag.name);
            if let Some(mine) = self.tags.iter_mut().find(|x| x.name == name) {
                mine.color = tag.color;
            }
        }
        let mut added = 0;
        for mut s in servers_from(pack.get("servers")) {
            if self.server(&s.addr).is_some() {
                continue;
            }
            s.category = s.category.and_then(|c| ids.get(&c).cloned());
            self.servers.push(s);
            added += 1;
        }
        for b in list::<String>(pack.get("buddies")).unwrap_or_default() {
            if !self.buddies.contains(&b) {
                self.buddies.push(b);
            }
        }
        for q in list::<SavedSearch>(pack.get("savedSearches")).unwrap_or_default() {
            if !self.saved_searches.iter().any(|x| x.name == q.name) {
                self.saved_searches.push(q);
            }
        }
        Ok(added)
    }

    // Servers

    pub fn server(&self, addr: &str) -> Option<&SavedServer> {
        self.servers.iter().find(|s| s.addr == addr)
    }

    fn each(&mut self, addrs: &[String], mut f: impl FnMut(&mut SavedServer)) {
        let set: HashSet<&str> = addrs.iter().map(String::as_str).collect();
        self.servers.iter_mut().filter(|s| set.contains(s.addr.as_str())).for_each(&mut f);
    }

    /// Adds the servers not in the list yet; returns how many that was.
    pub fn add_servers(&mut self, entries: Vec<(String, Option<String>)>, category: Option<String>, tags: &[String]) -> usize {
        let mut have: HashSet<String> = self.servers.iter().map(|s| s.addr.clone()).collect();
        let tags: Vec<String> = tags.iter().map(|t| self.ensure_tag(t)).collect();
        let before = self.servers.len();
        for (addr, host) in entries {
            if !have.insert(addr.clone()) {
                continue;
            }
            self.servers.push(SavedServer {
                addr,
                host,
                category: category.clone(),
                tags: tags.clone(),
                added_at: yaqs_core::poller::now_ms() as f64,
                ..Default::default()
            });
        }
        self.servers.len() - before
    }

    pub fn remove_servers(&mut self, addrs: &[String]) {
        let set: HashSet<&str> = addrs.iter().map(String::as_str).collect();
        self.servers.retain(|s| !set.contains(s.addr.as_str()));
        self.alerts.retain(|a| !a.scope.strip_prefix("srv:").is_some_and(|x| set.contains(x)));
    }

    pub fn update_server(&mut self, addr: &str, f: impl FnOnce(&mut SavedServer)) {
        if let Some(s) = self.servers.iter_mut().find(|s| s.addr == addr) {
            f(s);
        }
    }

    pub fn move_to_category(&mut self, addrs: &[String], category: Option<String>) {
        self.each(addrs, |s| s.category = category.clone());
    }

    /// Sets the favorite flag, or flips each server's when `on` is None.
    pub fn set_favorite(&mut self, addrs: &[String], on: Option<bool>) {
        self.each(addrs, |s| s.favorite = on.unwrap_or(!s.favorite));
    }

    // Tags

    /// Creates the tag if needed and returns its name as first spelled.
    pub fn ensure_tag(&mut self, name: &str) -> String {
        let name = name.trim();
        let low = name.to_lowercase();
        if let Some(t) = self.tags.iter().find(|t| t.name.to_lowercase() == low) {
            return t.name.clone();
        }
        self.tags.push(Tag { name: name.into(), color: SWATCHES[self.tags.len() % SWATCHES.len()].into() });
        name.into()
    }

    pub fn add_tag(&mut self, addrs: &[String], name: &str) {
        let tag = self.ensure_tag(name);
        self.each(addrs, |s| {
            if !s.tags.contains(&tag) {
                s.tags.push(tag.clone());
            }
        });
    }

    pub fn remove_tag(&mut self, addrs: &[String], name: &str) {
        self.each(addrs, |s| s.tags.retain(|t| t != name));
    }

    pub fn delete_tag(&mut self, name: &str) {
        self.tags.retain(|t| t.name != name);
        self.servers.iter_mut().for_each(|s| s.tags.retain(|t| t != name));
        if self.view == (View::Tag { name: name.into() }) {
            self.view = View::All;
        }
    }

    pub fn tag_color(&self, name: &str) -> Hsla {
        self.tags.iter().find(|t| t.name == name).map(|t| hex(&t.color)).unwrap_or(rgb(0x99acbb).into())
    }

    // Categories

    pub fn create_category(&mut self, name: &str) -> String {
        let id = uid();
        self.categories.push(Category { id: id.clone(), name: name.into(), color: SWATCHES[self.categories.len() % SWATCHES.len()].into() });
        id
    }

    pub fn delete_category(&mut self, id: &str) {
        self.categories.retain(|c| c.id != id);
        for s in self.servers.iter_mut().filter(|s| s.category.as_deref() == Some(id)) {
            s.category = None;
        }
        self.alerts.retain(|a| a.scope.strip_prefix("cat:") != Some(id));
        if self.view == (View::Category { id: id.into() }) {
            self.view = View::All;
        }
    }

    pub fn move_category(&mut self, id: &str, delta: i32) {
        let Some(i) = self.categories.iter().position(|c| c.id == id) else { return };
        let j = i as i32 + delta;
        if j >= 0 && (j as usize) < self.categories.len() {
            self.categories.swap(i, j as usize);
        }
    }

    pub fn category_name(&self, id: &str) -> Option<&str> {
        self.categories.iter().find(|c| c.id == id).map(|c| c.name.as_str())
    }

    pub fn view_title(&self) -> String {
        match &self.view {
            View::All => t().view_all.into(),
            View::Favorites => t().view_favorites.into(),
            View::Uncategorized => t().uncategorized.into(),
            View::Category { id } => self.category_name(id).unwrap_or(t().view_category).into(),
            View::Tag { name } => (t().view_tag)(name),
            View::Browse { .. } => t().view_browse.into(),
            View::Buddies => t().view_buddies.into(),
            View::Alerts => t().view_alerts.into(),
        }
    }

    /// With a per-IP limit, the IP with the most servers sets how often each
    /// of them can refresh: (servers on it, seconds between refreshes).
    pub fn busiest_ip(&self) -> (usize, u64) {
        let mut per_ip: HashMap<&str, usize> = HashMap::new();
        for s in &self.servers {
            *per_ip.entry(s.addr.rsplit_once(':').map_or(s.addr.as_str(), |x| x.0)).or_default() += 1;
        }
        let n = per_ip.values().copied().max().unwrap_or(0);
        let every = if self.settings.query_rate > 0. { (n as f64 / self.settings.query_rate).ceil() as u64 } else { 0 };
        (n, every)
    }
}

/// What the bulk edit changes; None (or empty) keeps each server's own value.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct BulkChange {
    pub category: Option<Option<String>>,
    pub favorite: Option<bool>,
    /// Some(0) clears the reserved slots.
    pub reserved: Option<u32>,
    pub add_tags: Vec<String>,
    pub drop_tags: Vec<String>,
    /// Only applied when editing a single server.
    pub alias: Option<String>,
    pub notes: Option<String>,
    pub clear_notes: bool,
}

impl BulkChange {
    pub fn is_empty(&self) -> bool {
        *self == BulkChange::default()
    }
}

impl State {
    pub fn apply_bulk(&mut self, addrs: &[String], ch: &BulkChange) {
        let names: Vec<String> = ch.add_tags.iter().map(|t| self.ensure_tag(t)).collect();
        let single = addrs.len() == 1;
        self.each(addrs, |s| {
            if let Some(c) = &ch.category {
                s.category = c.clone();
            }
            if let Some(f) = ch.favorite {
                s.favorite = f;
            }
            if let Some(r) = ch.reserved {
                s.reserved = (r > 0).then_some(r);
            }
            s.tags.retain(|t| !ch.drop_tags.contains(t));
            for n in &names {
                if !s.tags.contains(n) {
                    s.tags.push(n.clone());
                }
            }
            if let (true, Some(a)) = (single, &ch.alias) {
                s.alias = Some(a.trim().to_string()).filter(|a| !a.is_empty());
            }
            if ch.clear_notes {
                s.notes = None;
            } else if let Some(n) = &ch.notes {
                s.notes = Some(n.clone());
            }
        });
    }
}

/// "#4db8ff" to a color; grey when it doesn't parse.
pub fn hex(s: &str) -> Hsla {
    u32::from_str_radix(s.trim_start_matches('#'), 16).map(|v| rgb(v).into()).unwrap_or(rgb(0x99acbb).into())
}

pub fn in_view(s: &SavedServer, view: &View) -> bool {
    match view {
        View::All => true,
        View::Favorites => s.favorite,
        View::Uncategorized => s.category.is_none(),
        View::Category { id } => s.category.as_deref() == Some(id),
        View::Tag { name } => s.tags.contains(name),
        View::Browse { .. } | View::Buddies | View::Alerts => false,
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
    /// Takes in a batch; returns each result with the one before it, for alerts.
    pub fn apply(&mut self, batch: Vec<Arc<ServerResult>>) -> Vec<(Option<Arc<ServerResult>>, Arc<ServerResult>)> {
        let now = Instant::now();
        let mut events = Vec::with_capacity(batch.len());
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
                fn seen(x: &ServerResult) -> Option<(u8, &str)> {
                    x.info.as_ref().map(|i| (i.players, i.map.as_str()))
                }
                if prev.online != r.online || seen(prev) != seen(&r) {
                    let count = |x: &ServerResult| if x.online { x.info.as_ref().map_or(0, |i| i.players as i32) } else { -1 };
                    let (b, a) = (count(prev), count(&r));
                    let dir = if a > b { Dir::Up } else if a < b { Dir::Down } else { Dir::Same };
                    self.changes.insert(r.addr.clone(), (now, dir));
                }
            }
            let prev = self.results.insert(r.addr.clone(), r.clone());
            events.push((prev, r));
        }
        self.changes.retain(|_, (t, _)| now.duration_since(*t).as_secs_f32() < 2.0);
        self.last_update = yaqs_core::poller::now_ms();
        events
    }

    /// Forgets servers nobody watches any more. Their graph samples go too, so
    /// browsing the master list for days doesn't pile them up.
    pub fn forget_unwatched(&mut self, watched: &HashSet<String>) {
        self.results.retain(|a, _| watched.contains(a));
        self.samples.retain(|a, _| watched.contains(a));
        self.changes.retain(|a, _| watched.contains(a));
    }
}

// Rows

#[derive(Clone, Copy, PartialEq)]
pub enum Status {
    Waiting,
    Online,
    Offline,
}

/// Everything one table row or wall card draws.
pub struct Row {
    pub addr: SharedString,
    pub name: SharedString,
    pub real_name: Option<SharedString>,
    pub favorite: bool,
    pub category: Option<String>,
    pub status: Status,
    pub error: Option<SharedString>,
    pub password: bool,
    pub vac: bool,
    pub country: Option<(SharedString, SharedString)>,
    pub map: SharedString,
    pub humans: u32,
    pub bots: u32,
    pub max: u32,
    pub reserved: u32,
    pub public_slots: u32,
    pub full: bool,
    pub ping: Option<u32>,
    pub game: SharedString,
    pub tags: Vec<(SharedString, Hsla)>,
    pub ts: u64,
    /// The name in lower case, for sorting.
    sort_name: String,
}

impl Row {
    fn new(s: &SavedServer, r: Option<&ServerResult>, state: &State) -> Row {
        let name = row_name(s, r);
        let real = r.and_then(|r| r.info.as_ref());
        let info = real.filter(|_| r.is_some_and(|r| r.online));
        let reserved = s.reserved.unwrap_or(0);
        let (humans, bots, max) = info.map_or((0, 0, 0), |i| (i.players.saturating_sub(i.bots) as u32, i.bots as u32, i.max_players as u32));
        let public_slots = max.saturating_sub(reserved);
        Row {
            addr: s.addr.clone().into(),
            real_name: s.alias.as_ref().filter(|a| !a.is_empty()).and(real.map(|i| i.name.clone().into())),
            sort_name: name.to_lowercase(),
            name: name.into(),
            favorite: s.favorite,
            category: s.category.clone(),
            status: match r {
                None => Status::Waiting,
                Some(r) if r.online => Status::Online,
                Some(_) => Status::Offline,
            },
            error: r.and_then(|r| r.error.clone()).map(Into::into),
            password: real.is_some_and(|i| i.password),
            vac: real.is_some_and(|i| i.vac),
            country: r.and_then(|r| r.geo.as_ref()).filter(|g| !g.country_code.is_empty()).map(|g| (g.country_code.clone().into(), g.country.clone().into())),
            map: real.map(|i| i.map.clone()).unwrap_or_default().into(),
            humans,
            bots,
            max,
            reserved,
            public_slots,
            full: info.is_some() && humans + bots >= public_slots,
            ping: r.filter(|r| r.online).map(|r| r.ping),
            game: real.map(|i| short_game(i.app_id, &i.folder, &i.game)).unwrap_or_default().into(),
            tags: s.tags.iter().map(|t| (t.clone().into(), state.tag_color(t))).collect(),
            ts: r.map_or(0, |r| r.ts),
        }
    }
}

pub fn row_name(s: &SavedServer, r: Option<&ServerResult>) -> String {
    s.alias
        .clone()
        .filter(|a| !a.is_empty())
        .or_else(|| r.and_then(|r| r.info.as_ref()).map(|i| i.name.clone()).filter(|n| !n.is_empty()))
        .or_else(|| s.host.clone())
        .unwrap_or_else(|| s.addr.clone())
}

fn matches(s: &SavedServer, r: Option<&ServerResult>, name: &str, q: &str) -> bool {
    let has = |h: &str| h.to_lowercase().contains(q);
    name.contains(q)
        || has(&s.addr)
        || s.host.as_deref().is_some_and(has)
        || s.notes.as_deref().is_some_and(has)
        || s.tags.iter().any(|t| has(t))
        || r.is_some_and(|r| r.info.as_ref().is_some_and(|i| has(&i.name) || has(&i.map)) || r.players.iter().any(|p| has(&p.name)))
}

/// Rows by address, reused until the server's result or the saved state
/// changes: a batch only rebuilds the rows it brought news for.
#[derive(Default)]
pub struct RowCache {
    rev: u64,
    rows: HashMap<String, (Option<Arc<ServerResult>>, Rc<Row>)>,
}

impl RowCache {
    fn row(&mut self, s: &SavedServer, r: Option<&Arc<ServerResult>>, state: &State) -> Rc<Row> {
        if let Some((from, row)) = self.rows.get(&s.addr) {
            if from.as_ref().map(Arc::as_ptr) == r.map(Arc::as_ptr) {
                return row.clone();
            }
        }
        let row = Rc::new(Row::new(s, r.map(|r| r.as_ref()), state));
        self.rows.insert(s.addr.clone(), (r.cloned(), row.clone()));
        row
    }

    /// The rows of the current view after search and filters, sorted. `rev`
    /// says which revision of `state` this is; a new one drops every row.
    pub fn build(&mut self, state: &State, rev: u64, live: &Live, query: &str) -> Vec<Rc<Row>> {
        if self.rev != rev {
            self.rev = rev;
            self.rows.clear();
        }
        let q = query.trim().to_lowercase();
        let st = &state.settings;
        let mut rows = Vec::new();
        for s in &state.servers {
            if !in_view(s, &state.view) {
                continue;
            }
            let r = live.results.get(&s.addr);
            let row = self.row(s, r, state);
            if (!q.is_empty() && !matches(s, r.map(|r| r.as_ref()), &row.sort_name, &q))
                || (st.hide_offline && row.status == Status::Offline)
                || (row.status == Status::Online && ((st.hide_empty && row.humans == 0) || (st.hide_full && row.full)))
            {
                continue;
            }
            rows.push(row);
        }
        let players = |x: &Row| if x.status == Status::Online { (x.humans + x.bots) as i64 } else { -1 };
        let ping = |x: &Row| x.ping.map_or(99_999, |p| p as i64);
        let cmp = |a: &Row, b: &Row| -> Ordering {
            match st.sort.key {
                SortKey::Name => a.sort_name.cmp(&b.sort_name),
                SortKey::Addr => compare_addr(&a.addr, &b.addr),
                SortKey::Map => a.map.to_lowercase().cmp(&b.map.to_lowercase()),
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
                .then_with(|| if st.sort.dir < 0 { cmp(b, a) } else { cmp(a, b) })
                .then_with(|| a.sort_name.cmp(&b.sort_name))
        });
        rows
    }
}

/// The counts the sidebar and the title show, from one pass over the servers.
#[derive(Default, PartialEq, Debug)]
pub struct Totals {
    pub servers: usize,
    pub players: u32,
    pub favorites: usize,
    pub uncategorized: usize,
    /// Servers and players per category id.
    pub categories: HashMap<String, (usize, u32)>,
    pub buddies_online: usize,
    /// Players on the servers of the view on screen (every saved server when
    /// the view isn't a list), and how many of them are down.
    pub view_players: u32,
    pub view_down: usize,
    /// Whether any server of the view has answered yet.
    pub view_seen: bool,
}

impl Totals {
    pub fn count(state: &State, live: &Live) -> Totals {
        let mut n = Totals::default();
        let buddies = buddy_needles(&state.buddies);
        let mut online: HashSet<&str> = HashSet::new();
        for s in &state.servers {
            let r = live.results.get(&s.addr);
            let humans = r.filter(|r| r.online).and_then(|r| r.info.as_ref()).map_or(0, |i| i.players.saturating_sub(i.bots) as u32);
            n.servers += 1;
            n.players += humans;
            n.favorites += s.favorite as usize;
            match &s.category {
                Some(c) => {
                    let e = n.categories.entry(c.clone()).or_default();
                    e.0 += 1;
                    e.1 += humans;
                }
                None => n.uncategorized += 1,
            }
            if !state.view.is_list() || in_view(s, &state.view) {
                n.view_players += humans;
                n.view_down += r.is_some_and(|r| !r.online) as usize;
                n.view_seen |= r.is_some();
            }
            if let (false, Some(r)) = (buddies.is_empty(), r.filter(|r| r.online)) {
                online.extend(r.players.iter().filter(|p| is_buddy(&p.name, &buddies)).map(|p| p.name.as_str()));
            }
        }
        n.buddies_online = online.len();
        n
    }
}

// Buddies: partial names match, ignoring case.

pub fn buddy_needles(buddies: &[String]) -> Vec<String> {
    buddies.iter().map(|b| b.trim().to_lowercase()).filter(|b| !b.is_empty()).collect()
}

pub fn is_buddy(player: &str, needles: &[String]) -> bool {
    if needles.is_empty() {
        return false;
    }
    let n = player.to_lowercase();
    needles.iter().any(|b| n.contains(b))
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

/// Browse presets: app id, name, short name and game directory. GoldSrc mods
/// share app id 10 on the master list, so they also filter by directory.
pub const GAMES: [(u32, &str, &str, Option<&str>); 11] = [
    (10, "Counter-Strike 1.6", "CS 1.6", Some("cstrike")),
    (80, "Condition Zero", "CZ", Some("czero")),
    (30, "Day of Defeat", "DoD", Some("dod")),
    (20, "Team Fortress Classic", "TFC", Some("tfc")),
    (70, "Half-Life", "HL", Some("valve")),
    (240, "Counter-Strike: Source", "CS:S", None),
    (730, "Counter-Strike 2", "CS2", None),
    (440, "Team Fortress 2", "TF2", None),
    (4000, "Garry's Mod", "GMod", None),
    (550, "Left 4 Dead 2", "L4D2", None),
    (252490, "Rust", "Rust", None),
];

pub fn region_name(id: i32) -> &'static str {
    let t = t();
    match id {
        0 => t.region_0,
        1 => t.region_1,
        2 => t.region_2,
        3 => t.region_3,
        4 => t.region_4,
        5 => t.region_5,
        6 => t.region_6,
        7 => t.region_7,
        255 | -1 => t.region_255,
        _ => "",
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
    let by_app = GAMES.iter().find(|g| g.0 == appid).map(|g| g.2);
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
    let t = t();
    if ts == 0 {
        return t.ago_never.into();
    }
    let s = (now.saturating_sub(ts) + 500) / 1000;
    match s as usize {
        0..5 => t.ago_now.into(),
        s @ 5..60 => (t.ago_s)(s),
        s @ 60..3600 => (t.ago_m)(s / 60),
        s @ 3600..86400 => (t.ago_h)(s / 3600),
        s => (t.ago_d)(s / 86400),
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
    for (cvar, text) in [("mp_timelimit", t().facts_min), ("mp_maxrounds", t().facts_rounds), ("mp_winlimit", t().facts_wins), ("mp_fraglimit", t().facts_frags)] {
        if num(cvar) > 0. {
            limits.push(text(num(cvar)));
        }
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
        limits: (!rules.is_empty()).then(|| if limits.is_empty() { t().facts_none.into() } else { limits.join(", ") }),
        friendly_fire: r.get("mp_friendlyfire").map(|v| if *v != "0" { t().facts_on.into() } else { t().facts_off.into() }),
        addons: addons
            .iter()
            .filter_map(|(c, n)| r.get(*c).map(|v| format!("{n} {}", v.split_whitespace().next().unwrap_or(""))))
            .collect(),
        contact: first(&["sv_contact"]),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use yaqs_core::a2s::{Info, Player};

    pub fn result(addr: &str, players: u8, map: &str) -> Arc<ServerResult> {
        Arc::new(ServerResult {
            addr: addr.into(),
            online: true,
            ping: 20,
            info: Some(Info {
                protocol: 48,
                name: format!("Server {addr}"),
                map: map.into(),
                folder: "cstrike".into(),
                game: "Counter-Strike".into(),
                app_id: 10,
                players,
                max_players: 32,
                bots: 0,
                server_type: "dedicated".into(),
                environment: "linux".into(),
                password: false,
                vac: true,
                version: None,
                game_port: None,
                steam_id: None,
                keywords: None,
                game_id: None,
                tv_port: None,
                tv_name: None,
                engine: "goldsrc",
            }),
            players: vec![],
            players_at: None,
            geo: None,
            error: None,
            ts: 1000,
            last_seen: Some(1000),
        })
    }

    fn state(addrs: &[&str]) -> State {
        let mut s = State::default();
        s.add_servers(addrs.iter().map(|a| (a.to_string(), None)).collect(), None, &[]);
        s
    }

    #[test]
    fn a_state_survives_a_round_trip() {
        let mut s = state(&["1.1.1.1:27015"]);
        s.settings.lang = "es-AR".into();
        s.settings.steam_key = "KEY".into();
        s.saved_searches.push(SavedSearch { id: "q".into(), name: "NG".into(), filter: BrowseFilter { appid: 10, not_empty: true, ..Default::default() } });
        s.view = View::Browse { search: Some("q".into()) };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["view"], json!({"kind": "browse", "search": "q"}));
        assert_eq!(v["savedSearches"][0]["filter"], json!({"appid": 10, "notEmpty": true}));
        assert_eq!(State::from_value(&v), s);
    }

    #[test]
    fn malformed_entries_do_not_cost_the_rest() {
        let s = State::from_value(&json!({
            "servers": [{"addr": "1.1.1.1:1", "category": null}, {"addr": 5}, {}, {"addr": "2.2.2.2:2", "tags": ["a"]}],
            "alerts": [{"id": "x", "kind": "nonsense", "scope": "all", "enabled": true}],
            "settings": {"interval": "fast", "density": "comfortable", "unknown": 1},
            "view": {"kind": "never heard of it"},
        }));
        assert_eq!(s.servers.iter().map(|s| s.addr.as_str()).collect::<Vec<_>>(), ["1.1.1.1:1", "2.2.2.2:2"]);
        assert!(s.alerts.is_empty());
        assert_eq!((s.settings.interval, s.settings.density.as_str()), (2.0, "comfortable"));
        assert_eq!(s.view, View::All);
        assert_eq!(s.categories.len(), 2, "missing categories get the defaults");
    }

    #[test]
    fn an_unreadable_file_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("yaqs-test-{}", uid()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        assert!(State::load(&path).is_none());
        std::fs::write(&path, "{ half a file").unwrap();
        assert!(State::load(&path).is_none());
        assert_eq!(std::fs::read_to_string(dir.join("state.json.bad")).unwrap(), "{ half a file");
        state(&["1.1.1.1:1"]).save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap().servers.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn importing_merges_or_replaces() {
        let mut s = state(&["1.1.1.1:1"]);
        s.categories = vec![Category { id: "a".into(), name: "Mine".into(), color: "#fff".into() }];
        let pack = json!({"yaqs": 1,
            "servers": [{"addr": "1.1.1.1:1", "category": "z"}, {"addr": "2.2.2.2:2", "category": "z"}, {"addr": "3.3.3.3:3", "category": "a"}],
            "categories": [{"id": "z", "name": "mine", "color": "#000"}, {"id": "a", "name": "Theirs", "color": "#111"}],
            "tags": [{"name": "mix", "color": "#222"}], "buddies": ["shiobi"]}).to_string();
        assert_eq!(s.import_pack(&pack, false), Ok(2));
        assert_eq!(s.server("1.1.1.1:1").unwrap().category, None, "a saved server keeps its settings");
        assert_eq!(s.server("2.2.2.2:2").unwrap().category.as_deref(), Some("a"), "categories match by name");
        let theirs = s.categories.iter().find(|c| c.name == "Theirs").unwrap();
        assert_ne!(theirs.id, "a", "a taken id gets a new one");
        assert_eq!(s.server("3.3.3.3:3").unwrap().category.as_ref(), Some(&theirs.id));
        assert_eq!((s.tags.len(), s.buddies.len()), (1, 1));

        s.settings.lang = "en".into();
        assert_eq!(s.import_pack(&pack, true), Ok(3));
        assert_eq!((s.servers.len(), s.settings.lang.as_str()), (3, "en"));
        assert_eq!(s.import_pack("nope", false), Err(ImportError::NotJson));
        assert_eq!(s.import_pack("{}", false), Err(ImportError::NotYaqs));
        let mut again = State::default();
        assert_eq!(again.import_pack(&s.export_pack(), true), Ok(3));
        assert_eq!(again.servers, s.servers);
    }

    #[test]
    fn deleting_things_cleans_up_after_them() {
        let mut s = state(&["1.1.1.1:1", "2.2.2.2:2"]);
        let one = vec!["1.1.1.1:1".to_string()];
        let cat = s.create_category("X");
        s.move_to_category(&one, Some(cat.clone()));
        s.add_tag(&one, " Mix ");
        s.add_tag(&one, "mix");
        assert_eq!(s.servers[0].tags, ["Mix"]);
        s.alerts = vec![
            AlertRule { id: "1".into(), kind: AlertKind::Map, scope: format!("cat:{cat}"), threshold: None, enabled: true },
            AlertRule { id: "2".into(), kind: AlertKind::Map, scope: "srv:1.1.1.1:1".into(), threshold: None, enabled: true },
        ];
        s.view = View::Category { id: cat.clone() };
        s.delete_category(&cat);
        assert_eq!((s.servers[0].category.clone(), s.alerts.len(), s.view.clone()), (None, 1, View::All));
        s.view = View::Tag { name: "Mix".into() };
        s.delete_tag("Mix");
        assert_eq!((s.servers[0].tags.len(), s.view.clone()), (0, View::All));
        s.remove_servers(&one);
        assert_eq!((s.servers.len(), s.alerts.len()), (1, 0));
    }

    #[test]
    fn bulk_edits_only_touch_what_changed() {
        let mut s = state(&["1.1.1.1:1", "2.2.2.2:2"]);
        s.servers[0].alias = Some("One".into());
        s.servers[0].tags = vec!["old".into()];
        s.servers[1].notes = Some("keep".into());
        let both: Vec<String> = s.servers.iter().map(|x| x.addr.clone()).collect();
        assert!(BulkChange::default().is_empty());
        s.apply_bulk(&both, &BulkChange { favorite: Some(true), reserved: Some(2), add_tags: vec!["new".into()], drop_tags: vec!["old".into()], alias: Some("Same".into()), ..Default::default() });
        assert_eq!(s.servers[0].alias.as_deref(), Some("One"), "an alias is for one server");
        assert_eq!((s.servers[0].tags.clone(), s.servers[1].notes.as_deref(), s.servers[1].reserved), (vec!["new".to_string()], Some("keep"), Some(2)));
        s.apply_bulk(&both[..1], &BulkChange { alias: Some("  ".into()), reserved: Some(0), ..Default::default() });
        assert_eq!((s.servers[0].alias.clone(), s.servers[0].reserved), (None, None));
    }

    #[test]
    fn rows_filter_sort_and_are_reused() {
        let mut s = state(&["1.1.1.1:1", "2.2.2.2:2", "3.3.3.3:3", "4.4.4.4:4"]);
        let mut live = Live::default();
        live.apply(vec![result("1.1.1.1:1", 5, "de_dust2"), result("2.2.2.2:2", 0, "aim_map"), result("3.3.3.3:3", 30, "jail")]);
        s.servers[2].reserved = Some(2);
        let mut cache = RowCache::default();
        let addrs = |rows: &[Rc<Row>]| rows.iter().map(|r| r.addr[..1].to_string()).collect::<String>();
        let first = cache.build(&s, 1, &live, "");
        assert_eq!(addrs(&first), "3124", "most players first, waiting servers last");
        assert!(first[0].full, "30 of 32 with 2 reserved is full");

        live.apply(vec![result("1.1.1.1:1", 31, "de_dust2")]);
        let second = cache.build(&s, 1, &live, "");
        assert_eq!(addrs(&second), "1324");
        assert!(Rc::ptr_eq(&first[0], &second[1]), "an unchanged server keeps its row");
        assert!(live.changes["1.1.1.1:1"].1 == Dir::Up);

        s.settings.hide_empty = true;
        s.settings.hide_full = true;
        assert_eq!(addrs(&cache.build(&s, 2, &live, "")), "14");
        assert_eq!(addrs(&cache.build(&s, 2, &live, "DUST")), "1");
        s.settings = Settings { sort: Sort { key: SortKey::Addr, dir: 1 }, ..Default::default() };
        s.servers[3].favorite = true;
        assert_eq!(addrs(&cache.build(&s, 3, &live, "")), "4123", "favorites float");
    }

    #[test]
    fn totals_and_buddies() {
        let mut s = state(&["1.1.1.1:1", "2.2.2.2:2"]);
        s.buddies = vec![" Shiobi ".into(), "".into()];
        let mut r = (*result("1.1.1.1:1", 3, "x")).clone();
        r.players = vec![Player { name: "[NG] shiobi".into(), score: 1, duration: 1., bot: false }, Player { name: "other".into(), score: 1, duration: 1., bot: false }];
        let mut live = Live::default();
        live.apply(vec![Arc::new(r)]);
        let n = Totals::count(&s, &live);
        assert_eq!((n.servers, n.players, n.uncategorized, n.buddies_online, n.view_players), (2, 3, 2, 1, 3));
        live.forget_unwatched(&HashSet::new());
        assert!(live.results.is_empty() && live.samples.is_empty());
    }

    #[test]
    fn addresses_sort_numerically() {
        let mut v = vec!["10.0.0.10:1", "10.0.0.2:27016", "10.0.0.2:27015", "[::1]:1"];
        v.sort_by(|a, b| compare_addr(a, b));
        assert_eq!(v, ["10.0.0.2:27015", "10.0.0.2:27016", "10.0.0.10:1", "[::1]:1"]);
    }
}
