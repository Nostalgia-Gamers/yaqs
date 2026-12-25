//! The players-over-time histogram under the list and the detail sparklines,
//! styled after .pchart and .spark in src/ui.css. Ported from
//! src/components/PlayersChart.tsx and Sparkline.tsx.

use crate::app::Yaqs;
use crate::i18n::{lang, t, Lang};
use crate::theme::*;
use crate::ui;
use chrono::{Local, TimeZone};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use yaqs_core::history::Chart;

pub const WINDOWS: [u64; 7] = [600, 1800, 3600, 4 * 3600, 12 * 3600, 24 * 3600, 3 * 24 * 3600];
pub const BARS: usize = 60;
const HEIGHT: f32 = 96.;
const HEAD: f32 = 22.;
/// Fixed heights, so the chart can be a cached view (which needs a definite
/// size): border 1 + 8 + head + 4 + plot + 6, or the 30 px bar collapsed.
pub const OPEN_HEIGHT: f32 = 1. + 8. + HEAD + 4. + HEIGHT + 6.;
pub const CLOSED_HEIGHT: f32 = 31.;
const PAD_L: f32 = 34.;
const PAD_R: f32 = 4.;
const PAD_T: f32 = 8.;
const PAD_B: f32 = 20.;

pub struct ChartState {
    pub data: Option<Chart>,
    /// The addresses and window the data is for; a change refetches.
    pub key: String,
    pub due: Instant,
    pub hover: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for ChartState {
    fn default() -> Self {
        ChartState { data: None, key: String::new(), due: Instant::now(), hover: None, bounds: Default::default() }
    }
}

/// Y axis for a peak of v: a round step (1, 2, 2.5 or 5 × 10ⁿ, whole numbers)
/// with at most three intervals. A peak of 251 gives 0–100–200–300.
pub fn nice_scale(v: f32) -> (f32, f32) {
    let want = v.max(1.) / 3.;
    let pow = 10f32.powf(want.log10().floor());
    let step = [1., 2., 2.5, 5., 10.].iter().map(|m| m * pow).find(|s| *s >= want && s.fract() == 0.).unwrap_or(10. * pow).max(1.);
    (((v / step).ceil() * step).max(step), step)
}

fn win_label(s: u64) -> String {
    let s = s as usize;
    if s < 3600 {
        (t().ch_minutes)(s / 60)
    } else if s < 86400 {
        (t().ch_hours)(s / 3600)
    } else {
        (t().ch_days)(s / 86400)
    }
}

/// Hour and minute, the way each language writes them; with the weekday for
/// windows longer than a day.
fn clock(ms: u64, with_day: bool) -> String {
    use chrono::Locale::{en_US, es_AR};
    let Some(at) = Local.timestamp_millis_opt(ms as i64).single() else { return String::new() };
    match (lang(), with_day) {
        (Lang::En, false) => at.format_localized("%I:%M %p", en_US),
        (Lang::En, true) => at.format_localized("%a %I:%M %p", en_US),
        (Lang::EsAr, false) => at.format_localized("%H:%M", es_AR),
        (Lang::EsAr, true) => at.format_localized("%a, %H:%M", es_AR),
    }
    .to_string()
}

impl Yaqs {
    /// Refetches the totals when the view or window changed, or about once
    /// per bar (5 s to 1 min); every 30 s while collapsed.
    pub fn refresh_chart(&mut self, force: bool) {
        let addrs = self.view_addrs();
        let win = self.state.settings.chart_window;
        let key = format!("{win}|{}", addrs.join(","));
        if !force && key == self.chart.key && Instant::now() < self.chart.due {
            return;
        }
        let now = yaqs_core::poller::now_ms();
        self.chart.data = Some(self.backend.history.chart(&addrs, win.clamp(60, 3 * 86400) * 1000, BARS, now));
        self.chart.key = key;
        let every = if self.state.settings.chart_open { (win as f64 / BARS as f64).clamp(5., 60.) } else { 30. };
        // Nothing recorded yet (a new list): look again soon.
        let empty = self.chart.data.as_ref().is_some_and(|d| d.values.iter().all(Option::is_none));
        self.chart.due = Instant::now() + Duration::from_secs_f64(if empty { 5. } else { every });
    }

