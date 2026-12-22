#!/usr/bin/env python3
"""The suite's visual-system source scan.

The palette, type ladder and shell are tests already. The shapes the audit
found drifting are not: a one-off 5px corner, a literal text size, a raw colour,
or a shared control quietly losing its 32px/500 menu row. This check reads the
source the build reads, so a regression fails in CI before a screenshot can.

It is deliberately narrow: every rule below is a shape the design system names,
with the documented inline exceptions (2/3px marks) allowed. It is not a style
linter and says nothing about behaviour.
"""

from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent

ALLOWED_RADII = {0.0, 2.0, 3.0, 4.0, 6.0, 8.0, 10.0}
RADIUS = re.compile(r"\.rounded(?:_[a-z]+)?\(px\(\s*([0-9]+(?:\.[0-9]*)?)\s*\)\)")
RADIUS_SCALED = re.compile(
    r"\.rounded(?:_[a-z]+)?\(px\(theme::scaled\(\s*([0-9]+(?:\.[0-9]*)?)\s*\)\)\)"
)
LITERAL_TEXT = re.compile(r"text_size\(px\(\s*[0-9]")
RAW_COLOUR = re.compile(
    r"\b(?:rgb|rgba)\(0x|\bhsla?\(|[\"']#[0-9A-Fa-f]{6}[\"']"
)

# Standalone output and the platform-only overlay keep their own colour
# language; the palette module is where the tokens themselves are defined.
RAW_COLOUR_EXEMPT = (
    "apps/warp-notes/src/export.rs",
    "apps/warp-snapit/src",
    "kits/warpui-kit-core/src/palette.rs",
)

APP_FAMILY_LINKS = (
    "apps/warp-station/src/ui/window.rs",
    "apps/warp-agent/src/ui/window.rs",
    "apps/warp-notes/src/ui/notes/titlebar/bar.rs",
    "apps/warp-flow/src/ui/chrome.rs",
    "apps/warp-pomodoro/src/ui/window.rs",
    "apps/warp-scribe/src/ui/window.rs",
)

KIT_INVARIANTS = {
    "kits/warpui-kit-core/src/controls.rs": (
        ".h(px(shell::scaled(32.)))",
        ".font_weight(FontWeight::MEDIUM)",
        "pub fn quiet_close(",
        "palette::HOVER",
    ),
    "kits/warpui-kit-core/src/field.rs": ("font_mono_meta",),
    "kits/warpui-kit-core/src/shell.rs": (
        "pub fn dialog_scrim(",
        "pub fn dialog_card(",
        "pub fn dialog_header(",
        "pub fn dialog_header_element(",
        "pub fn dialog_footer(",
        "pub fn empty_state(",
        "pub fn family_links(",
        "pub fn family_links_with(",
    ),
    "kits/warpui-kit-picker/src/lib.rs": (
        "const ROW_HEIGHT: f32 = 32.;",
        "palette::accent_ink()",
        "h(shell::control_height())",
    ),
    "kits/warpui-kit-diff/src/aligned.rs": (
        "crate::DIFF_LINE_HEIGHT",
        "pub fn aligned_pane_head_for(",
    ),
    "kits/warpui-kit-markdown/src/editor/icons.rs": ("stroke-width=\"1.9\"",),
}

DOC_INVARIANTS = {
    "docs/agents/design-system.md": (
        "Compact icon verb",
        "family_links(current, show_tooltips)",
        "Flow's dense surfaces use three documented line-height ratios",
    ),
}


def source_files() -> list[Path]:
    files: list[Path] = []
    for base in (ROOT / "kits", ROOT / "apps"):
        if not base.exists():
            continue
        for app in sorted(base.iterdir()):
            src = app / "src"
            if src.is_dir():
                files.extend(sorted(src.rglob("*.rs")))
    return files


def relative(path: Path) -> str:
    try:
        return path.relative_to(ROOT).as_posix()
    except ValueError:
        return path.as_posix()


def main() -> int:
    errors: list[str] = []

    for path in source_files():
        rel = relative(path)
        text = path.read_text(encoding="utf-8", errors="replace")
        for number, line in enumerate(text.splitlines(), 1):
            for match in RADIUS.finditer(line):
                value = float(match.group(1))
                if value not in ALLOWED_RADII:
                    errors.append(
                        f"{rel}:{number}: radius {value:g} is off the 4/6/8/10 grid "
                        f"(pills use rounded_full; inline marks may use 2/3)"
                    )
            for match in RADIUS_SCALED.finditer(line):
                value = float(match.group(1))
                if value not in ALLOWED_RADII:
                    errors.append(
                        f"{rel}:{number}: scaled radius {value:g} is off the "
                        f"4/6/8/10 grid (pills use rounded_full)"
                    )
            if LITERAL_TEXT.search(line):
                errors.append(
                    f"{rel}:{number}: literal text size; use a font_* token"
                )
            if RAW_COLOUR.search(line) and not any(
                rel == exempt or rel.startswith(exempt) for exempt in RAW_COLOUR_EXEMPT
            ):
                errors.append(
                    f"{rel}:{number}: raw colour literal; use a palette reader"
                )

    for rel, needles in KIT_INVARIANTS.items():
        path = ROOT / rel
        text = path.read_text(encoding="utf-8") if path.is_file() else ""
        for needle in needles:
            if needle not in text:
                errors.append(f"{rel}: shared UI invariant missing: {needle}")

    for rel, needles in DOC_INVARIANTS.items():
        path = ROOT / rel
        text = path.read_text(encoding="utf-8") if path.is_file() else ""
        for needle in needles:
            if needle not in text:
                errors.append(f"{rel}: design contract missing: {needle}")

    for rel in APP_FAMILY_LINKS:
        path = ROOT / rel
        if not path.is_file():
            continue
        text = path.read_text(encoding="utf-8")
        if "shell::family_links" not in text and "shell::family_links_with" not in text:
            errors.append(f"{rel}: title bar does not use the shared family links")

    if errors:
        print("ui: found visual-system drift")
        for error in errors:
            print(f"  {error}")
        return 1

    print("ui ok: radii, literal type, raw colours, shared shapes and family links")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
