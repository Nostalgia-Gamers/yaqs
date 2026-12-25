//! The server list: gpui-component's virtualized DataTable over the rows the
//! app builds on every update, styled like `table.servers` in src/ui.css.
//! Ported from src/components/ServerTable.tsx.

use crate::app::Yaqs;
use crate::model::{Dir, Row, SortKey, Status};
use crate::theme::*;
use crate::ui::{self, Dot};
use gpui_kit::assets::IconName;
use gpui_kit::component::table::{Column, TableDelegate, TableState};
use gpui_kit::component::{h_flex, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How long a row flash lasts.
pub const FLASH: Duration = Duration::from_millis(1600);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Col {
    Check,
    Status,
    Lock,
    Vac,
    Name,
    Addr,
    Map,
    Players,
    Ping,
    Game,
    Tags,
    Updated,
}

impl Col {
    fn from_key(k: &str) -> Option<Col> {
        Some(match k {
            "status" => Col::Status,
            "lock" => Col::Lock,
            "vac" => Col::Vac,
            "name" => Col::Name,
            "addr" => Col::Addr,
            "map" => Col::Map,
            "players" => Col::Players,
            "ping" => Col::Ping,
            "game" => Col::Game,
            "tags" => Col::Tags,
            "updated" => Col::Updated,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Col::Name => "Server",
            Col::Addr => "Address",
            Col::Map => "Map",
            Col::Players => "Players",
            Col::Ping => "Ping",
            Col::Game => "Game",
            Col::Tags => "Tags",
            Col::Updated => "Updated",
            _ => "",
        }
    }

    fn sort(self) -> Option<SortKey> {
        Some(match self {
            Col::Name => SortKey::Name,
            Col::Addr => SortKey::Addr,
            Col::Map => SortKey::Map,
            Col::Players => SortKey::Players,
            Col::Ping => SortKey::Ping,
            Col::Game => SortKey::Game,
            Col::Updated => SortKey::Updated,
            _ => return None,
        })
    }
}

/// The addresses being dragged onto a category, a tag or Favorites.
#[derive(Clone)]
pub struct DraggedServers(pub Vec<String>);

struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px_3().py_1().rounded_full().bg(c(BLUE)).text_color(c(WHITE)).text_sm().child(self.0.clone())
    }
}

pub struct ServerTable {
    pub rows: Vec<Row>,
    pub cols: Vec<Col>,
    pub sort: (SortKey, i8),
    /// The selection is by address, not row index: rows reorder on every
    /// update, and the table's own selection would scroll to follow them.
    pub selected: Option<SharedString>,
    pub checked: HashSet<SharedString>,
    /// Width the columns were laid out for; the HTML table sizes its columns
    /// from the width it gets (Server 45 %, Map 14 %), so this does too.
    pub width: f32,
    pub has_tags: bool,
    root: WeakEntity<Yaqs>,
}

impl ServerTable {
    pub fn new(root: WeakEntity<Yaqs>) -> Self {
        ServerTable {
            rows: vec![],
            cols: vec![],
            sort: (SortKey::Players, -1),
            selected: None,
            checked: HashSet::new(),
            width: 1200.,
            has_tags: false,
            root,
        }
    }

    pub fn set_columns(&mut self, keys: &[String]) {
        // Fixed order, like the headers array in ServerTable.tsx; the setting
        // only says which ones show.
        const ORDER: [&str; 11] = ["status", "lock", "vac", "name", "addr", "map", "players", "ping", "game", "tags", "updated"];
        self.cols = std::iter::once(Col::Check)
            .chain(ORDER.iter().filter(|k| keys.iter().any(|x| x == *k)).filter_map(|k| Col::from_key(k)))
            .collect();
    }

    /// Column widths as the browser lays out table.servers: fixed widths plus
    /// padding, percentages of the table, the name column taking what's left.
    fn width_of(&self, col: Col) -> f32 {
        let w = self.width;
        match col {
            // ui.css sets box-sizing: border-box, so these include padding.
            Col::Check => 28.,
            Col::Status => 22.,
            Col::Lock | Col::Vac => 20.,
            Col::Addr => 150.,
            Col::Map => (w * 0.14).max(110.),
            Col::Players => 170.,
            Col::Ping => 52.,
            Col::Game => 64.,
            Col::Tags => {
                if self.has_tags {
                    150.
                } else {
                    48.
                }
            }
            Col::Updated => 80.,
            Col::Name => {
                let others: f32 = self.cols.iter().filter(|c| **c != Col::Name).map(|c| self.width_of(*c)).sum();
                (w - others).max(w * 0.30).max(220.)
            }
        }
    }
}

impl TableDelegate for ServerTable {
    fn columns_count(&self, _: &App) -> usize {
        self.cols.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let col = self.cols[ix];
        let c = Column::new(format!("{col:?}"), col.label()).width(px(self.width_of(col))).resizable(false).movable(false);
        let pad = |l: f32, r: f32| Edges { left: px(l), right: px(r), top: px(0.), bottom: px(0.) };
        match col {
            Col::Check | Col::Status => c.paddings(pad(8., 0.)),
            Col::Lock | Col::Vac => c.paddings(pad(2., 2.)),
            _ => c.paddings(pad(8., 8.)),
        }
    }

