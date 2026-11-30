# Spec: Title Bar Unification — V1

Status: **approved** (owner, 2026-12-01). Four open questions resolved; see
Open Questions below for the answers. Planning proceeds against this spec.
Intent: [`docs/intent/title-bars.md`](../docs/intent/title-bars.md) (confirmed
2026-12-01). This spec turns that intent into testable conditions; it does not
reopen it.

## Objective

Every suite window draws one title bar. Today five apps assemble five bars:
Station hand-builds its own instead of calling `shell::title_bar()`, Agent and
Notes each carry a private shortcuts button, Flow draws a bare accent glyph
where the other four draw a graphite tile, and Pomodoro hides a sibling launch
link inside its window-control cluster.

After V1, a person moving between the five windows cannot tell which app grew a
private bar: same left lockup, same separator rhythm, same right cluster, close
button's hover block ending exactly at the window edge.

**Who benefits:** the owner, in one Hyprland session where all five windows
stack on one workspace and a bar that changes shape between them reads as a
bug.

**Success looks like:** the five bars are interchangeable at a glance, the
shortcuts icon is gone but `?` and `Ctrl+/` still open the sheet everywhere,
and Station's search field is still dead centre.

## The five rules, as testable conditions

R1 **Window cluster flush right.** The bar's own horizontal padding is zero.
The window buttons are one cluster with no gap between them, and the close
button's right edge equals the window's right edge, so its hover block reaches
the edge. The left inset survives by moving onto the left column, not the bar
(see R1 note).

R1 note — *why the inset moves.* With padding `L=14, R=0` and the field between
two `flex_1` columns, the field's centre lands at `W/2 + 7`. Station's
`search_probe.rs` asserts within 2px of `W/2`, and that assertion is correct,
not stale. Moving the inset into the left column (`bar padding 0`,
`left column pl 14`) keeps the brand where it is **and** puts the field at
exactly `W/2`, because both flexible columns stay equal-width.

R2 **Family row left, shortcuts icon gone.** Order: app glyph, wordmark,
separator, sibling links in suite order, then a flexible spacer. Each app draws only
the siblings it can actually launch today — no new launch links — but always in
suite order `station → agent → notes → flow → pomodoro`. The keyboard-shortcuts
icon is removed from every bar; the keybind is unchanged. The list/sidebar
toggle stays.

R3 **Two-tone wordmark, no hyphen, bare glyph.** The wordmark is one lowercase
token built from `AppId::key()`: `warpstation`, `warpagent`, `warpnotes`,
`warpflow`, `warppomodoro`. `warp` renders in `text()`, the app word in
`accent_ink()`. The brand mark is a single-tint glyph in `accent_ink()` at
`icon_large()`, with **no** `brand_ground()` tile. `about::brand_tile` is
unchanged — the About screen keeps its tiles.

R4 **Minimize hidden on Hyprland.** Every Hyprland window (tiled and floating)
draws no minimize control. X11, Windows, and non-Hyprland Wayland keep it.
Detection is the session fact `HYPRLAND_INSTANCE_SIGNATURE`, read once per
process — not the per-window `hyprctl` path `zoom_control` uses, because
"is this Hyprland" does not vary per window and needs no `Unknown` state or
retry. A `WARP_HYPRLAND` override answers first, so a probe states the answer
it needs instead of inheriting the machine's session — see ticket 03.

R5 **Three separators.** After the wordmark, before the right-hand icon group,
and between the icons and the window cluster. 1×20 `hairline()`, matching what
the bars draw today.

## Tech Stack

Unchanged. Rust 2024, `gpui-pre 0.3.11` (crate `gpui`), `gpui-kit 0.9`, the
seven `warpui-kit-*` crates. No new dependency.

## Commands

