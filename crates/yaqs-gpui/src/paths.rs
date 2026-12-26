//! Where YAQS keeps its files: the same folder the Tauri versions used, so an
//! update finds the player history (and the server list, see migrate.rs).

use gpui_kit::{point, px, size, Bounds, Pixels, WindowBounds};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "ar.nostalgia.yaqs";

/// The version CI built (from the tag), or the crate's own.
pub const VERSION: &str = match option_env!("YAQS_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};

/// Portable mode: when the exe's name contains "portable", the server list and
/// settings live in a YAQS-data folder next to it, so the app and its data
/// travel together (e.g. on a USB stick).
pub fn portable_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = exe.file_name()?.to_string_lossy().to_lowercase();
    name.contains("portable").then(|| exe.parent().map(|d| d.join("YAQS-data")))?
}

/// YAQS_DATA overrides the folder, to try a build without touching your list.
pub fn data_dir() -> PathBuf {
    let dir = std::env::var_os("YAQS_DATA")
        .map(PathBuf::from)
        .or_else(portable_dir)
        .or_else(|| dirs::data_dir().map(|d| d.join(APP_ID)))
        .unwrap_or_else(|| PathBuf::from("YAQS-data"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The window's place and size, kept in window.json.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct WindowPlace {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

impl WindowPlace {
    pub fn load(dir: &Path) -> Option<Self> {
        let p: Self = serde_json::from_slice(&std::fs::read(dir.join("window.json")).ok()?).ok()?;
        (p.width >= 200. && p.height >= 200.).then_some(p)
    }

    pub fn save(&self, dir: &Path) {
        if let Ok(b) = serde_json::to_vec(self) {
            let _ = std::fs::write(dir.join("window.json"), b);
        }
    }

    pub fn of(b: WindowBounds) -> Self {
        let (r, maximized) = match b {
            WindowBounds::Windowed(r) => (r, false),
            WindowBounds::Maximized(r) | WindowBounds::Fullscreen(r) => (r, true),
        };
        WindowPlace { x: r.origin.x.into(), y: r.origin.y.into(), width: r.size.width.into(), height: r.size.height.into(), maximized }
    }

    pub fn bounds(&self) -> WindowBounds {
        let r: Bounds<Pixels> = Bounds::new(point(px(self.x), px(self.y)), size(px(self.width), px(self.height)));
        if self.maximized { WindowBounds::Maximized(r) } else { WindowBounds::Windowed(r) }
    }
}

/// Moves and shrinks a window so all of it, title bar included, is on one of
/// the screens: the one its middle is on, or the first (the main one). Small
/// laptops, and places saved on a monitor that's gone, need it.
pub fn fit(window: WindowBounds, screens: &[Bounds<Pixels>]) -> WindowBounds {
    let on = |r: Bounds<Pixels>| {
        let Some(s) = screens.iter().find(|s| s.contains(&r.center())).or(screens.first()) else { return r };
        let size = size(r.size.width.min(s.size.width), r.size.height.min(s.size.height));
        let clamp = |at: Pixels, len: Pixels, from: Pixels, room: Pixels| at.min(from + room - len).max(from);
        Bounds::new(
            point(clamp(r.origin.x, size.width, s.origin.x, s.size.width), clamp(r.origin.y, size.height, s.origin.y, s.size.height)),
            size,
        )
    };
    match window {
        WindowBounds::Windowed(r) => WindowBounds::Windowed(on(r)),
        WindowBounds::Maximized(r) => WindowBounds::Maximized(on(r)),
        WindowBounds::Fullscreen(r) => WindowBounds::Fullscreen(on(r)),
    }
}

/// The part of a screen a window's inside may cover. On Windows GPUI adds the
/// frame around the bounds it's given, half of its height above them and half
/// below, so a window at the very top would lose its title bar.
pub fn room(screen: Bounds<Pixels>, windows_frame: bool) -> Bounds<Pixels> {
    if !windows_frame {
        return screen;
    }
    let (x, y) = (px(8.), px(20.));
    Bounds::new(screen.origin + point(x, y), size(screen.size.width - x * 2., screen.size.height - y * 2.))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn the_windows_frame_fits_too() {
        let screen = rect(0., 0., 1024., 720.);
        assert_eq!(room(screen, false), screen);
        assert_eq!(room(screen, true), rect(8., 20., 1008., 680.));
    }

    #[test]
    fn windows_open_on_a_screen() {
        let laptop = rect(0., 0., 1366., 728.);
        let second = rect(1366., -200., 1920., 1080.);
        let fitted = |r, screens: &[_]| fit(WindowBounds::Windowed(r), screens).get_bounds();
        // The default size, centered on a screen too small for it.
        assert_eq!(fitted(rect(-37., -76., 1440., 880.), &[laptop]), laptop);
        assert_eq!(fitted(rect(100., 50., 1000., 600.), &[laptop]), rect(100., 50., 1000., 600.), "a good place stays");
        assert_eq!(fitted(rect(1500., -100., 1000., 600.), &[laptop, second]), rect(1500., -100., 1000., 600.));
        assert_eq!(fitted(rect(1500., -100., 1000., 600.), &[laptop]), rect(366., 0., 1000., 600.), "its monitor is gone");
        assert_eq!(fitted(rect(5., 5., 10., 10.), &[]), rect(5., 5., 10., 10.));
        assert!(matches!(fit(WindowBounds::Maximized(rect(0., 0., 9999., 9999.)), &[laptop]), WindowBounds::Maximized(r) if r == laptop));
    }
}
