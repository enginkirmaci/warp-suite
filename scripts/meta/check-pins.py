#!/usr/bin/env python3
"""Check the suite's pin table against the app checkouts it points at.

Run from anywhere: python3 scripts/meta/check-pins.py

`suite.toml` names one released tag per app and one kit tag for the whole
suite. Nothing compared those values to the repositories they describe, so a
typo'd tag, a half-finished kit bump inside one manifest, or an app directory
nobody added to the table all read as healthy until a release failed hours
later in a download step.

The rules, and why each one is worth a gate:

- **A pin never runs ahead of the app's own version.** A tag newer than
  `version.toml` cannot exist, because the tag is cut from that file. A pin
  that is *older* is the normal, documented state — an app is released when it
  is released — so that is reported, never failed.
- **One kit tag per app manifest.** The app repositories repeat the kit pin on
  every kit line. A half-applied bump leaves one line on the old tag, and the
  build then resolves two kit versions of the same crate.
- **Every checkout has a pin, and every pin has a checkout.** `apps/<name>` is
  a local symlink, so this only speaks for the checkouts that are present; a
  fresh clone with no links checks nothing and says so.
- **The kit pin names a tag this repository has.** Already checked in CI with a
  fetch; checked here from the local tags too, so a local run catches it.

Exit status is 1 when any rule fails.
"""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SUITE = ROOT / "suite.toml"
APPS = ROOT / "apps"

# `<pnpm>`/`<cargo>` style version spellings both sort the same way for the
# tags this table holds: dotted numbers, optionally with a pre-release tail.
VERSION_RE = re.compile(r"^v?(\d+(?:\.\d+)*)(?:[-+].*)?$")


def parse_version(text: str) -> tuple[int, ...] | None:
    match = VERSION_RE.match(text.strip())
    if not match:
        return None
    return tuple(int(part) for part in match.group(1).split("."))


def comparable(a: tuple[int, ...], b: tuple[int, ...]) -> tuple[int, ...]:
    """Pad the shorter tuple so `0.1.4` and `0.1.4.1` do not compare blind."""
    width = max(len(a), len(b))
    return a + (0,) * (width - len(a)), b + (0,) * (width - len(b))


def local_tags(repo: Path) -> set[str]:
    try:
        out = subprocess.run(
            ["git", "tag", "--list"],
            cwd=repo,
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError:
        return set()
    return {line.strip() for line in out.stdout.splitlines() if line.strip()}


def kit_pins(manifest: Path) -> set[str]:
    """Every `tag = "kits-v…"` in one app manifest."""
    if not manifest.is_file():
        return set()
    return set(re.findall(r'tag\s*=\s*"(kits-v[^"]+)"', manifest.read_text(encoding="utf-8")))


def main() -> int:
    errors: list[str] = []
    notes: list[str] = []

    data = tomllib.loads(SUITE.read_text(encoding="utf-8"))
    suite = data.get("suite", {})
    apps = data.get("apps", {})
    kits = data.get("kits", {})

    # --- the kit pin names a tag this repository carries -------------------
    kit_tag = kits.get("tag", "")
    if not kit_tag:
        errors.append("suite.toml [kits].tag is empty")
    else:
        tags = local_tags(ROOT)
        if tags and kit_tag not in tags:
            errors.append(
                f"suite.toml [kits].tag is {kit_tag}, which is not a tag in this repository"
                f" (newest similar: {', '.join(sorted(t for t in tags if t.startswith('kits-'))[-3:]) or 'none'})"
            )

    # --- each app directory is in the table, and each entry has a directory
    present = {p.name for p in APPS.glob("warp-*") if p.is_dir()}
    listed = set(apps)
    for name in sorted(present - listed):
        errors.append(f"apps/{name} exists but suite.toml has no [apps.{name}]")
    for name in sorted(listed - present):
        notes.append(f"suite.toml lists {name}, which is not linked under apps/ (skipped)")

    # --- per app -----------------------------------------------------------
    for name, entry in apps.items():
        checkout = APPS / name
        if not checkout.is_dir():
            continue

        tag = entry.get("tag", "")
        if not tag:
            errors.append(f"[apps.{name}] has no tag")
            continue

        # one kit tag, not a half-applied bump
        pins = kit_pins(checkout / "Cargo.toml")
        if len(pins) > 1:
            errors.append(
                f"{name} pins {len(pins)} different kit tags in its Cargo.toml"
                f" ({', '.join(sorted(pins))}); a bump left the manifest half-done"
            )

        # a pin never runs ahead of the app's own version
        version_file = checkout / "version.toml"
        if not version_file.is_file():
            notes.append(f"{name} has no version.toml (skipped)")
            continue
        local_text = tomllib.loads(version_file.read_text(encoding="utf-8")).get("version", "")
        local = parse_version(local_text)
        pinned = parse_version(tag)
        if local is None or pinned is None:
            errors.append(f"{name}: cannot read {tag!r} or version {local_text!r} as a version")
            continue
        pinned, local = comparable(pinned, local)
        if pinned > local:
            errors.append(
                f"[apps.{name}] pins {tag}, which is newer than its own version.toml ({local_text})"
                " — a tag cannot exist beyond the version it was cut from"
            )
        elif pinned < local:
            notes.append(f"{name} pin {tag} is behind its checkout ({local_text}); normal until release")

        # the app's kit pin is a tag this repository has
        tags = local_tags(ROOT)
        for pin in sorted(pins):
            if tags and pin not in tags:
                errors.append(f"{name} pins kit tag {pin}, which this repository does not have")

    for note in notes:
        print(f"note: {note}")

    if errors:
        for error in errors:
            print(f"::error::{error}" if _in_actions() else f"error: {error}")
        print(f"\ncheck-pins: {len(errors)} problem(s)")
        return 1

    checked = len([n for n in apps if (APPS / n).is_dir()])
    print(
        f"check-pins: {checked} app(s) checked against suite.toml"
        f" (suite {suite.get('version', '?')}, kits {kit_tag or '?'})"
    )
    return 0


def _in_actions() -> bool:
    import os

    return os.environ.get("GITHUB_ACTIONS") == "true"


if __name__ == "__main__":
    sys.exit(main())
