//! The selected server's panel: actions, ping and player graphs, facts from
//! its rules, and the player and rule lists. Ported from src/components/Detail.tsx.

use crate::app::Yaqs;
use crate::chart::sparkline;
use crate::model::{ago, duration, facts, row_name, short_game};
use crate::theme::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::{Duration, Instant};
use yaqs_core::a2s::Rule;

const RULES_EVERY: Duration = Duration::from_secs(10); // time left and next map change

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Players,
    Rules,
}

pub struct DetailState {
    pub addr: String,
    pub tab: Tab,
    pub rules: Option<Result<Vec<Rule>, String>>,
    pub copied: Option<Instant>,
    _task: Task<()>,
}

impl Yaqs {
    pub fn select(&mut self, addr: Option<String>, cx: &mut Context<Self>) {
        if addr == self.selected {
            return;
        }
        self.selected = addr.clone();
        self.detail = addr.map(|addr| {
            // Load the rules now, then keep them fresh while selected.
            let backend = self.backend.clone();
            let a = addr.clone();
            let task = cx.spawn(async move |this, cx| {
                let mut have = false;
                loop {
                    let res = backend.rules(&a).await;
                    let alive = this.update(cx, |this, cx| {
                        let Some(d) = this.detail.as_mut().filter(|d| d.addr == a) else { return false };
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
            });
            DetailState { addr, tab: Tab::Players, rules: None, copied: None, _task: task }
        });
        self.sync_watch();
        self.refresh(cx);
    }

    pub fn render_detail(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let d = self.detail.as_ref()?;
        let addr = d.addr.clone();
        let saved = self.state.servers.iter().find(|s| s.addr == addr);
        let r = self.live.results.get(&addr).cloned();
        let info = r.as_ref().and_then(|r| r.info.as_ref());
        let name = match saved {
            Some(s) => row_name(s, r.as_deref()),
            None => info.map(|i| i.name.clone()).unwrap_or(addr.clone()),
        };
        let rules: &[Rule] = match &d.rules {
            Some(Ok(r)) => r,
            _ => &[],
        };
        let f = facts(rules);
        let samples: Vec<_> = self.live.samples.get(&addr).map(|h| h.iter().copied().collect()).unwrap_or_default();
        let pings: Vec<Option<f32>> = samples.iter().map(|s| s.ping.map(|p| p as f32)).collect();
        let ok: Vec<f32> = pings.iter().flatten().copied().collect();
        let avg = (!ok.is_empty()).then(|| ok.iter().sum::<f32>() / ok.len() as f32);
        let now = yaqs_core::poller::now_ms();
        let copied = d.copied.is_some_and(|t| t.elapsed() < Duration::from_millis(1500));

        let status = match &r {
            None => c(FAINT),
            Some(r) if r.online => c(OK),
            Some(_) => c(BAD),
        };
        let fact = |label: &'static str, value: AnyElement| {
            h_flex().items_start().gap_3().child(div().w(px(92.)).flex_none().text_color(c(FAINT)).child(label)).child(div().flex_1().min_w_0().child(value))
        };
        let txt = |s: String| div().child(s).into_any_element();
        let dim = |s: String| div().text_color(c(DIM)).child(s).into_any_element();

        let favorite = saved.is_some_and(|s| s.favorite);
        let a1 = addr.clone();
        let a2 = addr.clone();
        let a3 = addr.clone();
        let header = v_flex()
            .gap_1()
            .p_3()
            .border_b_1()
            .border_color(c(LINE))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().size(px(9.)).flex_none().rounded_full().bg(status))
                    .child(div().flex_1().min_w_0().truncate().text_lg().font_weight(FontWeight::BOLD).text_color(c(0xffffff)).child(name))
                    .child(
                        Button::new("close-detail")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .on_click(cx.listener(|this, _, _, cx| this.select(None, cx))),
                    ),
            )
            .when_some(saved.and_then(|s| s.alias.as_ref()).and(info.map(|i| i.name.clone())), |d, n| {
                d.child(div().text_sm().text_color(c(DIM)).child(n))
            })
            .child(div().font_family("Consolas").text_sm().text_color(c(DIM)).child(addr.clone()))
            .child(
                h_flex()
                    .pt_2()
                    .gap_2()
                    .child(
                        Button::new("connect").primary().small().label("Connect").on_click(cx.listener(move |_, _, _, cx| {
                            cx.open_url(&format!("steam://connect/{a1}"));
                        })),
                    )
                    .child(
                        Button::new("copy")
                            .small()
                            .label(if copied { "Copied" } else { "Copy connect" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(format!("connect {a2}")));
                                if let Some(d) = this.detail.as_mut() {
                                    d.copied = Some(Instant::now());
                                }
                                cx.notify();
                            })),
                    )
                    .when(saved.is_some(), |d| {
                        d.child(
                            Button::new("fav")
                                .small()
                                .icon(IconName::Star)
                                .when(favorite, |b| b.warning())
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_favorite(&[a3.clone()], cx))),
                        )
                    }),
            );

        let mut body = v_flex().gap_3().p_3();
        body = body.child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().text_color(c(FAINT)).child("Ping"))
                        .child(match &r {
                            Some(r) if r.online => div().font_weight(FontWeight::SEMIBOLD).text_color(ping_color(r.ping)).child(format!("{} ms", r.ping)),
                            Some(_) => div().font_weight(FontWeight::SEMIBOLD).text_color(c(BAD)).child("no reply"),
                            None => div(),
                        })
                        .when_some(avg, |d, a| d.child(div().text_sm().text_color(c(FAINT)).child(format!("avg {a:.1}")))),
                )
                .child(sparkline(pings, None, c(ACCENT), 52.)),
        );

        match (&r, info) {
            (None, _) => body = body.child(div().text_color(c(DIM)).child("Waiting for the first reply…")),
            (Some(r), info) => {
                if !r.online {
                    let since = r.last_seen.map(|t| format!(", last seen {}", ago(t, now))).unwrap_or_default();
                    body = body.child(div().text_color(c(BAD)).child(format!("Offline{since}")));
                }
                let mut facts_list = v_flex().gap_1p5();
                if let Some(g) = r.geo.as_ref().filter(|g| !g.country.is_empty()) {
                    let isp = if g.isp.is_empty() { String::new() } else { format!(", {}", g.isp) };
                    facts_list = facts_list.child(fact("Location", txt(format!("{}{isp}", g.country))));
                }
                if let Some(i) = info {
                    let reserved = saved.and_then(|s| s.reserved).unwrap_or(0);
                    let humans = i.players.saturating_sub(i.bots);
                    let full = (i.players as u32) >= (i.max_players as u32).saturating_sub(reserved);
                    facts_list = facts_list
                        .child(fact("Game", txt(format!("{} ({})", i.game, short_game(i.app_id, &i.folder, &i.game)))))
                        .child(fact(
                            "Players",
                            h_flex()
                                .gap_1()
                                .child(div().text_lg().font_weight(FontWeight::BOLD).child(humans.to_string()))
                                .child(h_flex().child(format!("/ {}", i.max_players)).child(div().text_color(c(DIM)).child(
                                    [(i.bots > 0).then(|| format!("{} bots", i.bots)), (reserved > 0).then(|| format!("{reserved} reserved"))]
                                        .into_iter()
                                        .flatten()
                                        .map(|s| format!(", {s}"))
                                        .collect::<String>(),
                                )))
                                .when(full, |d| d.child(div().ml_1().px_1p5().rounded(px(4.)).bg(c(WARN)).text_color(c(BG_DEEP)).text_xs().child("FULL")))
                                .into_any_element(),
                        ))
                        .child(fact(
                            "Map",
                            h_flex()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(i.map.clone()))
                                .when_some(f.next_map.clone(), |d, m| d.child(div().text_color(c(DIM)).child(format!(", next {m}"))))
                                .into_any_element(),
                        ));
                    if let Some(t) = &f.time_left {
                        facts_list = facts_list.child(fact("Time left", txt(t.clone())));
                    }
                    if let Some(l) = &f.limits {
                        facts_list = facts_list.child(fact("Limits", txt(l.clone())));
                    }
                    if let Some(ff) = &f.friendly_fire {
                        facts_list = facts_list.child(fact("Friendly fire", txt(ff.clone())));
                    }
                    if !f.addons.is_empty() {
                        facts_list = facts_list.child(fact("Addons", txt(f.addons.join(", "))));
                    }
                    let mut env = i.environment.clone();
                    if let Some(c0) = env.get_mut(0..1) {
                        c0.make_ascii_uppercase();
                    }
                    let server = [env, i.server_type.clone(), if i.vac { "VAC".into() } else { "no VAC".into() }, if i.password { "password".into() } else { String::new() }]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(", ");
                    facts_list = facts_list
                        .child(fact("Server", txt(server)))
                        .child(fact("Version", dim(format!("{} (protocol {})", i.version.as_deref().unwrap_or("—"), i.protocol))));
                    if let Some(c0) = &f.contact {
                        facts_list = facts_list.child(fact("Contact", txt(c0.clone())));
                    }
                    if let Some(k) = i.keywords.as_ref().filter(|k| !k.is_empty()) {
                        facts_list = facts_list.child(fact("Keywords", dim(k.clone())));
                    }
                }
                body = body.child(facts_list);
                if samples.len() > 1 {
                    let mins = ((samples[samples.len() - 1].ts - samples[0].ts) / 60_000).max(1);
                    body = body.child(
                        v_flex()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().text_color(c(FAINT)).child("Players"))
                                    .child(div().text_sm().text_color(c(FAINT)).child(format!("last {mins} min"))),
                            )
                            .child(sparkline(
                                samples.iter().map(|s| Some(s.players as f32)).collect(),
                                info.map(|i| i.max_players as f32),
                                c(BLUE),
                                30.,
                            )),
                    );
                }
            }
        }

        // Tabs
        let tab = d.tab;
        let players_n = r.as_ref().filter(|r| r.online).map(|r| r.players.len());
        let rules_n = rules.len();
        let tab_btn = |id: &'static str, label: String, t: Tab| {
            Button::new(id)
                .small()
                .label(label)
                .when(tab == t, |b| b.primary())
                .when(tab != t, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.detail.as_mut() {
                        d.tab = t;
                    }
                    cx.notify();
                }))
        };
        body = body.child(
            h_flex()
                .gap_1()
                .pt_1()
                .border_t_1()
                .border_color(c(LINE))
                .child(tab_btn("tab-players", players_n.map_or("Players".into(), |n| format!("Players ({n})")), Tab::Players))
                .child(tab_btn("tab-rules", if rules_n > 0 { format!("Rules ({rules_n})") } else { "Rules".into() }, Tab::Rules)),
        );

        match tab {
            Tab::Players => {
                let mut players = r.as_ref().map(|r| r.players.clone()).unwrap_or_default();
                players.sort_by(|a, b| b.score.cmp(&a.score));
                if players.is_empty() {
                    let online = r.as_ref().is_some_and(|r| r.online);
                    body = body.child(div().text_color(c(DIM)).child(if online { "Nobody's playing." } else { "No player list while offline." }));
                } else {
                    let buddies = &self.state.buddies;
                    body = body.child(v_flex().children(players.into_iter().map(|p| {
                        let buddy = buddies.iter().any(|b| !b.is_empty() && p.name.to_lowercase().contains(&b.to_lowercase()));
                        h_flex()
                            .gap_2()
                            .py(px(3.))
                            .border_b_1()
                            .border_color(c(LINE_DARK))
                            .when(buddy, |d| d.bg(c(BLUE).opacity(0.15)))
                            .when(p.bot, |d| d.text_color(c(DIM)))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .when(p.bot, |d| d.child(div().px_1().rounded(px(3.)).bg(c(LINE)).text_xs().child("BOT")))
                                    .child(div().truncate().child(if p.name.is_empty() { "(connecting)".into() } else { p.name.clone() })),
                            )
                            .child(div().w(px(44.)).flex().justify_end().child(p.score.to_string()))
                            .child(div().w(px(64.)).flex().justify_end().text_color(c(DIM)).child(duration(p.duration)))
                    })));
                }
            }
            Tab::Rules => match &d.rules {
                None => body = body.child(div().text_color(c(DIM)).child("Loading…")),
                Some(Err(e)) => {
                    let msg = if e.contains("timeout") { "The server didn't send its rules (timeout).".to_string() } else { e.clone() };
                    body = body.child(div().text_color(c(DIM)).child(msg));
                }
                Some(Ok(rules)) => {
                    body = body.child(v_flex().children(rules.iter().map(|rule| {
                        h_flex()
                            .gap_3()
                            .py(px(2.))
                            .border_b_1()
                            .border_color(c(LINE_DARK))
                            .font_family("Consolas")
                            .text_sm()
                            .child(div().w(px(150.)).flex_none().truncate().text_color(c(DIM)).child(rule.name.clone()))
                            .child(div().flex_1().min_w_0().truncate().child(rule.value.clone()))
                    })));
                }
            },
        }

        Some(
            v_flex()
                .w(px(390.))
                .flex_none()
                .h_full()
                .bg(c(BG))
                .border_l_1()
                .border_color(c(LINE))
                .child(header)
                .child(div().id("detail-scroll").flex_1().min_h_0().overflow_y_scroll().child(body)),
        )
    }
}
