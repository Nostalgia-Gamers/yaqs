//! The panels as their own cached views. GPUI re-renders the window's root
//! view on every frame, including the frames a row-flash animation or a
//! hover asks for; a cached child view reuses last frame's output until an
//! entity it read (here the root, whose state it shows) is notified. So a
//! flash only re-renders the table, and a live update only the panels whose
//! numbers it changed (see Yaqs::apply).

use crate::app::Yaqs;
use crate::table::ServerTable;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{Sizable, Size};
use gpui_kit::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Panel renders since the last stats line (YAQS_STATS=1).
pub static PANEL_RENDERS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
pub enum Kind {
    Sidebar,
    Chart,
    Detail,
    /// Whatever fills the middle when it isn't the server table: the wall,
    /// browse, buddies, alerts or the welcome text.
    Main,
}

pub struct Panel {
    root: WeakEntity<Yaqs>,
    kind: Kind,
}

impl Panel {
    /// Re-renders whenever the root is notified (its state changed).
    pub fn new(root: &Entity<Yaqs>, kind: Kind, cx: &mut Context<Self>) -> Self {
        cx.observe(root, |_, _, cx| cx.notify()).detach();
        Panel { root: root.downgrade(), kind }
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        PANEL_RENDERS.fetch_add(1, Ordering::Relaxed);
        let Some(root) = self.root.upgrade() else { return div().into_any_element() };
        let kind = self.kind;
        // The root's render functions build the element tree, so listeners
        // stay bound to the root, where the state lives.
        root.update(cx, |r, cx| match kind {
            Kind::Sidebar => r.render_sidebar(window, cx).into_any_element(),
            Kind::Chart => r.render_chart(cx).into_any_element(),
            Kind::Detail => r.render_detail(window, cx).map(|d| d.into_any_element()).unwrap_or_else(|| div().into_any_element()),
            Kind::Main => r.render_main(window, cx),
        })
    }
}

/// The table in a view of its own, so the frames its row animations request
/// notify this view rather than the root.
pub struct TableHost {
    pub table: Entity<TableState<ServerTable>>,
    pub row_height: f32,
}

impl Render for TableHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        DataTable::new(&self.table)
            .with_size(Size::Size(px(self.row_height)))
            .header_row_height(px(30.))
            .scrollbar_visible(true, false)
    }
}
