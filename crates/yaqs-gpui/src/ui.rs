//! The small building blocks of src/app.css: .btn, .field, .chip, .dot, the
//! native-looking checkbox, flags and the brand gradient.

use crate::theme::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

include!(concat!(env!("OUT_DIR"), "/flags.rs"));

pub const DISPLAY: &str = "Jost";
pub const MONO: &str = "JetBrains Mono";

/// --grad: the brand's blue gradient.
pub fn grad() -> Background {
    linear_gradient(90., linear_color_stop(c(BLUE_DEEP), 0.), linear_color_stop(c(BLUE), 1.))
}

pub fn full_grad() -> Background {
    linear_gradient(90., linear_color_stop(c(0xa86f00), 0.), linear_color_stop(c(WARN), 1.))
}

fn btn_base(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .h(px(30.))
        .px(px(14.))
        .gap(px(6.))
        .rounded_full()
        .border_1()
        .border_color(c(LINE))
        .bg(c(PANEL))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(|s| s.border_color(c(ACCENT)))
        .child(label)
}

/// `.btn.ghost`: no frame until hovered.
pub fn btn_ghost(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    btn_base(id, label).bg(c(BG).opacity(0.)).border_color(c(LINE).opacity(0.)).hover(|s| s.bg(c(BG)).border_color(c(LINE)))
}

/// `.btn:disabled`: dimmed. The caller leaves out the click handler too.
pub fn disabled(b: Stateful<Div>, off: bool) -> Stateful<Div> {
    if off { b.opacity(0.5).cursor_default() } else { b }
}

/// `.small` on a button: 24 px, 12.5 px text.
pub fn small(b: Stateful<Div>) -> Stateful<Div> {
    b.h(px(24.)).px(px(10.)).text_size(px(12.5))
}

/// What the HTML `title` attribute did.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
}

/// A row's tooltip, written only when it shows: rows redraw many times a second.
pub fn row_tip(row: &std::rc::Rc<crate::model::Row>, text: impl Fn(&crate::model::Row) -> String + 'static) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let row = row.clone();
    move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text(&row)).build(window, cx)
}

/// h1–h3: the display face in white.
pub fn heading(size: f32, text: impl Into<SharedString>) -> Div {
    div().font_family(DISPLAY).text_size(px(size)).font_weight(FontWeight::BOLD).line_height(relative(1.15)).text_color(c(WHITE)).child(text.into())
}

/// A paragraph no wider than about 64 characters.
pub fn para(text: impl Into<SharedString>, color: u32) -> Div {
    div().max_w(px(520.)).text_color(c(color)).child(text.into())
}

/// A checkbox with its label; the whole thing is clickable.
pub fn check(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(label.clone())
        .aria_toggled(on.into())
        .flex_none()
        .gap(px(6.))
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(|s| s.text_color(c(ACCENT)))
        .child(checkbox(on))
        .child(label)
}

/// A radio button with its label.
pub fn radio(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Stateful<Div> {
    let ring = div().size(px(13.)).flex_none().rounded_full().border_1().flex().items_center().justify_center();
    let ring = if on { ring.border_color(c(BLUE)).child(div().size(px(7.)).rounded_full().bg(c(BLUE))) } else { ring.border_color(c(0x858585)) };
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_toggled(on.into())
        .flex_none()
        .gap(px(6.))
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(|s| s.text_color(c(ACCENT)))
        .child(ring)
        .child(label)
}

/// `.meter`: the player bar, with a tick where reserved slots start.
pub fn meter(row: &crate::model::Row, height: f32, back: Hsla) -> Div {
    let at = |n: u32| (n as f32 / row.max.max(1) as f32).min(1.);
    div()
        .relative()
        .h(px(height))
        .rounded(px(2.))
        .bg(back)
        .child(div().h_full().rounded(px(2.)).w(relative(at(row.humans + row.bots))).bg(if row.full { full_grad() } else { grad() }))
        .when(row.reserved > 0, |d| {
            d.child(div().absolute().top(px(-2.)).bottom(px(-2.)).left(relative(at(row.public_slots))).ml(px(-1.)).w(px(2.)).rounded(px(1.)).bg(c(WARN)))
        })
}

/// The shadow under menus, dialogs and toasts.
pub fn shadow(y: f32, blur: f32, alpha: f32) -> Vec<BoxShadow> {
    vec![BoxShadow { color: c(0x000000).opacity(alpha), offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(0.), inset: false }]
}

/// `.btn`: a pill with a border that turns blue on hover.
pub fn btn(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    btn_base(id, label).hover(|s| s.border_color(c(BLUE)))
}

/// `.btn.primary`
pub fn btn_primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    btn_base(id, label)
        .bg(grad())
        .border_color(c(BLUE).opacity(0.))
        .text_color(c(WHITE))
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.opacity(0.92))
}

