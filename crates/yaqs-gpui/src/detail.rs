//! The selected server's panel: actions, ping and player graphs, facts from
//! its rules, and the player, rule and organize tabs. Ported from
//! src/components/Detail.tsx, styled after .detail in src/ui.css.

use crate::app::Yaqs;
use crate::chart::sparkline;
use crate::dialogs::number_input;
use crate::i18n::t;
use crate::model::{ago, buddy_needles, duration, facts, is_buddy, row_name, short_game, SavedServer};
use crate::overlay::TagBox;
use crate::theme::*;
use crate::ui::{self, Dot, DISPLAY, MONO};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::Duration;
use yaqs_core::a2s::Rule;

const RULES_EVERY: Duration = Duration::from_secs(10); // time left and next map change

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Players,
    Rules,
    Organize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum PlayerSort {
    Score,
    Time,
    Name,
}

pub struct DetailState {
    pub addr: String,
    pub tab: Tab,
    sort: PlayerSort,
    rules: Option<Result<Vec<Rule>, String>>,
    busy: bool,
    copied: bool,
    filter: Option<(Entity<InputState>, Subscription)>,
    organize: Option<Organize>,
    _task: Task<()>,
}

impl DetailState {
    /// Drops the text boxes; they come back, relabeled, when next shown.
    pub fn forget_inputs(&mut self) {
        self.filter = None;
        self.organize = None;
    }
}

/// The Organize tab's text boxes and the values they were filled from.
struct Organize {
    from: (Option<String>, Option<u32>, Option<String>),
    alias: Entity<InputState>,
    reserved: Entity<InputState>,
    notes: Entity<TextareaState>,
    _subs: Vec<Subscription>,
}

fn organized(s: &SavedServer) -> (Option<String>, Option<u32>, Option<String>) {
    (s.alias.clone(), s.reserved, s.notes.clone())
}

impl Yaqs {
    pub fn select(&mut self, addr: Option<String>, cx: &mut Context<Self>) {
        if addr == self.selected {
            return;
        }
        self.save_organize(cx);
        // Organize is only for saved servers.
        let saved = addr.as_ref().is_some_and(|a| self.state.server(a).is_some());
        let tab = self.detail.as_ref().map(|d| d.tab).filter(|t| saved || *t != Tab::Organize).unwrap_or(Tab::Players);
        self.tag_inputs.remove(&TagBox::Detail);
        self.selected = addr.clone();
        self.detail = addr.map(|addr| {
            let task = self.rules_task(addr.clone(), cx);
            DetailState { addr, tab, sort: PlayerSort::Score, rules: None, busy: true, copied: false, filter: None, organize: None, _task: task }
        });
        self.sync_watch();
        self.touch(cx);
    }