    pub fn render_chart(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.state.settings.chart_open;
        let win = self.state.settings.chart_window;
        let data = self.chart.data.as_ref();
        let vals: Vec<f32> = data.map(|d| d.values.iter().flatten().copied().collect()).unwrap_or_default();
        // "Now" is the live total, like the sidebar, not the last bar's average.
        let (seen, live_now) = (self.totals.view_seen, self.totals.view_players);
        let stats = (!vals.is_empty()).then(|| {
            let now = if seen { live_now } else { vals.last().copied().unwrap_or(0.).round() as u32 };
            // The highest total seen, not the tallest bar (bars are averages).
            let peak = data.map_or(0, |d| d.highs.iter().flatten().copied().max().unwrap_or(0)).max(now);
            let avg = (vals.iter().sum::<f32>() / vals.len() as f32).round() as u32;
            let (max, step) = nice_scale(vals.iter().copied().fold(0., f32::max));
            (now, peak, avg, max, step)
        });

        let section = v_flex().size_full().flex_none().border_t_1().border_color(c(LINE)).bg(c(BG_SUNK));

        if !open {
            // .pc-bar: a slim bar with the totals and a sparkline.
            let spark = data.zip(stats).map(|(d, s)| {
                let values = d.values.clone();
                let max = s.3;
                canvas(
                    |_, _, _| (),
                    move |b, _, window, _| {
                        let n = values.len().max(1);
                        let w = f32::from(b.size.width) / n as f32;
                        for (i, v) in values.iter().enumerate() {
                            let Some(v) = v.filter(|v| *v > 0.) else { continue };
                            let h = ((v / max) * 16.).max(1.);
                            window.paint_quad(fill(
                                Bounds::new(point(b.origin.x + px(i as f32 * w), b.origin.y + px(16. - h)), size(px((w - 1.).max(1.)), px(h))),
                                c(BLUE).opacity(0.45),
                            ));
                        }
                    },
                )
                .w(px(160.))
                .h(px(16.))
            });
            return section.child(
                h_flex()
                    .id("pc-bar")
                    .tooltip(ui::tip(t().ch_expand))
                    .h(px(30.))
                    .px(px(12.))
                    .gap(px(14.))
                    .text_size(px(12.5))
                    .text_color(c(DIM))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(BG)).text_color(c(TEXT)))
                    .child(div().w(px(10.)).text_color(c(FAINT)).child("▸"))
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(t().ch_title))
                    .when_some(stats, |d, (now, peak, _, _, _)| {
                        let b = |v: u32| div().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(v.to_string());
                        d.child(
                            h_flex()
                                .gap(px(12.))
                                .child(h_flex().gap(px(4.)).child(t().ch_now).child(b(now)))
                                .child(h_flex().gap(px(4.)).child(t().ch_peak).child(b(peak)))
                                .child(div().text_color(c(FAINT)).child(win_label(win))),
                        )
                    })
                    .child(div().flex_1())
                    .children(spark)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.settings.chart_open = true;
                        this.refresh_chart(true);
                        this.changed(cx);
                    })),
            );
        }

        let stat = |label: &'static str, v: u32| {
            h_flex()
                .gap(px(5.))
                .items_baseline()
                .child(div().text_color(c(FAINT)).child(label))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c(TEXT)).child(v.to_string()))
        };
        let head = h_flex()
            .h(px(HEAD))
            .gap(px(16.))
            .child(
                h_flex()
                    .id("pc-toggle")
                    .tooltip(ui::tip(t().ch_collapse))
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().w(px(10.)).text_color(c(FAINT)).child("▾"))
                    .child(t().ch_title)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.settings.chart_open = false;
                        this.changed(cx);
                    })),
            )
            .when_some(stats, |d, (now, peak, avg, _, _)| {
                d.child(h_flex().gap(px(14.)).text_size(px(12.5)).child(stat(t().ch_now, now)).child(stat(t().ch_peak, peak)).child(stat(t().ch_avg, avg)))
            })
            .child(div().flex_1())
            .child(
                // .pc-windows: a segmented pill.
                h_flex()
                    .id("pc-windows")
                    .role(Role::RadioGroup)
                    .aria_label(t().ch_window)
                    .p(px(2.))
                    .gap(px(2.))
                    .bg(c(BG_DEEP))
                    .border_1()
                    .border_color(c(LINE))
                    .rounded_full()
                    .children(WINDOWS.iter().map(|&s| {
                        let on = s == win;
                        div()
                            .id(("win", s as usize))
                            .px(px(8.))
                            .py(px(1.))
                            .rounded_full()
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .when(on, |d| d.bg(c(SELECT)).text_color(c(WHITE)))
                            .when(!on, |d| d.text_color(c(DIM)).hover(|s| s.text_color(c(TEXT))))
                            .child(win_label(s))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.settings.chart_window = s;
                                this.refresh_chart(true);
                                this.changed(cx);
                            }))
                    })),
            );

        let mut section = section.pt(px(8.)).px(px(12.)).pb(px(6.)).child(head);
        let Some(d) = data else { return section };
        let (max, step) = stats.map(|s| (s.3, s.4)).unwrap_or((4., 1.));
        let plot_h = HEIGHT - PAD_T - PAD_B;
        let y_of = move |v: f32| PAD_T + plot_h - (v / max) * plot_h;
        let ticks: Vec<f32> = if stats.is_some() { (0..=((max / step).round() as usize)).map(|i| i as f32 * step).collect() } else { vec![0.] };
        let values = d.values.clone();
        let hover = self.chart.hover;
        let bounds_cell = self.chart.bounds.clone();
        let n = values.len().max(1);
        // Bar geometry from last frame's width, for the labels and tooltip.
        let width = f32::from(self.chart.bounds.get().size.width).max(200.);
        let geom = move |width: f32| {
            let plot_w = width - PAD_L - PAD_R;
            let gap = if plot_w / n as f32 > 5. { 2. } else { 1. };
            let bar_w = ((plot_w - gap * (n as f32 - 1.)) / n as f32).max(1.);
            (gap, bar_w)
        };
        let x_of = move |i: usize, width: f32| {
            let (gap, bar_w) = geom(width);
            PAD_L + i as f32 * (bar_w + gap)
        };

        let paint_ticks = ticks.clone();
        let plot = canvas(
            move |b, _, _| bounds_cell.set(b),
            move |b, _, window, _| {
                let o = b.origin;
                let w = f32::from(b.size.width);
                let plot_w = w - PAD_L - PAD_R;
                for t in &paint_ticks {
                    let color = if *t == 0. { c(LINE) } else { c(LINE_DARK) };
                    window.paint_quad(fill(Bounds::new(point(o.x + px(PAD_L), o.y + px(y_of(*t))), size(px(plot_w), px(1.))), color));
                }
                let (_, bar_w) = geom(w);
                for (i, v) in values.iter().enumerate() {
                    let Some(v) = v.filter(|v| *v > 0.) else { continue };
                    let h = ((v / max) * plot_h).max(1.);
                    let top = PAD_T + plot_h - h;
                    let r = 2f32.min(bar_w / 2.).min(h);
                    let color = if hover == Some(i) { c(ACCENT) } else { c(BLUE).opacity(0.75) };
                    window.paint_quad(
                        fill(Bounds::new(point(o.x + px(x_of(i, w)), o.y + px(top)), size(px(bar_w), px(h))), color).corner_radii(Corners {
                            top_left: px(r),
                            top_right: px(r),
                            bottom_left: px(0.),
                            bottom_right: px(0.),
                        }),
                    );
                }
            },
        )
        .absolute()
        .size_full();

        let tick_label = |s: String| div().absolute().text_size(px(11.)).line_height(px(13.)).text_color(c(FAINT)).child(s);
        let with_day = win > 86400;
        let tooltip = hover.filter(|i| *i < d.values.len()).map(|i| {
            let from = d.start + i as u64 * d.bucket;
            let x = x_of(i, width);
            let (_, bar_w) = geom(width);
            let left_side = x > width / 2.;
            let hv = d.values[i];
            let (lo, hi) = (d.lows[i], d.highs[i]);
            let tip = v_flex()
                .px(px(10.))
                .py(px(6.))
                .gap(px(1.))
                .bg(c(BG))
                .border_1()
                .border_color(c(LINE))
                .rounded(px(8.))
                .shadow(vec![BoxShadow {
                    color: c(0x000000).opacity(0.5),
                    offset: point(px(0.), px(8.)),
                    blur_radius: px(24.),
                    spread_radius: px(0.),
                inset: false,
                }])
                .text_size(px(12.5))
                .when(left_side, |d| d.items_end())
                .child(div().text_color(c(DIM)).child(format!("{}–{}", clock(from, with_day), clock(from + d.bucket, with_day))))
                .child(div().font_weight(FontWeight::BOLD).text_color(c(WHITE)).child(match hv {
                    Some(v) => (t().ch_players)(v.round() as usize),
                    None => t().ch_gap.into(),
                }))
                .when(hv.is_some(), |d| d.child(div().text_size(px(11.5)).text_color(c(FAINT)).child(t().ch_avg_note)))
                .when_some(lo.zip(hi), |d, (lo, hi)| d.child(div().text_size(px(11.5)).text_color(c(DIM)).child((t().ch_range)(lo as usize, hi as usize))));
            // .pc-tip.left sits left of the bar; .right to its right.
            let anchor = div().absolute().top(px(2.));
            if left_side {
                anchor.right(px(width - (x - 6.))).child(tip)
            } else {
                anchor.left(px(x + bar_w + 6.)).child(tip)
            }
        });

        section = section.child(
            div()
                .id("chart-plot")
                .role(Role::Image)
                .aria_label(match stats {
                    Some((now, peak, avg, _, _)) => (t().ch_summary)(&win_label(win), now as usize, peak as usize, avg as usize),
                    None => t().ch_no_data.into(),
                })
                .relative()
                .mt(px(4.))
                .w_full()
                .h(px(HEIGHT))
                .child(plot)
                .children(ticks.iter().map(|t| tick_label(format!("{}", t.round())).left_0().w(px(PAD_L - 6.)).top(px(y_of(*t) - 6.5)).flex().justify_end()))
                .children([0, n / 3, 2 * n / 3].into_iter().map(|i| tick_label(clock(d.start + i as u64 * d.bucket, with_day)).left(px(x_of(i, width))).bottom(px(2.))))
                .child(tick_label(t().ch_now_label.into()).right(px(PAD_R)).bottom(px(2.)))
                .when(stats.is_none(), |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom(px(PAD_B))
                            .left(px(PAD_L))
                            .right_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.))
                            .text_color(c(FAINT))
                            .child(t().ch_no_data),
                    )
                })
                .children(tooltip)
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let b = this.chart.bounds.get();
                    let w = f32::from(b.size.width);
                    let x = f32::from(ev.position.x - b.origin.x);
                    let y = f32::from(ev.position.y - b.origin.y);
                    let (gap, bar_w) = geom(w);
                    let i = ((x - PAD_L + gap / 2.) / (bar_w + gap)).floor();
                    let inside = x >= PAD_L - gap / 2. && i < n as f32 && (PAD_T..=PAD_T + plot_h).contains(&y);
                    let hover = inside.then_some(i as usize);
                    if hover != this.chart.hover {
                        this.chart.hover = hover;
                        this.chart_view.update(cx, |_, cx| cx.notify());
                    }
                }))
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if !inside && this.chart.hover.is_some() {
                        this.chart.hover = None;
                        this.chart_view.update(cx, |_, cx| cx.notify());
                    }
                })),
        );
        section
    }
}

