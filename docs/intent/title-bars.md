# Intent: one title bar for the five windows

Status: **confirmed** (2026-12-01). No code written yet. This is the intent a
spec or task list should be written against — it is not a spec itself, and it
carries no implementation detail beyond the ground truth needed to start.

Owner: Engin. Scope: warp-suite, because the shape lives in
`kits/warpui-kit-core` and all five app repositories must render it the same
way.

## The statement

- **Outcome.** Every suite title bar becomes the same object: a bare
  accent-ink glyph, a one-token two-tone lowercase wordmark, the app's
  launchable siblings in suite order behind a hairline, a second hairline
  before the right-hand icons, a third before the window cluster, and window
  buttons flush to the window's right edge with no gaps — the `X` hover block
  ending exactly at the edge.
- **User.** The owner, in the daily Hyprland session, where the five windows
  stack on one workspace and a bar that changes shape between them reads as a
  bug.
- **Why now.** Each bar grew its own assembly. Station hand-builds its bar
  instead of using `shell::title_bar()`, Pomodoro puts a sibling link inside
  the window cluster, and Notes and Agent each lay out their own left column.
  The shortcuts icon spends right-edge space on something `?` and `Ctrl+/`
  already do.
- **Success.** The five bars are interchangeable: same left lockup, same
  separator rhythm, same right cluster, `X` at the edge. A person moving
  between the windows cannot tell which app grew a private bar.
- **Constraint.** No app gains a launch link it cannot actually launch — each
  keeps its existing set, only the order standardizes. The family row must not
  push Station's search field off the window's centre. Minimize hides on
  Hyprland for every window, tiled and floating; X11 and Windows keep it.

## The five rules

1. **Window buttons flush right.** The bar's right padding is zero, and the
   window buttons form one cluster with no gaps, so the close button's hover
   block reaches the window edge. The left side keeps its inset. The search
   field's centring must survive this.
2. **Family row on the left, second voice hidden.** Each app draws its own
   mark, then its wordmark, then the siblings it can launch in suite order
   (station → agent → notes → flow → pomodoro). The keyboard-shortcuts icon is
   gone from every bar; its keybind stays. The list toggle stays.
3. **Two-tone wordmark, no hyphen.** One lowercase token — `warpstation`,
   `warpagent`, `warpnotes`, `warpflow`, `warppomodoro` — with `warp` in text
   ink and the app word in accent ink, exactly Flow's lockup minus the hyphen.
   The brand mark drops the graphite tile: a bare glyph in accent ink, as Flow
   draws it today.
4. **Minimize hidden on Hyprland.** Not on Wayland generally, not only on
   floating surfaces: every Hyprland window. X11 and Windows keep the control.
   This follows the existing precedent that a control which cannot act is not
   drawn (`shell::zoom_control`, which already hides maximize on a floating
   Wayland surface).
5. **Three separators.** After the wordmark, before the right-hand icon group,
   and between the icons and the window cluster. Hairline, 1×20, matching what
   the bars use today.

## Decisions taken, and what they replaced

| Question | Decision | Rejected |
|---|---|---|
| Naming | literal lowercase, no hyphen | hyphenated `warp-station`; Title Case |
| Right edge | flush to the window edge, no gaps in the cluster | flush but gapped; inset kept |
| Toggles | remove the shortcuts icon, keep the list toggle | remove both; move both to Settings |
| Family row | suite order, but each app's existing launchable set | all siblings in every app |
| Minimize | Hyprland only, all windows | only where zoom is hidden; all Wayland |
| Separators | three: wordmark, icons, cluster | two; wordmark only |
| Mini card | exempt from the whole treatment | full treatment; partial |
| Brand mark | bare accent glyph, drop the tile | keep the tile everywhere |

## Ground truth, for whoever writes the spec

The shared shapes:

- `kits/warpui-kit-core/src/shell.rs:64` — `title_bar()`; `:85` `app_links()`;
  `:119` `app_link()`; `:443` `WINDOW_BUTTON_WIDTH` (36, the flush cluster's
  unit); `:456` `window_button()`; `:474` `window_close_button()`.
- `kits/warpui-kit-core/src/about.rs:41` — `AppId` (the suite order source);
  `:376` `mark()`; `:395` `brand_tile()` (the tile rule 3 drops).
- `kits/warpui-kit-core/src/shell.rs:642` — `zoom_control_in_render()`, the
  pattern rule 4 follows; `:701` `probe_window_floating()`, the Hyprland
  `hyprctl` call a minimize probe can share.
- `kits/warpui-kit-core/tests/window_controls_probe.rs` — the existing gate on
  window-control shape; the new rules belong here.

The five bars, each assembled differently:

- `apps/warp-flow/src/ui/chrome.rs:27` — the reference bar; `:261` `brand()`,
  the two-tone wordmark rule 3 generalizes.
- `apps/warp-station/src/ui/window.rs:1699` — a hand-built bar, not
  `shell::title_bar()`; its left column is flexible on purpose so the search
  field lands centred.
- `apps/warp-agent/src/ui/window.rs:1332` — own shortcuts button (`:1393`) and
  its own 36px window-control copies rather than the kit helpers.
- `apps/warp-notes/src/ui/notes.rs:5974` — tiled mark, Title Case name,
  shortcuts button.
- `apps/warp-pomodoro/src/ui/window.rs:922` — the sibling launch link sits
  inside the window cluster; the mini card shares this render path and must be
  exempted rather than moved.

## Work implied by this intent

1. **Three missing glyph assets.** Only Flow (`icon-app-flow.svg`) and Station
   (`icon-app-window.svg`) ship a bare app glyph. Agent, Notes and Pomodoro
   have only the kit's two-tone `marks/*.svg`, so a bare accent-ink glyph has
   to be drawn for each before rule 3 can apply to them.
2. **A minimize probe.** Rule 4 needs a Hyprland answer at render time, with
   the same "unknown yet, retry" handling the zoom control already has.
3. **A Station rewrite.** Its bar moves onto the kit shape rather than being
   edited in place, while keeping the search field centred.
4. **Wordmark helper.** The `warp` + accent-word lockup is currently a private
   `brand()` in warp-flow; five apps need it, so it moves into the kit.

## Explicitly out of scope

- Pomodoro's floating mini card — it keeps its compact bar.
- The list toggles — they stay in every bar that has one.
- The keyboard-shortcut sheets themselves — they stay, still opened by key.
- Station's feature-gated Notes and Agent switches — they stay gated.
- Any new launch link for an app that cannot launch that sibling today.

## What would make this wrong

If the bars were meant to keep their tile marks and only borrow Flow's
wordmark, rule 3's glyph work disappears and the job shrinks to typography and
layout. That is the one decision worth re-checking before the glyphs are drawn.
