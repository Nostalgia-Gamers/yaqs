//! YAQS main screen in GPUI, a spike to compare look and performance with
//! the Tauri app. Same backend (yaqs-core), new front end.
//!
//!   yaqs-gpui                         the list saved in %APPDATA%\yaqs-gpui
//!   yaqs-gpui --import <export.json>  load a pack exported from the Tauri app
//!   yaqs-gpui --demo <N>              watch N CS 1.6 servers from the Steam
//!                                     master list (needs STEAM_KEY in the env)
//!   yaqs-gpui --select <ip:port>      open with that server selected
//!   yaqs-gpui --view <category name>  open on that category
//!   yaqs-gpui --maximized             open maximized

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backend;
mod chart;
mod detail;
mod model;
mod parts;
mod table;
mod theme;
mod ui;

use gpui_kit::*;
use model::{SavedServer, State};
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
use std::time::Instant;

fn main() {
    let started = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();

    let dir = model::data_dir();
    let state_path = dir.join("state.json");
    let mut state = State::load(&state_path);
    let mut notice = None;
    if let Some(pack) = arg("--import") {
        notice = Some(match state.import_pack(pack.as_ref()) {
            Ok(n) => {
                state.save(&state_path);
                format!("Imported {n} servers")
            }
            Err(e) => e,
        });
    }

    // First run, or an import: start from the Tauri app's player history, so
    // the chart has the same data to show.
    let history = dir.join("history.json");
    if !history.exists() || arg("--import").is_some() {
        if let Some(tauri) = std::env::var_os("APPDATA").map(|d| std::path::PathBuf::from(d).join("ar.nostalgia.yaqs").join("history.json")) {
            let _ = std::fs::copy(tauri, &history);
        }
    }

    if let Some(name) = arg("--view") {
        if let Some(c) = state.categories.iter().find(|c| c.name.eq_ignore_ascii_case(&name)) {
            state.view = model::View::Category { id: c.id.clone() };
        }
    }
    let select = arg("--select");
    let maximized = args.iter().any(|a| a == "--maximized");

    let (backend, rx) = backend::Backend::start(&dir, state.settings.query_rate);

    if let Some(n) = arg("--demo").and_then(|n| n.parse::<u32>().ok()) {
        notice = Some(demo(&backend, &mut state, n));
        state.save(&state_path);
    }

    gpui_kit::application().with_assets(AppAssets).run(move |cx| {
        gpui_kit::init(cx);
        cx.text_system()
            .add_fonts(vec![
                include_bytes!("../assets/fonts/Inter-400.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Inter-500.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Inter-600.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Inter-700.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Jost-600.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Jost-700.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/Jost-800.ttf").as_slice().into(),
                include_bytes!("../assets/fonts/JetBrainsMono-400.ttf").as_slice().into(),
            ])
            .expect("embedded fonts");
        theme::apply(cx);

        let history = backend.history.clone();
        cx.on_app_quit(move |_| {
            let h = history.clone();
            async move { h.save() }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1440.), px(880.)), cx);
        let options = WindowOptions {
            window_bounds: Some(if maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }),
            window_min_size: Some(size(px(900.), px(560.))),
            titlebar: Some(TitlebarOptions { title: Some("YAQS".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| app::Yaqs::new(backend, rx, state, state_path, notice, select, window, cx))
        })
        .expect("failed to open window");
        eprintln!("window opened {:?} after start", started.elapsed());
    });
}

/// Fills the list with N servers from the master list, in a "Demo" category.
fn demo(backend: &backend::Backend, state: &mut State, n: u32) -> String {
    let Ok(key) = std::env::var("STEAM_KEY") else {
        return "--demo needs a Steam Web API key in STEAM_KEY".into();
    };
    let filter = yaqs_core::master::Filter { appid: 10, gamedir: Some("cstrike".into()), limit: Some(n), ..Default::default() };
    let list = match futures::executor::block_on(backend.browse(key, filter)) {
        Ok(l) => l,
        Err(e) => return e,
    };
    let id = match state.categories.iter().find(|c| c.name == "Demo") {
        Some(c) => c.id.clone(),
        None => {
            let id = model::uid();
            state.categories.push(model::Category { id: id.clone(), name: "Demo".into(), color: model::SWATCHES[3].into() });
            id
        }
    };
    let mut added = 0;
    for s in list.into_iter().take(n as usize) {
        if state.servers.iter().any(|x| x.addr == s.addr) {
            continue;
        }
        state.servers.push(SavedServer {
            addr: s.addr,
            category: Some(id.clone()),
            added_at: yaqs_core::poller::now_ms() as f64,
            ..Default::default()
        });
        added += 1;
    }
    format!("Demo: added {added} servers from the master list")
}
