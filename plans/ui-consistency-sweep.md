# UI consistency sweep

Status: **completed — historical record.** Safe visual fixes and the
owner-approved behaviour/design follow-up are applied. The owner selected every
remaining group on 2026-12-22.

Scope: shared `warpui-kit-*` crates and the five windowed GPUI apps (Station,
Agent, Notes, Flow, Scribe) plus the Station-hosted `plugin:pomodoro` native
plugin screen. SnapIt is Windows-only and links no kit crate; its overlay
palette is user-configurable, so it was left out of the shared-token pass.
Pomodoro is not a separate windowed app since 2026-12-27 (see `README.md`).

## Method

A swarm of 27 named audit agents inspected the kit and each app by dimension
(icons, type, radii, colour, controls, spacing) plus app-specific surfaces.
22 reports landed; the remaining scopes were resumed in place and then checked
by hand. Findings were deduplicated into shared-kit root causes and app drift,
then split into safe visual corrections and owner decisions.

## Safe fixes applied

### Shared kit

- Menu rows are now one 32-high, 14/500 shape (`controls::menu_row*` and
  `popup_menu_item`); the popup menu item no longer inherits the kit's 26-high
  default.
- Keycaps use the documented `font_mono_meta` 13 with a 1.2 line height.
- Segmented controls use one MEDIUM label weight; the text-size and palette
  pickers ride the text factor for their 34/28 geometry.
- The picker uses `accent_ink()` for selected text, checks and the open edge
  (not the accent fill), 32-high rows, a 34-high field trigger, the documented
  Regular/Compact type pair, one popover chrome, a padded delete target, a
  truncated empty-state row and a shared outlined refresh button.
- Aligned diffs size their gutter from the body font, use the 21/13 diff pitch,
  and draw a 4px, 12px-check pick box.
- The markdown find bar uses the popover edge/shadow; its inline glyphs use the
  family 1.9 stroke and circle geometry.
- The About licence and shortcut dialogs use the 44-high header and a shared
  quiet close glyph; About link glyphs use the icon step and 1.9 stroke.
- Tooltip fallback text is the 13px meta step and stays on one line.

### Apps

- **Station:** titlebar list toggle uses the shared window control; the global
  search hint is English; menu-row hovers use `HOVER`; dialog ghost padding and
  disabled opacity match the kit; README actions use control height and one
  weight; Overview fact rows share the 6px/26px geometry and the shared keycap;
  worktree cards use `panel()` and status chips are pills; repo-band icons use
  the icon steps; custom primaries use MEDIUM; file/section radii are 6; the
  merge spinner uses an icon step; Pipelines cards use `panel()` and the running
  pill spins; the reviewer completion uses the menu shape.
- **Agent:** context-menu rows are 14px; settings pickers use the settings-slot
  spec; settings fields are 340 wide; the refresh button uses the shared
  metrics; toasts match Station/Notes; the sidebar scope strip is 34/28; the
  image preview uses `SCRIM` and the shared icon button; copy checks use
  `accent_ink()`; the custom answer field is text, not mono; answered permission
  cards drop the pending accent; the Flow sheet header is 44/15 and Submit is
  the primary; question markers share the 15px/line-strong geometry; queue rows
  carry an edge.
- **Notes:** row/tab verbs have 22–24px targets; tag chips use the 6px/13px
  shape and a distinct hover; the activity chip uses `BEHIND`; the find bar
  aligns to the 24px detail inset; caret popovers use the 8px popover chrome and
  `HOVER`; the AI rewrite uses `motion::spinner`; dialog Cancel/Close and
  settings-row actions use the outlined control shape; menu keycaps match the
  shortcut sheet; counts are singular/plural.
- **Flow:** the board title uses the 14px step; off-grid 5/11/14 radii and magic
  `999` pills are on the grid or `rounded_full()`; off-ladder 13/15 glyphs use
  icon steps; the settings head is 16/2; the select and notice controls use the
  family hover and hit target; the titlebar icons match the 34×32 sibling size;
  the empty card is 8px.
- **Pomodoro (historical):** the retired separate app's screen had a 36-high
  sound field, 8px history session rows and `well()` ring tracks. Since
  2026-12-27 it is the Station-hosted native `plugin:pomodoro`: its screen
  (`apps/warp-station/plugins/pomodoro/src/screen.rs`) has no ring, history
  screen, custom sound control or separate window, and renders through
  Station's generic native plugin screen. The old UI fixes are not claims
  about the plugin.
- **Scribe:** overlay cards are 10px, onboarding cards 8px, and the titlebar/rail
  glyphs are the family 1.9-stroke set embedded locally.

## Verification

