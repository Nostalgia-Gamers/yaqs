//! Updates from GitHub Releases, on two channels:
//! - stable: /releases/latest/download/latest.json (never a pre-release)
//! - beta:   the channel-beta release's latest.json, which CI points at the
//!   newest pre-release or stable version, whichever is newer.
//!
//! Every kind of install downloads its own package and checks it against the
//! public key below before touching anything: the NSIS installer or the
//! portable exe on Windows; the .deb, .rpm (both through pkexec) or AppImage on
//! Linux. The manifest, the key and the package names are the ones the Tauri
//! versions used, so those update to this one by themselves.

use crate::paths::VERSION;
use base64::Engine;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const STABLE: &str = "https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/latest.json";
const BETA: &str = "https://github.com/Nostalgia-Gamers/yaqs/releases/download/channel-beta/latest.json";
const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDk5RURBNUE4NkRENzg4NTcKUldSWGlOZHRxS1h0bWY4aUZNTWhvSU5OSlJtUHlqalpxbGtNTXBRdzhIMTlqZlpTN2ZtTUhqcmQK";

/// How this copy was installed, which decides what it downloads.
#[derive(Clone, Copy, PartialEq, Debug)]
#[allow(dead_code)] // each system only builds some of these
pub enum Install {
    WindowsSetup,
    WindowsPortable,
    Deb,
    Rpm,
    AppImage,
    /// A development build or an unpacked binary: nothing to update.
    Unknown,
}

impl Install {
    /// The entry in latest.json.
    fn platform(self) -> Option<&'static str> {
        Some(match self {
            Install::WindowsSetup => "windows-x86_64",
            Install::WindowsPortable => "windows-x86_64-portable",
            Install::Deb => "linux-x86_64-deb",
            Install::Rpm => "linux-x86_64-rpm",
            Install::AppImage => "linux-x86_64-appimage",
            Install::Unknown => return None,
        })
    }

    #[cfg(windows)]
    pub fn detect() -> Install {
        if crate::paths::portable_dir().is_some() {
            return Install::WindowsPortable;
        }
        let setup = std::env::current_exe().is_ok_and(|e| e.with_file_name("uninstall.exe").exists());
        if setup { Install::WindowsSetup } else { Install::Unknown }
    }

    #[cfg(not(windows))]
    pub fn detect() -> Install {
        if std::env::var_os("APPIMAGE").is_some() {
            return Install::AppImage;
        }
        let Ok(exe) = std::env::current_exe() else { return Install::Unknown };
        if !exe.starts_with("/usr") {
            return Install::Unknown;
        }
        let owns = |cmd: &str, arg: &str| std::process::Command::new(cmd).arg(arg).arg(&exe).output().is_ok_and(|o| o.status.success());
        if owns("rpm", "-qf") {
            Install::Rpm
        } else if owns("dpkg", "-S") {
            Install::Deb
        } else {
            Install::Unknown
        }
    }
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    platforms: HashMap<String, Asset>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    signature: String,
    url: String,
}

/// The channel this copy follows: the setting, or beta when running a beta.
pub fn channel_for(setting: &str) -> &'static str {
    match setting {
        "stable" => "stable",
        "beta" => "beta",
        _ if VERSION.contains('-') => "beta",
        _ => "stable",
    }
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(180)).user_agent("YAQS updater").build().expect("http client")
}

fn parse_version(v: &str) -> Result<semver::Version, String> {
    semver::Version::parse(v.trim().trim_start_matches('v')).map_err(|e| format!("bad version {v}: {e}"))
}

fn newer(mut m: Manifest, current: &str, install: Install) -> Result<Option<(String, Asset)>, String> {
    if parse_version(&m.version)? <= parse_version(current)? {
        return Ok(None);
    }
    Ok(install.platform().and_then(|p| m.platforms.remove(p)).map(|a| (m.version, a)))
}

/// The newer version on `channel` for this kind of install, if any.
pub async fn check(channel: &'static str, install: Install) -> Result<Option<(String, Asset)>, String> {
    let url = if channel == "beta" { BETA } else { STABLE };
    let res = http().get(url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
    newer(res.json().await.map_err(|e| e.to_string())?, VERSION, install)
}

/// Verifies `data` against a base64 minisign signature.
fn verify(pubkey: &str, data: &[u8], signature: &str) -> Result<(), String> {
    let text = |b64: &str| {
        let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| e.to_string())?;
        String::from_utf8(bytes).map_err(|e| e.to_string())
    };
    let pk = minisign_verify::PublicKey::decode(&text(pubkey)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&text(signature)?).map_err(|e| e.to_string())?;
    pk.verify(data, &sig, true).map_err(|_| "signature does not match: refusing the update".to_string())
}

/// What to start once YAQS has quit.
#[derive(Debug)]
pub enum Next {
    /// Restart from this path.
    #[cfg_attr(windows, allow(dead_code))]
    Restart(PathBuf),
    /// Something already waits for YAQS to exit and starts the new version.
    #[cfg_attr(not(windows), allow(dead_code))]
    Quit,
}

/// Downloads, verifies and installs `asset`.
pub async fn install(asset: Asset, install: Install) -> Result<Next, String> {
    let res = http().get(&asset.url).send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
    let bytes = res.bytes().await.map_err(|e| e.to_string())?;
    verify(PUBKEY, &bytes, &asset.signature)?;
    tokio::task::spawn_blocking(move || put_in_place(&bytes, install)).await.map_err(|e| e.to_string())?
}

/// Swaps the file at `path` for `bytes`; the old one stays put on any failure.
#[cfg_attr(windows, allow(dead_code))]
fn replace_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let new = path.with_extension("new");
    let write = || -> std::io::Result<()> {
        std::fs::write(&new, bytes)?;
        std::fs::set_permissions(&new, std::fs::metadata(path)?.permissions())?;
        std::fs::rename(&new, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("can't replace {}: {e}", path.display())
    })
}

