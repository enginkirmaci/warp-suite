#!/usr/bin/env python3
"""Every app ships its own icon set, so one file name is five apps' namespace.

The audit that produced this check found 129 distinct glyphs stored as 249
files: 114 copies of something another app already had, and 10 names that two
apps draw *differently*. Neither is a build error, which is exactly why it
went unnoticed — nothing fails, the family just quietly stops looking like one
product.

One rule, about the name rather than the picture: a name that more than one app
ships must carry identical bytes, unless it is listed in `DIFFERENT` below. Two
apps agreeing on a name and disagreeing on the glyph is the failure; five apps
each coining their own name is merely wasteful, and a separate concern.

What this deliberately does *not* check, and why:

- **`fill`/`stroke`.** gpui renders every `Svg` through
  `svg_renderer::render_alpha_mask` — it rasterises the document to an alpha
  mask and paints it in the element's `text_color`. A glyph with no `fill` is
  therefore correct and common here, and a rule demanding `fill="currentColor"`
  would have flagged 15 icons that are all right. What does break the tint is a
  *literal* colour, so that is what is checked.
- **Stroke width.** The audit listed 1.8 / 1.9 / 2.2 outliers, and every one of
  them is a brand mark (`icon-logo-mark`, the two `packaging` logos and the kit
  `marks/`): a logo is drawn once at its own weight and is not part of the
  24-grid icon set. Checking it would demand changing six logos to satisfy a
  rule that exists for glyphs beside text.

Exit 1 prints each offender with both hashes and the files. A no-op change
otherwise: the current tree is recorded in `DIFFERENT`, so this starts green
and fails only on new drift.
"""

from __future__ import annotations

import hashlib
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
ICON_DIRS = sorted((ROOT / "apps").glob("*/assets/icons"))
FAMILY_DIR = ROOT / "kits" / "warpui-kit-platform" / "assets" / "icons"
MARKS_DIR = ROOT / "kits" / "warpui-kit-core" / "assets" / "marks"
PACKAGING_GLOB = "*/packaging/*/icons"

# `#fff`-style literals inside a colour attribute. `currentColor` is the tint
# and is not one.
LITERAL_COLOUR = re.compile(r'(?:fill|stroke|stop-color)="(#[0-9a-fA-F]{3,8})"')

# A brand mark is drawn once at its own weight and ships its own colours; the
# 24-grid rules beside text do not apply to it.
BRAND_MARKS = {"logo.svg"}
# Name -> why two apps are allowed to draw it differently.
#
# Every entry is a name that two apps happen to want, not a glyph they share.
# The audit's finding is that the suite has one *name* namespace and five
# independent picture sets; this table makes that a decision on record instead
# of a thing nobody looked at. Removing an entry is the goal, not a side
# effect: once a glyph is genuinely shared it moves to the kit and the entry
# goes away.
DIFFERENT = {
    "icon-arrow-right.svg": "notes draws a chevron over a rule; flow draws a plain arrow",
    "icon-branch.svg": "agent draws three commits on a curve; flow draws a ref split",
    "icon-expand.svg": "agent ships a solid two-arrow mark; pomodoro a stroked one",
    "icon-flow.svg": "agent draws the node graph its name means; flow draws chevrons",
    "icon-info.svg": "same idea, two radii (10 vs 9.5) — normalise when the set is shared",
    "icon-lock.svg": "station draws Lucide's 18x11 body; flow a smaller 15x9.5 one",
    "icon-pause.svg": "pomodoro fills two bars for a media button; flow strokes a hold mark",
    "icon-pin.svg": "agent draws a thumbtack; pomodoro a pushpin",
    "icon-play.svg": "same triangle, filled in pomodoro and stroked in the other three",
    "icon-timer.svg": "pomodoro draws a stopwatch face; station a clock with a hand",
}


def svg_files() -> list[pathlib.Path]:
    """Every icon in the tree, for the palette rule."""
    files: list[pathlib.Path] = []
    for directory in ICON_DIRS:
        files.extend(sorted(directory.glob("*.svg")))
    for directory in (FAMILY_DIR, MARKS_DIR):
        if directory.is_dir():
            files.extend(sorted(directory.glob("*.svg")))
    for directory in sorted(ROOT.glob(PACKAGING_GLOB)):
        files.extend(sorted(directory.glob("*.svg")))
    return files