```sh
cargo fmt --all
cargo build -p warpui-kit-core
cargo test  -p warpui-kit-core
cargo test  -p warp-station -p warp-station-core
cargo test  -p warp-agent -p warp-notes -p warp-pomodoro -p warp-flow
cargo clippy --all-targets -p warpui-kit-core -p warpui-kit-diff \
  -p warpui-kit-markdown -p warpui-kit-picker -p warpui-kit-platform \
  -p warpui-kit-worktree -p warpui-kit-build -- -D warnings
python3 scripts/meta/check-icons.py
python3 scripts/meta/check-docs.py
```

Focused probes while iterating:

```sh
cargo test -p warpui-kit-core --test window_controls_probe
cargo test -p warpui-kit-core --test title_bar_probe
cargo test -p warp-station --test search_probe
cargo test -p warp-station --test shortcuts_probe
cargo test -p warp-agent  --test shortcuts_probe
cargo test -p warp-flow   --test shortcuts_probe
```

## Project Structure

```text
kits/warpui-kit-core/src/shell.rs        bar shapes: title_bar, cluster, separator, wordmark
kits/warpui-kit-core/src/about.rs        AppId, mark(), brand_tile(), + glyph()
kits/warpui-kit-core/assets/glyphs/      five single-tint app glyphs (new)
kits/warpui-kit-core/tests/              window_controls_probe, title_bar_probe (new)
apps/warp-flow/src/ui/chrome.rs          reference bar
apps/warp-station/src/ui/window.rs       hand-built bar → kit shape
apps/warp-agent/src/ui/window.rs         own 36px controls → kit helpers
apps/warp-notes/src/ui/notes.rs          tiled mark → bare glyph
apps/warp-pomodoro/src/ui/window.rs      sibling link out of the cluster; mini card exempt
docs/agents/design-system.md             the five rules become the family rule
```

App sources live in their own repositories. In this workspace they are
symlinks; the same change lands in five repositories plus this one, in the same
window (kit first, apps after, per the pin rule).

## Code Style

One kit helper per rule, so no app re-derives a bar. The shape:

```rust
// kits/warpui-kit-core/src/shell.rs

/// The app's name in the family's two voices: `warp` in the text ink, the
/// app's own word in the accent. One lowercase token, no hyphen — the word
/// comes from `AppId::key()`, so a bar cannot drift from its app id.
pub fn wordmark(id: crate::about::AppId) -> Div {
    div()
        .flex()
        .items_center()
        .gap_0p5()
        .text_size(px(crate::fonts::font_brand()))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(div().text_color(palette::text()).child("warp"))
        .child(div().text_color(palette::accent_ink()).child(id.key()))
}
```

Conventions that hold across every file touched:

- The app word is never a literal in an app: it comes from `AppId::key()`.
- A colour comes from the palette reader helpers, never a cached constant and
  never a literal (`theme.rs` re-exports the kit; app code holds no colour).
- A size that rides the text scale goes through `shell::scaled`.
- A kit shape takes the caller's `ElementId` and exposes it through
  `debug_selector` via `selector_for`, so a probe reaches it by the name the
  app passed in.
- Every bar control occludes the drag region and stops the press, or the
  compositor turns a click into a window move.

## Testing Strategy

Headless probes, the family's existing level. No new framework.

**Kit (`kits/warpui-kit-core/tests/title_bar_probe.rs`, new):**

- The cluster's close button's right edge equals the bar's right edge.
- Adjacent window buttons share an edge (zero gap): `min.right == zoom.left`,
  `zoom.right == close.left`.
- Three separators render, each 1 wide × 20 high.
- `wordmark(Station)` renders two runs, reading "warp" + "station".
- The glyph element is present for each of the five `AppId`s.

**Kit (`window_controls_probe.rs`, extended):**

- `minimize_control_visible()` returns the inverse of `is_hyprland()`, and the
  `WARP_HYPRLAND` seam wins over the real session in both directions — so the
  test states the answer it needs rather than inheriting the machine's.

**App probes, updated not deleted:**

- `warp-station/tests/search_probe.rs` — unchanged assertions must still pass
  (`left.size.width == right.size.width` within 2px; field centre within 2px
  of `W/2`). This is the probe that proves R1's inset move did not break
  centring.