    fn render_th(&mut self, ix: usize, _: &mut Window, _: &mut Context<TableState<Self>>) -> impl IntoElement {
        let col = self.cols[ix];
        let base = h_flex().size_full().text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(c(DIM));
        match col {
            Col::Check => {
                let all = !self.rows.is_empty() && self.rows.iter().all(|r| self.checked.contains(&r.addr));
                let root = self.root.clone();
                base.child(div().id("check-all").cursor_pointer().child(ui::checkbox(all)).on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let _ = root.update(cx, |r, cx| r.check_all(!all, cx));
                }))
                .into_any_element()
            }
            Col::Lock => base.justify_center().child(Icon::new(IconName::Lock).size(px(12.)).text_color(c(WARN))).into_any_element(),
            Col::Vac => base.justify_center().child(Icon::new(IconName::Shield).size(px(12.)).text_color(c(FAINT))).into_any_element(),
            Col::Status => base.into_any_element(),
            _ => {
                let Some(key) = col.sort() else { return base.child(col.label()).into_any_element() };
                let active = self.sort.0 == key;
                let dir = self.sort.1;
                let root = self.root.clone();
                base.when(col == Col::Ping, |d| d.justify_end())
                    .child(
                        h_flex()
                            .id(("th", ix))
                            .gap(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.text_color(c(TEXT)))
                            .child(col.label())
                            .when(active, |d| d.child(div().text_size(px(9.)).text_color(c(ACCENT)).child(if dir > 0 { "▲" } else { "▼" })))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                // Same column flips; a new one starts high-to-low
                                // for players and updated, A–Z for the rest.
                                let next = if active {
                                    -dir
                                } else if matches!(key, SortKey::Players | SortKey::Updated) {
                                    -1
                                } else {
                                    1
                                };
                                let _ = root.update(cx, |r, cx| r.set_sort(key, next, cx));
                            }),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_tr(&mut self, ix: usize, _: &mut Window, _: &mut Context<TableState<Self>>) -> Stateful<Div> {
        let row = &self.rows[ix];
        let addr = row.addr.to_string();
        let label: SharedString = row.name.clone();
        let root = self.root.clone();
        let click_addr = addr.clone();
        let selected = self.selected.as_ref() == Some(&row.addr);
        let dragged: Vec<String> = if self.checked.contains(&row.addr) {
            self.checked.iter().map(|a| a.to_string()).collect()
        } else {
            vec![addr]
        };
        let mut tr = div()
            .id(("row", ix))
            .relative()
            .on_click(move |ev, _, cx| {
                let a = click_addr.clone();
                let ctrl = ev.modifiers().control;
                let _ = root.update(cx, |r, cx| if ctrl { r.toggle_checked(&a, cx) } else { r.click_row(a, cx) });
            })
            .on_drag(DraggedServers(dragged), move |d, _, _, cx| {
                let l = if d.0.len() > 1 { format!("{} servers", d.0.len()).into() } else { label.clone() };
                cx.new(|_| DragPreview(l))
            });
        if self.checked.contains(&row.addr) {
            tr = tr.bg(c(BLUE).opacity(0.1));
        }
        if selected {
            tr = tr.bg(c(SELECT)).text_color(c(WHITE)).child(div().absolute().left_0().top_0().bottom_0().w(px(3.)).bg(c(BLUE)));
        }
        // Flash a row when its players, map or status change: the
        // flash-up/down/same keyframes, a 1.6 s ease-out fade. The app wakes
        // the table about 15 times a second while a fade runs (see
        // Yaqs::flash_ticker), rather than an animation asking for every vsync.
        if let Some((at, dir)) = row.change {
            let t = Instant::now().duration_since(at).as_secs_f32() / FLASH.as_secs_f32();
            if t < 1. {
                let (color, alpha) = match dir {
                    Dir::Up => (c(OK), 0.38),
                    Dir::Down => (c(BAD), 0.38),
                    Dir::Same => (c(BLUE), 0.35),
                };
                // CSS ease-out, close enough: 1 - (1 - t)^2.
                let eased = 1. - (1. - t) * (1. - t);
                tr = tr.child(div().absolute().inset_0().bg(color.opacity(alpha * (1. - eased))));
            }
        }
        tr
    }

