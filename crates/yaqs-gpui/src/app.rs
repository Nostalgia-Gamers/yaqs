//! The main window: sidebar, toolbar, server table, players chart, detail
//! panel and status bar. Ported from src/App.tsx and src/components/Sidebar.tsx.

use crate::backend::{Backend, Batch};
use crate::chart::ChartState;
use crate::detail::DetailState;
use crate::model::*;
use crate::model::View;
use crate::table::{DraggedServers, ServerTable};
use crate::theme::*;
use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{h_flex, v_flex, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::PathBuf;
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
    search: Entity<InputState>,
    add: Entity<InputState>,
    query: String,
    pub selected: Option<String>,
    pub detail: Option<DetailState>,
    pub chart: ChartState,
    notice: Option<(String, Instant)>,
    watch_key: String,
    /// Frames rendered and batches applied, shown in the status bar so the
    /// cost of live updates is visible while comparing with the Tauri app.
    frames: u64,
    batches: u64,
    _tasks: Vec<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Yaqs {
    pub fn new(
        backend: Arc<Backend>,
        rx: mpsc::UnboundedReceiver<Batch>,
        state: State,
        state_path: PathBuf,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let sort = (state.settings.sort.key, state.settings.sort.dir);
        let me = cx.entity().downgrade();
        let table = cx.new(|cx| TableState::new(ServerTable::new(me, sort), window, cx).row_selectable(false).col_movable(false));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search servers, maps, players…"));
        let add = cx.new(|cx| InputState::new(window, cx).placeholder("Add ip:port or hostname, Enter"));

        let subs = vec![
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
        // Once a second: "updated 3s ago", row flashes, the chart.
        let tick = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this
                .update(cx, |this, cx| {
                    this.refresh_chart(false);
                    if !this.live.changes.is_empty() {
                        this.refresh(cx);
                    }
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
            search,
            add,
            query: String::new(),
            selected: None,
            detail: None,
            chart: ChartState::default(),
            notice: notice.map(|n| (n, Instant::now())),
            watch_key: String::new(),
            frames: 0,
            batches: 0,
            _tasks: vec![updates, tick],
            _subs: subs,
        };
        app.sync_watch();
        app.refresh_chart(true);
        app.refresh(cx);
        app
    }

    pub fn save(&self) {
        self.state.save(&self.state_path);
    }

    fn apply(&mut self, batch: Batch, cx: &mut Context<Self>) {
        self.batches += 1;
        self.live.apply(batch);
        self.refresh(cx);
    }

    /// Rebuilds the rows and hands them to the table.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let rows = build_rows(&self.state, &self.live, &self.query);
        let selected: Option<SharedString> = self.selected.clone().map(Into::into);
        let sort = (self.state.settings.sort.key, self.state.settings.sort.dir);
        self.table.update(cx, |t, cx| {
            let d = t.delegate_mut();
            d.rows = rows;
            d.selected = selected;
            d.sort = sort;
            cx.notify();
        });
        cx.notify();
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
        let mut items: Vec<WatchItem> = self
            .state
            .servers
            .iter()
            .map(|s| WatchItem { addr: s.addr.clone(), interval: iv, players })
            .collect();
        if let Some(a) = &self.selected {
            items.push(WatchItem { addr: a.clone(), interval: 1., players: Some(0.) });
        }
        let key = format!(
            "{iv}|{players:?}|{:?}|{}",
            self.selected,
            items.iter().map(|i| i.addr.as_str()).collect::<Vec<_>>().join(",")
        );
        if key == self.watch_key {
            return;
        }
        self.watch_key = key;
        let watched: std::collections::HashSet<String> = items.iter().map(|i| i.addr.clone()).collect();
        let _rejected = self.backend.poller.set_watch(items);
        // Forget results for servers nobody watches any more.
        self.live.results.retain(|a, _| watched.contains(a));
    }

    pub fn set_sort(&mut self, key: SortKey, dir: i8, cx: &mut Context<Self>) {
        self.state.settings.sort = Sort { key, dir };
        self.save();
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
        self.notice = Some((format!("Moved {} server{}", addrs.len(), if addrs.len() == 1 { "" } else { "s" }), Instant::now()));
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
        self.save();
        self.refresh_chart(true);
        self.refresh(cx);
    }

    /// Resolves what was typed (ip:port, hostname, or an IP to scan) and adds
    /// what answered to the category on screen, or the first one.
    fn add_servers(&mut self, text: String, cx: &mut Context<Self>) {
        let fut = self.backend.discover(text.clone());
        self.notice = Some((format!("Looking up {text}…"), Instant::now()));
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
                this.notice = Some((msg, Instant::now()));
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
            format!("No server matches \"{}\".", self.query)
        } else if st.hide_empty || st.hide_offline || st.hide_full {
            "Every server here is hidden by the filters.".into()
        } else if self.state.servers.is_empty() {
            "No servers yet. Add one above, or start with --import <export.json>.".into()
        } else {
            "No servers in this view yet. Drag servers here from another view.".into()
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

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let (total, total_players) = self.stats(|_| true);
        let (favs, _) = self.stats(|s| s.favorite);
        let (uncat, _) = self.stats(|s| s.category.is_none());
        let view = self.state.view.clone();

        let item = |id: SharedString, label: SharedString, v: View, bar: Option<Hsla>, players: u32, n: Option<usize>| {
            let active = view == v;
            div()
                .id(id)
                .h(px(30.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(8.))
                .border_1()
                .border_color(c(BG_SUNK).opacity(0.))
                .cursor_pointer()
                .when(active, |d| d.bg(c(SELECT)).text_color(c(0xffffff)))
                .when(!active, |d| d.hover(|s| s.bg(c(BG))))
                .when_some(bar, |d, color| d.child(div().w(px(4.)).h(px(16.)).rounded(px(2.)).bg(color)))
                .child(div().flex_1().truncate().child(label))
                .when(players > 0, |d| d.child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(c(ACCENT)).child(players.to_string())))
                .when_some(n, |d, n| d.child(div().text_sm().text_color(c(FAINT)).child(n.to_string())))
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(v.clone(), cx)))
        };
        let drop_style = |s: StyleRefinement, _: &DraggedServers, _: &mut Window, _: &mut App| s.border_color(c(ACCENT)).bg(c(BG));
        let head = |label: &'static str| div().px_2().pt_3().pb_1().text_sm().text_color(c(FAINT)).child(label);

        let mut cats = v_flex();
        for cat in self.state.categories.clone() {
            let (n, players) = self.stats(|s| s.category.as_deref() == Some(cat.id.as_str()));
            let id = cat.id.clone();
            cats = cats.child(
                item(format!("cat-{}", cat.id).into(), cat.name.clone().into(), View::Category { id: cat.id.clone() }, Some(hex(&cat.color)), players, Some(n))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, Some(id.clone()), cx))),
            );
        }
        if uncat > 0 {
            cats = cats.child(
                item("uncat".into(), "Uncategorized".into(), View::Uncategorized, Some(c(FAINT)), 0, Some(uncat))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, None, cx))),
            );
        }

        let tags = h_flex().flex_wrap().gap_1p5().px_2().children(self.state.tags.clone().into_iter().map(|t| {
            let active = view == View::Tag { name: t.name.clone() };
            let name = t.name.clone();
            let name2 = t.name.clone();
            div()
                .id(SharedString::from(format!("tag-{}", t.name)))
                .px_2()
                .rounded_full()
                .border_2()
                .border_color(if active { c(TEXT) } else { c(BG_SUNK) })
                .bg(hex(&t.color))
                .text_color(c(BG_DEEP))
                .text_sm()
                .cursor_pointer()
                .child(t.name.clone())
                .drag_over::<DraggedServers>(|s, _, _, _| s.border_color(c(ACCENT)))
                .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.add_tag(&d.0, &name2, cx)))
                .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Tag { name: name.clone() }, cx)))
        }));

        v_flex()
            .id("sidebar")
            .w(px(236.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .px_2()
            .py_3()
            .bg(c(BG_SUNK))
            .border_r_1()
            .border_color(c(LINE))
            .child(
                h_flex()
                    .gap_2p5()
                    .px_2()
                    .pb_3()
                    .child(
                        div()
                            .size(px(34.))
                            .rounded(px(9.))
                            .bg(linear_gradient(90., linear_color_stop(c(BLUE_DEEP), 0.), linear_color_stop(c(BLUE), 1.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(c(0xffffff))
                            .text_xl()
                            .font_weight(FontWeight::EXTRA_BOLD)
                            .child("Y"),
                    )
                    .child(
                        v_flex()
                            .child(div().text_xl().font_weight(FontWeight::EXTRA_BOLD).text_color(c(0xffffff)).child("YAQS"))
                            .child(div().text_sm().text_color(c(DIM)).child(format!("{total_players} players on {total} servers"))),
                    ),
            )
            .child(item("all".into(), "All servers".into(), View::All, None, 0, Some(total)))
            .child(
                item("favs".into(), "★ Favorites".into(), View::Favorites, None, 0, Some(favs))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.set_favorite(&d.0, cx))),
            )
            .child(head("Categories"))
            .child(cats)
            .when(!self.state.tags.is_empty(), |d| d.child(head("Tags")).child(tags))
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let st = &self.state.settings;
        let toggle = |id: &'static str, label: &'static str, on: bool, set: fn(&mut Settings, bool)| {
            Checkbox::new(id).label(label).checked(on).on_click(cx.listener(move |this, checked: &bool, _, cx| {
                set(&mut this.state.settings, *checked);
                this.save();
                this.refresh(cx);
            }))
        };
        h_flex()
            .flex_none()
            .gap_3()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(c(LINE))
            .child(div().text_xl().font_weight(FontWeight::BOLD).text_color(c(0xffffff)).child(self.state.view_title()))
            .child(div().w(px(260.)).child(Input::new(&self.search).small().cleanable(true)))
            .child(toggle("hide-empty", "Hide empty", st.hide_empty, |s, v| s.hide_empty = v))
            .child(toggle("hide-full", "Hide full", st.hide_full, |s, v| s.hide_full = v))
            .child(toggle("hide-offline", "Hide offline", st.hide_offline, |s, v| s.hide_offline = v))
            .child(div().flex_1())
            .child(div().w(px(250.)).child(Input::new(&self.add).small()))
    }

    fn render_status(&mut self) -> impl IntoElement {
        let now = yaqs_core::poller::now_ms();
        let notice = self.notice.as_ref().filter(|(_, at)| at.elapsed() < Duration::from_secs(6)).map(|(m, _)| m.clone());
        h_flex()
            .flex_none()
            .h(px(26.))
            .px_3()
            .gap_5()
            .text_sm()
            .text_color(c(DIM))
            .bg(c(BG_SUNK))
            .border_t_1()
            .border_color(c(LINE))
            .child(
                h_flex()
                    .gap_1p5()
                    .child(div().size(px(7.)).rounded_full().bg(if self.state.servers.is_empty() { c(FAINT) } else { c(OK) }))
                    .child(format!("Watching {} servers", self.state.servers.len())),
            )
            .child(format!("Updated {}", ago(self.live.last_update, now)))
            .child(format!("Refresh every {}s", self.state.settings.interval))
            .when_some(notice, |d, n| d.child(div().text_color(c(ACCENT)).child(n)))
            .child(div().flex_1())
            .child(div().text_color(c(FAINT)).child(format!("GPUI spike · {} frames · {} batches", self.frames, self.batches)))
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

        let sidebar = self.render_sidebar(cx);
        let toolbar = self.render_toolbar(cx);
        let chart = self.render_chart(cx);
        let detail = self.render_detail(cx);
        let status = self.render_status();

        v_flex()
            .size_full()
            .bg(c(BG_DEEP))
            .text_color(c(TEXT))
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
                            .child(toolbar)
                            .child(div().flex_1().min_h_0().child(DataTable::new(&self.table).small().scrollbar_visible(true, true)))
                            .child(chart),
                    )
                    .children(detail),
            )
            .child(status)
    }
}