- `warp-station/tests/shortcuts_probe.rs`, `warp-agent/tests/shortcuts_probe.rs`,
  `warp-flow/tests/shortcuts_probe.rs` — the `shortcuts-toggle` /
  `flow-shortcuts-button` pointer paths no longer exist. The keyboard and
  action paths stay asserted; the pointer assertion is removed with a comment
  naming the rule, not silently dropped.
- `warp-station/tests/search_probe.rs` (`:304`, `:354`) and
  `warp-station/tests/repos_probe.rs` (`:2533`) treat `minimize-window` as
  required. Under R4 it is legitimately absent, so these re-anchor on `zoom`
  and `close` and keep the 36px pitch assertion. Never delete them: the pitch
  check is the only guard on the cluster's geometry, and the flush cluster
  makes it more load-bearing, not less.
- Notes and Pomodoro have **no** shortcuts icon today (verified: their
  `open_shortcuts` has a single key-handler caller and neither ships a help or
  keyboard glyph). R2 is a no-op in those two apps; their tickets say so.

**Manual capture:** one screenshot of all five bars stacked on one workspace,
which is how the owner actually reads this change.

## Boundaries

- **Always:** run `cargo fmt --all`; keep `search_probe` green; keep every
  control's accessible name matching its tooltip; occlude every bar control
  from the drag region; run `check-icons.py` and `check-docs.py` before calling
  it done.
- **Ask first:** adding a glyph whose shape is not derived from an existing
  `marks/*.svg`; changing what any probe asserts about geometry; touching
  `about::brand_tile` or the About screen; adding a launch link an app cannot
  serve.
- **Never:** commit a colour literal in app code; remove a probe instead of
  updating it; revert or reformat unrelated dirty files; land the kit change in
  a different window from the apps that consume it.

## Success Criteria

1. All five bars call `shell::title_bar()`; no app builds a bar element by
   hand.
2. The close button's right edge equals the window's right edge in every app,
   and adjacent window buttons have zero horizontal gap.
3. `search_probe` passes with its centring assertions unchanged.
4. No bar renders a keyboard-shortcuts control; `?`, `Ctrl+/`, and
   `ShowShortcuts` still open the sheet in all five apps.
5. Every bar's sibling links appear in suite order; the set each app offers is
   exactly what it offers today.
6. Every titlebar wordmark reads one lowercase token with `warp` in text ink
   and the app word in accent ink; no titlebar draws the graphite tile.
7. A Hyprland session renders no minimize control; a non-Hyprland session
   renders it.
8. `cargo fmt --all --check`, kit clippy `-D warnings`, all listed test
   commands, `check-icons.py`, and `check-docs.py` pass.
9. `docs/agents/design-system.md` states the five rules as the family rule.

## Out of Scope (Deferred)

- **Pomodoro's floating mini card** — keeps its compact bar. It shares
  `render_titlebar` with the dashboard, so V1 branches on mode.
- **The list/sidebar toggles** — stay.
- **The shortcut sheets themselves** — stay, still opened by key.
- **Station's Notes/Agent feature switches** — stay gated.
- **New launch links** — no app gains a sibling it cannot launch.
- **The About screen's tiled marks** — out of scope; only the titlebar drops
  the tile.
- **Rewriting Station's whole window module** — only its titlebar moves onto
  the kit shape.

## Open Questions

All four are resolved (owner, 2026-12-01). Recorded here so the resolutions are
not re-litigated during implementation:

1. **The OS window title — no change.** `activity_title("Warp Station", …)`
   keeps putting Title Case in the taskbar and compositor title. The wordmark
   is a lockup; the OS title is a sentence read in a window list. The
   design-system section states the difference so it reads as a decision.
2. **Station's unused `icon-app-window.svg` — delete it** in the glyph commit.
   Nothing references it, and it draws a browser window rather than Station's
   bars mark.
