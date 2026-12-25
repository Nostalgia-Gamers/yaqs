//! The main window: sidebar, toolbar, server table, players chart, detail
//! panel and status bar. Ported from src/App.tsx and src/components/Sidebar.tsx,
//! styled after the .app, .sidebar and .status rules in src/ui.css.

use crate::backend::{Backend, Batch};
use crate::chart::ChartState;
use crate::detail::DetailState;
use crate::model::View;
use crate::parts::{Kind, Panel, TableHost};
use crate::model::*;
use crate::table::{DraggedServers, ServerTable};
use crate::theme::*;
use crate::ui::{self, DISPLAY};
use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::table::TableState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use yaqs_core::poller::WatchItem;

/// Seconds between player-list checks for buddies: a join can wait that long.
const BUDDY_PLAYERS_EVERY: f64 = 10.;

pub struct Yaqs {
    pub backend: Arc<Backend>,
    pub state: State,
    state_path: PathBuf,
    pub live: Live,
    table: Entity<TableState<ServerTable>>,
    table_view: Entity<TableHost>,
    sidebar_view: Entity<Panel>,
    chart_view: Entity<Panel>,
    detail_view: Entity<Panel>,
    /// The table's width last frame; columns are laid out from it.
    table_width: Rc<Cell<f32>>,
    search: Entity<InputState>,
    add: Entity<InputState>,
    new_category: Entity<InputState>,
    rule_filter: Entity<InputState>,
    add_open: bool,
    query: String,
    pub selected: Option<String>,
    checked: HashSet<String>,
    pub detail: Option<DetailState>,
    pub chart: ChartState,
    notice: Option<(String, Instant)>,
    watch_key: String,
    rejected: usize,
    /// Renders since the last stats line (YAQS_STATS=1 prints one every 10 s).
    pub frames: u64,
    flash_ticking: bool,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Yaqs {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: Arc<Backend>,
        rx: mpsc::UnboundedReceiver<Batch>,
        state: State,
        state_path: PathBuf,
        notice: Option<String>,
        select: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let me = cx.entity().downgrade();
        let mut delegate = ServerTable::new(me.clone());
        delegate.set_columns(&state.settings.columns);
        delegate.sort = (state.settings.sort.key, state.settings.sort.dir);
        delegate.has_tags = state.servers.iter().any(|s| !s.tags.is_empty());
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx).row_selectable(false).col_selectable(false).col_movable(false).col_resizable(false).sortable(false)
        });
        let root = cx.entity();
        let row_height = if state.settings.density == "comfortable" { 36. } else { 28. };
        let table_view = cx.new(|_| TableHost { table: table.clone(), row_height });
        let sidebar_view = cx.new(|cx| Panel::new(&root, Kind::Sidebar, cx));
        let chart_view = cx.new(|cx| Panel::new(&root, Kind::Chart, cx));
        let detail_view = cx.new(|cx| Panel::new(&root, Kind::Detail, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search servers, maps, players"));
        let add = cx.new(|cx| InputState::new(window, cx).placeholder("ip:port, a hostname, or an IP to scan"));
        let new_category = cx.new(|cx| InputState::new(window, cx).placeholder("New category"));
        let rule_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter cvars"));

        let subs = vec![
            cx.subscribe(&rule_filter, |_, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.query = input.read(cx).value().to_string();
                    this.sync_watch();
                    this.refresh(cx);
                }
            }),
            cx.subscribe_in(&add, window, |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let text = input.read(cx).value().trim().to_string();
                    if !text.is_empty() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.add_servers(text, cx);
                    }
                }
            }),
            cx.subscribe_in(&new_category, window, |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    let name = input.read(cx).value().trim().to_string();
                    if !name.is_empty() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        let id = uid();
                        let color = SWATCHES[this.state.categories.len() % SWATCHES.len()].to_string();
                        this.state.categories.push(Category { id: id.clone(), name, color });
                        this.set_view(View::Category { id }, cx);
                    }
                }
            }),
        ];

        // Live results: the poller flushes every 200 ms.
        let updates = cx.spawn(async move |this, cx| {
            let mut rx = rx;
            while let Some(mut batch) = rx.next().await {
                while let Ok(more) = rx.try_recv() {
                    batch.extend(more);
                }
                if this.update(cx, |this, cx| this.apply(batch, cx)).is_err() {
                    break;
                }
            }
        });
        // Every 5 s like useNow(): "updated 3s ago" and the chart.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            if this
                .update(cx, |this, cx| {
                    this.refresh_chart(false);
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        });

        let mut app = Yaqs {
            backend,
            state,
            state_path,
            live: Live::default(),
            table,
            table_view,
            sidebar_view,
            chart_view,
            detail_view,
            table_width: Rc::new(Cell::new(0.)),
            search,
            add,
            new_category,
            rule_filter,
            add_open: false,
            query: String::new(),
            selected: None,
            checked: HashSet::new(),
            detail: None,
            chart: ChartState::default(),
            notice: notice.map(|n| (n, Instant::now())),
            watch_key: String::new(),
            rejected: 0,
            frames: 0,
            flash_ticking: false,
            _tasks: vec![updates, tick],
            _subs: subs,
        };
        if std::env::var_os("YAQS_STATS").is_some() {
            let stats = cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(Duration::from_secs(10)).await;
                let Ok(()) = this.update(cx, |this, _| {
                    let panels = crate::parts::PANEL_RENDERS.swap(0, std::sync::atomic::Ordering::Relaxed);
                    eprintln!("root {:.1} renders/s, panels {:.1} renders/s", this.frames as f32 / 10., panels as f32 / 10.);
                    this.frames = 0;
                }) else { break };
            });
            app._tasks.push(stats);
        }
        app.sync_watch();
        app.refresh_chart(true);
        app.refresh(cx);
        if select.is_some() {
            app.select(select, cx);
        }
        app
    }

    pub fn rule_filter(&self) -> &Entity<InputState> {
        &self.rule_filter
    }

    pub fn rule_filter_text(&self, cx: &App) -> String {
        self.rule_filter.read(cx).value().to_string()
    }

    pub fn save(&self) {
        self.state.save(&self.state_path);
    }

    fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) {
        self.live.apply(batch);
        self.refresh(cx);
        self.flash_ticker(cx);
    }

    /// While a row flash fades, wakes only the table about 15 times a second.
    fn flash_ticker(&mut self, cx: &mut Context<Self>) {
        let fading = |this: &Self| this.live.changes.values().any(|(at, _)| at.elapsed() < crate::table::FLASH);
        if self.flash_ticking || !fading(self) {
            return;
        }
        self.flash_ticking = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(66)).await;
            let more = this.update(cx, |this, cx| {
                this.table_view.update(cx, |_, cx| cx.notify());
                let more = fading(this);
                this.flash_ticking = more;
                more
            });
            if !matches!(more, Ok(true)) {
                break;
            }
        })
        .detach();
    }

    /// Rebuilds the rows and hands them to the table.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let rows = build_rows(&self.state, &self.live, &self.query);
        let selected: Option<SharedString> = self.selected.clone().map(Into::into);
        let checked: HashSet<SharedString> = self.checked.iter().map(|a| a.clone().into()).collect();
        let sort = (self.state.settings.sort.key, self.state.settings.sort.dir);
        let has_tags = self.state.servers.iter().any(|s| !s.tags.is_empty());
        self.table.update(cx, |t, cx| {
            let d = t.delegate_mut();
            d.rows = rows;
            d.selected = selected;
            d.checked = checked;
            d.sort = sort;
            if d.has_tags != has_tags {
                d.has_tags = has_tags;
                t.refresh(cx);
            }
            cx.notify();
        });
        self.table_view.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn set_table_width(&mut self, w: f32, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            if (t.delegate().width - w).abs() >= 1. {
                t.delegate_mut().width = w;
                t.refresh(cx);
                cx.notify();
            }
        });
        self.table_view.update(cx, |_, cx| cx.notify());
    }

    /// Tells the poller what to watch: every saved server at the chosen
    /// interval, the selected one every second with its players. Player lists
    /// for the rest only while searching (it matches player names) or when
    /// there are buddies to spot. Same rules as src/lib/live.ts.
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
        let key = format!("{iv}|{players:?}|{:?}|{}", self.selected, items.iter().map(|i| i.addr.as_str()).collect::<Vec<_>>().join(","));
        if key == self.watch_key {
            return;
        }
        self.watch_key = key;
        let watched: HashSet<String> = items.iter().map(|i| i.addr.clone()).collect();
        self.rejected = self.backend.poller.set_watch(items).len();
        // Forget results for servers nobody watches any more.
        self.live.results.retain(|a, _| watched.contains(a));
    }

    pub fn set_sort(&mut self, key: SortKey, dir: i8, cx: &mut Context<Self>) {
        self.state.settings.sort = Sort { key, dir };
        self.save();
        self.refresh(cx);
    }

    /// A click selects the row, or closes the detail when it was selected.
    pub fn click_row(&mut self, addr: String, cx: &mut Context<Self>) {
        let next = if self.selected.as_deref() == Some(addr.as_str()) { None } else { Some(addr) };
        self.select(next, cx);
    }

    pub fn toggle_checked(&mut self, addr: &str, cx: &mut Context<Self>) {
        if !self.checked.remove(addr) {
            self.checked.insert(addr.to_string());
        }
        self.refresh(cx);
    }

    pub fn check_all(&mut self, on: bool, cx: &mut Context<Self>) {
        self.checked.clear();
        if on {
            self.checked.extend(build_rows(&self.state, &self.live, &self.query).into_iter().map(|r| r.addr.to_string()));
        }
        self.refresh(cx);
    }

    pub fn toggle_favorite(&mut self, addrs: &[String], cx: &mut Context<Self>) {
        let on = !addrs.iter().all(|a| self.state.servers.iter().any(|s| &s.addr == a && s.favorite));
        for s in self.state.servers.iter_mut().filter(|s| addrs.contains(&s.addr)) {
            s.favorite = on;
        }
        self.save();
        self.refresh(cx);
    }

    fn set_favorite(&mut self, addrs: &[String], cx: &mut Context<Self>) {
        for s in self.state.servers.iter_mut().filter(|s| addrs.contains(&s.addr)) {
            s.favorite = true;
        }
        self.save();
        self.refresh(cx);
    }

    fn move_to_category(&mut self, addrs: &[String], cat: Option<String>, cx: &mut Context<Self>) {
        for s in self.state.servers.iter_mut().filter(|s| addrs.contains(&s.addr)) {
            s.category = cat.clone();
        }
        self.toast(format!("Moved {} server{}", addrs.len(), if addrs.len() == 1 { "" } else { "s" }));
        self.save();
        self.refresh_chart(true);
        self.refresh(cx);
    }

    fn add_tag(&mut self, addrs: &[String], tag: &str, cx: &mut Context<Self>) {
        for s in self.state.servers.iter_mut().filter(|s| addrs.contains(&s.addr)) {
            if !s.tags.iter().any(|t| t == tag) {
                s.tags.push(tag.to_string());
            }
        }
        self.save();
        self.refresh(cx);
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.state.view = view;
        self.checked.clear();
        self.save();
        self.refresh_chart(true);
        self.refresh(cx);
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }

    fn not_in_spike(&mut self, what: &str, cx: &mut Context<Self>) {
        self.toast(format!("{what} isn't part of the GPUI spike yet."));
        cx.notify();
    }

    /// Resolves what was typed (ip:port, hostname, or an IP to scan) and adds
    /// what answered to the category on screen, or the first one.
    fn add_servers(&mut self, text: String, cx: &mut Context<Self>) {
        let fut = self.backend.discover(text.clone());
        self.toast(format!("Looking up {text}…"));
        cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |this, cx| {
                let msg = match res {
                    Err(e) => e,
                    Ok(d) if d.servers.is_empty() => d.error.unwrap_or_else(|| format!("No servers answered at {text}")),
                    Ok(d) => {
                        let category = match &this.state.view {
                            View::Category { id } => Some(id.clone()),
                            _ => this.state.categories.first().map(|c| c.id.clone()),
                        };
                        let mut added = 0;
                        for r in d.servers {
                            if this.state.servers.iter().any(|s| s.addr == r.addr) {
                                continue;
                            }
                            this.state.servers.push(SavedServer {
                                addr: r.addr.clone(),
                                host: d.host.clone(),
                                category: category.clone(),
                                added_at: yaqs_core::poller::now_ms() as f64,
                                ..Default::default()
                            });
                            added += 1;
                        }
                        this.save();
                        this.sync_watch();
                        this.refresh(cx);
                        format!("Added {added} server{}", if added == 1 { "" } else { "s" })
                    }
                };
                this.toast(msg);
                cx.notify();
            });
        })
        .detach();
    }

    /// Every saved server of the current view, whatever search or filters hide.
    pub fn view_addrs(&self) -> Vec<String> {
        self.state.servers.iter().filter(|s| in_view(s, &self.state.view)).map(|s| s.addr.clone()).collect()
    }

    pub fn empty_text(&self) -> String {
        let st = &self.state.settings;
        if !self.query.is_empty() {
            format!("No servers match \"{}\".", self.query)
        } else if st.hide_empty || st.hide_offline || st.hide_full {
            "Every server here is hidden by the filters above.".into()
        } else {
            "No servers in this view yet. Drag servers here from another view, or add some.".into()
        }
    }

    fn stats(&self, filter: impl Fn(&SavedServer) -> bool) -> (usize, u32) {
        let mut n = 0;
        let mut players = 0;
        for s in self.state.servers.iter().filter(|s| filter(s)) {
            n += 1;
            players += self.live.humans(&s.addr).unwrap_or(0);
        }
        (n, players)
    }

    pub fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (total, total_players) = self.stats(|_| true);
        let (favs, _) = self.stats(|s| s.favorite);
        let (uncat, _) = self.stats(|s| s.category.is_none());
        let view = self.state.view.clone();

        // .sidebar .item
        let item = |id: SharedString, label: AnyElement, active: bool| {
            h_flex()
                .id(id)
                .relative()
                .w_full()
                .h(px(30.))
                .px(px(8.))
                .gap(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(c(BG_SUNK).opacity(0.))
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(c(SELECT))
                        .text_color(c(WHITE))
                        .child(div().absolute().left(px(-1.)).top(px(-1.)).bottom(px(-1.)).w(px(3.)).rounded_l(px(8.)).bg(c(BLUE)))
                })
                .when(!active, |d| d.hover(|s| s.bg(c(BG))))
                .child(label)
        };
        let label = |s: SharedString| div().flex_1().min_w_0().truncate().child(s).into_any_element();
        let n = |v: usize, active: bool| div().text_size(px(12.5)).text_color(if active { c(WHITE).opacity(0.8) } else { c(FAINT) }).child(v.to_string());
        let players_badge = |p: u32, active: bool| {
            div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(if active { c(WHITE) } else { c(ACCENT) }).child(p.to_string())
        };
        let bar = |color: Hsla| div().w(px(4.)).h(px(16.)).flex_none().rounded(px(2.)).bg(color);
        let drop_style = |s: StyleRefinement, _: &DraggedServers, _: &mut Window, _: &mut App| s.border_color(c(ACCENT)).bg(c(BG));
        // .sidebar .head
        let head = |text: &'static str| {
            h_flex()
                .justify_between()
                .px(px(8.))
                .pt(px(6.))
                .pb(px(4.))
                .text_size(px(12.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c(FAINT))
                .child(text)
        };
        let group = || v_flex().mt(px(10.));

        let mut cats = group().child(head("Categories").child(
            h_flex()
                .id("edit-cats")
                .h(px(22.))
                .px(px(8.))
                .rounded_full()
                .border_1()
                .border_color(c(LINE).opacity(0.))
                .text_size(px(12.5))
                .text_color(c(TEXT))
                .cursor_pointer()
                .hover(|s| s.bg(c(BG)).border_color(c(LINE)))
                .child("Edit")
                .on_click(cx.listener(|this, _, _, cx| this.not_in_spike("Editing categories", cx))),
        ));
        for cat in self.state.categories.clone() {
            let (count, players) = self.stats(|s| s.category.as_deref() == Some(cat.id.as_str()));
            let v = View::Category { id: cat.id.clone() };
            let active = view == v;
            let id = cat.id.clone();
            cats = cats.child(
                item(format!("cat-{}", cat.id).into(), bar(hex(&cat.color)).into_any_element(), active)
                    .child(label(cat.name.clone().into()))
                    .when(players > 0, |d| d.child(players_badge(players, active)))
                    .child(n(count, active))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, Some(id.clone()), cx)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(v.clone(), cx))),
            );
        }
        if uncat > 0 {
            let active = view == View::Uncategorized;
            cats = cats.child(
                item("uncat".into(), bar(c(FAINT)).into_any_element(), active)
                    .child(div().flex_1().text_color(c(DIM)).child("Uncategorized"))
                    .child(n(uncat, active))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, None, cx)))
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Uncategorized, cx))),
            );
        }
        cats = cats.child(div().pt(px(4.)).pl(px(2.)).child(ui::input(&self.new_category).h(px(28.))));

        let tags = h_flex().flex_wrap().gap(px(6.)).px(px(8.)).py(px(4.)).children(self.state.tags.clone().into_iter().map(|t| {
            let active = view == View::Tag { name: t.name.clone() };
            let name = t.name.clone();
            let name2 = t.name.clone();
            div()
                .id(SharedString::from(format!("tag-{}", t.name)))
                .rounded_full()
                .border_1()
                .border_color(c(BG_SUNK).opacity(0.))
                .when(active, |d| d.border_2().border_color(c(TEXT)))
                .cursor_pointer()
                .child(ui::chip(t.name.clone(), hex(&t.color)))
                .drag_over::<DraggedServers>(|s, _, _, _| s.border_color(c(ACCENT)))
                .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.add_tag(&d.0, &name2, cx)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Tag { name: name.clone() }, cx)))
        }));

        let simple = |id: &'static str, text: &'static str, what: &'static str| {
            item(id.into(), label(text.into()), false).on_click(cx.listener(move |this, _, _, cx| this.not_in_spike(what, cx)))
        };

        v_flex()
            .id("sidebar")
            .w(px(236.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .pt(px(12.))
            .px(px(8.))
            .pb(px(24.))
            .bg(c(BG_SUNK))
            .border_r_1()
            .border_color(c(LINE))
            .child(
                // .brand
                h_flex()
                    .gap(px(10.))
                    .pt(px(4.))
                    .px(px(8.))
                    .pb(px(14.))
                    .child(
                        div()
                            .size(px(34.))
                            .flex_none()
                            .rounded(px(9.))
                            .bg(ui::grad())
                            .shadow(vec![BoxShadow {
                                color: c(BLUE).opacity(0.8),
                                offset: point(px(0.), px(8.)),
                                blur_radius: px(24.),
                                spread_radius: px(-10.),
                inset: false,
                            }])
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(DISPLAY)
                            .text_size(px(22.))
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .text_color(c(WHITE))
                            .child("Y"),
                    )
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .font_family(DISPLAY)
                                    .text_size(px(21.))
                                    .line_height(relative(1.1))
                                    .font_weight(FontWeight::EXTRA_BOLD)
                                    .text_color(c(WHITE))
                                    .child("YAQS"),
                            )
                            .child(div().text_size(px(12.5)).text_color(c(DIM)).child(format!(
                                "{total_players} playing on {total} {}",
                                if total == 1 { "server" } else { "servers" }
                            ))),
                    ),
            )
            .child(
                group()
                    .child(
                        item("all".into(), label("All servers".into()), view == View::All)
                            .child(n(total, view == View::All))
                            .on_click(cx.listener(|this, _, _, cx| this.set_view(View::All, cx))),
                    )
                    .child(
                        item("favs".into(), label("★ Favorites".into()), view == View::Favorites)
                            .child(n(favs, view == View::Favorites))
                            .drag_over::<DraggedServers>(drop_style)
                            .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.set_favorite(&d.0, cx)))
                            .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Favorites, cx))),
                    ),
            )
            .child(cats)
            .when(!self.state.tags.is_empty(), |d| d.child(group().child(head("Tags")).child(tags)))
            .child(group().child(head("Find servers")).child(simple("browse", "Browse master list", "Browsing the master list")))
            .child(
                group()
                    .child(head("Watch"))
                    .child(simple("buddies", "Buddies", "Buddies"))
                    .child(simple("alerts", "Alerts", "Alerts")),
            )
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let st = &self.state.settings;
        let toggle = |id: &'static str, text: &'static str, on: bool, set: fn(&mut Settings, bool)| {
            h_flex()
                .id(id)
                .gap(px(5.))
                .cursor_pointer()
                .child(ui::checkbox(on))
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| {
                    set(&mut this.state.settings, !on);
                    this.save();
                    this.refresh(cx);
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
            .child(
                div()
                    .mr(px(6.))
                    .font_family(DISPLAY)
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(relative(1.15))
                    .text_color(c(WHITE))
                    .child(self.state.view_title()),
            )
            .child(ui::field().w(px(260.)).child(ui::input(&self.search).cleanable(true)))
            .child(
                h_flex()
                    .gap(px(12.))
                    .text_size(px(13.5))
                    .text_color(c(DIM))
                    .child(toggle("hide-empty", "Hide empty", st.hide_empty, |s, v| s.hide_empty = v))
                    .child(toggle("hide-full", "Hide full", st.hide_full, |s, v| s.hide_full = v))
                    .child(toggle("hide-offline", "Hide offline", st.hide_offline, |s, v| s.hide_offline = v)),
            )
            .child(div().flex_1())
            .child(ui::btn("wall", "Wall").on_click(cx.listener(|this, _, _, cx| this.not_in_spike("Wall mode", cx))))
            .child(ui::btn_primary("add", "Add servers").on_click(cx.listener(|this, _, window, cx| {
                this.add_open = !this.add_open;
                if this.add_open {
                    this.add.update(cx, |s, cx| s.focus(window, cx));
                }
                cx.notify();
            })))
            .child(ui::btn_icon_bordered("options", IconName::Settings).on_click(cx.listener(|this, _, _, cx| this.not_in_spike("Settings", cx))))
    }

    fn render_add_bar(&mut self) -> impl IntoElement {
        h_flex()
            .flex_none()
            .gap(px(10.))
            .px(px(12.))
            .py(px(8.))
            .bg(c(BG))
            .border_b_1()
            .border_color(c(LINE))
            .text_size(px(13.5))
            .child(div().text_color(c(DIM)).child("Add servers"))
            .child(ui::field().w(px(360.)).child(ui::input(&self.add)))
            .child(div().text_color(c(FAINT)).child("Enter to add to this category"))
    }

    fn render_status(&mut self) -> impl IntoElement {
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
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(ui::dot(if n > 0 { ui::Dot::On } else { ui::Dot::Wait }))
                    .child(format!("Watching {n} {}", if n == 1 { "server" } else { "servers" })),
            )
            .child(format!("Updated {}", ago(self.live.last_update, now)))
            .child(format!("Refresh {} s, selected 1 s", self.state.settings.interval))
            .when(self.rejected > 0, |d| {
                d.child(div().text_color(c(WARN)).child(format!(
                    "{} invalid {}",
                    self.rejected,
                    if self.rejected == 1 { "address" } else { "addresses" }
                )))
            })
            .child(div().flex_1())
            .child(div().text_color(c(FAINT)).child("Ping measured from this PC"))
    }

    /// .toasts: messages in the bottom right, gone after 6 s.
    fn render_toast(&mut self) -> Option<impl IntoElement> {
        let (msg, _) = self.notice.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(6))?;
        Some(
            div().absolute().right(px(16.)).bottom(px(40.)).w(px(340.)).child(
                div()
                    .px(px(12.))
                    .py(px(10.))
                    .bg(c(BG))
                    .border_1()
                    .border_l_3()
                    .border_color(c(LINE))
                    .rounded(px(10.))
                    .shadow(vec![BoxShadow {
                        color: c(0x000000).opacity(0.45),
                        offset: point(px(0.), px(10.)),
                        blur_radius: px(30.),
                        spread_radius: px(0.),
                inset: false,
                    }])
                    .child(msg.clone()),
            ),
        )
    }
}

