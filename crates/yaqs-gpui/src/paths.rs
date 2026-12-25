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