/// .spark: a line over time on a sunk background; None breaks the line.
/// Like Sparkline.tsx, it shows the last 150 values.
pub fn sparkline(label: &'static str, values: Vec<Option<f32>>, max: Option<f32>, color: Hsla, height: f32) -> impl IntoElement {
    let values: Vec<Option<f32>> = values.iter().rev().take(150).rev().copied().collect();
    div().id(label).role(Role::Image).aria_label(label).w_full().h(px(height)).rounded(px(4.)).bg(c(BG_SUNK)).child(
        canvas(
            |_, _, _| (),
            move |b, _, window, _| {
                let n = values.len();
                if n < 2 {
                    return;
                }
                let top = max.unwrap_or_else(|| values.iter().flatten().copied().fold(1., f32::max)).max(1.);
                let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
                let mut path = PathBuilder::stroke(px(1.5));
                let mut pen = false;
                for (i, v) in values.iter().enumerate() {
                    let x = w * i as f32 / (n - 1) as f32;
                    match v {
                        Some(v) => {
                            let p = point(b.origin.x + px(x), b.origin.y + px(h - 2. - (v.min(top) / top) * (h - 4.)));
                            if pen {
                                path.line_to(p);
                            } else {
                                path.move_to(p);
                                pen = true;
                            }
                        }
                        None => pen = false,
                    }
                }
                if let Ok(p) = path.build() {
                    window.paint_path(p, color);
                }
            },
        )
        .size_full(),
    )
}
