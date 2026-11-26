//! The server list: gpui-component's virtualized DataTable over the rows the
//! app builds on every update. Ported from src/components/ServerTable.tsx.

use crate::app::Yaqs;
use crate::model::{Dir, Row, SortKey, Status};
use crate::theme::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableState};
use gpui_kit::component::{h_flex, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq)]
enum Col {
    Status,
    Lock,
    Name,
    Addr,
    Map,
    Players,
    Ping,
    Game,
    Tags,
}

const COLS: [Col; 9] = [Col::Status, Col::Lock, Col::Name, Col::Addr, Col::Map, Col::Players, Col::Ping, Col::Game, Col::Tags];

/// The addresses being dragged onto a category, a tag or Favorites.
#[derive(Clone)]
pub struct DraggedServers(pub Vec<String>);

struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_full()
            .bg(c(BLUE))
            .text_color(c(0xffffff))
            .text_sm()
            .child(self.0.clone())
    }
}

pub struct ServerTable {
    pub rows: Vec<Row>,
    pub sort: (SortKey, i8),
    /// The selection is by address, not row index: rows reorder on every
    /// update, and the table's own selection would scroll to follow them.
    pub selected: Option<SharedString>,
    root: WeakEntity<Yaqs>,
}

impl ServerTable {
    pub fn new(root: WeakEntity<Yaqs>, sort: (SortKey, i8)) -> Self {
        ServerTable { rows: vec![], sort, selected: None, root }
    }

    fn sort_key(col: Col) -> Option<SortKey> {
        Some(match col {
            Col::Name => SortKey::Name,
            Col::Addr => SortKey::Addr,
            Col::Map => SortKey::Map,
            Col::Players => SortKey::Players,
            Col::Ping => SortKey::Ping,
            Col::Game => SortKey::Game,
            _ => return None,
        })
    }
}

fn dot(status: Status) -> Div {
    let color = match status {
        Status::Waiting => c(FAINT),
        Status::Online => c(OK),
        Status::Offline => c(BAD),
    };
    div().size(px(8.)).rounded_full().bg(color)
}

impl TableDelegate for ServerTable {
    fn columns_count(&self, _: &App) -> usize {
        COLS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let col = COLS[ix];
        let (key, name, width) = match col {
            Col::Status => ("status", "", 30.),
            Col::Lock => ("lock", "", 28.),
            Col::Name => ("name", "Server", 380.),
            Col::Addr => ("addr", "Address", 170.),
            Col::Map => ("map", "Map", 130.),
            Col::Players => ("players", "Players", 140.),
            Col::Ping => ("ping", "Ping", 64.),
            Col::Game => ("game", "Game", 76.),
            Col::Tags => ("tags", "Tags", 160.),
        };
        let mut c = Column::new(key, name).width(px(width));
        if matches!(col, Col::Status | Col::Lock) {
            c = c.resizable(false).p_0().text_center();
        }
        if let Some(k) = Self::sort_key(col) {
            c = if self.sort.0 == k {
                if self.sort.1 < 0 { c.descending() } else { c.ascending() }
            } else {
                c.sortable()
            };
        }
        if matches!(col, Col::Players | Col::Ping) {
            c = c.text_right();
        }
        c
    }

    fn perform_sort(&mut self, ix: usize, sort: ColumnSort, _: &mut Window, cx: &mut Context<TableState<Self>>) {
        let Some(key) = Self::sort_key(COLS[ix]) else { return };
        let dir = match sort {
            ColumnSort::Ascending => 1,
            ColumnSort::Descending => -1,
            ColumnSort::Default => {
                // Back to the default order: most players first.
                self.sort = (SortKey::Players, -1);
                let root = self.root.clone();
                cx.defer(move |cx| {
                    let _ = root.update(cx, |r, cx| r.set_sort(SortKey::Players, -1, cx));
                });
                return;
            }
        };
        self.sort = (key, dir);
        let root = self.root.clone();
        // The root rebuilds the rows and pushes them back into this table, so
        // it must run after this update of the table returns.
        cx.defer(move |cx| {
            let _ = root.update(cx, |r, cx| r.set_sort(key, dir, cx));
        });
    }

