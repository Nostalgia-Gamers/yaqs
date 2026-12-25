//! What fills the middle besides the table: the wall, Browse, Buddies, Alerts
//! and the welcome text. Ported from Wall.tsx, Browse.tsx, Buddies.tsx and
//! Alerts.tsx, styled after .wall, .browse and .page in src/ui.css.

use crate::app::{InputAndSub, Yaqs};
use crate::dialogs::number_input;
use crate::i18n::t;
use crate::model::*;
use crate::model::View;
use crate::overlay::{choice, group, Choice};
use crate::theme::*;
use crate::ui::{self, Dot, DISPLAY, MONO};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, v_virtual_list};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use yaqs_core::master::Server;

/// Live-query this many browse results; the rest show the master's snapshot.
const LIVE_LIMIT: usize = 150;

/// The text boxes of the pages, kept while switching between them.
pub struct PageInputs {
    buddy: Entity<InputState>,
    key: Entity<InputState>,
    name: Entity<InputState>,
    map: Entity<InputState>,
    local: Entity<InputState>,
    /// Player counts of the alert rules, by rule id.
    thresholds: HashMap<String, InputAndSub>,
    _subs: Vec<Subscription>,
}

impl PageInputs {
    pub fn new(window: &mut Window, cx: &mut Context<Yaqs>) -> Self {
        let mut input = || cx.new(|cx| InputState::new(window, cx));
        let (buddy, key, name, map, local) = (input(), input(), input(), input(), input());
        let enter = |ev: &InputEvent| matches!(ev, InputEvent::PressEnter { .. });
        let subs = vec![
            cx.subscribe_in(&buddy, window, move |this, _, ev: &InputEvent, window, cx| {
                if enter(ev) {
                    this.add_buddy(window, cx);
                }
            }),
            cx.subscribe(&key, move |this, _, ev: &InputEvent, cx| {
                if enter(ev) {
                    this.save_key(cx);
                }
            }),
            cx.subscribe(&name, move |this, i, ev: &InputEvent, cx| {
                this.browse.filter.name = Some(i.read(cx).value().to_string()).filter(|s| !s.is_empty());
                if enter(ev) {
                    this.run_browse(cx);
                }
            }),
            cx.subscribe(&map, move |this, i, ev: &InputEvent, cx| {
                this.browse.filter.map = Some(i.read(cx).value().to_string()).filter(|s| !s.is_empty());
                if enter(ev) {
                    this.run_browse(cx);
                }
            }),
            cx.subscribe(&local, |this, i, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    this.browse.local = i.read(cx).value().trim().to_lowercase();
                    this.browse_sort();
                    cx.notify();
                }
            }),
        ];
        let mut inputs = PageInputs { buddy, key, name, map, local, thresholds: HashMap::new(), _subs: subs };
        inputs.relabel(window, cx);
        inputs
    }

    /// Sets the placeholders in the current language.
    pub fn relabel(&mut self, window: &mut Window, cx: &mut Context<Yaqs>) {
        let t = t();
        for (input, text) in
            [(&self.buddy, t.bd_name_ph), (&self.key, t.br_key_ph), (&self.name, t.br_name_contains), (&self.map, t.br_map), (&self.local, t.br_filter_results)]
        {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum BrowseSort {
    Players,
    Name,
    Map,
    Ping,
}

pub struct BrowseState {
    filter: BrowseFilter,
    list: Option<Vec<Server>>,
    /// Indexes into `list`: what the filter box lets through, sorted.
    shown: Vec<usize>,
    error: Option<String>,
    busy: bool,
    local: String,
    sort: BrowseSort,
    /// Category new servers go to; None until the user picks or it defaults.
    target: Option<String>,
}

fn preset(appid: u32) -> (u32, Option<String>) {
    (appid, GAMES.iter().find(|g| g.0 == appid).and_then(|g| g.3).map(String::from))
}

impl Default for BrowseState {
    fn default() -> Self {
        let (appid, gamedir) = preset(10);
        BrowseState {
            filter: BrowseFilter { appid, gamedir, not_empty: true, limit: Some(500), ..Default::default() },
            list: None,
            shown: vec![],
            error: None,
            busy: false,
            local: String::new(),
            sort: BrowseSort::Players,
            target: None,
        }
    }
}

impl BrowseState {
    /// The results worth querying live: the first ones on screen.
    pub fn live_addrs(&self) -> impl Iterator<Item = &str> {
        self.shown.iter().take(LIVE_LIMIT).filter_map(|i| self.list.as_ref()?.get(*i)).map(|s| s.addr.as_str())
    }
}

enum WallLine {
    Head(SharedString, Hsla),
    Cards(Vec<Rc<Row>>),
}

impl Yaqs {
    pub fn render_main(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.state.view {
            View::Browse { .. } => self.render_browse(cx),
            View::Buddies => self.render_buddies(cx),
            View::Alerts => self.render_alerts(window, cx),
            _ if self.state.servers.is_empty() => self.render_welcome(cx),
            _ => self.render_wall(cx),
        }
    }

    fn render_welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        v_flex()
            .px(px(32.))
            .py(px(48.))
            .w_full()
            .max_w(px(640.))
            .child(ui::heading(28., t.welcome_title).mb(px(10.)))
            .child(ui::para(t.welcome_body, DIM).mb(px(20.)))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(ui::btn_primary("welcome-add", t.add_servers).on_click(cx.listener(|this, _, window, cx| this.open_add(window, cx))))
                    .child(ui::btn("welcome-browse", t.welcome_browse).on_click(cx.listener(|this, _, window, cx| this.open_browse(None, window, cx))))
                    .child(ui::btn_ghost("welcome-import", t.welcome_import).on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))),
            )
            .into_any_element()
    }

    // Wall

    /// Cards grouped by category, in sidebar order, uncategorized last. Only
    /// the lines on screen are built.
    fn render_wall(&mut self, cx: &mut Context<Self>) -> AnyElement {
        const HEAD: f32 = 34.;
        const CARD: f32 = 132.;
        const GAP: f32 = 10.;
        let width = (self.main_width.get() - 40.).max(240.);
        let per_line = (((width + GAP) / (240. + GAP)).floor() as usize).max(1);

        let known = |r: &Row| r.category.as_ref().is_some_and(|id| self.state.categories.iter().any(|c| &c.id == id));
        let groups = self
            .state
            .categories
            .iter()
            .map(|cat| (cat.name.clone(), hex(&cat.color), self.rows.iter().filter(|r| r.category.as_ref() == Some(&cat.id)).cloned().collect::<Vec<_>>()))
            .chain([(t().uncategorized.to_string(), c(FAINT), self.rows.iter().filter(|r| !known(r)).cloned().collect())]);
        let (mut lines, mut sizes) = (vec![], vec![]);
        for (name, color, rows) in groups.filter(|g| !g.2.is_empty()) {
            let above = if lines.is_empty() { 0. } else { 24. - GAP };
            lines.push(WallLine::Head(name.into(), color));
            sizes.push(size(px(width), px(HEAD + above)));
            for chunk in rows.chunks(per_line) {
                lines.push(WallLine::Cards(chunk.to_vec()));
                sizes.push(size(px(width), px(CARD + GAP)));
            }
        }
        if lines.is_empty() {
            return div().px(px(20.)).py(px(16.)).text_color(c(DIM)).child(t().wall_empty).into_any_element();
        }
        let card_w = (width - GAP * (per_line as f32 - 1.)) / per_line as f32;
        let list = v_virtual_list(cx.entity(), "wall", Rc::new(sizes), move |this, range, _, cx| {
            range
                .filter_map(|i| lines.get(i))
                .map(|line| match line {
                    WallLine::Head(name, color) => h_flex()
                        .size_full()
                        .items_end()
                        .pb(px(10.))
                        .gap(px(8.))
                        .child(div().w(px(5.)).h(px(20.)).rounded(px(2.)).bg(*color))
                        .child(ui::heading(20., name.clone()))
                        .into_any_element(),
                    WallLine::Cards(rows) => {
                        h_flex().items_start().gap(px(GAP)).children(rows.iter().map(|r| this.render_card(r, card_w, CARD, cx))).into_any_element()
                    }
                })
                .collect::<Vec<_>>()
        });
        div().size_full().px(px(20.)).pt(px(16.)).child(list).into_any_element()
    }

    fn render_card(&self, row: &Rc<Row>, width: f32, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let selected = self.selected.as_deref() == Some(row.addr.as_ref());
        let (a1, a2) = (row.addr.to_string(), row.addr.to_string());
        // The pulse-up/down/same keyframes: a 3 px ring fading out.
        let pulse = self.live.changes.get(row.addr.as_ref()).and_then(|(at, dir)| {
            let x = Instant::now().duration_since(*at).as_secs_f32() / crate::table::FLASH.as_secs_f32();
            let (color, alpha) = match dir {
                Dir::Up => (OK, 0.7),
                Dir::Down => (BAD, 0.7),
                Dir::Same => (BLUE, 0.6),
            };
            (x < 1.).then(|| c(color).opacity(alpha * (1. - x) * (1. - x)))
        });
        let mut card = v_flex()
            .id(SharedString::from(format!("card-{}", row.addr)))
            .w(px(width))
            .h(px(height))
            .px(px(14.))
            .py(px(12.))
            .gap(px(6.))
            .bg(c(BG))
            .border_1()
            .border_color(if selected { c(BLUE) } else { c(LINE) })
            .rounded(px(12.))
            .cursor_pointer()
            .when(row.status == Status::Offline, |d| d.opacity(0.7))
            .when_some(pulse, |d, color| {
                d.shadow(vec![BoxShadow { color, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }])
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_selected(a1.clone(), cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| this.server_menu(vec![a2.clone()], ev.position, window, cx)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(ui::dot(match row.status {
                        Status::Waiting => Dot::Wait,
                        Status::Online => Dot::On,
                        Status::Offline => Dot::Off,
                    }))
                    .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(row.name.clone())),
            );
        card = match row.status {
            Status::Online => card
                .child(
                    h_flex()
                        .items_baseline()
                        .text_size(px(15.))
                        .text_color(c(DIM))
                        .child(
                            div()
                                .font_family(DISPLAY)
                                .text_size(px(38.))
                                .line_height(px(38.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(c(ACCENT))
                                .child(row.humans.to_string()),
                        )
                        .child(format!("/{}", row.max)),
                )
                .child(ui::meter(row, 6., c(BG_SUNK)))
                .child(
                    h_flex()
                        .justify_between()
                        .gap(px(8.))
                        .text_size(px(13.5))
                        .text_color(c(DIM))
                        .child(div().min_w_0().truncate().child(row.map.clone()))
                        .children(row.ping.map(|p| div().flex_none().text_color(ping_color(p)).child(format!("{p} ms")))),
                ),
            Status::Offline => card.child(div().py(px(10.)).text_size(px(22.)).text_color(c(BAD)).child(t.wall_offline)),
            Status::Waiting => card.child(div().py(px(10.)).text_size(px(22.)).text_color(c(FAINT)).child(t.wall_waiting)),
        };
        card.into_any_element()
    }

    // Browse

    /// Opens Browse, running a saved search if one was picked.
    pub fn open_browse(&mut self, search: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let saved = search.as_ref().and_then(|id| self.state.saved_searches.iter().find(|s| &s.id == id)).map(|s| s.filter.clone());
        self.set_view(View::Browse { search }, cx);
        if let Some(f) = saved.filter(|_| !self.state.settings.steam_key.is_empty()) {
            for (input, v) in [(&self.inputs.name, &f.name), (&self.inputs.map, &f.map)] {
                input.update(cx, |s, cx| s.set_value(v.clone().unwrap_or_default(), window, cx));
            }
            self.browse.filter = f;
            self.run_browse(cx);
        }
    }

    fn save_key(&mut self, cx: &mut Context<Self>) {
        let key = self.inputs.key.read(cx).value().trim().to_string();
        if !key.is_empty() {
            self.state.settings.steam_key = key;
            self.changed(cx);
        }
    }

    fn run_browse(&mut self, cx: &mut Context<Self>) {
        if self.browse.busy {
            return;
        }
        self.browse.busy = true;
        self.browse.error = None;
        let search = self.backend.browse(self.state.settings.steam_key.clone(), self.browse.filter.to_master());
        cx.spawn(async move |this, cx| {
            let res = search.await;
            let _ = this.update(cx, |this, cx| {
                let t = t();
                this.browse.busy = false;
                match res {
                    Ok(list) => this.browse.list = Some(list),
                    Err(e) => {
                        this.browse.list = None;
                        this.browse.error = Some(if e.contains("rejected") {
                            t.br_err_key.into()
                        } else if e.contains("unreachable") {
                            t.br_err_net.into()
                        } else {
                            e
                        });
                    }
                }
                this.browse_sort();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Filters and sorts the results with the live numbers, and watches the
    /// ones that come first.
    pub fn browse_sort(&mut self) {
        let Some(list) = &self.browse.list else {
            self.browse.shown.clear();
            return self.sync_watch();
        };
        let q = &self.browse.local;
        let live = &self.live.results;
        let mut shown: Vec<usize> = (0..list.len())
            .filter(|i| {
                let s = &list[*i];
                q.is_empty() || s.name.to_lowercase().contains(q) || s.map.to_lowercase().contains(q) || s.addr.contains(q)
            })
            .collect();
        match self.browse.sort {
            BrowseSort::Players => shown.sort_by_cached_key(|i| {
                let s = &list[*i];
                std::cmp::Reverse(live.get(&s.addr).and_then(|r| r.info.as_ref()).map_or(s.players, |i| i.players as u32))
            }),
            BrowseSort::Name => shown.sort_by_cached_key(|i| list[*i].name.to_lowercase()),
            BrowseSort::Map => shown.sort_by_cached_key(|i| list[*i].map.to_lowercase()),
            BrowseSort::Ping => shown.sort_by_cached_key(|i| live.get(&list[*i].addr).map_or(9999, |r| r.ping)),
        }
        self.browse.shown = shown;
        self.sync_watch();
    }

    /// Where Browse adds servers: the picked category, or the one for other
    /// communities, or the first.
    fn browse_target(&self) -> String {
        if let Some(id) = &self.browse.target {
            return id.clone();
        }
        let others = self.state.categories.iter().find(|c| {
            let n = c.name.to_lowercase();
            n.contains("other") || n.contains("otras")
        });
        others.or(self.state.categories.first()).map(|c| c.id.clone()).unwrap_or_default()
    }

    fn browse_add(&mut self, addrs: Vec<String>, cx: &mut Context<Self>) -> usize {
        let target = Some(self.browse_target()).filter(|c| !c.is_empty());
        let n = self.state.add_servers(addrs.into_iter().map(|a| (a, None)).collect(), target, &[]);
        self.changed(cx);
        n
    }

    fn render_browse(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        if self.state.settings.steam_key.is_empty() {
            return v_flex()
                .p(px(24.))
                .gap(px(10.))
                .w_full()
                .max_w(px(560.))
                .child(ui::heading(22., t.br_key_title))
                .child(div().flex_none().child(t.br_key_body))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(ui::field().flex_1().font_family(MONO).text_size(px(12.3)).child(ui::input(&self.inputs.key)))
                        .child(ui::btn_primary("save-key", t.br_save_key).on_click(cx.listener(|this, _, _, cx| this.save_key(cx)))),
                )
                .child(div().text_color(c(FAINT)).child(t.br_no_key_hint))
                .into_any_element();
        }
        let f = self.browse.filter.clone();
        let saved = match &self.state.view {
            View::Browse { search: Some(id) } => self.state.saved_searches.iter().find(|s| &s.id == id).cloned(),
            _ => None,
        };
        let games = GAMES.iter().map(|g| choice(g.0, g.1)).collect();
        let game = self.select_box("br-game", &f.appid.to_string(), games, cx, |this, v, _, cx| {
            let (appid, gamedir) = preset(v.parse().unwrap_or(10));
            this.browse.filter.appid = appid;
            this.browse.filter.gamedir = gamedir;
            cx.notify();
        });
        let toggle = |id: &'static str, on: bool, text: &'static str, set: fn(&mut BrowseFilter, bool)| {
            ui::check(id, on, text).text_size(px(13.5)).on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.browse.filter, !on);
                cx.notify();
            }))
        };
        let busy = self.browse.busy;
        let filters = h_flex()
            .flex_none()
            .flex_wrap()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(c(LINE))
            .bg(c(BG_SUNK))
            .child(game.w(px(190.)).aria_label(t.br_game))
            .child(ui::field().w(px(180.)).child(ui::input(&self.inputs.name)))
            .child(ui::field().w(px(110.)).child(ui::input(&self.inputs.map)))
            .child(toggle("br-players", f.not_empty, t.br_has_players, |f, v| f.not_empty = v))
            .child(toggle("br-full", f.not_full, t.br_not_full, |f, v| f.not_full = v))
            .child(toggle("br-lock", f.no_password, t.br_no_password, |f, v| f.no_password = v))
            .child(
                ui::disabled(ui::btn_primary("br-search", if busy { t.br_searching } else { t.br_search }), busy)
                    .when(!busy, |b| b.on_click(cx.listener(|this, _, _, cx| this.run_browse(cx)))),
            )
            .map(|d| match saved {
                Some(s) => d.child(ui::btn_ghost("br-forget", (t.br_forget)(&s.name)).on_click(cx.listener(move |this, _, _, cx| {
                    this.state.saved_searches.retain(|x| x.id != s.id);
                    this.set_view(View::Browse { search: None }, cx);
                }))),
                None if self.browse.list.is_some() => d.child(ui::btn_ghost("br-save", t.br_save_search).on_click(cx.listener(|this, _, window, cx| {
                    let f = &this.browse.filter;
                    let short = GAMES.iter().find(|g| g.0 == f.appid).map_or("", |g| g.2);
                    let name = f.name.clone().unwrap_or(short.into());
                    this.prompt(t.br_name_search, name, window, cx, |this, name, _, cx| {
                        let id = uid();
                        this.state.saved_searches.push(SavedSearch { id: id.clone(), name, filter: this.browse.filter.clone() });
                        this.set_view(View::Browse { search: Some(id) }, cx);
                    });
                }))),
                None => d,
            });

        let page = v_flex().size_full().child(filters).children(self.browse.error.clone().map(|e| div().px(px(12.)).py(px(14.)).text_color(c(BAD)).child(e)));
        let Some(list) = &self.browse.list else {
            return page.when(!busy, |d| d.child(ui::para(t.br_hint, DIM).px(px(12.)).py(px(24.)))).into_any_element();
        };

        let (shown, total) = (self.browse.shown.len(), list.len());
        let target = self.browse_target();
        let categories = self.category_choices();
        let target = self.select_box("br-target", &target, categories, cx, |this, v, _, cx| {
            this.browse.target = Some(v);
            cx.notify();
        });
        let bar = h_flex()
            .flex_none()
            .flex_wrap()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .border_b_1()
            .border_color(c(LINE))
            .child(div().text_color(c(DIM)).child((t.br_count)(shown, total, (total > LIVE_LIMIT).then_some(LIVE_LIMIT))))
            .child(ui::field().w(px(180.)).child(ui::input(&self.inputs.local)))
            .child(div().flex_1())
            .child(h_flex().gap(px(6.)).text_size(px(13.5)).text_color(c(DIM)).child(t.br_add_to).child(target.w(px(180.)).text_color(c(TEXT))))
            .child(ui::disabled(ui::btn("br-add-all", (t.br_add_all)(shown)), shown == 0).when(shown > 0, |b| {
                b.on_click(cx.listener(|this, _, _, cx| {
                    let list = this.browse.list.as_deref().unwrap_or_default();
                    let addrs = this.browse.shown.iter().map(|i| list[*i].addr.clone()).collect();
                    let n = this.browse_add(addrs, cx);
                    this.toast((t.br_added)(n), "", cx);
                }))
            }));

        let sort = self.browse.sort;
        let th = |id: &'static str, text: &'static str, key: Option<BrowseSort>| {
            div().id(id).px(px(8.)).truncate().child(text).when_some(key, |d, key| {
                d.cursor_pointer().when(sort == key, |d| d.text_color(c(TEXT))).hover(|s| s.text_color(c(TEXT))).on_click(cx.listener(move |this, _, _, cx| {
                    this.browse.sort = key;
                    this.browse_sort();
                    cx.notify();
                }))
            })
        };
        let head = h_flex()
            .flex_none()
            .h(px(30.))
            .bg(c(PANEL))
            .border_b_1()
            .border_color(c(LINE))
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c(DIM))
            .child(th("bh-name", t.br_server, Some(BrowseSort::Name)).flex_1().min_w_0())
            .child(th("bh-map", t.col_map, Some(BrowseSort::Map)).w(px(150.)))
            .child(th("bh-players", t.col_players, Some(BrowseSort::Players)).w(px(90.)).text_right())
            .child(th("bh-ping", t.col_ping, Some(BrowseSort::Ping)).w(px(60.)).text_right())
            .child(th("bh-region", t.br_region, None).w(px(120.)))
            .child(div().w(px(110.)));
        let rows = uniform_list("browse-rows", shown, cx.processor(|this, range: std::ops::Range<usize>, _, cx| range.filter_map(|i| this.render_browse_row(i, cx)).collect::<Vec<_>>())).flex_1();
        page.child(bar).child(head).child(rows).into_any_element()
    }

    fn render_browse_row(&self, i: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = t();
        let s = self.browse.list.as_ref()?.get(*self.browse.shown.get(i)?)?;
        let r = self.live.results.get(&s.addr);
        let info = r.and_then(|r| r.info.as_ref());
        let sel = self.selected.as_ref() == Some(&s.addr);
        let faint = if sel { c(WHITE).opacity(0.85) } else { c(FAINT) };
        let dim = if sel { c(WHITE).opacity(0.85) } else { c(DIM) };
        let humans = info.map_or(s.players.saturating_sub(s.bots), |i| i.players.saturating_sub(i.bots) as u32);
        let cell = || div().px(px(8.)).truncate();
        let (a1, a2, a3) = (s.addr.clone(), s.addr.clone(), s.addr.clone());
        let row = h_flex()
            .id(("browse", i))
            .w_full()
            .h(px(28.))
            .border_b_1()
            .border_color(c(LINE_DARK))
            .cursor_pointer()
            .when(sel, |d| d.bg(c(SELECT)).text_color(c(WHITE)))
            .when(!sel, |d| d.hover(|s| s.bg(c(BG))))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_selected(a1.clone(), cx)))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, ev: &MouseDownEvent, window, cx| this.server_menu(vec![a2.clone()], ev.position, window, cx)))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .px(px(8.))
                    .gap(px(8.))
                    .child(ui::dot(match r {
                        None => Dot::Wait,
                        Some(r) if r.online => Dot::On,
                        Some(_) => Dot::Off,
                    }))
                    .child(div().min_w_0().truncate().child(info.map_or(s.name.clone(), |i| i.name.clone())))
                    .child(div().flex_none().font_family(MONO).text_size(px(12.3)).text_color(faint).child(s.addr.clone())),
            )
            .child(cell().w(px(150.)).child(info.map_or(s.map.clone(), |i| i.map.clone())))
            .child(h_flex().w(px(90.)).px(px(8.)).justify_end().child(humans.to_string()).child(div().text_color(dim).child(format!("/{}", s.max_players))))
            .child(cell().w(px(60.)).text_right().children(r.filter(|r| r.online).map(|r| div().text_color(ping_color(r.ping)).child(r.ping.to_string()))))
            .child(cell().w(px(120.)).text_color(dim).child(region_name(s.region)))
            .child(h_flex().w(px(110.)).px(px(8.)).justify_end().map(|d| {
                if self.state.server(&s.addr).is_some() {
                    d.child(div().text_color(faint).child(t.br_in_list))
                } else {
                    d.child(ui::small(ui::btn(("browse-add", i), t.br_add)).text_color(c(TEXT)).on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.browse_add(vec![a3.clone()], cx);
                    })))
                }
            }));
        Some(row.into_any_element())
    }

    // Buddies

    fn add_buddy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.inputs.buddy.clone();
        let name = input.read(cx).value().trim().to_string();
        input.update(cx, |s, cx| s.set_value("", window, cx));
        if !name.is_empty() && !self.state.buddies.iter().any(|b| b.to_lowercase() == name.to_lowercase()) {
            self.state.buddies.push(name);
            self.changed(cx);
        }
    }

    fn render_buddies(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let names = v_flex().mt(px(12.)).gap(px(2.)).max_w(px(420.)).children(self.state.buddies.iter().enumerate().map(|(i, b)| {
            let name = b.clone();
            h_flex().justify_between().px(px(8.)).py(px(2.)).bg(c(BG)).rounded(px(8.)).child(b.clone()).child(
                ui::small(ui::btn_ghost(("buddy-x", i), t.remove)).on_click(cx.listener(move |this, _, _, cx| {
                    this.state.buddies.retain(|x| *x != name);
                    this.changed(cx);
                })),
            )
        }));
        let who = v_flex()
            .max_w(px(820.))
            .child(ui::heading(22., t.bd_title).mb(px(6.)))
            .child(ui::para(t.bd_intro, DIM).mb(px(12.)))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(ui::field().w(px(260.)).child(ui::input(&self.inputs.buddy).aria_label(t.bd_name_aria)))
                    .child(ui::btn_primary("buddy-add", t.bd_add).on_click(cx.listener(|this, _, window, cx| this.add_buddy(window, cx)))),
            )
            .when(!self.state.buddies.is_empty(), |d| d.child(names));

        let needles = buddy_needles(&self.state.buddies);
        let mut online = vec![];
        for s in &self.state.servers {
            let Some(r) = self.live.results.get(&s.addr).filter(|r| r.online) else { continue };
            for p in r.players.iter().filter(|p| is_buddy(&p.name, &needles)) {
                online.push((p.clone(), row_name(s, Some(r)), r.info.as_ref().map(|i| i.map.clone()).unwrap_or_default(), s.addr.clone()));
            }
        }
        let cols = |cells: [AnyElement; 5]| {
            let [player, server, map, score, time] = cells;
            h_flex()
                .w_full()
                .child(div().w(px(190.)).px(px(8.)).truncate().child(player))
                .child(div().flex_1().min_w_0().px(px(8.)).truncate().child(server))
                .child(div().w(px(140.)).px(px(8.)).truncate().text_color(c(DIM)).child(map))
                .child(div().w(px(70.)).px(px(8.)).text_right().child(score))
                .child(div().w(px(90.)).px(px(8.)).text_right().text_color(c(DIM)).child(time))
        };
        let text = |s: &'static str| div().child(s).into_any_element();
        let now = v_flex().max_w(px(820.)).child(ui::heading(17., t.bd_playing_now).mb(px(10.))).map(|d| {
            if online.is_empty() {
                return d.child(div().text_color(c(DIM)).child(if self.state.buddies.is_empty() { t.bd_none } else { t.bd_none_online }));
            }
            d.child(
                cols([text(t.bd_player), text(t.col_server), text(t.col_map), text(t.dt_score), text(t.dt_time)])
                    .pb(px(6.))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(DIM)),
            )
            .children(online.into_iter().enumerate().map(|(i, (p, server, map, addr))| {
                let sel = self.selected.as_ref() == Some(&addr);
                cols([
                    div().text_color(c(ACCENT)).font_weight(FontWeight::SEMIBOLD).child(p.name).into_any_element(),
                    server.into_any_element(),
                    map.into_any_element(),
                    p.score.to_string().into_any_element(),
                    duration(p.duration).into_any_element(),
                ])
                .id(("buddy", i))
                .py(px(4.))
                .border_b_1()
                .border_color(c(LINE_DARK))
                .cursor_pointer()
                .when(sel, |d| d.bg(c(SELECT)).text_color(c(WHITE)))
                .when(!sel, |d| d.hover(|s| s.bg(c(BG))))
                .on_click(cx.listener(move |this, _, _, cx| this.select(Some(addr.clone()), cx)))
            }))
        });
        page().child(who).child(now).into_any_element()
    }

    // Alerts

    fn threshold_input(&mut self, rule: &AlertRule, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some((i, _)) = self.inputs.thresholds.get(&rule.id) {
            return i.clone();
        }
        let input = number_input(Some(rule.threshold.unwrap_or(10)), 3, window, cx);
        let id = rule.id.clone();
        let sub = cx.subscribe(&input, move |this, i, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                let n = i.read(cx).value().parse().unwrap_or(0);
                if let Some(a) = this.state.alerts.iter_mut().find(|a| a.id == id) {
                    a.threshold = Some(n);
                    this.changed(cx);
                }
            }
        });
        self.inputs.thresholds.insert(rule.id.clone(), (input.clone(), sub));
        input
    }

    fn set_rule(&mut self, id: &str, cx: &mut Context<Self>, f: impl FnOnce(&mut AlertRule)) {
        if let Some(a) = self.state.alerts.iter_mut().find(|a| a.id == id) {
            f(a);
            self.changed(cx);
        }
    }

    fn render_alerts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let (notify, sound) = (self.state.settings.notify, self.state.settings.sound);
        let options = v_flex()
            .max_w(px(820.))
            .child(ui::heading(22., t.al_title).mb(px(6.)))
            .child(ui::para(t.al_intro, DIM).mb(px(12.)))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(20.))
                    .child(ui::check("al-notify", notify, t.al_notify).on_click(cx.listener(move |this, _, _, cx| {
                        this.state.settings.notify = !notify;
                        this.changed(cx);
                    })))
                    .child(ui::check("al-sound", sound, t.al_sound).on_click(cx.listener(move |this, _, _, cx| {
                        this.state.settings.sound = !sound;
                        this.changed(cx);
                    })))
                    .child(ui::btn("al-test", t.al_test).on_click(|_, _, _| crate::alerts::notify(t.al_test_title.into(), t.al_test_body.into()))),
            )
            .child(ui::para(t.al_test_hint, FAINT).mt(px(12.)));

        let kinds = [(AlertKind::Offline, t.al_kind_offline), (AlertKind::Online, t.al_kind_online), (AlertKind::Players, t.al_kind_players), (AlertKind::Map, t.al_kind_map)];
        let scopes = || -> Vec<Choice> {
            let mut v = vec![choice("all", t.al_any_server), group(t.al_group_category)];
            v.extend(self.state.categories.iter().map(|c| choice(format!("cat:{}", c.id), c.name.clone())));
            v.push(group(t.al_group_server));
            v.extend(self.state.servers.iter().map(|s| choice(format!("srv:{}", s.addr), row_name(s, self.live.results.get(&s.addr).map(|r| r.as_ref())))));
            v
        };
        let mut scopes: Vec<Vec<Choice>> = self.state.alerts.iter().map(|_| scopes()).collect();
        let mut rules = v_flex().gap(px(6.)).mb(px(10.));
        for a in self.state.alerts.clone().into_iter().rev() {
            let (i1, i2, i3, i4) = (a.id.clone(), a.id.clone(), a.id.clone(), a.id.clone());
            let id = |what: &str| SharedString::from(format!("al-{what}-{}", a.id));
            let scope = self.select_box(id("scope"), &a.scope, scopes.pop().unwrap_or_default(), cx, move |this, v, _, cx| this.set_rule(&i1, cx, |a| a.scope = v));
            let names = kinds.iter().map(|(k, text)| choice(format!("{k:?}"), *text)).collect();
            let kind = self.select_box(id("kind"), &format!("{:?}", a.kind), names, cx, move |this, v, _, cx| {
                if let Some((k, _)) = kinds.iter().find(|(k, _)| format!("{k:?}") == v) {
                    this.set_rule(&i2, cx, |a| a.kind = *k);
                }
            });
            let threshold = (a.kind == AlertKind::Players).then(|| self.threshold_input(&a, window, cx));
            let row = h_flex()
                .flex_wrap()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .bg(c(BG))
                .rounded(px(8.))
                .when(!a.enabled, |d| d.opacity(0.55))
                .child(
                    div().id(id("on")).cursor_pointer().tooltip(ui::tip(t.al_enabled)).child(ui::checkbox(a.enabled)).on_click(cx.listener(move |this, _, _, cx| {
                        this.set_rule(&i3, cx, |a| a.enabled = !a.enabled);
                    })),
                )
                .child(div().text_color(c(DIM)).child(t.al_when))
                .child(scope.w(px(240.)).aria_label(t.al_which))
                .child(kind.w(px(170.)).aria_label(t.al_event))
                .children(threshold.map(|i| ui::field().w(px(70.)).child(ui::input(&i).aria_label(t.al_player_count))))
                .child(div().flex_1())
                .child(ui::small(ui::btn_ghost(id("delete"), t.delete)).on_click(cx.listener(move |this, _, _, cx| {
                    this.state.alerts.retain(|a| a.id != i4);
                    this.inputs.thresholds.remove(&i4);
                    this.changed(cx);
                })));
            rules = rules.child(row);
        }
        let rules = v_flex()
            .max_w(px(820.))
            .child(ui::heading(17., t.al_rules).mb(px(10.)))
            .child(rules.flex_col_reverse())
            .child(h_flex().child(ui::btn("al-add", t.al_add_rule).on_click(cx.listener(|this, _, _, cx| {
                this.state.alerts.push(AlertRule { id: uid(), kind: AlertKind::Offline, scope: "all".into(), threshold: Some(10), enabled: true });
                this.changed(cx);
            }))));

        let now = yaqs_core::poller::now_ms();
        let recent = v_flex().max_w(px(820.)).child(ui::heading(17., t.al_recent).mb(px(10.))).map(|d| {
            if self.log.is_empty() {
                return d.child(div().text_color(c(DIM)).child(t.al_nothing));
            }
            d.child(v_flex().gap(px(2.)).mb(px(8.)).children(self.log.iter().map(|x| {
                let addr = x.addr.clone();
                h_flex()
                    .id(("log", x.id as usize))
                    .w_full()
                    .items_baseline()
                    .gap(px(10.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(BG)))
                    .child(div().w(px(80.)).flex_none().text_size(px(12.5)).text_color(c(FAINT)).child(ago(x.ts, now)))
                    .child(div().font_weight(FontWeight::BOLD).child(x.title.clone()))
                    .child(div().min_w_0().truncate().text_color(c(DIM)).child(x.body.clone()))
                    .on_click(cx.listener(move |this, _, _, cx| this.select(addr.clone(), cx)))
            })))
            .child(h_flex().child(ui::btn_ghost("al-clear", t.al_clear).on_click(cx.listener(|this, _, _, cx| {
                this.log.clear();
                cx.notify();
            }))))
        });
        page().child(options).child(rules).child(recent).into_any_element()
    }
}

/// `.page`: a scrolling column of sections.
fn page() -> Stateful<Div> {
    v_flex().id("page").size_full().overflow_y_scroll().px(px(24.)).py(px(20.)).gap(px(28.))
}
