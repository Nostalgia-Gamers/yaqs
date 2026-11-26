//! The players-over-time histogram under the list and the detail sparklines.
//! Ported from src/components/PlayersChart.tsx and Sparkline.tsx.

use crate::app::Yaqs;
use crate::theme::*;
use chrono::{Local, TimeZone};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use yaqs_core::history::Chart;

pub const WINDOWS: [u64; 7] = [600, 1800, 3600, 4 * 3600, 12 * 3600, 24 * 3600, 3 * 24 * 3600];
pub const BARS: usize = 60;
const HEIGHT: f32 = 96.;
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
    let step = [1., 2., 2.5, 5., 10.]
        .iter()
        .map(|m| m * pow)
        .find(|s| *s >= want && s.fract() == 0.)
        .unwrap_or(10. * pow)
        .max(1.);
    ((v / step).ceil() * step).max(step).pipe(|max| (max, step))
}

trait Pipe: Sized {
    fn pipe<R>(self, f: impl FnOnce(Self) -> R) -> R {
        f(self)
    }
}
impl<T> Pipe for T {}

fn win_label(s: u64) -> String {
    if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86400 {
        format!("{}h", s / 3600)
    } else {
        format!("{}d", s / 86400)
    }
}

fn clock(ms: u64, with_day: bool) -> String {
    match Local.timestamp_millis_opt(ms as i64).single() {
        Some(t) if with_day => t.format("%a %H:%M").to_string(),
        Some(t) => t.format("%H:%M").to_string(),
        None => String::new(),
    }
}