    fn render_td(&mut self, ix: usize, col_ix: usize, _: &mut Window, _: &mut Context<TableState<Self>>) -> impl IntoElement {
        let row = &self.rows[ix];
        let sel = self.selected.as_ref() == Some(&row.addr);
        let dim = if sel { c(WHITE).opacity(0.85) } else { c(DIM) };
        let faint = if sel { c(WHITE).opacity(0.85) } else { c(FAINT) };
        let offline = row.status == Status::Offline;
        match self.cols[col_ix] {
            Col::Check => {
                let root = self.root.clone();
                let addr = row.addr.to_string();
                h_flex()
                    .size_full()
                    .child(div().id(("check", ix)).cursor_pointer().child(ui::checkbox(self.checked.contains(&row.addr))).on_click(
                        move |_, _, cx| {
                            cx.stop_propagation();
                            let a = addr.clone();
                            let _ = root.update(cx, |r, cx| r.toggle_checked(&a, cx));
                        },
                    ))
                    .into_any_element()
            }
            Col::Status => h_flex()
                .size_full()
                .child(ui::dot(match row.status {
                    Status::Waiting => Dot::Wait,
                    Status::Online => Dot::On,
                    Status::Offline => Dot::Off,
                }))
                .into_any_element(),
            Col::Lock => h_flex()
                .size_full()
                .justify_center()
                .when(row.password, |d| d.child(Icon::new(IconName::Lock).size(px(12.)).text_color(c(WARN))))
                .into_any_element(),
            Col::Vac => h_flex()
                .size_full()
                .justify_center()
                .when(row.vac, |d| d.child(Icon::new(IconName::Shield).size(px(12.)).text_color(c(FAINT)).opacity(0.75)))
                .into_any_element(),
            Col::Name => {
                let addr = row.addr.to_string();
                let root = self.root.clone();
                h_flex()
                    .size_full()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id(("fav", ix))
                            .flex_none()
                            .mr(px(6.))
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(if row.favorite { c(WARN) } else { c(FAINT).opacity(0.35) })
                            .child("★")
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let addr = addr.clone();
                                let _ = root.update(cx, |r, cx| r.toggle_favorite(&[addr], cx));
                            }),
                    )
                    .when_some(row.country.as_ref().and_then(|cc| ui::flag(cc, 16., 12.)), |d, f| d.child(f.mr(px(6.))))
                    .child(
                        div()
                            .flex_shrink(1.)
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .when(offline && !sel, |d| d.text_color(c(FAINT)))
                            .child(row.name.clone()),
                    )
                    .when_some(row.real_name.clone(), |d, n| {
                        d.child(div().ml(px(8.)).flex_shrink(1.).min_w_0().truncate().text_size(px(12.5)).text_color(faint).child(n))
                    })
                    .into_any_element()
            }
            Col::Addr => h_flex().size_full().font_family(ui::MONO).text_size(px(12.3)).text_color(dim).child(row.addr.clone()).into_any_element(),
            Col::Map => h_flex()
                .size_full()
                .min_w_0()
                .overflow_hidden()
                .when(offline && !sel, |d| d.text_color(c(FAINT)))
                .child(row.map.clone())
                .into_any_element(),
            Col::Players => {
                if row.status != Status::Online {
                    return h_flex()
                        .size_full()
                        .text_color(faint)
                        .when(row.status == Status::Offline, |d| d.child("offline"))
                        .into_any_element();
                }
                let fill = ((row.humans + row.bots) as f32 / row.max.max(1) as f32).min(1.0);
                let reserve = (row.public_slots < row.max).then(|| row.public_slots as f32 / row.max.max(1) as f32);
                h_flex()
                    .size_full()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .w(px(58.))
                            .flex_none()
                            .items_baseline()
                            .child(div().font_weight(FontWeight::BOLD).text_color(c(WHITE)).child(row.humans.to_string()))
                            .when(row.bots > 0, |d| d.child(div().ml(px(1.)).text_size(px(12.)).text_color(dim).child(format!("+{}", row.bots))))
                            .child(div().text_color(dim).child(format!("/{}", row.max))),
                    )
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w(px(40.))
                            .h(px(10.))
                            .rounded(px(2.))
                            .bg(if sel { c(0x000000).opacity(0.3) } else { c(BG_SUNK) })
                            .child(
                                div()
                                    .h_full()
                                    .rounded(px(2.))
                                    .w(relative(fill))
                                    .bg(if row.full { ui::full_grad() } else { ui::grad() }),
                            )
                            .when_some(reserve, |d, at| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top(px(-2.))
                                        .bottom(px(-2.))
                                        .left(relative(at))
                                        .ml(px(-1.))
                                        .w(px(2.))
                                        .rounded(px(1.))
                                        .bg(c(WARN)),
                                )
                            }),
                    )
                    .into_any_element()
            }
            Col::Ping => match row.ping {
                Some(p) => h_flex().size_full().justify_end().text_color(ping_color(p)).child(p.to_string()).into_any_element(),
                None => div().into_any_element(),
            },
            Col::Game => h_flex().size_full().text_color(dim).child(row.game.clone()).into_any_element(),
            Col::Tags => h_flex()
                .size_full()
                .gap(px(4.))
                .overflow_hidden()
                .children(row.tags.iter().map(|(name, color)| ui::chip(name.clone(), *color)))
                .into_any_element(),
            Col::Updated => h_flex()
                .size_full()
                .text_size(px(12.5))
                .text_color(faint)
                .child(if row.ts > 0 { crate::model::ago(row.ts, yaqs_core::poller::now_ms()) } else { String::new() })
                .into_any_element(),
        }
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let text = self.root.upgrade().map(|r| r.read(cx).empty_text()).unwrap_or_default();
        div().size_full().px(px(16.)).py(px(32.)).text_color(c(DIM)).child(text)
    }
}
