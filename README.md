# YAQS Desktop

YAQS ("Yet Another Query Server") as an installed Windows and Linux app: a live game-server watcher in the spirit of HLSW, built in **Rust with GPUI**, drawn on the GPU with no browser inside. There's no separate server: YAQS sends the A2S queries straight from your PC.

It works with any game that speaks Valve's A2S protocol: GoldSrc (CS 1.6, CZ, DoD, TFC, HL) and Source/Source 2 (CS:S, CS2, TF2, GMod, L4D2, Rust…). LAN servers work too.

## Features

- **Refresh like HLSW:** your list every 2 s (configurable) and the selected server every second. Rows flash **green** when players join or a server comes back, **red** when players leave or it goes down, and **blue** on a map change.
- **HLSW-style info box:** ping graph with average, location (flag, country, ISP), game, players, map and next map, time left, limits, friendly fire, addons (AMX Mod X, Metamod, ReAPI, ReUnion, SourceMod…), version and contact. Players and rules (cvars) are tabs below it.
- **Gentle on hosting providers:** queries to the same IP are evenly spaced, 5 per second by default (Settings → Refresh), so providers that rate-limit UDP don't drop them and make servers look down.
- **Two languages:** Español (Argentina) and English. YAQS follows the system language by default; change it under ⚙ Options → Language.
- **Right-click menu:** connect, show details, copy the address or the `connect` command, favorite, move to a category, edit, remove. It acts on the clicked server or on the whole selection.
- **Bulk edit:** select several servers and use Edit to change category, favorite, reserved slots, tags or notes at once. Fields you don't touch keep each server's value.
- **Reserved slots:** per server. A server counts as full once max players minus reserved slots are taken. That sets the amber bar and the **Full** badge, drives "Hide full", and puts a tick on the meter.
- **Organizing:** categories, tags, favorites, aliases and notes. You can drag rows onto a category or tag, and multi-select (Ctrl/Shift-click) for bulk changes. Columns are sortable, including address (numeric IP:port).
- **Adding servers:** paste an IP alone and YAQS scans ports 27000–27060 and 28015–28017. Ranges (`ip:27015-27030`) and lists (`ip:27015,27017`) work too. You get a preview before anything is added.
- **Browse Steam's master list:** needs a free Steam Web API key, entered in Settings and stored only on this PC. You can save searches and "Add all" to import a whole community.
- **Buddies and alerts:** see where friends are playing, and get alerted on down, up, N+ players, or a map change. Alerts show as in-app toasts, with optional system notifications and sound.
- **Wall mode:** big cards per category for a second screen. The window title shows `⚠down (players)`.
- **Export/import:** a JSON server pack, compatible with the web version of YAQS.

## Download

Always the newest version:

**Windows**

- Installer: https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/YAQS_x64-setup.exe
- Portable: https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/YAQS_x64-portable.exe

**Linux** (x86-64)

- Ubuntu 22.04+, Debian 12+ and derivatives: https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/YAQS_amd64.deb (`sudo apt install ./YAQS_amd64.deb`)
- Fedora and other rpm distros: https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/YAQS.x86_64.rpm (`sudo dnf install ./YAQS.x86_64.rpm`)
- Any distro, no install: https://github.com/Nostalgia-Gamers/yaqs/releases/latest/download/YAQS_amd64.AppImage (`chmod +x` and run; needs FUSE 2: `libfuse2` on Ubuntu, `fuse-libs` on Fedora)

## Updates

YAQS checks for a newer version when it starts and every 6 hours. If it finds one, it downloads it, verifies its signature against the public key built into the app, installs it and restarts:

- **Installed copies on Windows** run the new installer in passive mode.
- **Portable copies on Windows** download the new portable exe, swap their own file and keep `YAQS-data`.
- **.deb and .rpm installs on Linux** download the new package and reinstall it; the system asks for your password (pkexec), as for any package install.
- **AppImages** replace their own file.

