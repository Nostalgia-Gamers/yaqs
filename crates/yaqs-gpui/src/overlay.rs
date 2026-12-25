//! Everything that floats over the window: menus and selects (one popup system
//! for the right-click menu, Options and every <select>), dialogs, questions,
//! tag suggestions and toasts. Ported from ContextMenu.tsx, OptionsMenu.tsx,
//! Dialog.tsx and Toasts.tsx, styled after .ctx, .dialog and .toasts.

use crate::app::Yaqs;
use crate::i18n::{self, t};
use crate::model::*;
use crate::theme::*;
use crate::ui;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Icon};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub type Act = Rc<dyn Fn(&mut Yaqs, &mut Window, &mut Context<Yaqs>)>;
type Answer = Rc<dyn Fn(&mut Yaqs, String, &mut Window, &mut Context<Yaqs>)>;
type PickCategory = Rc<dyn Fn(&mut Yaqs, Option<String>, &mut Context<Yaqs>)>;

pub fn act(f: impl Fn(&mut Yaqs, &mut Window, &mut Context<Yaqs>) + 'static) -> Act {
    Rc::new(f)
}

/// Where selects and tag fields were last painted, by id.
pub type Anchors = Rc<RefCell<HashMap<SharedString, Bounds<Pixels>>>>;

pub enum Item {
    Title(SharedString),
    Line,
    Do { label: SharedString, checked: Option<bool>, swatch: Option<Hsla>, danger: bool, run: Act },
    Sub { label: SharedString, items: Vec<Item> },
}

impl Item {
    pub fn new(label: impl Into<SharedString>, run: Act) -> Item {
        Item::Do { label: label.into(), checked: None, swatch: None, danger: false, run }
    }

    pub fn swatch(label: impl Into<SharedString>, color: Hsla, run: Act) -> Item {
        Item::Do { label: label.into(), checked: None, swatch: Some(color), danger: false, run }
    }

    pub fn checked(label: impl Into<SharedString>, on: bool, run: Act) -> Item {
        Item::Do { label: label.into(), checked: Some(on), swatch: None, danger: false, run }
    }

    fn can_focus(&self) -> bool {
        matches!(self, Item::Do { .. } | Item::Sub { .. })
    }
}

pub struct Popup {
    /// The select it belongs to, or "" for a menu.
    pub id: SharedString,
    pub at: Point<Pixels>,
    /// Opens leftwards from `at` (the Options menu), submenus too.
    pub leftwards: bool,
    pub min_width: f32,
    pub items: Vec<Item>,
    /// Highlighted item, and the one inside the open submenu.
    pub active: Option<usize>,
    pub sub: Option<Option<usize>>,
    pub scroll: ScrollHandle,
}

/// A yes/no question, or one that asks for a line of text.
pub struct Ask {
    text: SharedString,
    ok: SharedString,
    danger: bool,
    input: Option<Entity<InputState>>,
    run: Answer,
    _sub: Option<Subscription>,
}

#[derive(Clone)]
pub struct Toast {
    pub id: u64,
    pub title: SharedString,
    pub body: SharedString,
    pub addr: Option<String>,
    pub ts: u64,
}

/// One entry of a select.
pub struct Choice {
    pub value: String,
    pub label: SharedString,
    /// An <optgroup> label rather than a choice.
    pub group: bool,
}

pub fn choice(value: impl ToString, label: impl Into<SharedString>) -> Choice {
    Choice { value: value.to_string(), label: label.into(), group: false }
}

pub fn group(label: impl Into<SharedString>) -> Choice {
    Choice { value: String::new(), label: label.into(), group: true }
}

/// Which "Add tag" box a tag goes to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TagBox {
    /// The bar over the table: the checked servers.
    Checked,
    /// The detail panel's server.
    Detail,
    /// The bulk edit dialog.
    Bulk,
}

impl TagBox {
    fn anchor(self) -> SharedString {
        format!("tagbox-{self:?}").into()
    }
}