    fn render_tr(&mut self, ix: usize, _: &mut Window, _: &mut Context<TableState<Self>>) -> Stateful<Div> {
        let row = &self.rows[ix];
        let addr = row.addr.to_string();
        let label: SharedString = row.name.clone();
        let root = self.root.clone();
        let click_addr = addr.clone();
        let mut tr = div()
            .id(("row", ix))
            .on_click(move |_, _, cx| {
                let a = click_addr.clone();
                let _ = root.update(cx, |r, cx| r.select(Some(a), cx));
            })
            .on_drag(DraggedServers(vec![addr]), move |_, _, _, cx| {
                let l = label.clone();
                cx.new(|_| DragPreview(l))
            });
        if self.selected.as_ref() == Some(&row.addr) {
            tr = tr.bg(c(SELECT)).border_l_2().border_color(c(BLUE));
        }
        // Flash a row when its players, map or status change, fading out over 2 s.
        if let Some((at, dir)) = row.change {
            let t = Instant::now().duration_since(at).as_secs_f32();
            if t < 2.0 {
                let base = match dir {
                    Dir::Up => c(OK),
                    Dir::Down => c(BAD),
                    Dir::Same => c(BLUE),
                };
                tr = tr.bg(base.opacity(0.22 * (1.0 - t / 2.0)));
            }
        }
        if row.status == Status::Offline {
            tr = tr.opacity(0.55);
        }
        tr
    }

    fn render_td(&mut self, ix: usize, col_ix: usize, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let row = &self.rows[ix];
        match COLS[col_ix] {
            Col::Status => h_flex().size_full().justify_center().child(dot(row.status)).into_any_element(),
            Col::Lock => h_flex()
                .size_full()
                .justify_center()
                .text_color(c(DIM))
                .when(row.password, |d| d.child(Icon::new(IconName::Lock).xsmall()))
                .into_any_element(),
            Col::Name => {
                let addr = row.addr.to_string();
                let root = self.root.clone();
                h_flex()
                    .gap_2()
                    .min_w_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id(("fav", ix))
                            .flex_none()
                            .cursor_pointer()
                            .text_color(if row.favorite { c(WARN) } else { c(LINE) })
                            .hover(|s| s.text_color(c(WARN)))
                            .child(Icon::new(IconName::Star).xsmall())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let addr = addr.clone();
                                let _ = root.update(cx, |r, cx| r.toggle_favorite(&[addr], cx));
                            }),
                    )
                    .when_some(row.country.clone(), |d, cc| {
                        d.child(
                            div()
                                .flex_none()
                                .px(px(3.))
                                .rounded(px(3.))
                                .bg(c(LINE))
                                .text_color(c(DIM))
                                .text_xs()
                                .child(cc),
                        )
                    })
                    .child(div().truncate().child(row.name.clone()))
                    .when_some(row.real_name.clone(), |d, n| d.child(div().truncate().text_color(c(FAINT)).text_sm().child(n)))
                    .into_any_element()
            }
            Col::Addr => div().font_family(cx.theme_mono()).text_sm().text_color(c(DIM)).child(row.addr.clone()).into_any_element(),
            Col::Map => div().truncate().child(row.map.clone()).into_any_element(),
            Col::Players => {
                if row.status != Status::Online {
                    return h_flex()
                        .justify_end()
                        .text_color(c(FAINT))
                        .when(row.status == Status::Offline, |d| d.child("offline"))
                        .into_any_element();
                }
                let fill = ((row.humans + row.bots) as f32 / row.max.max(1) as f32).min(1.0);
                let reserve = (row.public_slots < row.max).then(|| row.public_slots as f32 / row.max.max(1) as f32);
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        h_flex()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(row.humans.to_string()))
                            .when(row.bots > 0, |d| d.child(div().text_color(c(FAINT)).text_sm().child(format!("+{}", row.bots))))
                            .child(div().text_color(c(FAINT)).text_sm().child(format!("/{}", row.max))),
                    )
                    .child(
                        div()
                            .relative()
                            .w(px(46.))
                            .h(px(5.))
                            .rounded_full()
                            .bg(c(LINE))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(relative(fill))
                                    .bg(if row.full { c(WARN) } else { c(BLUE) }),
                            )
                            .when_some(reserve, |d, at| {
                                d.child(div().absolute().top(px(-2.)).left(relative(at)).w(px(1.)).h(px(9.)).bg(c(TEXT)))
                            }),
                    )
                    .into_any_element()
            }
            Col::Ping => match row.ping {
                Some(p) => div().text_color(ping_color(p)).child(p.to_string()).into_any_element(),
                None => div().into_any_element(),
            },
            Col::Game => div().text_color(c(DIM)).child(row.game.clone()).into_any_element(),
            Col::Tags => h_flex()
                .gap_1()
                .overflow_hidden()
                .children(row.tags.iter().map(|(name, color)| {
                    div().px_2().rounded_full().bg(*color).text_color(c(BG_DEEP)).text_xs().child(name.clone())
                }))
                .into_any_element(),
        }
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let text = self.root.upgrade().map(|r| r.read(cx).empty_text()).unwrap_or_default();
        h_flex().size_full().justify_center().text_color(c(DIM)).child(text)
    }
}

trait MonoFont {
    fn theme_mono(&self) -> SharedString;
}

impl<T> MonoFont for Context<'_, T> {
    fn theme_mono(&self) -> SharedString {
        use gpui_kit::component::ActiveTheme;
        self.theme().mono_font_family.clone()
    }
}
