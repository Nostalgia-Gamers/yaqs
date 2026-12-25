//! The selected server's panel: actions, ping and player graphs, facts from
//! its rules, and the player, rule and organize tabs. Ported from
//! src/components/Detail.tsx, styled after .detail in src/ui.css.

use crate::app::Yaqs;
use crate::chart::sparkline;
use crate::model::{ago, duration, facts, row_name, short_game};
use crate::theme::*;
use crate::ui::{self, Dot, DISPLAY, MONO};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::{Duration, Instant};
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
    pub sort: PlayerSort,
    pub rules: Option<Result<Vec<Rule>, String>>,
    pub busy: bool,
    pub copied: Option<Instant>,
    _task: Task<()>,
}

impl Yaqs {
    pub fn select(&mut self, addr: Option<String>, cx: &mut Context<Self>) {
        if addr == self.selected {
            return;
        }
        let tab = self.detail.as_ref().map_or(Tab::Players, |d| d.tab);
        self.selected = addr.clone();
        self.detail = addr.map(|addr| {
            let task = self.rules_task(addr.clone(), cx);
            DetailState { addr, tab, sort: PlayerSort::Score, rules: None, busy: true, copied: None, _task: task }
        });
        self.sync_watch();
        self.refresh(cx);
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

    pub fn render_detail(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let d = self.detail.as_ref()?;
        let addr = d.addr.clone();
        let saved = self.state.servers.iter().find(|s| s.addr == addr).cloned();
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
        let copied = d.copied.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));
        let (tab, sort, busy) = (d.tab, d.sort, d.busy);
        let rules_err = match &d.rules {
            Some(Err(e)) => Some(if e.contains("timeout") {
                "The server did not answer the rules query. Some games (like CS2) turn it off.".to_string()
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
        let (a1, a2, a3) = (addr.clone(), addr.clone(), addr.clone());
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
                    .child(ui::btn_icon("close-detail", IconName::X).on_click(cx.listener(|this, _, _, cx| this.select(None, cx)))),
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
                    .child(ui::btn_primary("connect", "Connect").on_click(cx.listener(move |_, _, _, cx| {
                        cx.open_url(&format!("steam://connect/{a1}"));
                    })))
                    .child(ui::btn("copy", if copied { "Copied" } else { "Copy connect" }).on_click(cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(format!("connect {a2}")));
                        if let Some(d) = this.detail.as_mut() {
                            d.copied = Some(Instant::now());
                        }
                        cx.notify();
                    })))
                    .when(saved.is_some(), |d| {
                        d.child(
                            ui::btn("fav", "★")
                                .w(px(30.))
                                .px_0()
                                .justify_center()
                                .when(favorite, |b| b.text_color(c(WARN)))
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_favorite(&[a3.clone()], cx))),
                        )
                    }),
            );

        // Facts
        let graph_label = |label: &'static str| h_flex().items_baseline().gap(px(8.)).text_size(px(12.5)).text_color(c(DIM)).child(label);
        let mut facts_sec = section().gap(px(12.)).child(
            v_flex()
                .gap(px(4.))
                .child(
                    graph_label("Ping")
                        .child(match &r {
                            Some(r) if r.online => div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(ping_color(r.ping)).child(format!("{} ms", r.ping)),
                            Some(_) => div().text_size(px(15.)).font_weight(FontWeight::BOLD).text_color(c(BAD)).child("no reply"),
                            None => div(),
                        })
                        .when_some(avg, |d, a| d.child(div().text_color(c(FAINT)).child(format!("avg {a:.1}")))),
                )
                .child(sparkline(pings, None, c(ACCENT), 52.)),
        );
        match (&r, &info) {
            (None, _) => facts_sec = facts_sec.child(dim("Waiting for the first reply…".into())),
            (Some(r), info) => {
                if !r.online {
                    facts_sec = facts_sec.child(div().text_color(c(BAD)).child(match r.last_seen {
                        Some(t) => format!("Offline: last reply {}.", ago(t, now)),
                        None => "Offline: no reply yet.".into(),
                    }));
                }
                let mut dl = v_flex().gap(px(5.)).text_size(px(13.5));
                if let Some(g) = r.geo.as_ref().filter(|g| !g.country.is_empty()) {
                    dl = dl.child(fact(
                        "Location",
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
                    let server = [env, i.server_type.clone(), if i.vac { "VAC".into() } else { "no VAC".into() }, if i.password { "password".into() } else { String::new() }]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let extra: String = [
                        (i.bots > 0).then(|| format!("{} {}", i.bots, if i.bots == 1 { "bot" } else { "bots" })),
                        (reserved > 0).then(|| format!("{reserved} reserved")),
                    ]
                    .into_iter()
                    .flatten()
                    .map(|s| format!(", {s}"))
                    .collect();
                    dl = dl
                        .child(fact(
                            "Game",
                            h_flex().child(i.game.clone()).child(dim(format!(" ({}{folder})", short_game(i.app_id, &i.folder, &i.game)))).into_any_element(),
                        ))
                        .child(fact(
                            "Players",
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
                                            .child("Full"),
                                    )
                                })
                                .into_any_element(),
                        ))
                        .child(fact(
                            "Map",
                            h_flex()
                                .child(strong(i.map.clone()))
                                .when_some(f.next_map.clone(), |d, m| d.child(dim(format!(", next {m}"))))
                                .into_any_element(),
                        ));
                    for (label, v) in [("Time left", &f.time_left), ("Limits", &f.limits), ("Friendly fire", &f.friendly_fire)] {
                        if let Some(v) = v {
                            dl = dl.child(fact(label, txt(v.clone())));
                        }
                    }
                    if !f.addons.is_empty() {
                        dl = dl.child(fact("Addons", txt(f.addons.join(", "))));
                    }
                    dl = dl.child(fact("Server", txt(server))).child(fact(
                        "Version",
                        h_flex()
                            .child(i.version.clone().unwrap_or("—".into()))
                            .child(dim(format!(" (protocol {})", i.protocol)))
                            .into_any_element(),
                    ));
                    if let Some(v) = &f.contact {
                        dl = dl.child(fact("Contact", txt(v.clone())));
                    }
                    if let Some(k) = i.keywords.clone().filter(|k| !k.is_empty()) {
                        dl = dl.child(fact("Keywords", dim(k).into_any_element()));
                    }
                    if let Some(id) = i.steam_id.clone() {
                        dl = dl.child(fact("Steam ID", div().font_family(MONO).text_size(px(12.)).text_color(c(DIM)).child(id).into_any_element()));
                    }
                }
                facts_sec = facts_sec.child(dl);
                if samples.len() > 1 {
                    let mins = ((samples[samples.len() - 1].ts - samples[0].ts) / 60_000).max(1);
                    facts_sec = facts_sec.child(
                        v_flex()
                            .gap(px(4.))
                            .child(graph_label("Players").child(div().text_color(c(FAINT)).child(format!("last {mins} min"))))
                            .child(sparkline(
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
            .child(tab_btn("tab-players", players_n.map_or("Players".into(), |n| format!("Players ({n})")), Tab::Players))
            .child(tab_btn("tab-rules", if rules.is_empty() { "Rules".into() } else { format!("Rules ({})", rules.len()) }, Tab::Rules))
            .when(saved.is_some(), |d| d.child(tab_btn("tab-organize", "Organize".into(), Tab::Organize)));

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
                        "Nobody is playing right now."
                    } else {
                        "No player list while the server is offline."
                    }));
                } else {
                    let buddies = self.state.buddies.clone();
                    body = body
                        .child(
                            h_flex()
                                .child(list_head("Name", PlayerSort::Name, false).flex_1())
                                .child(list_head("Score", PlayerSort::Score, true).w(px(60.)))
                                .child(list_head("Time", PlayerSort::Time, true).w(px(76.))),
                        )
                        .children(players.into_iter().map(|p| {
                            let buddy = buddies.iter().any(|b| !b.is_empty() && p.name.to_lowercase().contains(&b.to_lowercase()));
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
                                                    .mr(px(6.))
                                                    .px(px(5.))
                                                    .rounded(px(4.))
                                                    .bg(c(LINE))
                                                    .text_size(px(10.5))
                                                    .line_height(px(16.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(c(DIM))
                                                    .child("BOT"),
                                            )
                                        })
                                        .child(div().truncate().child(if p.name.is_empty() { "(connecting)".into() } else { p.name.clone() })),
                                )
                                .child(cell().w(px(60.)).flex().justify_end().child(p.score.to_string()))
                                .child(cell().w(px(76.)).flex().justify_end().text_color(c(DIM)).child(duration(p.duration)))
                        }));
                }
            }
            Tab::Rules => {
                let q = self.rule_filter_text(cx).to_lowercase();
                body = body.child(
                    h_flex()
                        .gap(px(6.))
                        .pt(px(10.))
                        .pb(px(8.))
                        .child(ui::field().flex_1().child(ui::input(self.rule_filter())))
                        .child(ui::btn("rules-refresh", if busy { "Loading…" } else { "Refresh" }).on_click(cx.listener(|this, _, _, cx| {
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
                let cat = s.category.as_ref().and_then(|id| self.state.categories.iter().find(|c| &c.id == id)).map(|c| c.name.clone());
                let row = |label: &'static str, v: AnyElement| {
                    h_flex().gap(px(8.)).child(div().w(px(70.)).flex_none().text_color(c(FAINT)).child(label)).child(div().flex_1().child(v))
                };
                body = body.pt(px(12.)).gap(px(10.)).child(row("Alias", txt(s.alias.clone().unwrap_or("—".into()))))
                    .child(row("Category", txt(cat.unwrap_or("Uncategorized".into()))))
                    .child(row("Reserved", txt(s.reserved.map_or("0".into(), |r| r.to_string()))))
                    .child(row(
                        "Tags",
                        h_flex().gap(px(4.)).children(s.tags.iter().map(|t| ui::chip(t.clone(), self.state.tag_color(t)))).into_any_element(),
                    ))
                    .child(row("Notes", txt(s.notes.clone().unwrap_or_default())))
                    .child(
                        h_flex()
                            .justify_between()
                            .mt(px(6.))
                            .text_size(px(12.5))
                            .child(div().text_color(c(FAINT)).child(format!("Added {}", ago(s.added_at as u64, now))))
                            .child(div().text_color(c(FAINT)).child("Editing isn't in the spike yet")),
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
