# 01 — Five single-tint app glyphs in the kit

Status: resolved
Category: enhancement
Blocked by: —

## Acceptance

- `kits/warpui-kit-core/assets/glyphs/` holds five SVG documents, one per app
  that draws a titlebar mark: `station.svg`, `agent.svg`, `notes.svg`,
  `flow.svg`, `pomodoro.svg`.
- Each is a single `currentColor` document in a 24-unit viewBox, so
  `icon_data` tints it whole. No literal colour (`#rrggbb`) anywhere: the
  icon gate rejects one.
- Each shape is derived from that app's existing two-tone
  `assets/marks/<id>.svg` plus its `-second.svg`, following the pattern
  `apps/warp-flow/assets/icons/icon-app-flow.svg` already sets: the lead shape
  at full opacity, the second shape at `opacity=".45"`.
- `about::glyph(id: AppId, size: gpui::Pixels, color: impl Into<Hsla>) ->
  gpui::Svg` resolves them through `icon_data`, one match arm per `AppId`.
  The function is total: Snapit has no titlebar today, but it gets its own
  glyph from `marks/snapit.svg` rather than aliasing another app's mark, so
  the match has no arm that lies about which app it draws.
- `about::mark` and `about::brand_tile` are untouched. The About screen keeps
  its two-tone tiled marks.
- `apps/warp-station/assets/icons/icon-app-window.svg` is deleted: nothing
  references it, and it draws a browser window rather than Station's bars.

## Verify

```sh
cargo test  -p warpui-kit-core
cargo clippy --all-targets -p warpui-kit-core -- -D warnings
python3 scripts/meta/check-icons.py
```

A new unit test in `about.rs` asserts every `AppId` resolves a non-empty glyph
and that no glyph byte slice contains `#` (the literal-colour rule, asserted
where the asset is chosen rather than only in the Python gate).

## Files

- `kits/warpui-kit-core/assets/glyphs/*.svg` (5 new)
- `kits/warpui-kit-core/src/about.rs`
- `apps/warp-station/assets/icons/icon-app-window.svg` (delete)

## Notes

Flow's is the reference for the two-tone-to-single-tint collapse: its existing
`icon-app-flow.svg` is exactly the shape this ticket produces for the other
four. Compare against it rather than deriving the pattern from scratch.
