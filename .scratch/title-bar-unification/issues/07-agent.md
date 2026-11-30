# 07 — warp-agent: kit controls, glyph, no shortcuts icon

Status: resolved
Category: enhancement
Blocked by: 05

## Acceptance

- The brand tile and Title Case name become `about::glyph(AppId::Agent)` +
  `shell::wordmark(AppId::Agent)` → `warpagent`.
- The four hand-rolled 36px window-control divs (minimize, zoom, close, and the
  sidebar toggle's bespoke shape) move onto `shell::window_button` /
  `shell::window_close_button` / `shell::window_cluster`. Agent is the last app
  still copying the control geometry line by line.
- The `shortcuts-toggle` control at `window.rs:1393` is removed; `?` and
  `Ctrl+/` still open the sheet.
- The `toggle-sidebar` control stays, in the right-hand icon group behind its
  separator.
- Minimize drawn only when `shell::minimize_control_visible()`.
- The zoom glyph keeps its server-health gauge: `zoom_glyph(maximized,
  gauge_color)` and the four-state colour logic are untouched.
- The titlebar drag spacer stays a full-width drag region (Agent draws it as a
  `flex_1` child, unlike Station's full-bar hitbox) — moving to the kit must
  not lose it.

## Verify

```sh
cargo test -p warp-agent
cargo test -p warp-agent --test shortcuts_probe
cargo clippy --all-targets -p warp-agent -- -D warnings
cargo fmt --all --check
$HOME/.agents/skills/rust/scripts/check-windows.sh -p warp-agent
```

`tests/shortcuts_probe.rs:215` clicks `shortcuts-toggle`. Remove that pointer
assertion with a comment naming R2; keep the `?`, `Ctrl+/`, action and scrim
assertions that surround it.

## Files

- `apps/warp-agent/src/ui/window.rs`
- `apps/warp-agent/tests/shortcuts_probe.rs`

## Notes

Agent's `tip()` wrapper carries the tooltip and the a11y label together. The
kit's `window_button` takes the label and derives both from it, so `tip()`
around a window button becomes redundant — but keep `tip()` for the activity
chip and the sidebar toggle, which are not kit controls.

The zoom control is also the app's server-health gauge. Do not "simplify" it
to a plain `window_button` glyph: it passes a computed colour, and that is the
only reason the gauge exists.