- `cargo fmt --all --check`
- `cargo check` on the four touched kits and the five windowed apps (plus the
  Station-hosted `plugins/pomodoro` crate)
- `cargo test` on the four kits and the five apps (plus the Pomodoro plugin)
- `cargo clippy --all-targets` with `-D warnings` on the four kits
- `cargo clippy --no-deps --all-targets` with `-D warnings` on the five apps
- `python3 scripts/meta/check-icons.py`
- `python3 scripts/meta/check-ui.py`

## Owner-approved follow-up landed

1. **Shared dialog shell.** `shell::dialog_scrim`, `dialog_card`,
   `dialog_header`, `dialog_header_element` and `dialog_footer` now own the
   family's 10px card, 44px header, quiet close and 50px footer. Flow's review
   and brief dialogs, Agent's Flow sheet and Notes' prompt/Trash/Recovery cards
   use it; Notes prompts gained a header close.
2. **Behaviour fixes.**
   - Agent settings rows mastered by a switch stay in place, indented and dimmed
     when the master is off.
   - Station's New PR Create and Sort menus anchor to their triggers and close
     on outside presses; the Create menu also closes through its pane catcher.
   - Station's Pipelines log card names the run's real source.
   - Flow's titlebar search has the shared clear button.
   - Notes' Back/Forward buttons dim and drop the pointer at the ends of
     history.
3. **Flow line heights.** Flow now uses three documented ratios: 1.3 for titles,
   1.45 for compact prose/rows and 1.6 for long-form prose. The 75 one-off
   ratios were mapped to that policy.
4. **Empty states.** `shell::empty_state` is the full-pane title/detail shape
   (16/600 `text()` over 13 `text_dim`). Station's History, Stash, clean tree,
   PR/Issue/Pipelines/New PR/Overview states, Notes' empty editor and Flow's
   generic empty screen use it or match it; in-list placeholders stay quiet.
5. **Agent Concept 1.** Composer field and send square use the 6px control
   radius; bubbles and offer cards use the 8px card radius. The `panel()` stage
   over `surface()` tiles is documented as an intentional inversion because the
   tile is the base card and its inner cards use `panel()`/`raised()`.
6. **Scribe titlebar.** Scribe now carries the family row with the four other
   windowed siblings: Station, Agent, Notes and Flow (SnapIt is hosted and
   Pomodoro is a Station plugin, so neither is a titlebar destination).
7. **Compact tier.** The design system documents a 26px compact icon verb
   (`icon_small` 16) for the former Pomodoro app's stepper/mini controls (the
   native plugin has no such screen), Notes' list heads and Station's diff
   header; dense row/tab verbs remain 22–24px with `icon_tiny`.

## Second pass

- **Shared family row.** `shell::family_links(current, show_tooltips)` and
  `shell::family_links_with` now draw every windowed sibling in suite order,
  minus the current app and hosted SnapIt. All five windowed apps (Station,
  Agent, Notes, Flow, Scribe) use the row; Station keeps its Agent/Notes gates
  and store-backed launch paths through the `_with` form. Notes drops its
  wordmark only while repository-scoped so the scope chip, up verb and family
  row fit the 1180 window.
- **Remaining Station findings:** Settings/Tools buttons and page heads,
  Formatters segmented control, tool card edges/captions, Clipboard password
  clear, PR preview geometry, issue loading state, Pipelines focus divider,
  busy primary, failed-run tint, worktree Remove danger ink, tag/sort trigger
  heights, list-head geometry, PR commit rail/type, merge base toggle and empty
  detail.
- **Remaining Agent findings:** sidebar row verbs (24px/4px), sidebar title at
  `font_name`, settings subheads, padded gutter/attachment/state controls.
- **Remaining Notes findings:** disabled AI row matches the kit disabled shape;
  format-bar icons and labels share one hover treatment.
- **Remaining Flow findings:** status group 30px/44px header, rail verb 26px.
  The former Pomodoro cycle-dot finding does not apply to the native plugin
  (no cycle dots or ring).
- **Regression check.** `scripts/meta/check-ui.py` scans the kit sources and,
  when app checkouts are linked, every app source for off-grid radii, literal
  text sizes, raw colours, the shared menu/diff/dialog/picker invariants, the
  family row and the documented compact tier. Suite CI runs its kit half (a
  fresh clone has no app checkouts); every app now also carries a
  `family_shapes_probe` assertion that its title bar uses the shared row, so
  the app half is caught in the app's own CI.

## Deliberately not changed

- SnapIt is Windows-only and links no kit crate; its overlay palette is
  user-configurable, so it stays outside the shared-token pass.
- The Agent's Concept 1 stage/tile surface inversion is documented rather than
  swapped, because swapping would collapse the tile's inner `panel()` cards.
