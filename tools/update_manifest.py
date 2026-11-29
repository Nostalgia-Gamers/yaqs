#!/usr/bin/env python3
"""Write latest.json, the manifest the app reads to update itself.

Installed copies read the entry for their own package, which tauri-plugin-updater
picks as `{os}-{arch}-{bundle}` (the bundle type `tauri build` patched into the
binary), falling back to `{os}-{arch}`:
- windows-x86_64          NSIS installer (also the Windows fallback)
- linux-x86_64-deb        .deb, installed again with dpkg through pkexec
- linux-x86_64-rpm        .rpm, installed again with rpm through pkexec
- linux-x86_64-appimage   AppImage, replaced in place
There is deliberately no `linux-x86_64` fallback: rpm can't express a semver
pre-release (0.1.4-beta.1), so betas ship no .rpm, and an rpm install falling
back to the AppImage entry would try to `rpm -U` an AppImage. Without the
fallback, rpm installs on the beta channel just see no update until the next
stable version.
The portable exe reads windows-x86_64-portable (src-tauri/src/update.rs swaps
its own exe). Each signature is the content of the .sig file `tauri build` /
`tauri signer sign` wrote next to the binary.

Usage: python3 tools/update_manifest.py <version> <repository> <dist dir>
"""

from __future__ import annotations

import json
import sys
from datetime import datetime, timezone
from pathlib import Path


def asset(dist: Path, pattern: str, tag: str, repo: str) -> dict:
    """The single file in dist matching `pattern`, with its .sig."""
    found = [p for p in dist.glob(pattern) if not p.name.endswith(".sig")]
    if len(found) != 1:
        raise SystemExit(f"update_manifest: expected one {pattern} in {dist}, found {[p.name for p in found]}")
    sig = found[0].with_name(found[0].name + ".sig")
    if not sig.is_file():
        raise SystemExit(f"update_manifest: {sig.name} is missing from {dist}")
    return {
        "signature": sig.read_text().strip(),
        "url": f"https://github.com/{repo}/releases/download/{tag}/{found[0].name}",
    }


def main(argv: list[str]) -> int:
    if len(argv) != 4:
        print(__doc__, file=sys.stderr)
        return 2
    version, repo, dist = argv[1], argv[2], Path(argv[3])
    tag = f"v{version}"
    platforms = {
        "windows-x86_64": asset(dist, f"YAQS_{version}_x64-setup.exe", tag, repo),
        "windows-x86_64-portable": asset(dist, f"YAQS_{version}_x64-portable.exe", tag, repo),
        "linux-x86_64-deb": asset(dist, f"YAQS_{version}_amd64.deb", tag, repo),
        "linux-x86_64-appimage": asset(dist, f"YAQS_{version}_amd64.AppImage", tag, repo),
    }
    if "-" not in version:  # stable versions only: see the module docstring
        platforms["linux-x86_64-rpm"] = asset(dist, f"YAQS-{version}-1.x86_64.rpm", tag, repo)
    manifest = {
        "version": version,
        "notes": f"https://github.com/{repo}/releases/tag/{tag}",
        "pub_date": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "platforms": platforms,
    }
    (dist / "latest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