impl Yaqs {
    /// Refetches the totals when the view or window changed, or about once
    /// per bar (5 s to 1 min).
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
        let every = (win as f64 / BARS as f64).clamp(5., 60.);
        self.chart.due = Instant::now() + Duration::from_secs_f64(every);
    }

    pub fn render_chart(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.state.settings.chart_open;
        let win = self.state.settings.chart_window;
        let data = self.chart.data.as_ref();
        let vals: Vec<f32> = data.map(|d| d.values.iter().flatten().copied().collect()).unwrap_or_default();
        // "Now" is the live total, like the sidebar, not the last bar's average.
        let live_now: u32 = self.view_addrs().iter().filter_map(|a| self.live.humans(a)).sum();
        let stats = (!vals.is_empty()).then(|| {
            let peak = data.map_or(0, |d| d.highs.iter().flatten().copied().max().unwrap_or(0)).max(live_now);
            let avg = (vals.iter().sum::<f32>() / vals.len() as f32).round() as u32;
            let (max, step) = nice_scale(vals.iter().copied().fold(0., f32::max));
            (live_now, peak, avg, max, step)
        });

        let hover_text = self.chart.hover.zip(data).map(|(i, d)| {
            let from = d.start + i as u64 * d.bucket;
            let day = win > 86400;
            let when = format!("{}–{}", clock(from, day), clock(from + d.bucket, day));
            match (d.values.get(i).copied().flatten(), d.lows.get(i).copied().flatten(), d.highs.get(i).copied().flatten()) {
                (Some(v), Some(lo), Some(hi)) => format!("{when}: {} players avg ({lo}–{hi})", v.round()),
                (Some(v), _, _) => format!("{when}: {} players avg", v.round()),
                _ => format!("{when}: no data"),
            }
        });

        let stat = |label: &'static str, v: u32| {
            h_flex().gap_1().child(div().text_color(c(FAINT)).text_sm().child(label)).child(div().font_weight(FontWeight::SEMIBOLD).child(v.to_string()))
        };

        let head = h_flex()
            .gap_4()
            .h(px(30.))
            .child(
                div()
                    .id("chart-toggle")
                    .cursor_pointer()
                    .text_color(c(DIM))
                    .hover(|s| s.text_color(c(TEXT)))
                    .child(if open { "▾ Players over time" } else { "▸ Players over time" })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.settings.chart_open = !this.state.settings.chart_open;
                        this.save();
                        cx.notify();
                    })),
            )
            .when_some(stats, |d, (now, peak, avg, _, _)| {
                d.child(stat("Now", now)).child(stat("Peak", peak)).when(open, |d| d.child(stat("Avg", avg)))
            })
            .when_some(hover_text.filter(|_| open), |d, t| d.child(div().text_sm().text_color(c(ACCENT)).child(t)))
            .child(div().flex_1())
            .when(open, |d| {
                d.child(h_flex().gap_1().children(WINDOWS.iter().map(|&s| {
                    let b = Button::new(("win", s as usize)).xsmall().label(win_label(s));
                    let b = if s == win { b.primary() } else { b.ghost() };
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.state.settings.chart_window = s;
                        this.refresh_chart(true);
                        this.save();
                        cx.notify();
                    }))
                })))
            });

        let mut section = v_flex().flex_none().px_3().pb_1().border_t_1().border_color(c(LINE)).bg(c(BG_DEEP)).child(head);
        if !open {
            return section;
        }
        let Some(d) = data else { return section };
        let (max, step) = stats.map(|s| (s.3, s.4)).unwrap_or((4., 1.));
        let plot_h = HEIGHT - PAD_T - PAD_B;
        let y_of = move |v: f32| PAD_T + plot_h - (v / max) * plot_h;
        let ticks: Vec<f32> = (0..=((max / step).round() as usize)).map(|i| i as f32 * step).collect();
        let values = d.values.clone();
        let hover = self.chart.hover;
        let bounds_cell = self.chart.bounds.clone();
        let n = values.len().max(1);

        let plot = canvas(
            move |b, _, _| {
                bounds_cell.set(b);
            },
            move |b, _, window, _| {
                let o = b.origin;
                let w = f32::from(b.size.width);
                let plot_w = w - PAD_L - PAD_R;
                for t in &ticks {
                    let y = y_of(*t);
                    let color = if *t == 0. { c(LINE) } else { c(LINE_DARK) };
                    window.paint_quad(fill(Bounds::new(point(o.x + px(PAD_L), o.y + px(y)), size(px(plot_w), px(1.))), color));
                }
                let gap = if plot_w / n as f32 > 5. { 2. } else { 1. };
                let bar_w = ((plot_w - gap * (n as f32 - 1.)) / n as f32).max(1.);
                for (i, v) in values.iter().enumerate() {
                    let Some(v) = v.filter(|v| *v > 0.) else { continue };
                    let h = ((v / max) * plot_h).max(1.);
                    let x = PAD_L + i as f32 * (bar_w + gap);
                    let top = PAD_T + plot_h - h;
                    let r = 2f32.min(bar_w / 2.).min(h);
                    let color = if hover == Some(i) { c(ACCENT) } else { c(BLUE) };
                    window.paint_quad(
                        fill(Bounds::new(point(o.x + px(x), o.y + px(top)), size(px(bar_w), px(h))), color).corner_radii(Corners {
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

        let label = |s: String| div().text_xs().text_color(c(FAINT)).child(s);
        let with_day = win > 86400;
        let xs: Vec<String> = [0, n / 3, 2 * n / 3].iter().map(|i| clock(d.start + *i as u64 * d.bucket, with_day)).collect();

        section = section.child(
            div()
                .id("chart-plot")
                .relative()
                .w_full()
                .h(px(HEIGHT))
                .child(plot)
                .children(
                    stats
                        .map(|_| (0..=((max / step).round() as usize)).map(|i| i as f32 * step).collect::<Vec<_>>())
                        .unwrap_or_default()
                        .into_iter()
                        .map(|t| {
                            div()
                                .absolute()
                                .left_0()
                                .w(px(PAD_L - 6.))
                                .top(px(y_of(t) - 8.))
                                .flex()
                                .justify_end()
                                .child(label(format!("{}", t.round())))
                        }),
                )
                .child(
                    h_flex()
                        .absolute()
                        .bottom_0()
                        .left(px(PAD_L))
                        .right(px(PAD_R))
                        .justify_between()
                        .children(xs.into_iter().map(label))
                        .child(label("now".into())),
                )
                .when(stats.is_none(), |d| {
                    d.child(div().absolute().size_full().flex().items_center().justify_center().text_color(c(FAINT)).child("No history yet"))
                })
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let b = this.chart.bounds.get();
                    let plot_w = f32::from(b.size.width) - PAD_L - PAD_R;
                    let x = f32::from(ev.position.x - b.origin.x) - PAD_L;
                    let i = (x / plot_w * n as f32).floor();
                    let hover = (x >= 0. && i < n as f32).then_some(i as usize);
                    if hover != this.chart.hover {
                        this.chart.hover = hover;
                        cx.notify();
                    }
                }))
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if !inside {
                        this.chart.hover = None;
                        cx.notify();
                    }
                })),
        );
        section
    }
}

/// A line over time; None breaks the line (no reply).
pub fn sparkline(values: Vec<Option<f32>>, max: Option<f32>, color: Hsla, height: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            let n = values.len();
            if n < 2 {
                return;
            }
            let top = max.unwrap_or_else(|| values.iter().flatten().copied().fold(0., f32::max)).max(1.);
            let (w, h) = (f32::from(b.size.width), f32::from(b.size.height) - 2.);
            let mut path = PathBuilder::stroke(px(1.5));
            let mut drawing = false;
            for (i, v) in values.iter().enumerate() {
                let x = w * i as f32 / (n - 1) as f32;
                match v {
                    Some(v) => {
                        let p = point(b.origin.x + px(x), b.origin.y + px(1. + h - h * (v / top).min(1.)));
                        if drawing {
                            path.line_to(p);
                        } else {
                            path.move_to(p);
                            drawing = true;
                        }
                    }
                    None => drawing = false,
                }
            }
            if let Ok(p) = path.build() {
                window.paint_path(p, color);
            }
        },
    )
    .w_full()
    .h(px(height))
}
