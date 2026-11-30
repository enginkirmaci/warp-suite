# 05 — warp-flow: adopt the shapes (reference bar)

Status: resolved
Category: enhancement
Blocked by: 02, 03, 04

## Acceptance

Flow is already the closest to the target, so this ticket is the reference the
other four are compared against.

- `brand()` in `ui/chrome.rs` is replaced by `about::glyph(AppId::Flow,
  icon_large(), accent_ink())` + `shell::wordmark(AppId::Flow)`. The private
  two-tone builder is deleted, not left beside the kit's.
- Read `warpflow`, not `warp-flow` — `wordmark` derives it from
  `AppId::key()`, so the hyphen disappears by construction.
- The lists move into `shell::title_bar_left()` / `shell::window_cluster()`,
  and the three separators come from `shell::bar_separator()`.
- The `flow-shortcuts-button` control and its `title_icon` call are removed.
  `ShowShortcuts` stays bound to `ctrl-/`; the shortcuts sheet still opens.
- Minimize is drawn only when `shell::minimize_control_visible()`.
- The activity chip, the list toggle and the palette/text-size controls keep
  their current placement and behaviour. This ticket changes the bar's
  furniture, not what the app does.

## Verify

```sh
cargo test -p warp-flow
cargo test -p warp-flow --test shortcuts_probe
cargo clippy --all-targets -p warp-flow -- -D warnings
cargo fmt --all --check
```

`tests/shortcuts_probe.rs` asserts `flow-shortcuts-button` exists (`:75`) and
opens/closes the sheet by two clicks (`:85`, `:91`). Those three assertions are
the pointer path R2 removes. Remove them **with a comment naming rule R2**, and
keep every keyboard and action assertion in the same probe untouched — the
`ShowShortcuts` dispatch after them is the path that survives. Do not delete
the probe file.

## Files

- `apps/warp-flow/src/ui/chrome.rs`
- `apps/warp-flow/tests/shortcuts_probe.rs`

## Notes

Flow's `chrome.rs` also holds `title_icon`, a bar-local 30px icon button
(`chrome.rs:286`). Verified: its only caller is the list toggle (`:196`), so it
**stays** — the list toggle survives R2. Do not fold it into the kit in this
ticket; that is a separate concern and would widen the diff.

Capture a screenshot of the finished bar. It is the visual target for 06–09.
