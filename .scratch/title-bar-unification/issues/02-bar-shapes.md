# 02 — The bar shapes: wordmark, flush cluster, separators

Status: resolved
Category: enhancement
Blocked by: —

## Acceptance

Four kit shapes in `kits/warpui-kit-core/src/shell.rs`, each unit-testable and
each taking the caller's `ElementId` where it is stateful:

- `wordmark(id: about::AppId) -> Div` — `warp` in `palette::text()`, then
  `id.key()` in `palette::accent_ink()`, one flex row, `gap_0p5`,
  `font_brand()`, `SEMIBOLD`, `whitespace_nowrap`. The app word comes from
  `AppId::key()`, never a literal, so a bar cannot drift from its app id.
- `title_bar()`'s padding becomes zero. The left inset moves to a new
  `title_bar_left() -> Div` whose padding is `pl(px(scaled(14.)))` — the
  reason is recorded in the spec's R1 note: keeping the inset on the bar puts a
  centred field 7px right of the window's centre.
- `window_cluster() -> Div` — `flex`, `flex_shrink_0`, `items_center`, **no
  `gap`**, so its children abut. This is the zero-gap half of R1.
- `bar_separator() -> Div` — `w(px(1.))`, `h(px(scaled(20.)))`,
  `bg(palette::hairline())`, `flex_shrink_0`.

`window_button` and `window_close_button` keep their geometry: 36 wide by the
bar's height. The cluster's zero gap is what makes their hover blocks meet,
not a change to either control.

`docs/agents/design-system.md` is **not** touched by this ticket — that is 10.

## Verify

```sh
cargo test -p warpui-kit-core
cargo clippy --all-targets -p warpui-kit-core -- -D warnings
cargo fmt --all --check
```

## Files

- `kits/warpui-kit-core/src/shell.rs`

## Notes

`title_bar()` currently has `.gap_2()` and no padding, with each app adding its
own `.px(px(14.))`. Check every caller before changing the default: Station
does not call `title_bar()` at all, so the padding sweep is 05–09's job, not
this ticket's. This ticket defines the shapes; it does not migrate callers.