    fn rule_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<InputState>> {
        let d = self.detail.as_mut()?;
        if d.filter.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(t().dt_filter_cvars));
            let sub = cx.subscribe(&input, |_, _, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    cx.notify();
                }
            });
            d.filter = Some((input, sub));
        }
        d.filter.as_ref().map(|(i, _)| i.clone())
    }

    /// Saves what's in the Organize boxes: when one loses the focus, and before
    /// the panel moves to another server.
    pub fn save_organize(&mut self, cx: &mut Context<Self>) {
        let Some((addr, o)) = self.detail.as_mut().and_then(|d| Some((d.addr.clone(), d.organize.as_mut()?))) else { return };
        let text = |s: SharedString| Some(s.to_string()).filter(|s| !s.trim().is_empty());
        let now = (
            text(o.alias.read(cx).value()).map(|a| a.trim().to_string()),
            o.reserved.read(cx).value().parse().ok().filter(|n| *n > 0).map(|n: u32| n.min(64)),
            text(o.notes.read(cx).value()),
        );
        if now == o.from {
            return;
        }
        o.from = now.clone();
        self.state.update_server(&addr, |s| (s.alias, s.reserved, s.notes) = now);
        self.changed(cx);
    }

    /// The Organize boxes for the selected server, filled again when its values
    /// change elsewhere (a bulk edit, an import).
    fn organize(&mut self, saved: &SavedServer, window: &mut Window, cx: &mut Context<Self>) -> Option<(Entity<InputState>, Entity<InputState>, Entity<TextareaState>)> {
        let d = self.detail.as_mut()?;
        if d.organize.as_ref().is_none_or(|o| o.from != organized(saved)) {
            let alias = cx.new(|cx| InputState::new(window, cx).placeholder(t().dt_alias_ph).default_value(saved.alias.clone().unwrap_or_default()));
            let reserved = number_input(saved.reserved, 2, window, cx);
            reserved.update(cx, |s, cx| s.set_placeholder("0", window, cx));
            let notes = cx.new(|cx| TextareaState::new(window, cx).default_value(saved.notes.clone().unwrap_or_default()).rows(3));
            fn on(this: &mut Yaqs, ev: &InputEvent, cx: &mut Context<Yaqs>) {
                if let InputEvent::Blur = ev {
                    this.save_organize(cx);
                }
            }
            let subs = vec![
                cx.subscribe(&alias, |this, _, ev, cx| on(this, ev, cx)),
                cx.subscribe(&reserved, |this, _, ev, cx| on(this, ev, cx)),
                cx.subscribe(&notes, |this, _, ev, cx| on(this, ev, cx)),
            ];
            d.organize = Some(Organize { from: organized(saved), alias, reserved, notes, _subs: subs });
        }
        d.organize.as_ref().map(|o| (o.alias.clone(), o.reserved.clone(), o.notes.clone()))
    }

    /// Loads the rules now, then keeps them fresh while selected.
    fn rules_task(&mut self, a: String, cx: &mut Context<Self>) -> Task<()> {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| {
            let mut have = false;
            loop {
                let res = backend.rules(&a).await;
                let alive = this.update(cx, |this, cx| {
                    let Some(d) = this.detail.as_mut().filter(|d| d.addr == a) else { return false };
                    d.busy = false;
                    match res {
                        Ok(r) => {
                            have = true;
                            d.rules = Some(Ok(r));
                        }
                        // Keep the last good rules on a lost packet.
                        Err(e) if !have => d.rules = Some(Err(e)),
                        Err(_) => {}
                    }
                    cx.notify();
                    true
                });
                if !matches!(alive, Ok(true)) {
                    break;
                }
                cx.background_executor().timer(RULES_EVERY).await;
            }
        })
    }

    pub fn render_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let t = t();
        let addr = self.detail.as_ref()?.addr.clone();
        let saved = self.state.server(&addr).cloned();
        if saved.is_none() {
            // Removed while its Organize tab was open.
            if let Some(d) = self.detail.as_mut().filter(|d| d.tab == Tab::Organize) {
                d.tab = Tab::Players;
            }
        }
        let d = self.detail.as_ref()?;
        let r = self.live.results.get(&addr).cloned();
        let info = r.as_ref().and_then(|r| r.info.clone());
        let name = match &saved {
            Some(s) => row_name(s, r.as_deref()),
            None => info.as_ref().map(|i| i.name.clone()).unwrap_or(addr.clone()),
        };
        let rules: Vec<Rule> = match &d.rules {
            Some(Ok(r)) => r.clone(),
            _ => vec![],
        };
        let f = facts(&rules);
        let samples: Vec<_> = self.live.samples.get(&addr).map(|h| h.iter().copied().collect()).unwrap_or_default();
        let pings: Vec<Option<f32>> = samples.iter().map(|s| s.ping.map(|p| p as f32)).collect();
        let ok: Vec<f32> = pings.iter().flatten().copied().collect();
        let avg = (!ok.is_empty()).then(|| ok.iter().sum::<f32>() / ok.len() as f32);
        let now = yaqs_core::poller::now_ms();
        let copied = d.copied;
        let (tab, sort, busy) = (d.tab, d.sort, d.busy);
        let rules_err = match &d.rules {
            Some(Err(e)) => Some(if e.contains("timeout") {
                t.dt_rules_timeout.to_string()
            } else {
                e.clone()
            }),
            _ => None,
        };

        let section = || v_flex().flex_none().px(px(16.)).py(px(12.)).border_b_1().border_color(c(LINE_DARK));
        // .detail dl: 96 px labels, 13.5 px text.
        let fact = |label: &'static str, value: AnyElement| {
            h_flex()
                .items_start()
                .gap(px(12.))
                .child(div().w(px(96.)).flex_none().text_color(c(FAINT)).child(label))
                .child(div().flex_1().min_w_0().child(value))
        };
        let txt = |s: String| div().child(s).into_any_element();
        let strong = |s: String| div().font_weight(FontWeight::SEMIBOLD).text_color(c(WHITE)).child(s);
        let dim = |s: String| div().text_color(c(DIM)).child(s);

        // Header
        let favorite = saved.as_ref().is_some_and(|s| s.favorite);
        let (a1, a2, a3, a4) = (addr.clone(), addr.clone(), addr.clone(), addr.clone());
        let header = v_flex()
            .flex_none()
            .px(px(16.))
            .py(px(14.))
            .border_b_1()
            .border_color(c(LINE_DARK))
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(ui::dot(match &r {
                        None => Dot::Wait,
                        Some(r) if r.online => Dot::On,
                        Some(_) => Dot::Off,
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(DISPLAY)
                            .text_size(px(20.))
                            .font_weight(FontWeight::BOLD)
                            .line_height(relative(1.15))
                            .text_color(c(WHITE))
                            .child(name.clone()),
                    )
                    .child(ui::btn_icon("close-detail", IconName::X).tooltip(ui::tip(t.dt_close_details)).on_click(cx.listener(|this, _, _, cx| this.select(None, cx)))),
            )
            .when_some(saved.as_ref().and_then(|s| s.alias.clone()).and(info.as_ref().map(|i| i.name.clone())), |d, n| {
                d.child(div().mt(px(2.)).text_size(px(12.5)).text_color(c(DIM)).child(n))
            })
            .child(
                div()
                    .mt(px(4.))
                    .font_family(MONO)
                    .text_size(px(12.3))
                    .text_color(c(DIM))
                    .child(match saved.as_ref().and_then(|s| s.host.clone()) {
                        Some(h) => format!("{addr} ({h})"),
                        None => addr.clone(),
                    }),
            )
            .child(
                h_flex()
                    .mt(px(12.))
                    .gap(px(6.))
                    .child(ui::btn_primary("connect", t.dt_connect).on_click(cx.listener(move |_, _, _, cx| {
                        cx.open_url(&format!("steam://connect/{a1}"));
                    })))
                    .child(ui::btn("copy", if copied { t.dt_copied } else { t.dt_copy_connect }).on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(format!("connect {a2}")));
                        if let Some(d) = this.detail.as_mut() {
                            d.copied = true;
                        }
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_millis(1500)).await;
                            let _ = this.update(cx, |this, cx| {
                                if let Some(d) = this.detail.as_mut() {
                                    d.copied = false;
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                        cx.notify();
                    })))
                    .when(saved.is_some(), |d| {
                        d.child(
                            ui::btn("fav", "★")
                                .w(px(30.))
                                .px_0()
                                .justify_center()
                                .when(favorite, |b| b.text_color(c(WARN)))
                                .tooltip(ui::tip(if favorite { t.row_unfavorite } else { t.row_favorite }))
                                .on_click(cx.listener(move |this, _, _, cx| this.set_favorite(std::slice::from_ref(&a3), None, cx))),
                        )
                    })
                    .when(saved.is_none(), |d| {
                        d.child(ui::btn("add-to-list", t.dt_add_to_list).on_click(cx.listener(move |this, _, _, cx| {
                            let first = this.state.categories.first().map(|c| c.id.clone());
                            this.state.add_servers(vec![(a4.clone(), None)], first, &[]);
                            this.changed(cx);
                        })))
                    }),
            );

        // Facts
        let graph_label = |label: &'static str| h_flex().items_baseline().gap(px(8.)).text_size(px(12.5)).text_color(c(DIM)).child(label);
        let mut facts_sec = section().gap(px(12.)).child(
            v_flex()
                .gap(px(4.))
                .child(
                    graph_label(t.dt_ping)
                        .child(match &r {
                            Some(r) if r.online => div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(ping_color(r.ping)).child(format!("{} ms", r.ping)),
                            Some(_) => div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(c(BAD)).child(t.dt_no_reply),
                            None => div(),
                        })
                        .when_some(avg, |d, a| d.child(div().text_color(c(FAINT)).child((t.dt_avg)(&format!("{a:.1}"))))),
                )
                .child(sparkline(t.dt_ping_over_time, pings, None, c(ACCENT), 52.)),
        );
        match (&r, &info) {
            (None, _) => facts_sec = facts_sec.child(dim(t.dt_waiting.into())),
            (Some(r), info) => {
                if !r.online {
                    facts_sec = facts_sec.child(div().text_color(c(BAD)).child((t.dt_offline)(r.last_seen.map(|at| ago(at, now)).as_deref())));
                }
                let mut dl = v_flex().gap(px(5.)).text_size(px(13.5));
                if let Some(g) = r.geo.as_ref().filter(|g| !g.country.is_empty()) {
                    dl = dl.child(fact(
                        t.dt_location,
                        h_flex()
                            .gap(px(8.))
                            .children(ui::flag(&g.country_code, 20., 15.))
                            .child(
                                h_flex()
                                    .child(g.country.clone())
                                    .when(!g.isp.is_empty(), |d| d.child(dim(format!(", {}", g.isp)))),
                            )
                            .into_any_element(),
                    ));
                }
                if let Some(i) = info {
                    let reserved = saved.as_ref().and_then(|s| s.reserved).unwrap_or(0);
                    let humans = i.players.saturating_sub(i.bots);
                    let full = (i.players as u32) >= (i.max_players as u32).saturating_sub(reserved);
                    let folder = if i.folder.is_empty() { String::new() } else { format!(", {}", i.folder) };
                    let mut env = i.environment.clone();
                    if let Some(c0) = env.get_mut(0..1) {
                        c0.make_ascii_uppercase();
                    }
                    let server = [env, server_type(&i.server_type), if i.vac { t.dt_vac.into() } else { t.dt_no_vac.into() }, if i.password { t.dt_password.into() } else { String::new() }]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let extra: String = [
                        (i.bots > 0).then(|| (t.dt_bots)(i.bots as usize)),
                        (reserved > 0).then(|| (t.dt_reserved)(reserved as usize)),
                    ]
                    .into_iter()
                    .flatten()
                    .map(|s| format!(", {s}"))
                    .collect();
                    dl = dl
                        .child(fact(
                            t.dt_game,
                            h_flex().child(i.game.clone()).child(dim(format!(" ({}{folder})", short_game(i.app_id, &i.folder, &i.game)))).into_any_element(),
                        ))
                        .child(fact(
                            t.dt_players,
                            h_flex()
                                .items_baseline()
                                .child(
                                    div()
                                        .font_family(DISPLAY)
                                        .text_size(px(18.))
                                        .line_height(px(18.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(c(ACCENT))
                                        .child(humans.to_string()),
                                )
                                .child(format!(" / {}", i.max_players))
                                .child(dim(extra))
                                .when(full, |d| {
                                    d.child(
                                        div()
                                            .ml(px(8.))
                                            .px(px(8.))
                                            .py(px(1.))
                                            .rounded_full()
                                            .bg(c(WARN).opacity(0.16))
                                            .text_color(c(WARN))
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(t.dt_full),
                                    )
                                })
                                .into_any_element(),
                        ))
                        .child(fact(
                            t.dt_map,
                            h_flex()
                                .child(strong(i.map.clone()))
                                .when_some(f.next_map.clone(), |d, m| d.child(dim(format!(", {}", (t.dt_next)(&m)))))
                                .into_any_element(),
                        ));
                    for (label, v) in [(t.dt_time_left, &f.time_left), (t.dt_limits, &f.limits), (t.dt_friendly_fire, &f.friendly_fire)] {
                        if let Some(v) = v {
                            dl = dl.child(fact(label, txt(v.clone())));
                        }
                    }
                    if !f.addons.is_empty() {
                        dl = dl.child(fact(t.dt_addons, txt(f.addons.join(", "))));
                    }
                    dl = dl.child(fact(t.dt_server, txt(server))).child(fact(
                        t.dt_version,
                        h_flex()
                            .child(i.version.clone().unwrap_or("—".into()))
                            .child(dim(format!(" ({})", (t.dt_protocol)(i.protocol as usize))))
                            .into_any_element(),
                    ));
                    if let Some(v) = &f.contact {
                        dl = dl.child(fact(t.dt_contact, txt(v.clone())));
                    }
                    if let Some(k) = i.keywords.clone().filter(|k| !k.is_empty()) {
                        dl = dl.child(fact(t.dt_keywords, dim(k).into_any_element()));
                    }
                    if let Some(id) = i.steam_id.clone() {
                        dl = dl.child(fact(t.dt_steam_id, div().font_family(MONO).text_size(px(12.)).text_color(c(DIM)).child(id).into_any_element()));
                    }
                }
                facts_sec = facts_sec.child(dl);
                if samples.len() > 1 {
                    let mins = ((samples[samples.len() - 1].ts.saturating_sub(samples[0].ts) + 30_000) / 60_000).max(1);
                    facts_sec = facts_sec.child(
                        v_flex()
                            .gap(px(4.))
                            .child(graph_label(t.dt_players).child(div().text_color(c(FAINT)).child((t.dt_last_min)(mins as usize))))
                            .child(sparkline(
                                t.dt_players_over_time,
                                samples.iter().map(|s| Some(s.players as f32)).collect(),
                                info.as_ref().map(|i| i.max_players as f32),
                                c(BLUE),
                                30.,
                            )),
                    );
                }
            }
        }

        // .tabs: underlined, the active one white with a blue line.
        let players_n = r.as_ref().filter(|r| r.online).map(|r| r.players.len());
        let tab_btn = |id: &'static str, label: String, t: Tab| {
            let on = tab == t;
            div()
                .id(id)
                .px(px(12.))
                .py(px(7.))
                .mb(px(-1.))
                .border_b_2()
                .border_color(if on { c(BLUE) } else { c(BLUE).opacity(0.) })
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { c(WHITE) } else { c(DIM) })
                .cursor_pointer()
                .hover(|s| s.text_color(c(TEXT)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.detail.as_mut() {
                        d.tab = t;
                    }
                    cx.notify();
                }))
        };
        let tabs = h_flex()
            .flex_none()
            .gap(px(4.))
            .pt(px(10.))
            .px(px(16.))
            .border_b_1()
            .border_color(c(LINE))
            .child(tab_btn("tab-players", (t.tab_players)(players_n), Tab::Players))
            .child(tab_btn("tab-rules", (t.tab_rules)(Some(rules.len())), Tab::Rules))
            .when(saved.is_some(), |d| d.child(tab_btn("tab-organize", t.tab_organize.into(), Tab::Organize)));

        // .tabbody
        let mut body = v_flex().px(px(16.)).pb(px(12.)).text_size(px(13.5));
        let list_head = |label: &'static str, s: PlayerSort, right: bool| {
            div()
                .id(label)
                .px(px(6.))
                .pt(px(10.))
                .pb(px(6.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(c(FAINT))
                .cursor_pointer()
                .hover(|st| st.text_color(c(TEXT)))
                .when(right, |d| d.flex().justify_end())
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.detail.as_mut() {
                        d.sort = s;
                    }
                    cx.notify();
                }))
        };
        match tab {
            Tab::Players => {
                let mut players = r.as_ref().map(|r| r.players.clone()).unwrap_or_default();
                match sort {
                    PlayerSort::Score => players.sort_by(|a, b| b.score.cmp(&a.score)),
                    PlayerSort::Time => players.sort_by(|a, b| b.duration.total_cmp(&a.duration)),
                    PlayerSort::Name => players.sort_by(|a, b| a.name.cmp(&b.name)),
                }
                if players.is_empty() {
                    let online = r.as_ref().is_some_and(|r| r.online);
                    body = body.child(div().mt(px(12.)).text_color(c(DIM)).child(if online {
                        t.dt_nobody
                    } else {
                        t.dt_no_list_offline
                    }));
                } else {
                    let buddies = buddy_needles(&self.state.buddies);
                    body = body
                        .child(
                            h_flex()
                                .child(list_head(t.dt_name, PlayerSort::Name, false).flex_1())
                                .child(list_head(t.dt_score, PlayerSort::Score, true).w(px(60.)))
                                .child(list_head(t.dt_time, PlayerSort::Time, true).w(px(76.))),
                        )
                        .children(players.into_iter().enumerate().map(|(i, p)| {
                            let buddy = is_buddy(&p.name, &buddies);
                            let cell = || div().px(px(6.)).py(px(4.));
                            h_flex()
                                .border_b_1()
                                .border_color(c(LINE_DARK))
                                .when(buddy, |d| d.bg(c(BLUE).opacity(0.14)))
                                .when(p.bot, |d| d.text_color(c(DIM)))
                                .child(
                                    cell()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .when(buddy, |d| d.text_color(c(ACCENT)).font_weight(FontWeight::SEMIBOLD))
                                        .when(p.bot, |d| {
                                            d.child(
                                                div()
                                                    .id(("bot", i))
                                                    .tooltip(ui::tip(t.dt_bot_help))
                                                    .mr(px(6.))
                                                    .px(px(5.))
                                                    .rounded(px(4.))
                                                    .bg(c(LINE))
                                                    .text_size(px(10.5))
                                                    .line_height(px(16.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(c(DIM))
                                                    .child(t.dt_bot),
                                            )
                                        })
                                        .child(div().truncate().child(if p.name.is_empty() { t.dt_connecting.into() } else { p.name.clone() })),
                                )
                                .child(cell().w(px(60.)).flex().justify_end().child(p.score.to_string()))
                                .child(cell().w(px(76.)).flex().justify_end().text_color(c(DIM)).child(duration(p.duration)))
                        }));
                }
            }
            Tab::Rules => {
                let filter = self.rule_filter(window, cx)?;
                let q = filter.read(cx).value().trim().to_lowercase();
                body = body.child(
                    h_flex()
                        .gap(px(6.))
                        .pt(px(10.))
                        .pb(px(8.))
                        .child(ui::field().flex_1().child(ui::input(&filter).aria_label(t.dt_filter_rules)))
                        .child(ui::disabled(ui::btn("rules-refresh", if busy { t.dt_loading } else { t.dt_refresh }), busy).on_click(cx.listener(|this, _, _, cx| {
                            let Some(addr) = this.detail.as_ref().map(|d| d.addr.clone()) else { return };
                            let task = this.rules_task(addr, cx);
                            if let Some(d) = this.detail.as_mut() {
                                d.busy = true;
                                d._task = task;
                            }
                            cx.notify();
                        }))),
                );
                if let Some(e) = rules_err {
                    body = body.child(div().text_color(c(DIM)).child(e));
                }
                body = body.children(
                    rules
                        .iter()
                        .filter(|x| q.is_empty() || x.name.to_lowercase().contains(&q) || x.value.to_lowercase().contains(&q))
                        .map(|rule| {
                            h_flex()
                                .items_start()
                                .border_b_1()
                                .border_color(c(LINE_DARK))
                                .font_family(MONO)
                                .text_size(px(12.))
                                .child(div().w(px(170.)).flex_none().px(px(6.)).py(px(4.)).child(rule.name.clone()))
                                .child(div().flex_1().min_w_0().px(px(6.)).py(px(4.)).text_color(c(DIM)).child(rule.value.clone()))
                        }),
                );
            }
            Tab::Organize => {
                let s = saved.clone().unwrap_or_default();
                let (alias, reserved, notes) = self.organize(&s, window, cx)?;
                let choices = self.category_choices();
                let a = addr.clone();
                let category = self.select_box("dt-category", s.category.as_deref().unwrap_or(""), choices, cx, move |this, v, _, cx| {
                    this.move_to_category(std::slice::from_ref(&a), Some(v).filter(|v| !v.is_empty()), cx);
                });
                let tag_box = self.tag_box(TagBox::Detail, 110., 24., window, cx);
                let full_at = info.as_ref().map(|i| (i.max_players as u32).saturating_sub(s.reserved.unwrap_or(0)) as usize);
                let row = |label: &'static str, v: AnyElement| {
                    h_flex().gap(px(8.)).child(div().w(px(80.)).flex_none().text_color(c(FAINT)).child(label)).child(div().flex_1().min_w_0().child(v))
                };
                let tags = h_flex()
                    .flex_wrap()
                    .gap(px(4.))
                    .children(s.tags.iter().cloned().map(|tag| {
                        let (a, color) = (addr.clone(), self.state.tag_color(&tag));
                        div()
                            .id(SharedString::from(format!("dt-tag-{tag}")))
                            .cursor_pointer()
                            .tooltip(ui::tip(t.dt_remove_tag))
                            .child(ui::chip(format!("{tag} ✕"), color))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.remove_tag(std::slice::from_ref(&a), &tag);
                                this.changed(cx);
                            }))
                    }))
                    .child(tag_box);
                let (a, question) = (addr.clone(), (t.dt_confirm_remove)(&name));
                body = body
                    .pt(px(12.))
                    .gap(px(10.))
                    .child(row(t.dt_alias, ui::field().w_full().child(ui::input(&alias)).into_any_element()))
                    .child(row(t.dt_category, category.w_full().into_any_element()))
                    .child(row(
                        t.dt_reserved_label,
                        h_flex()
                            .gap(px(8.))
                            .text_size(px(12.5))
                            .child(ui::field().w(px(64.)).flex_none().child(ui::input(&reserved)))
                            .child(div().flex_1().min_w_0().text_color(c(FAINT)).child((t.dt_reserved_help)(full_at)))
                            .into_any_element(),
                    ))
                    .child(row(t.dt_tags, tags.into_any_element()))
                    .child(row(t.dt_notes, ui::textarea(&notes, 72.).into_any_element()).items_start())
                    .child(
                        h_flex()
                            .justify_between()
                            .mt(px(6.))
                            .text_size(px(12.5))
                            .child(div().text_color(c(FAINT)).child((t.dt_added)(&ago(s.added_at as u64, now))))
                            .child(ui::btn_ghost("dt-remove", t.dt_remove_from_list).text_color(c(BAD)).on_click(cx.listener(move |this, _, window, cx| {
                                let a = a.clone();
                                this.confirm(question.clone(), t.remove, window, cx, move |this, _, cx| this.remove_servers(std::slice::from_ref(&a), cx));
                            }))),
                    );
            }
        }

        Some(
            v_flex()
                .id("detail")
                .size_full()
                .w(px(410.))
                .flex_none()
                .h_full()
                .bg(c(BG))
                .border_l_1()
                .border_color(c(LINE))
                .child(header)
                .child(facts_sec)
                .child(tabs)
                .child(div().id("tabbody").flex_1().min_h(px(160.)).overflow_y_scroll().child(body)),
        )
    }
}

fn server_type(s: &str) -> String {
    match s {
        "dedicated" => t().type_dedicated.into(),
        "listen" => t().type_listen.into(),
        "proxy" => t().type_proxy.into(),
        other => other.into(),
    }
}