/// `.btn.ghost.icon`: a 30 px round button.
pub fn btn_icon(id: impl Into<ElementId>, icon: IconName) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(c(LINE).opacity(0.))
        .cursor_pointer()
        .tab_index(0)
        .focus_visible(|s| s.border_color(c(ACCENT)))
        .hover(|s| s.bg(c(BG)).border_color(c(LINE)))
        .child(Icon::new(icon).size(px(16.)))
}

/// `.btn.icon`: a bordered 30 px round button (the toolbar's options).
pub fn btn_icon_bordered(id: impl Into<ElementId>, icon: IconName) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(c(LINE))
        .bg(c(PANEL))
        .cursor_pointer()
        .hover(|s| s.border_color(c(BLUE)))
        .child(Icon::new(icon).small())
}

/// An input inside a .field: 14 px text like the page, no frame of its own.
pub fn input(state: &Entity<gpui_kit::component::input::InputState>) -> gpui_kit::component::input::Input {
    use gpui_kit::component::Size;
    gpui_kit::component::input::Input::new(state).appearance(false).with_size(Size::Size(px(16.))).h(px(28.))
}

/// `.field` around an input that draws no frame of its own.
pub fn field() -> Div {
    h_flex()
        .h(px(30.))
        .px(px(4.))
        .border_1()
        .border_color(c(LINE))
        .rounded(px(8.))
        .bg(c(BG_SUNK))
        .hover(|s| s.border_color(c(0x00365e)))
}

/// `textarea.field`
pub fn textarea(state: &Entity<gpui_kit::component::input::TextareaState>, height: f32) -> Div {
    use gpui_kit::component::input::Textarea;
    div()
        .w_full()
        .px(px(2.))
        .border_1()
        .border_color(c(LINE))
        .rounded(px(8.))
        .bg(c(BG_SUNK))
        .hover(|s| s.border_color(c(0x00365e)))
        .child(Textarea::new(state).appearance(false).h(px(height)))
}

/// `.chip`: a tag pill in the tag's color.
pub fn chip(label: impl Into<SharedString>, color: Hsla) -> Div {
    h_flex()
        .flex_none()
        .h(px(20.))
        .px(px(8.))
        .rounded_full()
        .bg(color)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(0x00111e))
        .child(label.into())
}

#[derive(Clone, Copy, PartialEq)]
pub enum Dot {
    On,
    Off,
    Wait,
}

/// `.dot`: green with a glow when online, red when down, grey while waiting.
pub fn dot(state: Dot) -> Div {
    let d = div().size(px(8.)).flex_none().rounded_full();
    match state {
        Dot::On => d.bg(c(OK)).shadow(vec![BoxShadow {
            color: c(OK).opacity(0.6),
            offset: point(px(0.), px(0.)),
            blur_radius: px(8.),
            spread_radius: px(0.),
                inset: false,
        }]),
        Dot::Off => d.bg(c(BAD)),
        Dot::Wait => d.bg(c(FAINT)),
    }
}

/// A dark-mode native checkbox, as WebView2 draws `<input type=checkbox>`.
pub fn checkbox(checked: bool) -> Div {
    let b = div().size(px(13.)).flex_none().rounded(px(2.5)).flex().items_center().justify_center();
    if checked {
        b.bg(c(BLUE)).text_color(c(WHITE)).child(Icon::new(IconName::Check).size(px(11.)))
    } else {
        b.border_1().border_color(c(0x858585)).bg(c(0x3b3b3b).opacity(0.))
    }
}

/// The flag-icons SVG for a country code (4:3), rendered once and cached.
pub fn flag(cc: &str, w: f32, h: f32) -> Option<Img> {
    static CACHE: OnceLock<Mutex<HashMap<String, Arc<Image>>>> = OnceLock::new();
    let cc = cc.to_lowercase();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    let image = match cache.get(&cc) {
        Some(i) => i.clone(),
        None => {
            let i = Arc::new(Image::from_bytes(ImageFormat::Svg, flag_svg(&cc)?.to_vec()));
            cache.insert(cc, i.clone());
            i
        }
    };
    Some(img(image).w(px(w)).h(px(h)).flex_none().rounded(px(2.)))
}
