# 08 — warp-notes: bare glyph, kit wordmark, no shortcuts icon

Status: resolved
Category: enhancement
Blocked by: 05

## Acceptance

- The `about::brand_tile(AppId::Notes, 28., …)` and Title Case "Warp Notes"
  become `about::glyph(AppId::Notes, icon_large(), accent_ink())` +
  `shell::wordmark(AppId::Notes)` → `warpnotes`.
- The `notes-titlebar-left` flexible column keeps its purpose: it exists so
  the search field between it and the window controls lands on the window's
  centre. Do not convert it to a fixed-width sibling.
- **Verified: Notes' bar has no shortcuts icon.** `open_shortcuts` is called
  exactly once (`notes.rs:3829`, inside the `?` / `Ctrl+/` key handler) and the
  app ships no `icon-help.svg` / `icon-keyboard.svg`. There is no R2 removal to
  make here — noted so the absence is deliberate, not an oversight.
- The remaining left-side controls — the repo-scope chip, the up-to-store
  button, the history back/forward pair, the outline toggle, refresh and
  `notes-list-toggle` — keep their behaviour and their order. This ticket
  changes the brand lockup and the shortcuts icon, not Notes' editing controls.
- Minimize drawn only when `shell::minimize_control_visible()`.
- Notes' local `crate::ui::window_button` wrapper keeps working; it already
  delegates to the kit helper. Do not duplicate the kit call inline.

## Verify

```sh
cargo test -p warp-notes
cargo clippy --all-targets -p warp-notes -- -D warnings
cargo fmt --all --check
```

No Notes probe asserts the shortcuts icon (there is none) or the brand tile
today. Add the bar-shape assertions to Notes' own probe only if one already
exists for the titlebar.

## Files

- `apps/warp-notes/src/ui/notes.rs`

## Notes

Notes has the most crowded left region of the five — the scope chip, the
up-to-store button, history back/forward, the outline toggle and refresh all
live there, beside `notes-list-toggle`. `wordmark` (`warpnotes`) is narrower
than "Warp Notes" was, which frees a little width for that cluster, but the
scope chip keeps its `max_w(220)` so a deep path cannot push the search field
off centre.

The mini/floating path is not Notes' concern: Notes has one window shape.