impl Yaqs {
    /// Remembers where the parent element is painted, for a popup under it.
    fn anchor(&self, id: SharedString) -> impl IntoElement {
        let anchors = self.anchors.clone();
        canvas(
            move |b, _, _| {
                anchors.borrow_mut().insert(id.clone(), b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// A <select>. `value` picks the label shown; `pick` gets the new one.
    pub fn select_box(
        &self,
        id: impl Into<SharedString>,
        value: &str,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Yaqs, String, &mut Window, &mut Context<Yaqs>) + 'static,
    ) -> Stateful<Div> {
        let id: SharedString = id.into();
        let label = choices.iter().find(|c| !c.group && c.value == value).map(|c| c.label.clone()).unwrap_or_default();
        let value = value.to_string();
        let choices = Rc::new(choices);
        let pick = Rc::new(pick);
        let open = self.popup.as_ref().is_some_and(|p| p.id == id);
        ui::field()
            .id(id.clone())
            .role(Role::ComboBox)
            .aria_value(label.clone())
            .aria_expanded(open)
            .relative()
            .px(px(10.))
            .gap(px(6.))
            .cursor_pointer()
            .tab_index(0)
            .focus_visible(|s| s.border_color(c(ACCENT)))
            .when(open, |d| d.border_color(c(BLUE)))
            .child(self.anchor(id.clone()))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(Icon::new(IconName::ChevronDown).size(px(13.)).text_color(c(FAINT)))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The mouse press that got here already closed this popup.
                if this.popup_closed.take().is_some_and(|(was, at)| was == id && at.elapsed() < Duration::from_millis(400)) {
                    return;
                }
                let Some(b) = this.anchors.borrow().get(&id).copied() else { return };
                let mut active = None;
                let items: Vec<Item> = choices
                    .iter()
                    .enumerate()
                    .map(|(i, ch)| {
                        if ch.group {
                            return Item::Title(ch.label.clone());
                        }
                        if ch.value == value {
                            active = Some(i);
                        }
                        let (pick, v) = (pick.clone(), ch.value.clone());
                        Item::checked(ch.label.clone(), ch.value == value, act(move |this, w, cx| pick(this, v.clone(), w, cx)))
                    })
                    .collect();
                let at = point(b.origin.x, b.origin.y + b.size.height + px(4.));
                this.open_popup(Popup { id: id.clone(), at, leftwards: false, min_width: b.size.width.into(), items, active, sub: None, scroll: ScrollHandle::new() }, window, cx);
                if let (Some(p), Some(i)) = (&this.popup, active) {
                    p.scroll.scroll_to_item(i);
                }
            }))
    }

    pub fn category_choices(&self) -> Vec<Choice> {
        self.state.categories.iter().map(|c| choice(&c.id, c.name.clone())).chain([choice("", t().uncategorized)]).collect()
    }

    pub fn open_popup(&mut self, p: Popup, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = Some(p);
        self.focus.focus(window, cx); // arrows and Enter drive the popup
        cx.notify();
    }

