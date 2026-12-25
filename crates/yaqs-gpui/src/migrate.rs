//! Brings the server list and settings over from the Tauri versions, which
//! kept them in the webview's localStorage under "yaqs:v1". Works on a copy:
//! the old files are never opened in place, so going back stays possible.

use crate::model::State;
use serde_json::Value;
use std::path::Path;

const KEY: &str = "yaqs:v1";

pub fn from_tauri(data_dir: &Path) -> Option<State> {
    let text = from_webkit(&data_dir.join("localstorage")).or_else(|| from_webview2(data_dir))?;
    let raw: Value = serde_json::from_str(&text).ok()?;
    raw["servers"].is_array().then(|| State::from_value(&raw))
}

fn copy_dir(from: &Path) -> Option<tempfile::TempDir> {
    let tmp = tempfile::tempdir().ok()?;
    for f in std::fs::read_dir(from).ok()?.flatten().filter(|f| f.path().is_file()) {
        // The LOCK file is held (and useless) while the old app runs.
        if f.file_name() != "LOCK" {
            std::fs::copy(f.path(), tmp.path().join(f.file_name())).ok()?;
        }
    }
    Some(tmp)
}

fn utf16(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    String::from_utf16(&units).ok()
}

/// WebKitGTK (Linux): one SQLite file per origin, values in UTF-16.
#[cfg(target_os = "linux")]
fn from_webkit(dir: &Path) -> Option<String> {
    let tmp = copy_dir(dir)?;
    let mut dbs: Vec<_> = std::fs::read_dir(tmp.path()).ok()?.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "localstorage")).collect();
    // A dev build's origin (http://localhost:1420) comes after the real one.
    dbs.sort_by_key(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("tauri_")));
    dbs.iter().find_map(|p| {
        let db = rusqlite::Connection::open(p).ok()?;
        let value: Vec<u8> = db.query_row("SELECT value FROM ItemTable WHERE key = ?1", [KEY], |r| r.get(0)).ok()?;
        utf16(&value)
    })
}

#[cfg(not(target_os = "linux"))]
fn from_webkit(_: &Path) -> Option<String> {
    None
}

/// WebView2 (Windows): Chromium's LevelDB, in the local app data folder for an
/// installed copy or next to the data of a portable one.
fn from_webview2(data_dir: &Path) -> Option<String> {
    let local = dirs::data_local_dir().map(|d| d.join(crate::paths::APP_ID));
    [Some(data_dir.to_path_buf()), local].into_iter().flatten().find_map(|d| from_leveldb(&d.join("EBWebView/Default/Local Storage/leveldb")))
}

fn from_leveldb(dir: &Path) -> Option<String> {
    let tmp = copy_dir(dir)?;
    let opts = rusty_leveldb::Options { create_if_missing: false, ..Default::default() };
    let mut db = rusty_leveldb::DB::open(tmp.path(), opts).ok()?;
    let value = ["http://tauri.localhost", "https://tauri.localhost"].iter().find_map(|origin| db.get(format!("_{origin}\0\u{1}{KEY}").as_bytes()))?;
    // Chromium marks the encoding in the first byte: 0 UTF-16, 1 Latin-1.
    match value.split_first()? {
        (0, rest) => utf16(rest),
        (1, rest) => Some(rest.iter().map(|b| *b as char).collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = r#"{"version":3,"servers":[{"addr":"1.1.1.1:27015","category":null,"tags":["ñandú"],"addedAt":1}],"settings":{"lang":"es-AR"},"view":{"kind":"favorites"}}"#;

    fn utf16_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn assert_loaded(s: Option<State>) {
        let s = s.expect("the old list loads");
        assert_eq!((s.servers[0].tags[0].as_str(), s.settings.lang.as_str()), ("ñandú", "es-AR"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_webkit_storage_and_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("localstorage");
        std::fs::create_dir(&store).unwrap();
        let file = store.join("tauri_localhost_0.localstorage");
        let db = rusqlite::Connection::open(&file).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB NOT NULL ON CONFLICT FAIL)").unwrap();
        db.execute("INSERT INTO ItemTable VALUES (?1, ?2)", rusqlite::params![KEY, utf16_bytes(SAVED)]).unwrap();
        let before = std::fs::read(&file).unwrap();
        // The old app still has it open, with the value only in the WAL.
        assert_loaded(from_tauri(dir.path()));
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    #[test]
    fn reads_webview2_storage() {
        for latin1 in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = dir.path().join("EBWebView/Default/Local Storage/leveldb");
            std::fs::create_dir_all(&store).unwrap();
            let mut value = vec![latin1 as u8];
            value.extend(if latin1 { SAVED.chars().map(|c| c as u8).collect() } else { utf16_bytes(SAVED) });
            let mut db = rusty_leveldb::DB::open(&store, rusty_leveldb::Options::default()).unwrap();
            db.put(b"_http://tauri.localhost\0\x01yaqs:v1", &value).unwrap();
            db.close().unwrap();
            assert_loaded(from_tauri(dir.path()));
        }
    }

    #[test]
    fn nothing_to_bring_over() {
        assert!(from_tauri(tempfile::tempdir().unwrap().path()).is_none());
    }
}