3. **Glyph placement — the kit.** The five glyphs ship in
   `kits/warpui-kit-core/assets/glyphs/` behind `about::glyph(AppId, size,
   color)`. One helper, one asset directory, no `icon-app-*.svg` name spread
   across five app icon namespaces.
4. **Station's sibling order — Agent, then Notes.** Station gains no link; it
   reorders the two it already has into suite order.

## One finding to carry into planning

`HYPRLAND_INSTANCE_SIGNATURE` is **not** set in an agent shell on this machine,
even though Hyprland is running (`hyprctl` reports it and
`/run/user/<uid>/hypr/<signature>_<pid>_<time>/` exists). An app launched from
the desktop session does inherit it, so the primary check is sound — but a
"Hyprland only" rule built on one environment variable is brittle for anything
launched from a service, a test harness, or an agent shell. R4's detection
takes the variable **first** and falls back to a signature directory under
`XDG_RUNTIME_DIR`/`/run/user/<uid>/hypr/`, so the answer stays true outside a
login shell. The probe covers the pure function, not the environment.

## Plan

Tickets are `.scratch/title-bar-unification/issues/`, numbered in dependency
order.

### Build order

```text
kit: 01 glyphs ─┐
     02 bar shapes ─┼─→ 04 integrated probe ─→ 05 flow (reference)
     03 hyprland ─┘                              │
                                                 ├─→ 06 station
                                                 ├─→ 07 agent
                                                 ├─→ 08 notes
                                                 └─→ 09 pomodoro
                                                     └─→ 10 design-system
```

`01`–`03` are independent of each other and touch the same crate in different
modules; they land first because every app task consumes them. `04` is the
integration gate on the kit alone, so a shape bug is caught before five apps
inherit it. `05` then proves the shapes in a real app that is already closest;
only after that does `06` — the riskiest — run. `07`–`09` are independent
repositories and can go in any order or in parallel once `05` is green.

### Why this order

- **Kit before apps** is forced by the pin rule: an app pins a kit tag, and a
  kit addition does not force every app to rebuild, so the kit tag has to exist
  before the apps can carry it.
- **Flow before Station** is risk ordering. Flow is the app the rules were
  derived from, so it is the closest to done and the cheapest place to discover
  that a shape is wrong. Station is the one that can genuinely break: it is the
  only hand-built bar, and it has the only probe asserting exact centring.
- **Station's centring is the plan's single highest risk.** R1 note's inset
  move (bar padding → left column padding) is what keeps `search_probe`'s
  within-2px assertion true. That probe runs in `06` and must be green before
  `06` is called done — not adjusted to fit.

### Checkpoints

1. **After 04:** `cargo test -p warpui-kit-core` green, including the new
   geometry assertions. Nothing has changed on screen yet.
2. **After 05:** Flow's bar is the reference; a screenshot of it is the
   target the other four are compared against.
3. **After 06:** `search_probe` and `shortcuts_probe` green in Station with
   the centring assertions untouched. This is the go/no-go for `07`–`09`.
4. **After 09:** five windows captured stacked on one workspace — the
   owner's actual reading of the change.
5. **After 10:** kit clippy `-D warnings`, all app gates, `check-icons.py`,
   `check-docs.py`.

### Parallelism and windows

`07`, `08`, `09` never touch each other's trees and can run at once. `06` must
not run concurrently with `05`, because `05` is where the shapes get their
final form. The kit change (`01`–`04`) and the app changes are the same
cross-repository window: the apps pin the kit tag `01`–`04` publishes.

### Verification checkpoints that are not cargo

- `check-icons.py` — after `01`, because three new glyphs and one deletion
  change the family icon set. It compares names across apps, so a glyph named
  `icon-app-*.svg` in two app repos would fail it; the kit placement in the
  spec's Open Question 3 is what avoids that.
- `check-docs.py` — after `10`, which adds a section to
  `docs/agents/design-system.md`.
- One screenshot per app, after its ticket, because every rule in this spec is
  a visual one and no probe reads a hover block's edge.