    pub fn close_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.popup.take() {
            self.popup_closed = Some((p.id, Instant::now()));
            cx.notify();
        }
    }

    /// Whether a dialog or the open popup is over this point of the table.
    pub fn is_covered(&self, at: Point<Pixels>) -> bool {
        self.dialog.is_some() || self.ask.is_some() || (self.popup.is_some() && self.anchors.borrow().get("popup").is_some_and(|b| b.contains(&at)))
    }

    fn run_item(&mut self, i: usize, sub: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.popup else { return };
        let item = match (p.items.get(i), sub) {
            (Some(Item::Sub { items, .. }), Some(j)) => items.get(j),
            (Some(Item::Sub { .. }), None) => {
                p.active = Some(i);
                p.sub = if p.sub.is_some() { None } else { Some(None) };
                return cx.notify();
            }
            (item, _) => item,
        };
        if let Some(Item::Do { run, .. }) = item {
            let run = run.clone();
            self.popup = None;
            run(self, window, cx);
            cx.notify();
        }
    }

    /// Arrows move, Enter picks, Escape closes. Returns whether the key was for
    /// the popup.
    pub fn popup_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.popup else { return false };
        fn step(items: &[Item], from: Option<usize>, delta: i32) -> Option<usize> {
            let n = items.len() as i32;
            let start = from.map_or(if delta > 0 { -1 } else { n }, |i| i as i32);
            (1..=n).map(|k| (start + delta * k).rem_euclid(n) as usize).find(|i| items[*i].can_focus())
        }
        let delta = if key == "down" { 1 } else { -1 };
        let into_sub = if p.leftwards { "left" } else { "right" };
        match (key, p.sub, p.active) {
            ("escape", ..) => self.close_popup(cx),
            ("up" | "down", Some(j), Some(i)) => {
                if let Item::Sub { items, .. } = &p.items[i] {
                    p.sub = Some(step(items, j, delta));
                }
            }
            ("up" | "down", _, i) => {
                p.active = step(&p.items, i, delta);
                if let Some(i) = p.active {
                    p.scroll.scroll_to_item(i);
                }
            }
            ("left" | "right", None, Some(i)) if key == into_sub => {
                if let Item::Sub { items, .. } = &p.items[i] {
                    p.sub = Some(step(items, None, 1));
                }
            }
            ("left" | "right", Some(_), _) if key != into_sub => p.sub = None,
            ("enter" | "space", sub, Some(i)) => self.run_item(i, sub.flatten(), window, cx),
            _ => return key == "tab",
        }
        cx.notify();
        true
    }

    /// Right-click menu for one server or the current multi-selection.
    pub fn server_menu(&mut self, addrs: Vec<String>, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let t = t();
        let n = addrs.len();
        let saved: Vec<&SavedServer> = addrs.iter().filter_map(|a| self.state.server(a)).collect();
        let one = (n == 1).then(|| addrs[0].clone());
        let label = match (&one, saved.first()) {
            (Some(a), s) => {
                let r = self.live.results.get(a).map(|r| r.as_ref());
                s.map(|s| row_name(s, r)).or_else(|| r.and_then(|r| r.info.as_ref()).map(|i| i.name.clone())).unwrap_or(a.clone())
            }
            _ => (t.servers)(n),
        };
        let mut items = vec![Item::Title(label.clone().into())];
        if let Some(a) = one.clone() {
            let b = a.clone();
            items.push(Item::new(t.dt_connect, act(move |_, _, cx| cx.open_url(&format!("steam://connect/{a}")))));
            items.push(Item::new(t.cm_details, act(move |this, _, cx| this.select(Some(b.clone()), cx))));
        }
        let copy = |text: String| act(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
        items.push(Item::new(if one.is_some() { t.cm_copy_addr.to_string() } else { (t.cm_copy_addrs)(n) }, copy(addrs.join("\n"))));
        if let Some(a) = &one {
            items.push(Item::new(t.cm_copy_connect, copy(format!("connect {a}"))));
        }
        items.push(Item::Line);

        let categories = |pick: PickCategory| -> Vec<Item> {
            let entry = |name: String, color: Hsla, id: Option<String>| {
                let pick = pick.clone();
                Item::swatch(name, color, act(move |this, _, cx| pick(this, id.clone(), cx)))
            };
            let mut v: Vec<Item> = self.state.categories.iter().map(|c| entry(c.name.clone(), hex(&c.color), Some(c.id.clone()))).collect();
            v.push(entry(t.uncategorized.into(), c(FAINT), None));
            v
        };
        if saved.len() == n {
            let all_fav = saved.iter().all(|s| s.favorite);
            let (a1, a2, a3, a4) = (addrs.clone(), addrs.clone(), addrs.clone(), addrs.clone());
            items.push(Item::new(if all_fav { t.cm_unfav } else { t.cm_fav }, act(move |this, _, cx| this.set_favorite(&a1, Some(!all_fav), cx))));
            items.push(Item::Sub { label: t.cm_move_to.into(), items: categories(Rc::new(move |this, id, cx| this.move_to_category(&a2, id, cx))) });
            items.push(Item::new(
                if one.is_some() { t.cm_edit.to_string() } else { (t.tbl_edit_n)(n) },
                act(move |this, window, cx| this.open_bulk(a3.clone(), window, cx)),
            ));
            items.push(Item::Line);
            let question = if one.is_some() { (t.dt_confirm_remove)(&label) } else { (t.tbl_confirm_remove)(n) };
            items.push(Item::Do {
                label: if one.is_some() { t.dt_remove_from_list.into() } else { (t.cm_remove_n)(n).into() },
                checked: None,
                swatch: None,
                danger: true,
                run: act(move |this, window, cx| {
                    let a = a4.clone();
                    this.confirm(question.clone(), t.remove, window, cx, move |this, _, cx| this.remove_servers(&a, cx));
                }),
            });
        } else {
            let new: Vec<String> = addrs.iter().filter(|a| self.state.server(a).is_none()).cloned().collect();
            items.push(Item::Sub {
                label: t.cm_add_to_list.into(),
                items: categories(Rc::new(move |this, id, cx| {
                    this.state.add_servers(new.iter().map(|a| (a.clone(), None)).collect(), id, &[]);
                    this.changed(cx);
                })),
            });
        }
        self.open_popup(Popup { id: "".into(), at, leftwards: false, min_width: 210., items, active: None, sub: None, scroll: ScrollHandle::new() }, window, cx);
    }

    /// The toolbar's Options menu: settings, language, export/import, version.
    pub fn options_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const ID: &str = "options";
        if self.popup_closed.take().is_some_and(|(was, at)| was == ID && at.elapsed() < Duration::from_millis(400)) {
            return;
        }
        let Some(b) = self.anchors.borrow().get(ID).copied() else { return };
        let t = t();
        let now = self.state.settings.lang.clone();
        let langs = [("auto", t.lang_auto)].into_iter().chain(i18n::LANGUAGES);
        let items = vec![
            Item::new(t.om_settings, act(|this, window, cx| this.open_settings(window, cx))),
            Item::Sub {
                label: t.om_language.into(),
                items: langs.map(|(id, name)| Item::checked(name, now == id, act(move |this, window, cx| this.set_language(id, window, cx)))).collect(),
            },
            Item::Line,
            Item::new(t.om_export, act(|this, _, cx| {
                let msg = this.export_list();
                this.toast(msg, "", cx);
            })),
            Item::new(t.om_import, act(|this, window, cx| this.import_list(false, window, cx))),
            Item::Line,
            Item::Title((t.om_version)(crate::paths::VERSION).into()),
        ];
        let at = point(b.origin.x + b.size.width, b.origin.y + b.size.height + px(6.));
        self.open_popup(Popup { id: ID.into(), at, leftwards: true, min_width: 210., items, active: None, sub: None, scroll: ScrollHandle::new() }, window, cx);
    }

    pub fn options_anchor(&self) -> impl IntoElement {
        self.anchor("options".into())
    }

    fn render_items(&self, items: &[Item], parent: Option<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.popup.as_ref().expect("a popup is open");
        let has_checks = items.iter().any(|i| matches!(i, Item::Do { checked: Some(_), .. }));
        items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let on = match parent {
                    Some(_) => p.sub == Some(Some(i)),
                    None => p.active == Some(i),
                };
                let id = SharedString::from(match parent {
                    Some(k) => format!("menu-{k}-{i}"),
                    None => format!("menu-{i}"),
                });
                let entry = |danger: bool| {
                    let (back, text) = if danger { (c(BAD).opacity(0.15), c(BAD)) } else { (c(SELECT), c(WHITE)) };
                    h_flex()
                        .id(id.clone())
                        .role(Role::MenuItem)
                        .relative()
                        .w_full()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .when(danger, |d| d.text_color(c(BAD)))
                        .when(on, |d| d.bg(back).text_color(text))
                        .hover(|s| s.bg(back).text_color(text))
                        // The mouse and the arrows move the same highlight.
                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                            let Some(p) = &mut this.popup else { return };
                            let is_sub = matches!(p.items.get(i), Some(Item::Sub { .. }));
                            let want = match parent {
                                Some(k) => (Some(k), Some(Some(i))),
                                None if p.active == Some(i) && p.sub.is_some() => return,
                                None => (Some(i), is_sub.then_some(None)),
                            };
                            if (p.active, p.sub) != want {
                                (p.active, p.sub) = want;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| match parent {
                            Some(k) => this.run_item(k, Some(i), window, cx),
                            // Hovering already opened a submenu; keep it open.
                            None if matches!(this.popup.as_ref().map(|p| &p.items[i]), Some(Item::Sub { .. })) => {}
                            None => this.run_item(i, None, window, cx),
                        }))
                };
                match item {
                    Item::Title(s) => div().px(px(10.)).py(px(6.)).max_w(px(280.)).truncate().text_size(px(12.)).text_color(c(FAINT)).child(s.clone()).into_any_element(),
                    Item::Line => div().my(px(4.)).mx(px(2.)).h(px(1.)).bg(c(LINE_DARK)).into_any_element(),
                    Item::Do { label, checked, swatch, danger, .. } => entry(*danger)
                        .when(has_checks, |d| d.child(div().w(px(14.)).flex_none().text_color(c(ACCENT)).child(if *checked == Some(true) { "✓" } else { "" })))
                        .when_some(*swatch, |d, color| d.child(div().w(px(4.)).h(px(14.)).flex_none().rounded(px(2.)).bg(color)))
                        .child(label.clone())
                        .into_any_element(),
                    Item::Sub { label, items } => {
                        let open = on && p.sub.is_some();
                        entry(false)
                            .child(label.clone())
                            .child(div().flex_1())
                            .child(div().text_color(c(FAINT)).child(if p.leftwards { "‹" } else { "›" }))
                            .when(open, |d| {
                                let list = menu_box(190.).children(self.render_items(items, Some(i), cx));
                                let side = div().absolute().top(px(-6.));
                                let side = if p.leftwards { side.right(relative(1.)).pr(px(4.)) } else { side.left(relative(1.)).pl(px(4.)) };
                                d.child(side.child(list))
                            })
                            .into_any_element()
                    }
                }
            })
            .collect()
    }

    pub fn render_popup(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.popup.as_ref()?;
        let list = self.render_items(&p.items, None, cx);
        let has_sub = p.items.iter().any(|i| matches!(i, Item::Sub { .. }));
        let title = p.items.iter().find_map(|i| if let Item::Title(s) = i { Some((t().cm_actions)(s)) } else { None }).filter(|_| p.id.is_empty());
        let body = menu_box(p.min_width)
            .id("popup")
            .role(if p.id.is_empty() || p.id == "options" { Role::Menu } else { Role::ListBox })
            .when_some(title, |d, s| d.aria_label(s))
            .occlude()
            // A submenu sticks out of its menu, so only plain lists scroll.
            .when(!has_sub, |d| d.max_h((window.viewport_size().height - px(24.)).min(px(340.))).overflow_y_scroll().track_scroll(&p.scroll))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close_popup(cx)))
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(self.anchor("popup".into()))
            .children(list);
        let corner = if p.leftwards { Anchor::TopRight } else { Anchor::TopLeft };
        Some(deferred(anchored().position(p.at).anchor(corner).snap_to_window_with_margin(px(8.)).child(body)).with_priority(3).into_any_element())
    }

    // Tag boxes: an input that suggests the tags there are.

    pub fn tag_input(&mut self, which: TagBox, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some((input, _)) = self.tag_inputs.get(&which) {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t().tbl_add_tag));
        let sub = cx.subscribe_in(&input, window, move |this, input, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { .. } => {
                let tag = input.read(cx).value().to_string();
                this.submit_tag(which, tag, window, cx);
            }
            // Bulk edit keeps what was typed when the box loses focus, except to
            // a click on one of its own suggestions.
            InputEvent::Blur if which == TagBox::Bulk && !this.picking_tag => {
                let tag = input.read(cx).value().to_string();
                this.submit_tag(which, tag, window, cx);
            }
            _ => cx.notify(),
        });
        self.tag_inputs.insert(which, (input.clone(), sub));
        input
    }

    fn submit_tag(&mut self, which: TagBox, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        self.picking_tag = false;
        if let Some((input, _)) = self.tag_inputs.get(&which) {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        let tag = tag.trim().to_string();
        if tag.is_empty() {
            return;
        }
        match which {
            TagBox::Checked => {
                let addrs = self.checked_list();
                self.add_tag(&addrs, &tag, cx);
            }
            TagBox::Detail => {
                if let Some(a) = self.selected.clone() {
                    self.add_tag(&[a], &tag, cx);
                }
            }
            TagBox::Bulk => self.bulk_add_tag(tag, cx),
        }
    }

    pub fn tag_box(&mut self, which: TagBox, width: f32, height: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let input = self.tag_input(which, window, cx);
        ui::field().relative().w(px(width)).h(px(height)).text_size(px(13.)).child(self.anchor(which.anchor())).child(ui::input(&input).h(px(height - 2.)).aria_label(t().tbl_add_tag_aria))
    }

    /// The tags matching what's being typed in the focused tag box.
    pub fn render_suggestions(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (which, input) = self.tag_inputs.iter().find(|(_, (i, _))| i.read(cx).focus_handle(cx).is_focused(window)).map(|(w, (i, _))| (*w, i))?;
        let q = input.read(cx).value().trim().to_lowercase();
        let found: Vec<Tag> = self.state.tags.iter().filter(|x| !q.is_empty() && x.name.to_lowercase().contains(&q) && x.name.to_lowercase() != q).take(8).cloned().collect();
        if found.is_empty() {
            return None;
        }
        let b = *self.anchors.borrow().get(&which.anchor())?;
        let list = menu_box(b.size.width.into()).id("tag-suggestions").occlude().children(found.into_iter().map(|tag| {
            let name = tag.name.clone();
            div()
                .id(SharedString::from(format!("suggest-{}", tag.name)))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(c(SELECT)))
                .flex()
                .child(ui::chip(tag.name, hex(&tag.color)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, _| {
                    this.picking_tag = true;
                    window.prevent_default(); // keep the focus in the box
                }))
                .on_click(cx.listener(move |this, _, window, cx| this.submit_tag(which, name.clone(), window, cx)))
        }));
        let at = point(b.origin.x, b.origin.y + b.size.height + px(4.));
        Some(deferred(anchored().position(at).snap_to_window_with_margin(px(8.)).child(list)).with_priority(3).into_any_element())
    }

    // Questions

    pub fn confirm(
        &mut self,
        text: impl Into<SharedString>,
        ok: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Yaqs, &mut Window, &mut Context<Yaqs>) + 'static,
    ) {
        self.ask = Some(Ask { text: text.into(), ok: ok.into(), danger: true, input: None, run: Rc::new(move |this, _, w, cx| run(this, w, cx)), _sub: None });
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn prompt(
        &mut self,
        text: impl Into<SharedString>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Yaqs, String, &mut Window, &mut Context<Yaqs>) + 'static,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                this.answer(true, window, cx);
            }
        });
        self.ask = Some(Ask { text: text.into(), ok: t().save.into(), danger: false, input: Some(input), run: Rc::new(run), _sub: Some(sub) });
        cx.notify();
    }

    pub fn answer(&mut self, yes: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ask) = self.ask.take() else { return };
        cx.notify();
        let text = ask.input.as_ref().map(|i| i.read(cx).value().trim().to_string());
        if yes && text.as_deref() != Some("") {
            (ask.run)(self, text.unwrap_or_default(), window, cx);
        }
    }

    pub fn render_ask(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.ask.as_ref()?;
        let ok = if a.danger { ui::btn("ask-ok", a.ok.clone()).text_color(c(BAD)) } else { ui::btn_primary("ask-ok", a.ok.clone()) };
        let panel = dialog_panel(420.).child(v_flex().p(px(18.)).gap(px(12.)).child(a.text.clone()).children(a.input.as_ref().map(|i| ui::field().child(ui::input(i))))).child(
            dialog_footer()
                .child(ui::btn("ask-cancel", t().cancel).on_click(cx.listener(|this, _, window, cx| this.answer(false, window, cx))))
                .child(ok.on_click(cx.listener(|this, _, window, cx| this.answer(true, window, cx)))),
        );
        Some(backdrop("ask-backdrop", panel, cx.listener(|this, _: &MouseDownEvent, window, cx| this.answer(false, window, cx))).with_priority(2).into_any_element())
    }

    /// A dialog's frame: title, close button, scrolling body and buttons.
    pub fn dialog_frame(&self, title: String, wide: bool, body: impl IntoElement, buttons: Div, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let panel = dialog_panel(if wide { 720. } else { 480. })
            .child(
                h_flex()
                    .justify_between()
                    .p(px(10.))
                    .pl(px(18.))
                    .border_b_1()
                    .border_color(c(LINE_DARK))
                    .child(ui::heading(18., title))
                    .child(ui::btn_icon("dialog-close", IconName::X).tooltip(ui::tip(t().close)).on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx)))),
            )
            .child(div().id("dialog-body").max_h(window.viewport_size().height - px(190.)).overflow_y_scroll().px(px(18.)).py(px(16.)).child(body))
            .child(buttons);
        backdrop("dialog-backdrop", panel, cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_dialog(cx))).with_priority(1).into_any_element()
    }

    // Toasts

    fn push_toast(&mut self, title: SharedString, body: SharedString, addr: Option<String>, secs: u64, cx: &mut Context<Self>) -> Toast {
        self.next_toast += 1;
        let toast = Toast { id: self.next_toast, title, body, addr, ts: yaqs_core::poller::now_ms() };
        self.toasts.push(toast.clone());
        let id = toast.id;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(secs)).await;
            let _ = this.update(cx, |this, cx| this.dismiss(id, cx));
        })
        .detach();
        cx.notify();
        toast
    }

    /// A plain in-app message (no sound, not logged as an alert).
    pub fn toast(&mut self, title: impl Into<SharedString>, body: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.push_toast(title.into(), body.into(), None, 5, cx);
    }

    /// An alert: a toast, the log, and a notification and sound if turned on.
    pub fn fire(&mut self, e: crate::alerts::Event, cx: &mut Context<Self>) {
        if self.state.settings.notify && !self.window_active {
            crate::alerts::notify(e.title.clone(), e.body.clone());
        }
        if self.state.settings.sound {
            crate::alerts::beep();
        }
        let toast = self.push_toast(e.title.into(), e.body.into(), Some(e.addr), 8, cx);
        self.log.push_front(toast);
        self.log.truncate(100);
    }

    pub fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.retain(|x| x.id != id);
        cx.notify();
    }

    pub fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let list = v_flex().absolute().right(px(16.)).bottom(px(40.)).w(px(340.)).gap(px(8.)).children(self.toasts.iter().map(|x| {
            let (id, addr) = (x.id, x.addr.clone());
            h_flex()
                .id(("toast", id as usize))
                .occlude()
                .items_start()
                .bg(c(BG))
                .border_1()
                .border_color(c(LINE))
                .rounded(px(10.))
                .overflow_hidden()
                .shadow(ui::shadow(10., 30., 0.45))
                .child(div().w(px(3.)).h_full().flex_none().bg(c(BLUE)))
                .child(
                    v_flex()
                        .id(("toast-body", id as usize))
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .px(px(12.))
                        .py(px(10.))
                        .cursor_pointer()
                        .child(div().font_weight(FontWeight::BOLD).child(x.title.clone()))
                        .when(!x.body.is_empty(), |d| d.child(div().text_size(px(13.5)).text_color(c(DIM)).child(x.body.clone())))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(a) = &addr {
                                this.select(Some(a.clone()), cx);
                            }
                            this.dismiss(id, cx);
                        })),
                )
                .child(
                    div()
                        .id(("toast-x", id as usize))
                        .p(px(10.))
                        .text_color(c(FAINT))
                        .cursor_pointer()
                        .hover(|s| s.text_color(c(TEXT)))
                        .tooltip(ui::tip(t().dismiss))
                        .child(Icon::new(IconName::X).size(px(14.)))
                        .on_click(cx.listener(move |this, _, _, cx| this.dismiss(id, cx))),
                )
        }));
        Some(list.into_any_element())
    }
}

/// `.ctx`: the frame of menus and lists.
fn menu_box(min_width: f32) -> Div {
    v_flex()
        .min_w(px(min_width))
        .p(px(5.))
        .bg(c(BG))
        .border_1()
        .border_color(c(LINE))
        .rounded(px(10.))
        .shadow(ui::shadow(14., 40., 0.55))
        .text_size(px(13.5))
        .text_color(c(TEXT))
}

fn dialog_panel(width: f32) -> Div {
    v_flex().w(px(width)).bg(c(BG)).border_1().border_color(c(LINE)).rounded(px(14.)).overflow_hidden().shadow(ui::shadow(18., 50., 0.5))
}

pub fn dialog_footer() -> Div {
    h_flex().justify_end().gap(px(8.)).px(px(18.)).py(px(12.)).border_t_1().border_color(c(LINE_DARK)).bg(c(BG_SUNK))
}

/// The dimmed window behind a dialog; pressing on it closes the dialog.
fn backdrop(id: &'static str, panel: Div, close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static) -> Deferred {
    deferred(
        div()
            .id(id)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(c(BG_SUNK).opacity(0.72))
            .on_mouse_down(MouseButton::Left, close)
            .child(panel.id("panel").occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
    )
}