impl Render for Yaqs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        // The window title shows live totals, like a tab on a second screen.
        let (mut players, mut down) = (0, 0);
        for a in self.view_addrs() {
            match self.live.results.get(&a) {
                Some(r) if r.online => players += r.info.as_ref().map_or(0, |i| i.players.saturating_sub(i.bots) as u32),
                Some(_) => down += 1,
                None => {}
            }
        }
        let warn = if down > 0 { format!("⚠{down} ") } else { String::new() };
        window.set_window_title(&format!("{warn}({players}) {} · YAQS", self.state.view_title()));

        // Lay the columns out again when the table's width changed.
        let w = self.table_width.get();
        if w > 0. {
            self.set_table_width(w, cx);
        }
        let toolbar = self.render_toolbar(cx);
        let add_bar = self.add_open.then(|| self.render_add_bar());
        let status = self.render_status();
        let toast = self.render_toast();
        let width_cell = self.table_width.clone();
        let me = cx.entity().downgrade();
        let chart_h = if self.state.settings.chart_open { crate::chart::OPEN_HEIGHT } else { crate::chart::CLOSED_HEIGHT };
        let cached = |w: Option<f32>, h: Option<f32>| {
            let s = StyleRefinement::default();
            let s = match w {
                Some(w) => s.w(px(w)).flex_none(),
                None => s.w_full(),
            };
            match h {
                Some(h) => s.h(px(h)).flex_none(),
                None => s.h_full(),
            }
        };
        let sidebar = AnyView::from(self.sidebar_view.clone()).cached(cached(Some(236.), None));
        let chart = AnyView::from(self.chart_view.clone()).cached(cached(None, Some(chart_h)));
        let detail = self.detail.is_some().then(|| AnyView::from(self.detail_view.clone()).cached(cached(Some(410.), None)));
        let table = AnyView::from(self.table_view.clone()).cached(StyleRefinement::default().size_full());

        v_flex()
            .relative()
            .size_full()
            .bg(c(BG_DEEP))
            .text_color(c(TEXT))
            .font_family("Inter")
            .text_size(px(14.))
            .line_height(relative(1.4))
            .font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1), ("cv11".into(), 1)])))
            .child(
                h_flex()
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
                            .children(add_bar)
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .child(
                                        canvas(
                                            move |b, _, cx| {
                                                let w = f32::from(b.size.width) - 12.;
                                                if (width_cell.get() - w).abs() >= 1. {
                                                    width_cell.set(w);
                                                    let me = me.clone();
                                                    cx.defer(move |cx| {
                                                        let _ = me.update(cx, |_, cx| cx.notify());
                                                    });
                                                }
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .size_full(),
                                    )
                                    .child(table),
                            )
                            .child(chart),
                    )
                    .children(detail),
            )
            .child(status)
            .children(toast)
    }
}
