# 06 — warp-station: hand-built bar onto the kit shape

Status: resolved
Category: enhancement
Blocked by: 05

## Acceptance

Station is the only app that does not call `shell::title_bar()`, and the only
one whose probe asserts exact centring. Both facts make this the plan's
highest-risk ticket.

- `render_titlebar` builds on `shell::title_bar_left()` and
  `shell::window_cluster()` instead of hand-rolled flex rows.
- **The bar's padding moves onto the left column** (`title_bar_left()` carries
  `pl 14`), so the search field's centre is exactly `W/2`. The spec's R1 note
  derives this; it is not a style preference.
- The brand tile and Title Case name are replaced by `about::glyph` +
  `shell::wordmark(AppId::Station)` → `warpstation`.
- `titlebar-brand` stays a `debug_selector`: `search_probe.rs:301` and `:350`
  reach it by that name.
- Sibling links reorder to **Agent, then Notes** (owner's decision). The
  `enable_warp_agent` / `enable_warp_notes` feature switches keep gating them;
  a disabled switch still hides its link. Station gains no third link.
- `shortcuts-toggle` is removed; `?` and `Ctrl+/` still open the sheet via
  the existing `on_key_down` handler.
- Minimize drawn only when `shell::minimize_control_visible()`.
- `theme::titlebar_h()` stays as the overlay-anchor accessor — several
  popups, menus and the search results card position from it. Do not delete
  it; it already returns `shell::scaled(TITLE_BAR_HEIGHT)`.

## Verify

```sh
cargo test -p warp-station -p warp-station-core
cargo test -p warp-station --test search_probe
cargo test -p warp-station --test shortcuts_probe
cargo clippy --all-targets -p warp-station -- -D warnings
cargo fmt --all --check
```

**`search_probe`'s centring assertions must pass unchanged.** Specifically
`left.size.width` vs `right.size.width` within 2px, and the field's centre
within 2px of `W/2`. If either fails, the padding move is wrong — fix the
layout, do not relax the assertion. This is the go/no-go for 07–09.

`tests/shortcuts_probe.rs:127` asserts `shortcuts-toggle` exists and opens the
sheet. Remove that pointer assertion with a comment naming R2; keep the
keyboard and action assertions.

**Three more probe sites that the minimize rule breaks.** All of them read
`minimize-window` as a required element, so they fail the moment R4 hides it:

- `tests/search_probe.rs:354` — `expect("minimize button")`, used as the
  right-cluster anchor in the sibling-order test.
- `tests/repos_probe.rs:2533` — the window-control box test, which then asserts
  36px widths and a 36px pitch across minimize/zoom/close (`:2545`–`:2567`).
- `tests/search_probe.rs:304` — the drag-surface containment list.

In each, "minimize is absent" is now the correct state, so anchor on `zoom` or
`close` instead of skipping the check, and keep the 36px pitch assertion
between the controls that remain. Do not delete these tests: the pitch
assertion is the one guard on the zero-gap cluster geometry, and it gets
stronger once the cluster is genuinely flush.

## Files

- `apps/warp-station/src/ui/window.rs`
- `apps/warp-station/tests/search_probe.rs` (only if a selector name moves)
- `apps/warp-station/tests/shortcuts_probe.rs`

## Notes

`search_probe.rs:240` asserts the two flexible side columns stay equal-width.
This is the assertion that catches the naive flush-right change, and the reason
the inset moved onto the column. Read it before editing the bar.

`theme::titlebar_h()` has five call sites (`window.rs:517, 636, 1267, 1468,
1892`) — keep them all working. The bar's own height should come from the kit
shape, not the constant, but the overlays keep using it.

**Sibling order contradicts an existing assertion.** `search_probe.rs:364`
asserts `notes.right() <= agent.origin.x` — Notes before Agent, which is
Station's current order. The owner's decision puts Agent first, so this
assertion inverts. Update it to `agent.right() <= notes.origin.x` **with the
decision recorded in a comment**, rather than deleting it: the adjacency check
is what keeps the family row a row.
