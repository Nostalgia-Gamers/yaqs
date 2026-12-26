//! YAQS: a live game-server watcher. The UI is GPUI (gpui-kit); the queries,
//! polling and history are yaqs-core on its own tokio runtime (backend.rs).
//!
//! YAQS_DATA=<folder> keeps the list and settings there instead of the usual
//! place; YAQS_STATS=1 prints how often things render.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod app;
mod backend;
mod chart;
mod detail;
mod dialogs;
mod i18n;
mod migrate;
mod model;
mod overlay;
mod pages;
mod parts;
mod paths;
mod sidebar;
mod table;
mod theme;
mod ui;
mod update;

use gpui_kit::*;
use model::State;
use std::borrow::Cow;

// gpui-kit bundles a default subset of Lucide; these are the extra icons.
gpui_kit::assets::icon_assets!(ExtraIcons, [Lock, Shield, X]);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// The saved list; on the first run, the one the Tauri version kept.
fn load_state(dir: &std::path::Path) -> State {
    let path = dir.join("state.json");
    if let Some(s) = State::load(&path) {
        i18n::set_lang(&s.settings.lang);
        return s;
    }
    i18n::set_lang("auto");
    let state = migrate::from_tauri(dir).unwrap_or_default();
    i18n::set_lang(&state.settings.lang);
    if let Err(e) = state.save(&path) {
        eprintln!("can't save the list: {e}");
    }
    state
}

fn main() {
    if std::env::args().any(|a| a == "--version") {
        println!("YAQS {}", paths::VERSION);
        return;
    }
    update::cleanup();
    let dir = paths::data_dir();
    #[cfg(windows)]
    alerts::register(&dir);
    let state = load_state(&dir);
    let (backend, rx) = backend::Backend::start(&dir, state.settings.query_rate);

    gpui_kit::application().with_assets(AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        load_fonts(cx);
        theme::apply(cx);

        let place = paths::WindowPlace::load(&dir).map(|p| p.bounds());
        let place = place.unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(880.)), cx)));
        // The main screen first; without the taskbar.
        let main = cx.primary_display();
        let mut screens: Vec<_> = main.iter().map(|d| d.visible_bounds()).collect();
        screens.extend(cx.displays().iter().filter(|d| main.as_ref().is_none_or(|m| m.id() != d.id())).map(|d| d.visible_bounds()));
        let options = WindowOptions {
            window_bounds: Some(paths::fit(place, &screens.iter().map(|s| paths::room(*s, cfg!(windows))).collect::<Vec<_>>())),
            window_min_size: Some(size(px(900.), px(560.))),
            titlebar: Some(TitlebarOptions { title: Some("YAQS".into()), ..Default::default() }),
            app_id: Some("YAQS".into()),
            ..Default::default()
        };
        let history = backend.history.clone();
        let (_, app) = gpui_kit::open_window(options, cx, move |window, cx| cx.new(|cx| app::Yaqs::new(backend, rx, state, dir, window, cx))).expect("failed to open window");
        app.update(cx, |app, cx| app.start_updater(cx));
        cx.on_app_quit(move |cx| {
            app.update(cx, |app, cx| {
                app.save_organize(cx);
                app.flush();
                app.save_place();
            });
            history.save();
            async {}
        })
        .detach();
    });
}

fn load_fonts(cx: &mut App) {
    let fonts: [&'static [u8]; 8] = [
        include_bytes!("../assets/fonts/Inter-400.ttf"),
        include_bytes!("../assets/fonts/Inter-500.ttf"),
        include_bytes!("../assets/fonts/Inter-600.ttf"),
        include_bytes!("../assets/fonts/Inter-700.ttf"),
        include_bytes!("../assets/fonts/Jost-600.ttf"),
        include_bytes!("../assets/fonts/Jost-700.ttf"),
        include_bytes!("../assets/fonts/Jost-800.ttf"),
        include_bytes!("../assets/fonts/JetBrainsMono-400.ttf"),
    ];
    cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec()).expect("embedded fonts");
}