#[cfg(not(windows))]
fn put_in_place(bytes: &[u8], install: Install) -> Result<Next, String> {
    if install == Install::AppImage {
        let path = PathBuf::from(std::env::var_os("APPIMAGE").ok_or("not running from an AppImage")?);
        replace_file(&path, bytes)?;
        return Ok(Next::Restart(path));
    }
    let ext = if install == Install::Rpm { ".rpm" } else { ".deb" };
    // A private folder: nobody else can swap the package between the check
    // above and the install.
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let pkg = dir.path().join(format!("yaqs-update{ext}"));
    std::fs::write(&pkg, bytes).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // The package managers also bring in a library the package newly needs;
    // plain rpm and dpkg would only refuse.
    let has = |cmd: &str| std::process::Command::new(cmd).arg("--version").output().is_ok_and(|o| o.status.success());
    let args: &[&str] = match (install, has("dnf"), has("apt-get")) {
        (Install::Rpm, true, _) => &["dnf", "install", "-y"],
        (Install::Rpm, false, _) => &["rpm", "-U", "--replacepkgs"],
        (_, _, true) => &["apt-get", "install", "-y"],
        _ => &["dpkg", "-i"],
    };
    let done = std::process::Command::new("pkexec").args(args).arg(&pkg).status().is_ok_and(|s| s.success());
    if done { Ok(Next::Restart(exe)) } else { Err("the package was not installed".into()) }
}

#[cfg(windows)]
fn put_in_place(bytes: &[u8], install: Install) -> Result<Next, String> {
    if install == Install::WindowsSetup {
        let setup = std::env::temp_dir().join("YAQS-update-setup.exe");
        std::fs::write(&setup, bytes).map_err(|e| e.to_string())?;
        // Passive, restart YAQS when done, updating: what Tauri's updater passes.
        std::process::Command::new(&setup).args(["/P", "/R", "/UPDATE"]).spawn().map_err(|e| e.to_string())?;
        return Ok(Next::Quit);
    }
    // A running exe can't be overwritten on Windows, but it can be renamed.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let new = exe.with_extension("exe.new");
    std::fs::write(&new, bytes).map_err(|e| format!("can't write the update next to the exe: {e}"))?;
    let old = old_path(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe); // put the current version back
        return Err(e.to_string());
    }
    relaunch_after_exit(&exe)?;
    Ok(Next::Quit)
}

#[cfg(windows)]
fn old_path(exe: &Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Removes the previous exe a portable update left behind (it was running then).
pub fn cleanup() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(old_path(&exe));
    }
}

/// Starts `exe` a moment after this process exits.
#[cfg(windows)]
fn relaunch_after_exit(exe: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

    // raw_arg, not arg: Rust would escape the quotes as \" , which cmd.exe
    // doesn't understand, and `start` would silently fail.
    let line = format!("/C ping 127.0.0.1 -n 2 >nul & start \"\" \"{}\"", exe.display());
    let spawn = |flags: u32| std::process::Command::new("cmd").raw_arg(&line).creation_flags(flags).spawn();
    // Leave any job object we were started in, so the relauncher survives our
    // exit; some launchers' jobs forbid that, so fall back to staying in it.
    spawn(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| spawn(CREATE_NO_WINDOW | DETACHED_PROCESS))
        .map(|_| ())
        .map_err(|e| format!("can't restart YAQS: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str) -> Manifest {
        let json = format!(r#"{{"version":"{version}","notes":"","platforms":{{"linux-x86_64-deb":{{"signature":"s","url":"u.deb"}},"windows-x86_64":{{"signature":"s","url":"u.exe"}}}}}}"#);
        serde_json::from_str(&json).unwrap()
    }

    #[test]
    fn only_a_newer_version_with_our_package() {
        let find = |v: &str, cur: &str, i| newer(manifest(v), cur, i).unwrap().map(|(v, a)| (v, a.url));
        assert_eq!(find("0.2.0", "0.1.9", Install::Deb), Some(("0.2.0".into(), "u.deb".into())));
        assert_eq!(find("0.2.0", "0.2.0-beta.3", Install::WindowsSetup), Some(("0.2.0".into(), "u.exe".into())));
        assert_eq!(find("0.2.0", "0.2.0", Install::Deb), None);
        assert_eq!(find("0.1.9", "0.2.0-beta.1", Install::Deb), None, "never a downgrade");
        assert_eq!(find("0.2.0", "0.1.0", Install::Rpm), None, "betas ship no .rpm");
        assert_eq!(find("0.2.0", "0.1.0", Install::Unknown), None);
        assert!(newer(manifest("latest"), "0.1.0", Install::Deb).is_err());
    }

    #[test]
    fn unsigned_packages_are_refused() {
        assert!(verify(PUBKEY, b"data", "").is_err());
        // A well-formed signature, by some other key.
        let sig = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";
        let b64 = base64::engine::general_purpose::STANDARD.encode(sig);
        assert!(verify(PUBKEY, b"test", &b64).is_err());
        let theirs = base64::engine::general_purpose::STANDARD.encode("untrusted comment: minisign public key\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3");
        assert!(verify(&theirs, b"test", &b64).is_ok(), "the check itself works");
        assert!(verify(&theirs, b"tesT", &b64).is_err());
    }

    #[test]
    fn replacing_a_file_keeps_its_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("YAQS.AppImage");
        std::fs::write(&path, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            replace_file(&path, b"new").unwrap();
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(std::fs::read(&path).unwrap(), b"new");
        }
        assert!(replace_file(&dir.path().join("missing"), b"x").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing left behind");
    }
}
