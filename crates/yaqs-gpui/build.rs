//! Embeds the flag SVGs from flag-icons (installed by `npm ci` at the repo
//! root) and, on Windows, the app icon.

use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let flags = root.join("node_modules/flag-icons/flags/4x3");
    println!("cargo:rerun-if-changed={}", flags.display());
    let mut arms = String::new();
    if let Ok(dir) = fs::read_dir(&flags) {
        let mut files: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "svg")).collect();
        files.sort();
        for p in files {
            let cc = p.file_stem().unwrap().to_string_lossy().to_string();
            arms.push_str(&format!("        {cc:?} => Some(include_bytes!({:?})),\n", p.display().to_string()));
        }
    } else {
        println!("cargo:warning=no flag-icons in node_modules; run npm ci at the repo root for flags");
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("flags.rs");
    fs::write(out, format!("pub fn flag_svg(cc: &str) -> Option<&'static [u8]> {{\n    match cc {{\n{arms}        _ => None,\n    }}\n}}\n")).unwrap();

    #[cfg(windows)]
    {
        let icon = root.join("src-tauri/icons/icon.ico");
        println!("cargo:rerun-if-changed={}", icon.display());
        if let Err(e) = winresource::WindowsResource::new().set_icon(&icon.display().to_string()).compile() {
            println!("cargo:warning=app icon not embedded: {e}");
        }
    }
}
