# 09 — warp-pomodoro: brand lockup, cluster cleanup, mini card exempt

Status: resolved
Category: enhancement
Blocked by: 05

## Acceptance

- The dashboard's brand tile and "Warp Pomodoro" become
  `about::glyph(AppId::Pomodoro, icon_large(), accent_ink())` +
  `shell::wordmark(AppId::Pomodoro)` → `warppomodoro`.
- **The sibling launch link leaves the window cluster.** Today it is a
  `shell::window_button` with a Station mark inside the min/zoom/close row,
  which is why Pomodoro's cluster does not match the other four. It moves into
  the brand-side family row behind the wordmark separator, in suite order.
- The collapse (`Mini screen`) button stays in the right-hand icon group, not
  in the window cluster — it is an app action, not a window action.
- Minimize drawn only when `shell::minimize_control_visible()`, in the
  dashboard only.
- **The mini card is exempt from all five rules.** It shares
  `render_titlebar`, so the exemption is a branch on `WindowMode`, not a
  separate function: a mini card keeps its current compact bar, its own brand
  treatment and its current window cluster.

## Verify

```sh
cargo test -p warp-pomodoro
cargo clippy --all-targets -p warp-pomodoro -- -D warnings
cargo fmt --all --check
```

Add a probe assertion that both modes render: the dashboard carries the
wordmark and the family row, the mini card carries neither. A single
`render_titlebar` serving two shapes is exactly where an exemption gets lost
in a later refactor.

## Files

- `apps/warp-pomodoro/src/ui/window.rs`
- `apps/warp-pomodoro/tests/` (a titlebar/mode probe, new or extended)

## Notes

Read `WindowMode` handling in `render_titlebar` before editing: the mini card
is always floating, so its zoom control already hides through
`zoom_control_in_render`. The minimize rule and the zoom rule now both apply
there, which is consistent — a floating card can neither maximize nor
minimize meaningfully.

**Verified: Pomodoro's bar has no shortcuts icon.** `open_shortcuts` has exactly
one caller in the app (`window.rs:1220`), inside the `?` / `Ctrl+/` key
handler. There is no R2 change to make here, so this ticket's scope is the
brand lockup, the sibling-link move and the minimize rule only. Records this so
the absence reads as deliberate rather than an oversight.
