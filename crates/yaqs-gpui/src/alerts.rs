//! Turns live updates into alerts: rule matches and buddies joining. Shown as
//! toasts, and as system notifications and a beep when turned on. Ported from
//! src/lib/alerts.ts.

use crate::i18n::t;
use crate::model::{buddy_needles, is_buddy, row_name, AlertKind, AlertRule, State};
use std::collections::HashSet;
use std::sync::Arc;
use yaqs_core::poller::ServerResult;

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub title: String,
    pub body: String,
    pub addr: String,
}

fn in_scope(rule: &AlertRule, addr: &str, category: Option<&str>) -> bool {
    match rule.scope.split_once(':') {
        None => rule.scope == "all",
        Some(("srv", a)) => a == addr,
        Some(("cat", c)) => category == Some(c),
        _ => false,
    }
}

/// The alerts one new result sets off.
pub fn check(state: &State, prev: Option<&Arc<ServerResult>>, next: &ServerResult) -> Vec<Event> {
    // First sight is a baseline, not an event.
    let (Some(prev), true) = (prev, !state.alerts.is_empty() || !state.buddies.is_empty()) else { return vec![] };
    let Some(saved) = state.server(&next.addr) else { return vec![] };
    let t = t();
    let name = row_name(saved, Some(next));
    let map = next.info.as_ref().map_or("", |i| i.map.as_str());
    let mut out = vec![];
    let mut fire = |title: String, body: String| out.push(Event { title, body, addr: next.addr.clone() });

    for rule in state.alerts.iter().filter(|r| r.enabled && in_scope(r, &next.addr, saved.category.as_deref())) {
        match rule.kind {
            AlertKind::Offline if prev.online && !next.online => fire((t.ev_down)(&name), (t.ev_down_body)(&next.addr)),
            AlertKind::Online if !prev.online && next.online => fire((t.ev_up)(&name), (t.ev_up_body)(map)),
            AlertKind::Players if next.online => {
                let at = rule.threshold.unwrap_or(1);
                let count = |r: &ServerResult| r.info.as_ref().map_or(0, |i| i.players as u32);
                if count(prev) < at && count(next) >= at {
                    fire((t.ev_players)(&name, count(next) as usize), (t.ev_players_body)(at as usize, map));
                }
            }
            AlertKind::Map if prev.online && next.online => {
                let before = prev.info.as_ref().map_or("", |i| i.map.as_str());
                if !before.is_empty() && !map.is_empty() && before != map {
                    fire((t.ev_map)(&name), format!("{before} → {map}"));
                }
            }
            _ => {}
        }
    }

    // Compare two fetched lists only: the first list a server gets is a
    // baseline, not a crowd of buddies who all "just joined".
    let needles = buddy_needles(&state.buddies);
    if !needles.is_empty() && next.online && matches!((prev.players_at, next.players_at), (Some(a), Some(b)) if b > a) {
        let before: HashSet<&str> = prev.players.iter().map(|p| p.name.as_str()).collect();
        for p in next.players.iter().filter(|p| !before.contains(p.name.as_str()) && is_buddy(&p.name, &needles)) {
            fire((t.ev_joined)(&p.name), format!("{name} ({map})"));
        }
    }
    out
}

/// Shows a system notification without making the UI wait for the desktop.
pub fn notify(title: String, body: String) {
    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.appname("YAQS").summary(&title).body(&body);
        #[cfg(windows)]
        n.app_id(crate::paths::APP_ID);
        #[cfg(not(windows))]
        n.icon("yaqs").hint(notify_rust::Hint::DesktopEntry("YAQS".into()));
        if let Err(e) = n.show() {
            eprintln!("notification failed: {e}");
        }
    });
}

/// Registers the app's notification identity (AppUserModelID) for this user.
/// Windows drops toasts from an ID it doesn't know; the installer's Start menu
/// shortcut registers it, but a portable copy has no shortcut.
#[cfg(windows)]
pub fn register(dir: &std::path::Path) {
    let icon = dir.join("notification-icon.png");
    let _ = std::fs::write(&icon, include_bytes!("../../../src-tauri/icons/128x128.png"));
    if let Ok(key) = windows_registry::CURRENT_USER.create(format!(r"Software\Classes\AppUserModelId\{}", crate::paths::APP_ID)) {
        let _ = key.set_string("DisplayName", "YAQS");
        let _ = key.set_string("IconUri", icon.display().to_string());
    }
}

