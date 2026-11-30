# 04 — The kit's own titlebar geometry probe

Status: resolved
Category: enhancement
Blocked by: 01, 02, 03

## Acceptance

New `kits/warpui-kit-core/tests/title_bar_probe.rs` assembling a bar purely
from the kit shapes, asserting the rules that no app needs to be built to
check:

- **Flush right.** The close button's `origin.x + size.width` equals the bar's
  right edge within a pixel.
- **Zero gap.** `min.right == zoom.left` and `zoom.right == close.left`. A
  non-zero gap is the failure this ticket exists to catch.
- **Separators.** Three render, each 1 wide and 20 high, in the order
  wordmark → icons → cluster.
- **Wordmark.** Two text runs, reading `warp` then the app's `key()`. Assert
  against `AppId::key()` rather than a hardcoded string, so the test cannot
  pass while the wordmark says something else.
- **Glyph.** One glyph element for each `AppId`, sized `icon_large()`.
- **No tile.** Nothing in the bar paints `palette::brand_ground()` behind the
  mark. Assert this structurally (the mark's parent carries no background),
  not by pixel-reading.

`window_controls_probe.rs` additionally asserts
`minimize_control_visible()` returns the inverse of `is_hyprland()` — a pure
assertion over the two booleans.

## Verify

```sh
cargo test -p warpui-kit-core --test title_bar_probe
cargo test -p warpui-kit-core --test window_controls_probe
cargo test -p warpui-kit-core
cargo clippy --all-targets -p warpui-kit-core -- -D warnings
```

## Files

- `kits/warpui-kit-core/tests/title_bar_probe.rs` (new)
- `kits/warpui-kit-core/tests/window_controls_probe.rs`

## Notes

This is the integration gate: it proves the shapes compose before five apps
inherit them. It deliberately builds its own bar rather than borrowing an
app's, so a failure here means the kit is wrong, not that an app wired it up
wrong. That distinction is what makes 06–09 cheap to debug.

Follow the existing probe conventions: `#[gpui_kit::gpui::test]`, explicit
imports (never `use gpui::*;` — it shadows the test attribute), a real
`VisualTestContext`, and `debug_selector` on every element the probe reaches.
