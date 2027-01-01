//! The main window: its state, what changes it, the toolbar and the status
//! bar. The panels are in sidebar.rs, table.rs, pages.rs, chart.rs and
//! detail.rs; what floats over them in overlay.rs and dialogs.rs. Ported from
//! src/App.tsx and the store actions in src/lib/store.ts.

use crate::alerts;
use crate::backend::{Backend, Batch};
use crate::chart::ChartState;
use crate::detail::DetailState;
use crate::dialogs::Dialog;
use crate::i18n::{self, t};
use crate::model::*;
use crate::model::View;
use crate::overlay::{choice, Anchors, Ask, Popup, TagBox, Toast};
use crate::pages::{BrowseState, PageInputs};
use crate::parts::{Kind, Panel, TableHost};
use crate::paths::WindowPlace;
use crate::table::ServerTable;
use crate::theme::*;
use crate::ui;
use crate::update;
use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{h_flex, v_flex, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use yaqs_core::poller::WatchItem;

/// Seconds between player-list checks for buddies: a join can wait that long.
const BUDDY_PLAYERS_EVERY: f64 = 10.;
const UPDATE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Below this width the detail panel covers the list instead of squeezing it.
const NARROW: f32 = 1100.;

pub type InputAndSub = (Entity<InputState>, Subscription);

pub struct Yaqs {
    pub backend: Arc<Backend>,
    pub state: State,
    /// Goes up with every change to `state`; rows built before it are stale.
    rev: u64,
    dir: PathBuf,
    save_due: bool,
    /// Whether the last save worked.
    pub storage_ok: bool,
    pub live: Live,
    pub totals: Totals,
    cache: RowCache,
    pub rows: Vec<Rc<Row>>,
    pub focus: FocusHandle,
    pub window_active: bool,
    title: String,
    /// The window's place last frame, and the one in window.json.
    place: Option<WindowPlace>,
    saved_place: Option<WindowPlace>,

    table: Entity<TableState<ServerTable>>,
    table_view: Entity<TableHost>,
    sidebar_view: Entity<Panel>,
    pub chart_view: Entity<Panel>,
    detail_view: Entity<Panel>,
    pub main_view: Entity<Panel>,
    /// The middle's width last frame; the table's columns and the wall's cards
    /// are laid out from it.
    pub main_width: Rc<Cell<f32>>,

    pub search: Entity<InputState>,
    pub new_category: Entity<InputState>,
    /// Name boxes of the categories being edited; None when not editing.
    pub cat_inputs: Option<HashMap<String, InputAndSub>>,
    pub tag_inputs: HashMap<TagBox, InputAndSub>,
    pub picking_tag: bool,
    pub inputs: PageInputs,
    pub browse: BrowseState,

    pub query: String,
    pub selected: Option<String>,
    pub checked: HashSet<String>,
    /// Where a Shift-click range starts.
    check_from: Option<String>,
    pub detail: Option<DetailState>,
    pub chart: ChartState,

    pub anchors: Anchors,
    pub popup: Option<Popup>,
    pub popup_closed: Option<(SharedString, Instant)>,
    pub dialog: Option<Dialog>,
    pub ask: Option<Ask>,
    pub toasts: Vec<Toast>,
    pub next_toast: u64,
    /// This session's alerts, newest first.
    pub log: VecDeque<Toast>,

    updating: bool,
    /// A version whose install failed or was refused: not offered again by the
    /// timer, so nobody gets a password prompt every six hours.
    refused: Option<String>,
    watch_key: String,
    rejected: Vec<String>,
    /// Renders since the last stats line (YAQS_STATS=1 prints one every 10 s).
    frames: u64,
    flash_ticking: bool,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Yaqs {
    pub fn new(backend: Arc<Backend>, rx: mpsc::UnboundedReceiver<Batch>, state: State, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = cx.entity();
        let mut delegate = ServerTable::new(root.downgrade());
        delegate.set_columns(&state.settings.columns);
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx).row_selectable(false).col_selectable(false).col_movable(false).col_resizable(false).sortable(false)
        });
        let table_view = cx.new(|_| TableHost { table: table.clone(), row_height: 28. });
        let mut panel = |kind| cx.new(|cx| Panel::new(&root, kind, cx));
        let (sidebar_view, chart_view, detail_view, main_view) = (panel(Kind::Sidebar), panel(Kind::Chart), panel(Kind::Detail), panel(Kind::Main));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t().search_placeholder));
        let new_category = cx.new(|cx| InputState::new(window, cx).placeholder(t().sb_new_category));
        let inputs = PageInputs::new(window, cx);

        let subs = vec![
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.query = input.read(cx).value().to_string();
                    this.sync_watch();
                    this.touch(cx);
                }
            }),
            cx.subscribe_in(&new_category, window, |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        let id = this.state.create_category(&name);
                        this.set_view(View::Category { id }, cx);
                    }
                }
            }),
            cx.observe_window_activation(window, |this, window, _| this.window_active = window.is_window_active()),
        ];

        // Live results: the poller flushes every 200 ms.
        let updates = cx.spawn_in(window, async move |this, cx| {
            let mut rx = rx;
            while let Some(mut batch) = rx.next().await {
                while let Ok(more) = rx.try_recv() {
                    batch.extend(more);
                }
                if this.update_in(cx, |this, window, cx| this.apply(batch, window, cx)).is_err() {
                    break;
                }
            }
        });
        // Every 5 s like useNow(): "updated 3s ago" and the chart.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let alive = this.update(cx, |this, cx| {
                this.save_place();
                this.refresh_chart(false);
                if this.state.settings.columns.iter().any(|c| c == "updated") {
                    this.table_view.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            });
            if alive.is_err() {
                break;
            }
        });

        let mut app = Yaqs {
            backend,
            state,
            rev: 1,
            dir,
            save_due: false,
            storage_ok: true,
            live: Live::default(),
            totals: Totals::default(),
            cache: RowCache::default(),
            rows: vec![],
            focus: cx.focus_handle(),
            window_active: window.is_window_active(),
            title: String::new(),
            place: None,
            saved_place: None,
            table,
            table_view,
            sidebar_view,
            chart_view,
            detail_view,
            main_view,
            main_width: Rc::new(Cell::new(0.)),
            search,
            new_category,
            cat_inputs: None,
            tag_inputs: HashMap::new(),
            picking_tag: false,
            inputs,
            browse: BrowseState::default(),
            query: String::new(),
            selected: None,
            checked: HashSet::new(),
            check_from: None,
            detail: None,
            chart: ChartState::default(),
            anchors: Anchors::default(),
            popup: None,
            popup_closed: None,
            dialog: None,
            ask: None,
            toasts: vec![],
            next_toast: 0,
            log: VecDeque::new(),
            updating: false,
            refused: None,
            watch_key: String::new(),
            rejected: vec![],
            frames: 0,
            flash_ticking: false,
            _tasks: vec![updates, tick],
            _subs: subs,
        };
        if std::env::var_os("YAQS_STATS").is_some() {
            app._tasks.push(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(10)).await;
                let Ok(()) = this.update(cx, |this, _| {
                    let panels = crate::parts::PANEL_RENDERS.swap(0, std::sync::atomic::Ordering::Relaxed);
                    eprintln!("root {:.1} renders/s, panels {:.1} renders/s", this.frames as f32 / 10., panels as f32 / 10.);
                    this.frames = 0;
                }) else { break };
            }));
        }
        app.backend.limiter.set_rate(app.state.settings.query_rate.clamp(0., 1000.));
        app.focus.focus(window, cx);
        app.sync_watch();
        app.refresh_chart(true);
        app.touch(cx);
        app
    }

    /// Looks for updates shortly after start and every few hours.
    pub fn start_updater(&mut self, cx: &mut Context<Self>) {
        self._tasks.push(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await; // let the window settle first
            loop {
                let Ok(check) = this.update(cx, |this, cx| this.update_now(false, cx)) else { break };
                check.await;
                cx.background_executor().timer(UPDATE_EVERY).await;
            }
        }));
    }

    /// Checks the channel and installs a newer version.
    pub fn update_now(&mut self, asked: bool, cx: &mut Context<Self>) -> Task<UpdateOutcome> {
        if self.updating {
            return Task::ready(UpdateOutcome::Installing);
        }
        self.updating = true;
        let backend = self.backend.clone();
        let channel = update::channel_for(&self.state.settings.update_channel);
        cx.spawn(async move |this, cx| {
            let done = |out: UpdateOutcome, cx: &mut AsyncApp| {
                let _ = this.update(cx, |this, _| this.updating = false);
                out
            };
            let kind = cx.background_executor().spawn(async { update::Install::detect() }).await;
            if kind == update::Install::Unknown && !asked {
                return done(UpdateOutcome::Latest, cx); // a development build
            }
            let (version, asset) = match backend.on_tokio(update::check(channel, kind)).await {
                Ok(Some(found)) => found,
                Ok(None) => return done(UpdateOutcome::Latest, cx),
                Err(e) => {
                    eprintln!("update check failed: {e}"); // offline or GitHub down: try again later
                    return done(UpdateOutcome::Failed, cx);
                }
            };
            let go = this.update(cx, |this, cx| {
                let go = asked || this.refused.as_ref() != Some(&version);
                if go {
                    this.toast((t().up_installing)(&version), t().up_restart, cx);
                }
                go
            });
            if !matches!(go, Ok(true)) {
                return done(UpdateOutcome::Latest, cx);
            }
            match backend.on_tokio(update::install(asset, kind)).await {
                Ok(next) => {
                    let _ = this.update(cx, |this, cx| {
                        this.flush();
                        match next {
                            update::Next::Restart(path) => {
                                cx.set_restart_path(path);
                                cx.restart();
                            }
                            update::Next::Quit => cx.quit(),
                        }
                    });
                    UpdateOutcome::Installing
                }
                Err(e) => {
                    eprintln!("update failed: {e}");
                    let _ = this.update(cx, |this, _| this.refused = Some(version));
                    done(UpdateOutcome::Failed, cx)
                }
            }
        })
    }

    // Saving

    /// Call after changing `state`: saves it soon and refreshes everything.
    pub fn changed(&mut self, cx: &mut Context<Self>) {
        self.rev += 1;
        self.sync_watch();
        self.refresh_chart(false);
        self.touch(cx);
        if !self.save_due {
            self.save_due = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let _ = this.update(cx, |this, cx| {
                    let was = this.storage_ok;
                    this.flush();
                    if was != this.storage_ok {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    /// Writes a pending save now.
    pub fn flush(&mut self) {
        if std::mem::take(&mut self.save_due) {
            let saved = self.state.save(&self.dir.join("state.json"));
            self.storage_ok = saved.is_ok();
            if let Err(e) = saved {
                eprintln!("can't save the list: {e}");
            }
        }
    }

    /// Writes where the window is, if it moved since the last time.
    pub fn save_place(&mut self) {
        if let Some(p) = self.place.filter(|p| self.saved_place != Some(*p)) {
            p.save(&self.dir);
            self.saved_place = Some(p);
        }
    }

    // Live data

    /// Takes in results and wakes only the panels whose numbers changed.
    fn apply(&mut self, batch: Batch, window: &mut Window, cx: &mut Context<Self>) {
        let events = self.live.apply(batch);
        let mut fired = vec![];
        let mut selected = false;
        for (prev, next) in &events {
            fired.extend(alerts::check(&self.state, prev.as_ref(), next));
            selected |= self.selected.as_ref() == Some(&next.addr);
        }
        for e in fired {
            self.fire(e, cx);
        }
        let totals = Totals::count(&self.state, &self.live);
        if totals != self.totals {
            self.totals = totals;
            // Not left to render(): a minimized or covered window isn't drawn,
            // and its title is what the taskbar or a panel shows.
            self.update_title(window);
            self.sidebar_view.update(cx, |_, cx| cx.notify());
            self.chart_view.update(cx, |_, cx| cx.notify());
        }
        if selected {
            self.detail_view.update(cx, |_, cx| cx.notify());
        }
        if matches!(self.state.view, View::Browse { .. }) {
            self.browse_sort();
        }
        self.refresh_rows(cx);
        self.flash_ticker(cx);
        // While flashes fade, the ticker's next frame (at most 66 ms away, or
        // 125) shows the new rows too; no need for one more in between.
        if !self.flash_ticking {
            self.notify_main(cx);
        }
    }

    /// Whether the middle shows the server table (and not a wall or a page).
    fn shows_table(&self) -> bool {
        self.state.view.is_list() && !self.state.wall && !self.state.servers.is_empty()
    }

    fn notify_main(&self, cx: &mut Context<Self>) {
        if self.shows_table() {
            self.table_view.update(cx, |_, cx| cx.notify());
        } else {
            self.main_view.update(cx, |_, cx| cx.notify());
        }
    }

    /// While a flash fades, wakes only the table or wall: 15 times a second
    /// while the color changes fast, 8 for the slow end of the fade.
    fn flash_ticker(&mut self, cx: &mut Context<Self>) {
        const FAST: Duration = Duration::from_millis(66);
        const SLOW: Duration = Duration::from_millis(125);
        /// How long until the next frame, or None when no flash is left.
        fn next(this: &Yaqs) -> Option<Duration> {
            if !this.state.view.is_list() {
                return None;
            }
            let newest = this.live.changes.values().map(|(at, _)| at.elapsed()).min().filter(|t| *t < crate::table::FLASH)?;
            Some(if newest < crate::table::FLASH / 3 { FAST } else { SLOW })
        }
        if self.flash_ticking {
            return;
        }
        let Some(mut wait) = next(self) else { return };
        self.flash_ticking = true;
        self.notify_main(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(wait).await;
            let more = this.update(cx, |this, cx| {
                this.notify_main(cx);
                let more = next(this);
                this.flash_ticking = more.is_some();
                more
            });
            match more {
                Ok(Some(t)) => wait = t,
                _ => break,
            }
        })
        .detach();
    }

    /// Rebuilds the rows and hands them to whatever shows them.
    fn refresh_rows(&mut self, cx: &mut Context<Self>) {
        self.rows = if self.state.view.is_list() { self.cache.build(&self.state, self.rev, &self.live, &self.query) } else { vec![] };
        if self.shows_table() {
            let rows = self.rows.clone();
            let changes = self.live.changes.iter().map(|(a, ch)| (a.clone().into(), *ch)).collect();
            self.table.update(cx, |t, _| {
                let d = t.delegate_mut();
                d.rows = rows;
                d.changes = changes;
            });
        }
    }

    /// Refreshes every panel: for changes the user made.
    pub fn touch(&mut self, cx: &mut Context<Self>) {
        self.totals = Totals::count(&self.state, &self.live);
        self.checked.retain(|a| self.state.server(a).is_some());
        let selected: Option<SharedString> = self.selected.clone().map(Into::into);
        let checked: HashSet<SharedString> = self.checked.iter().map(|a| a.clone().into()).collect();
        let st = &self.state.settings;
        let sort = (st.sort.key, st.sort.dir);
        let has_tags = self.state.servers.iter().any(|s| !s.tags.is_empty());
        let columns = st.columns.clone();
        let height = if st.density == "comfortable" { 36. } else { 28. };
        self.table.update(cx, |t, cx| {
            let d = t.delegate_mut();
            d.selected = selected;
            d.checked = checked;
            d.sort = sort;
            d.has_tags = has_tags;
            d.set_columns(&columns);
            t.refresh(cx);
        });
        self.table_view.update(cx, |v, _| v.row_height = height);
        self.refresh_rows(cx);
        self.notify_main(cx);
        cx.notify();
    }

    /// Tells the poller what to watch: every saved server at the chosen
    /// interval, the selected one every second with its players, and the first
    /// browse results. Player lists for the rest only while searching (it
    /// matches player names) or when there are buddies to spot.
    pub fn sync_watch(&mut self) {
        let iv = self.state.settings.interval;
        let players = if !self.query.trim().is_empty() {
            Some(0.)
        } else if !self.state.buddies.is_empty() {
            Some(BUDDY_PLAYERS_EVERY)
        } else {
            None
        };
        let mut items: Vec<WatchItem> = self.state.servers.iter().map(|s| WatchItem { addr: s.addr.clone(), interval: iv, players }).collect();
        if let Some(a) = &self.selected {
            items.push(WatchItem { addr: a.clone(), interval: 1., players: Some(0.) });
        }
        if matches!(self.state.view, View::Browse { .. }) {
            items.extend(self.browse.live_addrs().map(|a| WatchItem { addr: a.to_string(), interval: iv.max(5.), players: None }));
        }
        let key = format!("{iv}|{players:?}|{:?}|{}", self.selected, items.iter().map(|i| i.addr.as_str()).collect::<Vec<_>>().join(","));
        if key == self.watch_key {
            return;
        }
        self.watch_key = key;
        let watched: HashSet<String> = items.iter().map(|i| i.addr.clone()).collect();
        self.rejected = self.backend.poller.set_watch(items);
        self.live.forget_unwatched(&watched);
    }

    // What the user does

    pub fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.state.view = view;
        self.checked.clear();
        self.check_from = None;
        self.changed(cx);
    }

    pub fn set_language(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.state.settings.lang = id.into();
        i18n::set_lang(id);
        self.search.update(cx, |s, cx| s.set_placeholder(t().search_placeholder, window, cx));
        self.new_category.update(cx, |s, cx| s.set_placeholder(t().sb_new_category, window, cx));
        self.inputs.relabel(window, cx);
        if let Some(Dialog::Settings(d)) = &self.dialog {
            d.relabel(window, cx);
        }
        // These are rebuilt, in the new language, when next shown.
        self.tag_inputs.clear();
        if let Some(d) = &mut self.detail {
            d.forget_inputs();
        }
        self.changed(cx);
    }

    pub fn set_sort(&mut self, key: SortKey, dir: i8, cx: &mut Context<Self>) {
        self.state.settings.sort = Sort { key, dir };
        self.changed(cx);
    }

    /// A click selects the row, or closes the detail when it was selected.
    /// Ctrl checks it; Shift checks everything since the last click.
    pub fn click_row(&mut self, addr: String, keys: Modifiers, cx: &mut Context<Self>) {
        if let (true, Some(from)) = (keys.shift, &self.check_from) {
            let at = |a: &str| self.rows.iter().position(|r| r.addr == a);
            if let (Some(i), Some(j)) = (at(from), at(&addr)) {
                self.checked.extend(self.rows[i.min(j)..=i.max(j)].iter().map(|r| r.addr.to_string()));
                return self.touch(cx);
            }
        }
        self.check_from = Some(addr.clone());
        if keys.secondary() || keys.platform {
            self.toggle_checked(&addr, cx);
        } else {
            self.toggle_selected(addr, cx);
        }
    }

    pub fn toggle_selected(&mut self, addr: String, cx: &mut Context<Self>) {
        let next = (self.selected.as_ref() != Some(&addr)).then_some(addr);
        self.select(next, cx);
    }

    pub fn toggle_checked(&mut self, addr: &str, cx: &mut Context<Self>) {
        if !self.checked.remove(addr) {
            self.checked.insert(addr.to_string());
        }
        self.touch(cx);
    }

    pub fn check_all(&mut self, on: bool, cx: &mut Context<Self>) {
        self.checked.clear();
        if on {
            self.checked.extend(self.rows.iter().map(|r| r.addr.to_string()));
        }
        self.touch(cx);
    }

    /// The checked servers, in list order.
    pub fn checked_list(&self) -> Vec<String> {
        self.state.servers.iter().filter(|s| self.checked.contains(&s.addr)).map(|s| s.addr.clone()).collect()
    }

    /// Sets the favorite flag, or flips each server's when `on` is None.
    pub fn set_favorite(&mut self, addrs: &[String], on: Option<bool>, cx: &mut Context<Self>) {
        self.state.set_favorite(addrs, on);
        self.changed(cx);
    }

    pub fn move_to_category(&mut self, addrs: &[String], cat: Option<String>, cx: &mut Context<Self>) {
        self.state.move_to_category(addrs, cat);
        self.changed(cx);
    }

    pub fn add_tag(&mut self, addrs: &[String], tag: &str, cx: &mut Context<Self>) {
        self.state.add_tag(addrs, tag);
        self.changed(cx);
    }

    pub fn remove_servers(&mut self, addrs: &[String], cx: &mut Context<Self>) {
        self.state.remove_servers(addrs);
        if self.selected.as_ref().is_some_and(|s| addrs.contains(s)) {
            self.select(None, cx);
        }
        self.changed(cx);
    }

    // Export and import

    /// Saves the list to the Downloads folder; returns a message for the user.
    pub fn export_list(&self) -> String {
        let dir = dirs::download_dir().filter(|d| d.is_dir()).or_else(dirs::home_dir).unwrap_or_else(|| self.dir.clone());
        match write_export(&dir, &self.state.export_pack()) {
            Ok(()) => t().st_exported.into(),
            Err(e) => e.to_string(),
        }
    }

    /// Asks for a pack file and loads it.
    pub fn import_list(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(t().st_import.into()) });
        cx.spawn_in(window, async move |this, cx| {
            let path = match picked.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| this.say_import(e.to_string(), cx));
                    None
                }
                _ => None,
            };
            let Some(path) = path else { return };
            let read = std::fs::read_to_string(&path);
            let _ = this.update_in(cx, |this, window, cx| match read {
                Err(e) => this.say_import(e.to_string(), cx),
                Ok(text) if replace => this.confirm(t().st_confirm_replace, t().st_import, window, cx, move |this, _, cx| this.load_pack(&text, true, cx)),
                Ok(text) => this.load_pack(&text, false, cx),
            });
        })
        .detach();
    }

    pub fn load_pack(&mut self, text: &str, replace: bool, cx: &mut Context<Self>) {
        let t = t();
        let msg = match self.state.import_pack(text.trim_start_matches('\u{feff}'), replace) {
            Ok(n) => (if replace { t.st_loaded } else { t.st_imported })(n),
            Err(ImportError::NotJson) => t.st_bad_json.into(),
            Err(ImportError::NotYaqs) => t.st_not_export.into(),
        };
        self.say_import(msg, cx);
        self.changed(cx);
    }

    /// Says how an import went: in Settings if that's where it started.
    fn say_import(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(Dialog::Settings(s)) = &mut self.dialog {
            s.message = msg;
            cx.notify();
        } else {
            self.toast(msg, "", cx);
        }
    }

    /// Every saved server of the current view, whatever search or filters hide.
    pub fn view_addrs(&self) -> Vec<String> {
        self.state.servers.iter().filter(|s| in_view(s, &self.state.view)).map(|s| s.addr.clone()).collect()
    }

    pub fn empty_text(&self) -> String {
        let st = &self.state.settings;
        if !self.query.is_empty() {
            (t().empty_query)(&self.query)
        } else if st.hide_empty || st.hide_offline || st.hide_full {
            t().empty_filtered.into()
        } else {
            t().empty_view.into()
        }
    }

    // Keyboard

    /// Escape closes what's on top; arrows move the selection, Space checks.
    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if self.popup.is_some() {
            if self.popup_key(key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        let typing = window.context_stack().iter().any(|k| k.contains("Input"));
        if self.ask.is_some() {
            match key {
                "escape" => self.answer(false, window, cx),
                "enter" if self.focus.is_focused(window) => self.answer(true, window, cx),
                _ => {}
            }
            return;
        }
        if self.dialog.is_some() {
            if key == "escape" {
                self.close_dialog(cx);
            }
            return;
        }
        if typing || !self.shows_table() || self.rows.is_empty() {
            return;
        }
        match key {
            "up" | "down" => {
                let at = self.selected.as_ref().and_then(|a| self.rows.iter().position(|r| r.addr == a.as_str()));
                let last = self.rows.len() - 1;
                let next = match (at, key) {
                    (None, _) => 0,
                    (Some(i), "down") => (i + 1).min(last),
                    (Some(i), _) => i.saturating_sub(1),
                };
                self.table.update(cx, |t, cx| t.scroll_to_row(next, cx));
                self.select(Some(self.rows[next].addr.to_string()), cx);
                cx.stop_propagation();
            }
            "escape" => {
                self.checked.clear();
                self.select(None, cx);
                self.touch(cx);
            }
            "space" if self.focus.is_focused(window) => {
                if let Some(a) = self.selected.clone() {
                    self.toggle_checked(&a, cx);
                }
            }
            _ => {}
        }
    }

    // The frame around the panels

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = t();
        let st = &self.state.settings;
        let wall = self.state.wall;
        let toggle = |id: &'static str, text: &'static str, on: bool, set: fn(&mut Settings, bool)| {
            ui::check(id, on, text).gap(px(5.)).on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.state.settings, !on);
                this.changed(cx);
            }))
        };
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap(px(10.))
            .px(px(12.))
            .py(px(8.))
            .bg(c(BG_DEEP))
            .border_b_1()
            .border_color(c(LINE))
            .child(ui::heading(20., self.state.view_title()).mr(px(6.)))
            .when(self.state.view.is_list(), |d| {
                d.child(ui::field().w(px(260.)).child(ui::input(&self.search).cleanable(true).aria_label(t.search_aria))).child(
                    h_flex()
                        .gap(px(12.))
                        .text_size(px(13.5))
                        .text_color(c(DIM))
                        .child(toggle("hide-empty", t.filter_hide_empty, st.hide_empty, |s, v| s.hide_empty = v))
                        .child(toggle("hide-full", t.filter_hide_full, st.hide_full, |s, v| s.hide_full = v))
                        .child(toggle("hide-offline", t.filter_hide_offline, st.hide_offline, |s, v| s.hide_offline = v)),
                )
            })
            .child(div().flex_1())
            .when(self.state.view.is_list(), |d| {
                let b = if wall { ui::btn_primary("wall", t.wall) } else { ui::btn("wall", t.wall) };
                d.child(b.on_click(cx.listener(|this, _, _, cx| {
                    this.state.wall = !this.state.wall;
                    this.changed(cx);
                })))
            })
            .child(ui::btn_primary("add", t.add_servers).on_click(cx.listener(|this, _, window, cx| this.open_add(window, cx))))
            .child(
                div().relative().child(self.options_anchor()).child(
                    ui::btn_icon_bordered("options", IconName::Settings)
                        .when(self.popup.is_none(), |b| b.tooltip(ui::tip(t.options)))
                        .aria_label(t.options)
                        .on_click(cx.listener(|this, _, window, cx| this.options_menu(window, cx))),
                ),
            )
    }

    /// .bulk: what to do with the checked servers.
    fn render_bulk_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.checked.is_empty() {
            return None;
        }
        let t = t();
        let n = self.checked.len();
        let mut tags: Vec<String> = vec![];
        for s in self.state.servers.iter().filter(|s| self.checked.contains(&s.addr)) {
            tags.extend(s.tags.iter().filter(|x| !tags.contains(x)).cloned().collect::<Vec<_>>());
        }
        let choices = self
            .state
            .categories
            .iter()
            .map(|c| choice(&c.id, c.name.clone()))
            .chain([choice("-", t.uncategorized), choice("", t.tbl_move_to)])
            .collect::<Vec<_>>();
        let move_to = self.select_box("bulk-move", "", choices, cx, |this, v, _, cx| {
            if !v.is_empty() {
                let addrs = this.checked_list();
                this.move_to_category(&addrs, (v != "-").then_some(v), cx);
            }
        });
        let tag_box = self.tag_box(TagBox::Checked, 150., 30., window, cx);
        Some(
            h_flex()
                .flex_none()
                .flex_wrap()
                .gap(px(8.))
                .px(px(12.))
                .py(px(6.))
                .bg(c(BLUE).opacity(0.12))
                .border_b_1()
                .border_color(c(LINE))
                .child(h_flex().gap(px(4.)).child(div().font_weight(FontWeight::BOLD).child(n.to_string())).child(t.tbl_selected))
                .child(move_to.w(px(150.)).aria_label(t.tbl_move_aria))
                .child(tag_box)
                .children(tags.into_iter().map(|tag| {
                    let color = self.state.tag_color(&tag);
                    div()
                        .id(SharedString::from(format!("bulk-tag-{tag}")))
                        .cursor_pointer()
                        .tooltip(ui::tip(t.tbl_remove_from_selected))
                        .child(ui::chip(format!("{tag} ✕"), color))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let addrs = this.checked_list();
                            this.state.remove_tag(&addrs, &tag);
                            this.changed(cx);
                        }))
                }))
                .child(div().flex_1())
                .child(ui::btn_primary("bulk-edit", (t.tbl_edit_n)(n)).on_click(cx.listener(|this, _, window, cx| {
                    let addrs = this.checked_list();
                    this.open_bulk(addrs, window, cx);
                })))
                .child(ui::btn("bulk-remove", t.remove).text_color(c(BAD)).on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm((t.tbl_confirm_remove)(n), t.remove, window, cx, |this, _, cx| {
                        let addrs = this.checked_list();
                        this.remove_servers(&addrs, cx);
                    });
                })))
                .child(ui::btn_ghost("bulk-clear", t.tbl_clear_selection).on_click(cx.listener(|this, _, _, cx| {
                    this.checked.clear();
                    this.touch(cx);
                }))),
        )
    }

    fn render_status(&mut self) -> impl IntoElement {
        let t = t();
        let now = yaqs_core::poller::now_ms();
        let n = self.state.servers.len();
        h_flex()
            .flex_none()
            .h(px(26.))
            .px(px(12.))
            .gap(px(18.))
            .text_size(px(12.5))
            .text_color(c(DIM))
            .bg(c(BG_SUNK))
            .border_t_1()
            .border_color(c(LINE))
            .overflow_hidden()
            .whitespace_nowrap()
            .child(h_flex().gap(px(6.)).child(ui::dot(if n > 0 { ui::Dot::On } else { ui::Dot::Wait })).child((t.status_watching)(n)))
            .child((t.status_updated)(&ago(self.live.last_update, now)))
            .child((t.status_refresh)(self.state.settings.interval))
            .when(!self.rejected.is_empty(), |d| {
                d.child(
                    div()
                        .id("rejected")
                        .text_color(c(WARN))
                        .tooltip(ui::tip(self.rejected.join("\n")))
                        .child((t.status_invalid)(self.rejected.len())),
                )
            })
            .child(div().flex_1())
            .child(div().text_color(c(FAINT)).child(t.status_ping))
    }

    /// The window title shows live totals, like a tab on a second screen.
    fn update_title(&mut self, window: &mut Window) {
        let down = if self.totals.view_down > 0 { format!("⚠{} ", self.totals.view_down) } else { String::new() };
        let view = if self.state.view.is_list() { format!("{} · ", self.state.view_title()) } else { String::new() };
        let title = format!("{down}({}) {view}YAQS", self.totals.view_players);
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
    }

    /// Lays the columns out again when the middle's width changed.
    fn fit_table(&mut self, cx: &mut Context<Self>) {
        let w = self.main_width.get() - 12.; // the scrollbar
        self.table.update(cx, |t, cx| {
            if w > 0. && (t.delegate().width - w).abs() >= 1. {
                t.delegate_mut().width = w;
                t.refresh(cx);
            }
        });
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum UpdateOutcome {
    Latest,
    Installing,
    Failed,
}

/// Writes yaqs-<date>.json, or yaqs-<date> (1).json… when that one is taken.
fn write_export(dir: &std::path::Path, pack: &str) -> std::io::Result<()> {
    use std::io::Write;
    let day = chrono::Local::now().format("%Y-%m-%d");
    for i in 0.. {
        let name = if i == 0 { format!("yaqs-{day}.json") } else { format!("yaqs-{day} ({i}).json") };
        match std::fs::File::create_new(dir.join(name)) {
            Ok(mut f) => return f.write_all(pack.as_bytes()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

impl Focusable for Yaqs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Yaqs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        self.place = Some(WindowPlace::of(window.window_bounds()));
        self.update_title(window);
        self.fit_table(cx);
        // Keys go to whatever has the focus; when that went away, back here.
        // The table takes it on a click and would draw a ring around itself.
        if window.focused(cx).is_none() || self.table.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }

        let list = self.state.view.is_list() && !self.state.servers.is_empty();
        let table = self.shows_table();
        let narrow = f32::from(window.viewport_size().width) <= NARROW;
        let toolbar = self.render_toolbar(cx);
        let bulk = if table { self.render_bulk_bar(window, cx).map(|b| b.into_any_element()) } else { None };
        let status = self.render_status();
        let dialog = self.render_dialog(window, cx);
        let ask = self.render_ask(cx);
        let popup = self.render_popup(window, cx);
        let suggestions = self.render_suggestions(window, cx);
        let toasts = self.render_toasts(cx);

        let cached = |view: AnyView, w: Option<f32>, h: Option<f32>| {
            let s = StyleRefinement::default();
            let s = w.map_or(s.clone().w_full(), |w| s.w(px(w)).flex_none());
            view.cached(h.map_or(s.clone().h_full(), |h| s.h(px(h)).flex_none()))
        };
        let chart_h = if self.state.settings.chart_open { crate::chart::OPEN_HEIGHT } else { crate::chart::CLOSED_HEIGHT };
        let sidebar = cached(self.sidebar_view.clone().into(), Some(236.), None);
        let chart = list.then(|| cached(self.chart_view.clone().into(), None, Some(chart_h)));
        let detail = self.detail.is_some().then(|| cached(self.detail_view.clone().into(), Some(410.), None));
        let (beside, over) = if narrow { (None, detail) } else { (detail, None) };
        let middle = cached(if table { self.table_view.clone().into() } else { self.main_view.clone().into() }, None, None);

        let (width, me) = (self.main_width.clone(), cx.entity().downgrade());
        let measure = canvas(
            move |b, _, cx| {
                let w = f32::from(b.size.width);
                if (width.get() - w).abs() >= 1. {
                    width.set(w);
                    let me = me.clone();
                    cx.defer(move |cx| {
                        let _ = me.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        );

        // GNOME on Wayland leaves the title bar to the app; other desktops and
        // Windows draw their own.
        let title_bar = matches!(window.window_decorations(), Decorations::Client { .. }).then(|| {
            TitleBar::new().child(div().flex_1().min_w_0().truncate().text_center().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(DIM)).child(self.title.clone()))
        });
        // Dialogs and their backdrop stay below the title bar, so the window
        // can still be moved and closed.
        let content = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(sidebar)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(c(BG_DEEP))
                            .child(toolbar)
                            .children(bulk)
                            .child(div().relative().flex_1().min_h_0().child(measure.absolute().size_full()).child(middle))
                            .children(chart),
                    )
                    .children(beside)
                    .children(over.map(|d| div().absolute().top_0().bottom_0().right_0().w(px(410.)).occlude().shadow(ui::shadow(0., 40., 0.5)).child(d))),
            )
            .child(status)
            .children(toasts)
            .children(dialog)
            .children(ask)
            .children(suggestions)
            .children(popup);

        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .bg(c(BG_DEEP))
            .text_color(c(TEXT))
            .font_family("Inter")
            .text_size(px(14.))
            .line_height(relative(1.4))
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1), ("cv11".into(), 1)])))
            .children(title_bar)
            .child(content)
    }
}
