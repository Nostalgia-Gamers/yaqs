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
    h_flex()
        .id(id)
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
        .child(label.into())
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
