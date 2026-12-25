//! Views, categories, tags and the pages. Ported from
//! src/components/Sidebar.tsx, styled after .sidebar in src/ui.css.

use crate::app::Yaqs;
use crate::i18n::t;
use crate::model::*;
use crate::model::View;
use crate::table::DraggedServers;
use crate::theme::*;
use crate::ui::{self, DISPLAY};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashMap;

impl Yaqs {
    /// The name box of a category being edited.
    fn category_input(&mut self, cat: &Category, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<InputState>> {
        let map = self.cat_inputs.as_mut()?;
        if !map.contains_key(&cat.id) {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(cat.name.clone()));
            let id = cat.id.clone();
            let sub = cx.subscribe(&input, move |this, input, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    let name = input.read(cx).value().to_string();
                    if let Some(c) = this.state.categories.iter_mut().find(|c| c.id == id && c.name != name) {
                        c.name = name;
                        this.changed(cx);
                    }
                }
            });
            map.insert(cat.id.clone(), (input, sub));
        }
        map.get(&cat.id).map(|(i, _)| i.clone())
    }

    fn render_category_editor(&mut self, i: usize, cat: &Category, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = t();
        let last = self.state.categories.len() - 1;
        let input = self.category_input(cat, window, cx);
        let id = |what: &str| SharedString::from(format!("cat-{what}-{}", cat.id));
        let swatches = h_flex().gap(px(4.)).children(SWATCHES.iter().map(|sw| {
            let on = cat.color == *sw;
            let cat_id = cat.id.clone();
            div()
                .id(id(sw))
                .size(px(18.))
                .rounded_full()
                .border_2()
                .border_color(if on { c(TEXT) } else { hex(sw) })
                .bg(hex(sw))
                .cursor_pointer()
                .tooltip(ui::tip((t.sb_color)(sw)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(c) = this.state.categories.iter_mut().find(|c| c.id == cat_id) {
                        c.color = sw.to_string();
                    }
                    this.changed(cx);
                }))
        }));
        let arrow = |what: &str, text: &'static str, label: &'static str, delta: i32, off: bool, cx: &mut Context<Self>| {
            let cat_id = cat.id.clone();
            ui::disabled(ui::btn_ghost(id(what), text).w(px(30.)).px_0().justify_center().tooltip(ui::tip(label)), off).when(!off, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.state.move_category(&cat_id, delta);
                    this.changed(cx);
                }))
            })
        };
        let up = arrow("up", "↑", t.sb_move_up, -1, i == 0, cx);
        let down = arrow("down", "↓", t.sb_move_down, 1, i == last, cx);
        let (cat_id, name) = (cat.id.clone(), cat.name.clone());
        v_flex()
            .px(px(8.))
            .py(px(6.))
            .gap(px(6.))
            .border_b_1()
            .border_color(c(LINE_DARK))
            .children(input.map(|i| ui::field().w_full().child(ui::input(&i).aria_label(t.sb_cat_name))))
            .child(swatches)
            .child(h_flex().gap(px(4.)).child(up).child(down).child(ui::btn_ghost(id("delete"), t.delete).text_color(c(BAD)).on_click(cx.listener(
                move |this, _, window, cx| {
                    let cat_id = cat_id.clone();
                    this.confirm((t.sb_delete_cat)(&name), t.delete, window, cx, move |this, _, cx| {
                        this.state.delete_category(&cat_id);
                        this.changed(cx);
                    });
                },
            ))))
            .into_any_element()
    }

    pub fn render_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = t();
        let view = self.state.view.clone();
        let editing = self.cat_inputs.is_some();

        // .sidebar .item
        let item = |id: SharedString, active: bool| {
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
                .tab_index(0)
                .focus_visible(|s| s.border_color(c(ACCENT)))
                .when(active, |d| {
                    d.bg(c(SELECT))
                        .text_color(c(WHITE))
                        .child(div().absolute().left(px(-1.)).top(px(-1.)).bottom(px(-1.)).w(px(3.)).rounded_l(px(8.)).bg(c(BLUE)))
                })
                .when(!active, |d| d.hover(|s| s.bg(c(BG))))
        };
        let label = |s: SharedString| div().flex_1().min_w_0().truncate().child(s);
        let count = |v: usize, active: bool| div().text_size(px(12.5)).text_color(if active { c(WHITE).opacity(0.8) } else { c(FAINT) }).child(v.to_string());
        let badge = |s: String, active: bool| {
            div().text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).text_color(if active { c(WHITE) } else { c(ACCENT) }).child(s)
        };
        let bar = |color: Hsla| div().w(px(4.)).h(px(16.)).flex_none().rounded(px(2.)).bg(color);
        let drop_style = |s: StyleRefinement, _: &DraggedServers, _: &mut Window, _: &mut App| s.border_color(c(ACCENT)).bg(c(BG));
        // .sidebar .head
        let head = |text: &'static str| {
            h_flex().justify_between().px(px(8.)).pt(px(6.)).pb(px(4.)).text_size(px(12.5)).font_weight(FontWeight::MEDIUM).text_color(c(FAINT)).child(text)
        };
        let section = || v_flex().mt(px(10.));

        let mut cats = section().child(head(t.sb_categories).child(
            ui::small(ui::btn_ghost("edit-cats", if editing { t.done } else { t.sb_edit })).h(px(22.)).px(px(8.)).text_color(c(TEXT)).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cat_inputs = if this.cat_inputs.is_some() { None } else { Some(HashMap::new()) };
                    cx.notify();
                },
            )),
        ));
        for (i, cat) in self.state.categories.clone().into_iter().enumerate() {
            if editing {
                cats = cats.child(self.render_category_editor(i, &cat, window, cx));
                continue;
            }
            let (n, players) = self.totals.categories.get(&cat.id).copied().unwrap_or_default();
            let v = View::Category { id: cat.id.clone() };
            let active = view == v;
            let id = cat.id.clone();
            cats = cats.child(
                item(format!("cat-{}", cat.id).into(), active)
                    .tooltip(ui::tip((t.sb_summary)(players as usize, n)))
                    .child(bar(hex(&cat.color)))
                    .child(label(cat.name.into()))
                    .when(players > 0, |d| d.child(badge(players.to_string(), active)))
                    .child(count(n, active))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, Some(id.clone()), cx)))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(v.clone(), cx))),
            );
        }
        if self.totals.uncategorized > 0 && !editing {
            let active = view == View::Uncategorized;
            cats = cats.child(
                item("uncat".into(), active)
                    .child(bar(c(FAINT)))
                    .child(label(t.uncategorized.into()).text_color(c(DIM)))
                    .child(count(self.totals.uncategorized, active))
                    .drag_over::<DraggedServers>(drop_style)
                    .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.move_to_category(&d.0, None, cx)))
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Uncategorized, cx))),
            );
        }
        cats = cats.child(div().pt(px(4.)).pl(px(2.)).child(ui::input(&self.new_category).h(px(28.)).aria_label(t.sb_new_category_aria)));

        let tags = h_flex().flex_wrap().gap(px(6.)).px(px(8.)).py(px(4.)).children(self.state.tags.clone().into_iter().map(|tag| {
            let active = view == View::Tag { name: tag.name.clone() };
            let (n1, n2, n3) = (tag.name.clone(), tag.name.clone(), tag.name.clone());
            h_flex()
                .gap(px(2.))
                .child(
                    div()
                        .id(SharedString::from(format!("tag-{}", tag.name)))
                        .rounded_full()
                        .border_2()
                        .border_color(if active { c(TEXT) } else { c(BG_SUNK).opacity(0.) })
                        .cursor_pointer()
                        .child(ui::chip(tag.name.clone(), hex(&tag.color)))
                        .drag_over::<DraggedServers>(|s, _, _, _| s.border_color(c(ACCENT)))
                        .on_drop(cx.listener(move |this, d: &DraggedServers, _, cx| this.add_tag(&d.0, &n1, cx)))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_view(View::Tag { name: n2.clone() }, cx))),
                )
                .when(editing, |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("tag-x-{}", tag.name)))
                            .px(px(2.))
                            .text_color(c(FAINT))
                            .cursor_pointer()
                            .hover(|s| s.text_color(c(TEXT)))
                            .tooltip(ui::tip((t.sb_delete_tag)(&tag.name)))
                            .child("✕")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.delete_tag(&n3);
                                this.changed(cx);
                            })),
                    )
                })
        }));

        let mut browse = section().child(head(t.sb_find_servers)).child(
            item("browse".into(), view == View::Browse { search: None })
                .child(label(t.sb_browse.into()))
                .on_click(cx.listener(|this, _, window, cx| this.open_browse(None, window, cx))),
        );
        for q in self.state.saved_searches.clone() {
            let active = view == View::Browse { search: Some(q.id.clone()) };
            browse = browse.child(
                item(format!("search-{}", q.id).into(), active)
                    .pl(px(20.))
                    .text_size(px(13.5))
                    .child(label(q.name.into()))
                    .on_click(cx.listener(move |this, _, window, cx| this.open_browse(Some(q.id.clone()), window, cx))),
            );
        }

        let (on_buddies, on_alerts) = (view == View::Buddies, view == View::Alerts);
        let watch = section()
            .child(head(t.sb_watch))
            .child(
                item("buddies".into(), on_buddies)
                    .child(label(t.view_buddies.into()))
                    .when(self.totals.buddies_online > 0, |d| d.child(badge((t.sb_online)(self.totals.buddies_online), on_buddies)))
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Buddies, cx))),
            )
            .child(
                item("alerts".into(), on_alerts)
                    .child(label(t.view_alerts.into()))
                    .when(!self.log.is_empty(), |d| d.child(count(self.log.len(), on_alerts)))
                    .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Alerts, cx))),
            );

        let logo = div()
            .size(px(34.))
            .flex_none()
            .rounded(px(9.))
            .bg(ui::grad())
            .shadow(vec![BoxShadow { color: c(BLUE).opacity(0.8), offset: point(px(0.), px(8.)), blur_radius: px(24.), spread_radius: px(-10.), inset: false }])
            .flex()
            .items_center()
            .justify_center()
            .font_family(DISPLAY)
            .text_size(px(22.))
            .font_weight(FontWeight::EXTRA_BOLD)
            .text_color(c(WHITE))
            .child("Y");
        let brand = h_flex().gap(px(10.)).pt(px(4.)).px(px(8.)).pb(px(14.)).child(logo).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(ui::heading(21., "YAQS").line_height(relative(1.1)).font_weight(FontWeight::EXTRA_BOLD))
                .child(div().text_size(px(12.5)).text_color(c(DIM)).child((t.sb_summary)(self.totals.players as usize, self.totals.servers))),
        );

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
            .child(brand)
            .child(
                section()
                    .child(
                        item("all".into(), view == View::All)
                            .child(label(t.view_all.into()))
                            .child(count(self.totals.servers, view == View::All))
                            .on_click(cx.listener(|this, _, _, cx| this.set_view(View::All, cx))),
                    )
                    .child(
                        item("favs".into(), view == View::Favorites)
                            .child(label(format!("★ {}", t.view_favorites).into()))
                            .child(count(self.totals.favorites, view == View::Favorites))
                            .drag_over::<DraggedServers>(drop_style)
                            .on_drop(cx.listener(|this, d: &DraggedServers, _, cx| this.set_favorite(&d.0, Some(true), cx)))
                            .on_click(cx.listener(|this, _, _, cx| this.set_view(View::Favorites, cx))),
                    ),
            )
            .child(cats)
            .when(!self.state.tags.is_empty(), |d| d.child(section().child(head(t.sb_tags)).child(tags)))
            .child(browse)
            .child(watch)
    }
}
