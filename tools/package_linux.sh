#!/usr/bin/env bash
# Builds YAQS and its Linux packages into out/: .deb, AppImage and, for stable
# versions, .rpm (rpm can't express a pre-release like 1.2.3-beta.1).
# Needs cargo-deb and cargo-generate-rpm; linuxdeploy is downloaded.
# Usage: tools/package_linux.sh <version>
set -euo pipefail
version=${1:?usage: tools/package_linux.sh <version>}
root=$(cd "$(dirname "$0")/.." && pwd)
out=$root/out
mkdir -p "$out"
cd "$root/crates/yaqs-gpui"

export YAQS_VERSION=$version
cargo build --release --locked
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')

cargo deb --no-build --no-strip --deb-version "$version" --output "$out/YAQS_${version}_amd64.deb"
case $version in
  *-*) echo "pre-release: no .rpm" ;;
  *) cargo generate-rpm --target-dir "$target" --set-metadata "version = \"$version\"" --output "$out/YAQS-${version}-1.x86_64.rpm" ;;
esac

# linuxdeploy adds the few libraries a minimal desktop may lack. The graphics
# driver and glibc always come from the system.
tools=$target/appimage-tools
mkdir -p "$tools"
deploy=$tools/linuxdeploy-x86_64.AppImage
if [ ! -x "$deploy" ]; then
  curl -fsSL -o "$deploy.part" https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage
  chmod +x "$deploy.part"
  mv "$deploy.part" "$deploy"
fi
appdir=$target/AppDir
rm -rf "$appdir"
icon=$tools/yaqs.png
cp "$root/src-tauri/icons/128x128@2x.png" "$icon"
# These tools are AppImages themselves; extracting them needs no FUSE.
export APPIMAGE_EXTRACT_AND_RUN=1 LDAI_OUTPUT="$out/YAQS_${version}_amd64.AppImage" OUTPUT="$out/YAQS_${version}_amd64.AppImage"
"$deploy" --appdir "$appdir" --executable "$target/release/yaqs" --desktop-file packaging/YAQS.desktop --icon-file "$icon" --output appimage
ls -l "$out"