/// The alert sound as a WAV file: an 880 Hz square wave fading out over 0.18 s.
fn beep_wav() -> Vec<u8> {
    const RATE: u32 = 22_050;
    let n = RATE / 5;
    let mut wav = Vec::with_capacity(44 + n as usize * 2);
    wav.extend(b"RIFF");
    wav.extend((36 + n * 2).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes()); // PCM
    wav.extend(1u16.to_le_bytes()); // mono
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((n * 2).to_le_bytes());
    for i in 0..n {
        let at = i as f32 / RATE as f32;
        let gain = 0.06 * (0.0001f32 / 0.06).powf((at / 0.18).min(1.));
        let square = if (at * 880.).fract() < 0.5 { 1. } else { -1. };
        wav.extend(((square * gain * i16::MAX as f32) as i16).to_le_bytes());
    }
    wav
}

#[cfg(windows)]
pub fn beep() {
    use windows_sys::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    static WAV: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wav = WAV.get_or_init(beep_wav);
    // SAFETY: the buffer is a complete WAV file and lives as long as the program.
    unsafe { PlaySoundA(wav.as_ptr(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// Plays through the desktop's own player, so YAQS needs no audio library and
/// keeps no audio thread or stream open for a beep now and then.
#[cfg(not(windows))]
pub fn beep() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    std::thread::spawn(|| {
        let Ok(mut file) = tempfile::Builder::new().suffix(".wav").tempfile() else { return };
        if file.write_all(&beep_wav()).is_err() {
            return;
        }
        for player in ["pw-play", "paplay", "aplay"] {
            let played = Command::new(player).arg(file.path()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            if played.is_ok_and(|s| s.success()) {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use crate::model::tests::result;
    use yaqs_core::a2s::Player;

    fn setup(kind: AlertKind, scope: &str) -> State {
        i18n::set_lang("en");
        let mut s = State::default();
        s.add_servers(vec![("1.1.1.1:1".into(), None)], Some("c".into()), &[]);
        s.alerts = vec![AlertRule { id: "r".into(), kind, scope: scope.into(), threshold: Some(10), enabled: true }];
        s
    }

    fn offline() -> Arc<ServerResult> {
        let mut r = (*result("1.1.1.1:1", 0, "a")).clone();
        r.online = false;
        Arc::new(r)
    }

    #[test]
    fn rules_fire_on_the_change_only() {
        let up = result("1.1.1.1:1", 5, "a");
        let s = setup(AlertKind::Offline, "cat:c");
        assert!(check(&s, None, &offline()).is_empty(), "first sight is a baseline");
        assert_eq!(check(&s, Some(&up), &offline()).len(), 1);
        assert!(check(&s, Some(&offline()), &offline()).is_empty());
        assert!(check(&setup(AlertKind::Offline, "cat:other"), Some(&up), &offline()).is_empty());
        assert!(check(&setup(AlertKind::Offline, "srv:2.2.2.2:2"), Some(&up), &offline()).is_empty());
        assert_eq!(check(&setup(AlertKind::Online, "srv:1.1.1.1:1"), Some(&offline()), &up).len(), 1);

        let s = setup(AlertKind::Players, "all");
        let fired = check(&s, Some(&up), &result("1.1.1.1:1", 12, "a"));
        assert_eq!(fired[0].body, "Reached 10+ players on a.");
        assert!(check(&s, Some(&result("1.1.1.1:1", 11, "a")), &result("1.1.1.1:1", 12, "a")).is_empty());

        let mut s = setup(AlertKind::Map, "all");
        assert_eq!(check(&s, Some(&up), &result("1.1.1.1:1", 5, "b"))[0].body, "a → b");
        s.alerts[0].enabled = false;
        assert!(check(&s, Some(&up), &result("1.1.1.1:1", 5, "b")).is_empty());
    }

    #[test]
    fn buddies_joining() {
        let mut s = setup(AlertKind::Map, "all");
        s.alerts.clear();
        s.buddies = vec!["shiobi".into()];
        let list = |at: Option<u64>, names: &[&str]| {
            let mut r = (*result("1.1.1.1:1", 5, "a")).clone();
            r.players = names.iter().map(|n| Player { name: n.to_string(), score: 0, duration: 0., bot: false }).collect();
            r.players_at = at;
            Arc::new(r)
        };
        assert!(check(&s, Some(&list(None, &[])), &list(Some(1), &["Shiobi"])).is_empty(), "the first list is a baseline");
        assert_eq!(check(&s, Some(&list(Some(1), &["x"])), &list(Some(2), &["x", "[NG] Shiobi"]))[0].title, "[NG] Shiobi joined");
        assert!(check(&s, Some(&list(Some(1), &["Shiobi"])), &list(Some(2), &["Shiobi"])).is_empty());
    }

    #[test]
    fn the_beep_is_a_valid_wav() {
        let w = beep_wav();
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
    }
}