def app_icons() -> list[pathlib.Path]:
    """Only the app icon sets: one name is a namespace several apps fill.

    Kept apart from `svg_files` because the suite checkout has no `apps/`
    links — CI runs exactly that way — and the collision rule compares apps.
    Run against the kit marks alone it would report every sanctioned
    difference as stale, which is what happened the first time it ran in CI.
    """
    files: list[pathlib.Path] = []
    for directory in ICON_DIRS:
        files.extend(sorted(directory.glob("*.svg")))
    return files


def app_of(path: pathlib.Path) -> str:
    """The checkout a file belongs to, for the report."""
    parts = path.relative_to(ROOT).parts
    if parts[0] == "apps":
        return parts[1]
    if parts[0] == "kits":
        return parts[1]
    return parts[0]


def is_brand_mark(path: pathlib.Path) -> bool:
    """A logo rather than a 24-grid glyph: packaging art, or a `logo.svg`."""
    return "/packaging/" in path.as_posix() or path.name in BRAND_MARKS


def main() -> int:
    files = svg_files()
    if not files:
        print("icons ok (no app checkouts linked)")
        return 0

    by_name: dict[str, list[tuple[str, str, pathlib.Path]]] = {}
    problems: list[str] = []
    for path in files:
        raw = path.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        name = path.name
        text = raw.decode("utf-8", errors="replace")
        # Every icon is painted in the caller's `text_color`, so a literal
        # colour in the document is the one way a glyph can ignore the palette.
        # The brand marks are the exception and are skipped as a whole: a logo
        # ships its own colours on purpose.
        if not is_brand_mark(path):
            literal = LITERAL_COLOUR.search(text)
            if literal:
                problems.append(
                    f"{path}: paints {literal.group(0)}, which ignores the palette — "
                    "the icon is tinted by its caller"
                )
        # A packaging icon is the app's logo, one per app and named after it:
        # the same basename there is already a collision of program names. The
        # family's own glyphs are the reference the "one home" rule compares
        # against, so they are not entries themselves.
        if (
            "/packaging/" in path.as_posix()
            or is_brand_mark(path)
            or path.parent == FAMILY_DIR
        ):
            continue
        by_name.setdefault(name, []).append((app_of(path), digest, path))

    # The name rule compares apps, so it needs at least one app checkout. With
    # none — a fresh clone, which is exactly what CI checks out — the palette
    # rule above is all there is to check, and saying "0 names in more than one
    # app" is true rather than a failure.
    if not ICON_DIRS:
        if problems:
            for problem in problems:
                print(f"icon drift: {problem}")
            print(f"\nicons FAILED ({len(problems)} finding(s), {len(files)} files)")
            return 1
        print(f"icons ok ({len(files)} files, no app checkouts linked: names not checked)")
        return 0

    collisions = 0
    for name, entries in sorted(by_name.items()):
        if len(entries) < 2:
            continue
        digests = {digest for _, digest, _ in entries}
        if len(digests) == 1:
            continue
        collisions += 1
        if name in DIFFERENT:
            continue
        apps = ", ".join(sorted(app for app, _, _ in entries))
        problems.append(
            f"{name}: {apps} disagree on the same name and it is not in DIFFERENT — "
            "make the bytes match, or say why they differ"
        )

    # The one home rule: a glyph the family ships must not be copied back into
    # an app. The duplicate is how the set drifted apart in the first place, and
    # now that `warpui-kit-platform` is the fallback it is also dead weight.
    family = {path.name for path in FAMILY_DIR.glob("*.svg")} if FAMILY_DIR.is_dir() else set()
    for name, entries in sorted(by_name.items()):
        if name in family:
            apps = ", ".join(sorted(app for app, _, _ in entries))
            problems.append(
                f"{name}: shipped by the family and copied into {apps} — "
                "delete the app copy; the kit-backed source resolves it"
            )

    stale = sorted(set(DIFFERENT) - {name for name, entries in by_name.items() if len({d for _, d, _ in entries}) > 1})
    for name in stale:
        problems.append(
            f"{name}: listed in DIFFERENT but no two apps disagree on it any more — delete the entry"
        )

    unique = len({digest for entries in by_name.values() for _, digest, _ in entries})
    shared = sum(1 for entries in by_name.values() if len(entries) > 1)

    if problems:
        for problem in problems:
            print(f"icon drift: {problem}")
        print(f"\nicons FAILED ({len(problems)} finding(s), {len(files)} files, {unique} distinct glyphs)")
        return 1

    print(
        f"icons ok ({len(files)} files, {unique} distinct glyphs, "
        f"{shared} name(s) in more than one app, {collisions} let differ)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
