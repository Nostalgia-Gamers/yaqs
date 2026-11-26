//! The Nostalgia Gamers palette from src/app.css, applied to gpui-component's
//! dark theme. Dark only, like the brand.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{px, rgb, App, Hsla};

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub const BG_DEEP: u32 = 0x000a11; // table and page
pub const BG_SUNK: u32 = 0x000509; // sidebar, status bar
pub const BG: u32 = 0x001322; // toolbar, panels, row hover
pub const PANEL: u32 = 0x00182b; // table headers, buttons
pub const LINE: u32 = 0x002643;
pub const LINE_DARK: u32 = 0x001d32;
pub const TEXT: u32 = 0xe6edf2;
pub const WHITE: u32 = 0xffffff;
pub const DIM: u32 = 0x99acbb;
pub const FAINT: u32 = 0x668398;
pub const ACCENT: u32 = 0x4db8ff;
pub const BLUE: u32 = 0x0088ff;
pub const BLUE_DEEP: u32 = 0x0044ff;
pub const SELECT: u32 = 0x00325c;
pub const OK: u32 = 0x10b981;
pub const WARN: u32 = 0xffb000;
pub const BAD: u32 = 0xff6666;

pub fn ping_color(ping: u32) -> Hsla {
    c(if ping < 60 { OK } else if ping < 140 { WARN } else { BAD })
}

pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        t.font_size = px(14.);
        t.font_family = "Inter".into();
        t.mono_font_family = "JetBrains Mono".into();
        t.radius = px(8.);
        t.radius_lg = px(10.);
        t.shadow = false;

        t.background = c(BG_DEEP);
        t.foreground = c(TEXT);
        t.border = c(LINE);
        t.muted = c(BG);
        // Placeholders (.field::placeholder is --text-faint).
        t.muted_foreground = c(FAINT);
        t.ring = c(ACCENT);
        t.caret = c(ACCENT);
        t.selection = c(BLUE).opacity(0.35);
        t.link = c(ACCENT);

        t.primary = c(BLUE);
        t.primary_hover = c(0x1a94ff);
        t.primary_active = c(0x0077e0);
        t.primary_foreground = c(0xffffff);
        t.button_primary = c(BLUE);
        t.button_primary_hover = c(0x1a94ff);
        t.button_primary_active = c(0x0077e0);
        t.button_primary_foreground = c(0xffffff);

        t.secondary = c(PANEL);
        t.secondary_hover = c(LINE);
        t.secondary_active = c(SELECT);
        t.secondary_foreground = c(TEXT);
        t.button = c(PANEL);
        t.button_hover = c(LINE);
        t.button_active = c(SELECT);
        t.button_foreground = c(TEXT);

        t.accent = c(BG);
        t.accent_foreground = c(TEXT);
        t.input = c(LINE);
        t.popover = c(BG);
        t.popover_foreground = c(TEXT);

        t.table = c(BG_DEEP);
        t.table_even = c(BG_DEEP);
        t.table_head = c(PANEL);
        t.table_head_foreground = c(DIM);
        t.table_hover = c(BG);
        t.table_active = c(SELECT);
        t.table_active_border = c(BLUE);
        t.table_row_border = c(LINE_DARK);

        t.colors.list = c(BG_SUNK);
        t.list_hover = c(BG);
        t.list_active = c(SELECT);
        t.list_active_border = c(BLUE);

        t.tab_bar = c(BG_DEEP);
        t.tab = c(BG_DEEP);
        t.tab_active = c(BG);
        t.tab_foreground = c(DIM);
        t.tab_active_foreground = c(TEXT);

        t.sidebar = c(BG_SUNK);
        t.sidebar_border = c(LINE);
        t.status_bar = c(BG_SUNK);
        t.title_bar = c(BG_SUNK);
        t.scrollbar = c(BG_DEEP).opacity(0.);
        t.scrollbar_thumb = c(LINE);
        t.scrollbar_thumb_hover = c(FAINT);

        t.success = c(OK);
        t.warning = c(WARN);
        t.danger = c(BAD);
    });
}