Linux `.rpm` packages are only built for stable versions (rpm can't express `1.2.3-beta.1`), so an rpm install on the Beta channel waits for the next stable version. The `.deb` and the AppImage get betas too.

There are two channels, chosen in Settings → Updates:

| Channel | Gets | Reads |
|---|---|---|
| **Stable** | tested releases (`v1.2.3`) | `/releases/latest/download/latest.json` (GitHub never counts a pre-release as "latest") |
| **Beta** | pre-releases (`v1.2.3-beta.1`) first, then the stable version when it's out | `/releases/download/channel-beta/latest.json` |

"Automatic" (the default) follows Beta when the running version is a pre-release, and Stable otherwise. So installing a beta once puts that PC on the beta channel. YAQS never downgrades: switching back to Stable waits for the next stable version.

## Releasing

Work happens on `develop`. `master` only gets what's ready for everyone.

1. **Beta, for testing:** on `develop`, tag and push, e.g. `git tag v0.2.0-beta.1 && git push origin develop v0.2.0-beta.1`.
   - CI publishes a pre-release and moves the beta channel to it, so beta installs update.
   - Stable installs don't see it.
2. **Iterate:** fix things and tag `v0.2.0-beta.2`, `-beta.3`… as needed.
3. **Stable, for everyone:** merge `develop` into `master`, then tag the same version without the suffix: `git checkout master && git merge develop && git tag v0.2.0 && git push origin master v0.2.0`.
   - Everyone updates, including beta installs, because `0.2.0` is newer than `0.2.0-beta.N`.

For each tag, the **Build** workflow:
- runs the checks;
- builds the Windows installer and portable exe on `windows-latest`, and the `.deb`, `.rpm` (stable only) and AppImage on `ubuntu-22.04`;
- publishes the release with all of them, their `.sig` signatures, `latest.json`, always-latest copies and `SHA256SUMS.txt`.

A stable tag must point to a commit on `master`.

The tag decides the version (`tools/release_version.py`, strict semver, as in nginmod). A release that already exists is never overwritten.

Updates are signed with the key in the `TAURI_SIGNING_PRIVATE_KEY` repository secret. The same key lives in `%USERPROFILE%\.tauri\yaqs.key` on the maintainer's PC. **Back it up:** without it, no update can ever reach existing installs again, and you'd have to ship a new public key and ask everyone to reinstall.

## Portable

`YAQS_<version>_x64-portable.exe` is a single file that needs no install. Any copy of the exe whose name contains "portable" keeps its server list and settings in a `YAQS-data` folder next to itself instead of `%APPDATA%\ar.nostalgia.yaqs`, so the app and its data move together, for example on a USB stick.

## Your data

The list and settings are in `state.json`, next to the player history (`history.json`):

- Windows: `%APPDATA%\ar.nostalgia.yaqs`
- Linux: `~/.local/share/ar.nostalgia.yaqs`

Versions before 0.2 were a Tauri app and kept the list in the webview's storage. The first run of 0.2 reads it from there, without changing it, and writes `state.json`.

## Build

You need Rust, and Node 20+ for the country flags. On Windows: the MSVC toolchain and Visual Studio Build Tools with "Desktop development with C++". On Linux:

- Ubuntu/Debian: `sudo apt install libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libfontconfig-dev build-essential cmake pkg-config`
- Fedora: `sudo dnf install libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel fontconfig-devel gcc-c++ cmake`

```sh
npm ci                                  # the flags
cd crates/yaqs-gpui
YAQS_DATA=/tmp/yaqs cargo run           # try it without touching your own list
cargo test
(cd ../yaqs-core && cargo test)
```

Packages:

```sh
tools/package_linux.sh 0.2.0            # Linux: out/*.deb, .rpm, .AppImage (needs cargo-deb, cargo-generate-rpm)
cd crates/yaqs-gpui && cargo build --release && npx tauri bundle --bundles nsis   # Windows installer
node scripts/portable.mjs               # Windows portable exe, from that same build
```

`tauri bundle` is only the installer maker here. It gives the same installer the Tauri versions had, so those upgrade in place.

## Layout

```
crates/yaqs-core/src/      the backend, no UI
  a2s.rs                   A2S client: challenges, GoldSrc + Source split packets, bzip2
  poller.rs                per-server intervals, results in batches
  discover.rs              IP-only port scan, ranges and lists for the add box
  history.rs               player counts for the chart
  geo.rs, master.rs        country/ISP lookups; Steam's master list
crates/yaqs-gpui/src/      the app
  app.rs                   the window: state, keyboard, live updates, toolbar
  model.rs                 what's saved, import/export, table rows, totals
  sidebar.rs, table.rs, chart.rs, detail.rs, pages.rs   the panels
  overlay.rs, dialogs.rs   menus, selects, questions, toasts; add, settings, bulk edit
  alerts.rs                alert rules, notifications, sound
  i18n.rs                  Español (Argentina) and English
  migrate.rs, update.rs    the list from Tauri versions; automatic updates
src/, src-tauri/           the Tauri + React app this replaced (its icons are still used)
```
