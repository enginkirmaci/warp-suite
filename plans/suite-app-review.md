# Suite app review — findings and fix program

Status: **Phases 0–4 all landed and pushed** (2026-11-29). The kit tag
`kits-v0.2.153` is published, all five GPUI apps pin it, and every app's
gates are green — fmt, clippy `-D warnings` and its full test suite. The
kits are green too, and the suite's own gates (fmt, manifests, docs, a
published pin tag) run in `.github/workflows/suite-ci.yml`.

**Every row in the tables below is now closed**, P3 polish included, and two
row-level facts changed after the first pass — X4/I5 (the icon sets) and X10
(Station's icon prefix) each carry a correction under their own heading. What
remains is release bookkeeping only: `suite.toml`'s app tags still name the
last published app releases, and move when those releases are cut. This file
can be deleted when the next suite release lands.

Three gates the first pass did not have now run in `suite-ci.yml`: a published
kit tag, the docs pointers, and the icon names (`scripts/meta/check-icons.py`).
The first two were already in `AGENTS.md` and had no workflow; the third is new
and exists because the icon audit found drift nothing could catch.

Scope: warp-station, warp-agent, warp-flow, warp-notes, warp-pomodoro,
warp-snapit. Android is excluded by request.

## Open decisions

These block or reshape parts of the program; the recommended answer is first.

- **D1 — warp-notes' OS title.** Today it is the open note's name and never
  states running work (`ui/notes.rs:941`), while the other four use
  `activity::activity_title`. Adopt the family shape (activity, else note,
  else app) — or declare notes the exception in `design-system.md#motion`.
- **D2 — Warp Station's titlebar.** It hand-rolls the bar and uses
  `px(theme::TITLEBAR_H)` unscaled at 6 sites, so at Larger text every other
  window grows and Station's does not. Adopt `shell::title_bar()` (the 6
  absolute offsets move to `shell::scaled(TITLE_BAR_HEIGHT)`), or scale
  Station's constant in one place.
- **D3 — icon naming.** Agent stores bare names (`search.svg`), every other app
  `icon-search.svg`; the glyph bytes are identical. Rename agent's set now
  (mechanical), or move the shared glyphs into a kit asset crate with one
  loader (the durable fix, larger).
- **D4 — one card helper.** No kit card exists; head heights are 40 in
  Station's PR/Azure cards and 44 in Flow's, and Station uses both in
  `azure_pull.rs`. Add `shell::card()` with a 44 head, or document 40/44 as two
  sanctioned sizes.
- **D5 — Station's menu chrome.** `design-system.md` admits Station draws its
  own menu rows. Migrate to `controls::menu_row` (one row height/shape), or
  keep and say why.
- **D6 — kit pins.** Station and Agent pin `kits-v0.2.112`; Flow, Notes and
  Pomodoro pin `0.2.135`; the workspace is at `0.2.149` and `suite.toml` still
  names `0.2.112`. Move Station/Agent forward in this window, or on their next
  feature.
- **D7 — SnapIt's strict settings parse.** It is the sanctioned exception
  (`deny_unknown_fields`), but a typo silently resets every setting and only
  logs. Keep strict and add a visible failure (message box at startup), or
  align with the family's unknown-key tolerance.
- **D8 — the parked Flow run.** `.scratch/request-…/questions/ask-code-task-03.md`
  asks whether task 03 repairs main's red suite. Answer "land Phase 0 first",
  resume after it.
- **D9 — suite CI.** The kits have no workflow by design, so the two red suite
  gates below were invisible. Add a small `suite-ci.yml` (fmt, manifests, docs,
  kits clippy+tests), or keep local-only and add the checks to the release
  workflow.

## What was checked

- Read every app's `AGENTS.md`, the suite `AGENTS.md`, `design-system.md`,
  `settings-schema.md`, the ADRs and `README.md#cross-app-contracts`.
- Ran the gates with a warm target: `fmt --check`, `clippy -D warnings` and the
  tests on all seven kit crates and all six apps; `check-docs.py`;
  `check-manifests.py`; every app's `--version`; a Windows type-check of
  `warp-snapit`.
- Live desktop: read the AT-SPI trees of the running Warp Agent and Warp Flow
  windows, and of Warp Notes and Warp Pomodoro launched on hidden agent
  workspaces with a scratch `HOME` (read-only; both were closed afterwards).
  No pixel/contrast pass — this session's model has no image input, so the
  visual findings rest on code and the accessibility tree.
- Cross-app sweeps: colour/font literals, keybindings, settings keys,
  `schema_version`, packaging, desktop entries, icon bytes/strokes/viewBoxes,
  door protocols, `--version` format.

Evidence paths are relative to the repository that owns the row: inside a
per-app section, `src/...` is that app's own tree (`apps/<app>/src/...` from
here); suite rows are relative to this checkout.

## Gate status at HEAD

| Gate | Result | Evidence |
|---|---|---|
| `cargo fmt --all --check` (suite) | **FAIL** | two hunks in `kits/warpui-kit-core/src/controls.rs` (93, 161) |
| kits clippy `-D warnings` | pass | seven crates |
| kits tests | pass | 132 core + 26 platform + … |
| `python3 scripts/meta/check-manifests.py` | **FAIL** (exit 1) | `warpui-kit-worktree` in `[workspace.dependencies]` but no kit uses it |
| `python3 scripts/meta/check-docs.py` | pass | suite + 6 linked apps |
| warp-station fmt/clippy/tests | pass | 27 probes + unit |
| warp-agent fmt / clippy / tests | pass / **FAIL** / pass | `window.rs:4254` needless borrow |
| warp-flow fmt / clippy / tests | pass / **FAIL** / **FAIL** | `warp-flow-core/src/run.rs:2177`; 5 `ui::graph` + 2 `template_probe` tests |
| warp-notes fmt/clippy/tests | pass / pass / **FAIL** | `about_probe::only_installed_siblings_are_listed` |
| warp-pomodoro fmt/clippy/tests | pass | 58 tests |
| warp-snapit fmt/clippy/tests | pass (Linux) | 43 tests; Windows modules never compiled in CI |
| `cargo check --target x86_64-pc-windows-msvc -p warp-snapit` | pass | ran it here; the doc's cc-rs warning does not apply (no C deps) |

In the tables below, **†** marks a finding established by reading the source
without a runtime reproduction; everything else was reproduced by a command or
on the live desktop.

## Suite-level findings (`plans/` here)

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| G1 | P1 | The kits' own documented gate is red at HEAD: `cargo fmt --all --check`. | `kits/warpui-kit-core/src/controls.rs:93,161` | `cargo fmt --all`; add to whatever runs the kit gate. |
| G2 | P1 | `check-manifests.py` exits 1. | root `Cargo.toml:63` (`warpui-kit-worktree` unused by any kit) | Delete the workspace dependency; keep the `[patch]` entry (Agent uses the kit by git pin). |
| G3 | P2 | The pin table is stale: `[kits].tag = kits-v0.2.112`, but the newest published tag is `kits-v0.2.135` and the kit crates are `0.2.149`. The suite assembler prints this tag. | `suite.toml`; `git tag` | Bump after tagging; do not point at an untagged version. |
| G4 | P2 | Flow's gate is red and **unsatisfiable**: `.flow/workflow.toml` revision 3 (adds `approve-result`, moves `review` below `test`) was not carried into its own probes, so `cargo test --locked` fails 5 `ui::graph` tests and 2 `template_probe` tests. Flow's shipped `test` gate runs exactly those commands, so a Flow run on Flow can never pass. A live run is parked on a question about it. | `.flow/workflow.toml:96-101`; `src/ui/graph.rs:1403`; `crates/warp-flow-core/tests/template_probe.rs:116,242`; `.scratch/request-…/questions/ask-code-task-03.md` | Reconcile probes with rev 3 in one commit (D8). |
| G5 | P2 | Agent's CI gate is red. | `apps/warp-agent/src/ui/window.rs:4254` | Drop the `&`. |
| G6 | P2 | Flow's core clippy gate is red. | `crates/warp-flow-core/src/run.rs:2177` | Use `.next_back()` on the reversed iterator, or `rfind` the filter. |
| G7 | P2 | `about_probe` is not hermetic: it appends the real `PATH`, so on any machine with the suite installed the "not installed" rows exist and the probe fails. It passes only in a bare CI. | `apps/warp-notes/tests/about_probe.rs:137-175` | Replace `PATH` with the scratch bin (do not extend), or point the sibling lookup at an injected dir. |
| G8 | P2 | No workflow runs the suite gates, and SnapIt's CI never compiles its `#[cfg(windows)]` modules, so `app, cornering, engine, hooks, overlay, parent_watch, win32` are unlinted and untype-checked until release. | `.github/workflows/` (only `suite-release.yml`); `apps/warp-snapit/.github/workflows/ci.yml` | D9; the Windows check above is cheap and passes. |

## Cross-app inconsistency (the family layer)

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| X1 | P2 | `window_button`/`window_button_glyph` exist four times (station, notes, pomodoro, flow) and differ (Station's height is unscaled; Flow's builder is a different shape); Agent has none and hand-rolls its controls. | `warp-station/src/ui/window.rs:1666`, `warp-notes/src/ui/mod.rs:17`, `warp-pomodoro/src/ui/mod.rs:22`, `warp-flow/src/ui/chrome.rs:301` | One `shell::window_button` + `window_button_glyph` in the kit; apps pass only id, glyph, tooltip, action. |
| X2 | P2 | No kit card: head heights are 40 (Station PR/Azure cards) vs 44 (Flow), and Station uses both in one file. | `warp-station/src/ui/pull_request.rs:2950`, `ui/azure_pull.rs:982,1096` vs `:891,1346`; `warp-flow/src/ui/screens/diff.rs:2416` | D4. |
| X3 | P2 | Warp Notes' OS title never states running work, so the motion contract's third level is missing in one app. | `warp-notes/src/ui/notes.rs:941`; `activity::activity_title` in the other four | D1. |
| X4 | P2 | The same icon set is stored under two naming conventions: Agent bare, the other four `icon-` prefixed; the bytes are identical for every shared concept. | `warp-agent/assets/icons/*.svg` vs `warp-station/assets/icons/icon-*.svg` | **Closed**: Agent's 48 icons carry the family's `icon-` prefix. The durable half (one asset crate, one loader — see I5) is not started, deliberately: it moves five repositories' asset paths for bytes, not behaviour. |
| X5 | P3 | Station's titlebar does not follow the text size (46 px at every setting) while `shell::title_bar()` scales; at Larger the family's bar is 57.5. | `warp-station/src/theme.rs:30`; `warp-station/src/ui/window.rs:1929` (and 5 offset sites) | D2. |
| X6 | P3 | The About screen's SnapIt primary reads "Open controls" in Station and "Open Station" in the other four (visible on Windows only). | `warp-station/src/ui/window.rs:2407` vs `warp-agent/src/ui/about.rs:57` and siblings | Pass one label from a kit constant. |
| X7 | P3 | Station labels its sibling links with binary names — "Open warp-notes", "Open warp-agent" — while every other app says "Open Warp Station". | `warp-station/src/ui/window.rs:2016,2031` | Product names. |
| X8 | P3 | The show/hide-list control has four names: "Hide sidebar" (Agent), "Hide the list (Ctrl+\\)" (Flow), "Hide list" (Notes), "Show or hide the repository list" (Station sheet). | `warp-agent/src/ui/window.rs:1425`; `warp-flow/src/ui/chrome.rs:177`; `warp-notes` tree label; `warp-station/src/shortcuts.rs:55` | One label + key hint, in the kit. |
| X9 | P3 | Empty-state copy mixes sentence and fragment punctuation, including inside one app ("No task selected" and "No task selected." in Flow; Station 17 with a period vs 55 without). | counts over `src/**/*.rs` | One rule (quiet sentences take no period; full sentences do) and a pass over the strings. |
| X10 | P3 | Linux icon basenames differ: `warp-station-16.png` vs `warpagent-16.png` (Station is the only hyphenated prefix). | `packaging/linux/icons/`; `app.toml` `icon_prefix` | **Documented, not renamed**: `icon_prefix` must equal `app_id`, which must equal the desktop entry's `Icon=` and `StartupWMClass`. Matching the ID beats matching the neighbours' spelling; the reason is in `warp-station/app.toml`. |
| X11 | P3 | `--version` prints "warp-snapit 0.1.12 …" where the family prints "Warp Station 0.1.102 …". The About list parses either, but the copied support line differs in shape. | built binaries | Print the product name. |
| X12 | P2 | Window controls are inconsistently accessible: on a live, non-maximized Pomodoro window (760×720) the zoom control was named **"Restore"**, and Notes' zoom/close did not appear in its AT-SPI tree at all. | live AT-SPI; `warp-pomodoro/src/ui/window.rs:895-910`; `warp-notes/src/ui/notes.rs:5823-5845` | Fix as part of X1: one helper, one label source, one a11y role, plus a probe. |

## warp-station

Healthy on its own gates (fmt, clippy, 27 probes green) and it still carries the
previous audit's fixes (Pipelines tab, Issues toolbar, 320 px history column,
diff 13/21). Its problems are the family layer above plus:

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| ST1 | P2 | Selection is not reconciled after two filter changes: `solo_group` and `toggle_group_collapse` re-project but never call `ensure_row_selected`, so soloing/collapsing a folder that holds the selected repo leaves the detail pane showing a row the rail no longer draws. Every sibling filter does reconcile. | `src/store/mod.rs:3299-3330` vs `:3258,3269,3357` (the reconcile callers) | Call `ensure_row_selected(cx)` in both, and add the `repos_probe` case. |
| ST2 | P2 | The Worktrees tab is filtered out until a settled listing has a row (or an error), so `"No worktrees yet"` and its instruction card are unreachable; and the toolbar Refresh never kicks a worktree read, contradicting `AGENTS.md`. | `src/store/mod.rs:6086-6110`; dead state `src/ui/worktrees.rs:146-171`; refresh `src/store/mod.rs:924-936` vs auto path `:3206-3208` | Show the tab for every repository (as Pipelines now does) and let the empty state teach the toggle; add `kick_worktrees` to `refresh_inner`; fix the doc. |
| ST3 | P2 | "Max scan depth" is written and read by Settings, but the repo-list scan always passes `None` (depth 1); only the Add-Repo dialog honours the value. | `src/ui/settings.rs:690` writes; `src/net.rs:1585` `scan(&settings, None)`; `crates/warp-station-core/src/scan.rs:56` | Seed the scan from `settings.repos.max_scan_depth`, or relabel the row "Add-repo depth"; probe it. |
| ST4 | P2 | The merge editor seeds its Result with a blocking whole-file `read_to_string` inside `draw`, and re-stats it once a second from render (a changed file then re-reads in render). | `src/ui/merge.rs:387-419` (seed), `:452-478` (`check_external`), called from render at `:892-893` | Move both to `background_executor` and deliver a `UiEvent`, like every other read. |
| ST5 | P2 | Icon-step arithmetic at ten sites (`icon_small() - 1./2./4.`, `icon_large() + 10.`), which the design forbids and which drifts when the text factor is not 1. | `src/ui/readme.rs:142,191,241,293`; `src/ui/changes.rs:3699,3738,4699,4750`; `src/ui/window.rs:742,1152` | Use real steps; add a 30 px data mark to the assets. |
| ST6 | P2 | Five `primary_button` builders and three `neutral/plain` ones with divergent disabled opacity (0.4/0.45), icon slot and label type; three card helpers use two fills (`.bg(theme::card())` in the PR view, `.bg(theme::surface())` in Azure and Overview). | `src/ui/mod.rs:383`; `dialogs.rs:266`; `issue_detail.rs:365`; `pull_request.rs:3226,3235`; `azure_tab.rs:1395`; cards `pull_request.rs:2952`, `azure_pull.rs:2042`, `overview.rs:1073` | One button builder and one card (X2); delete the copies. |
| ST7 | P2 | Head menus are anchored at fixed offsets (`top: 56`, `top: 4; left: 16`) instead of the trigger's captured bounds; the PR view already has the prepaint-anchored `menu_layer`, so Station ships two menu models. | `src/ui/overview.rs:371-391`; `src/ui/repos.rs:1641-1650`; rule `docs/agents/design-system.md:432-440` | Route every head menu through `menu_layer`. |
| ST8 | P2 | Pomodoro polling gives up after 400 ms, but the answer waits for Pomodoro's 250 ms UI tick: one hitch reads as "not running", and Start then launches `--start`, which the live instance turns into `focus` — the session silently never starts. | `crates/warp-station-core/src/pomodoro.rs:142` vs `warp-pomodoro/src/ui/window.rs:36`; `warp-pomodoro/src/ipc.rs:365` | Answer `status` off the tick (snapshot published to the door), then raise the peer timeout to ~1 s. |
| ST9 | P3 | `theme.rs` claims to add layout constants but adds ~30 alias fns, two misleading (`blue_bright()` → `accent_ink()`, `overlay()` → `popup`). | `src/theme.rs:43-103` | Trim to the constants the views use; read the kit. |
| ST10 | P3 | Doc drift: `AGENTS.md`'s `src/ui/` list omits nine modules, and the suite `AGENTS.md` still says "23 probes" (there are 27 + 3 core). | `../warp-station/AGENTS.md:31-36`; suite `AGENTS.md` (Testing) | Regenerate both lists. |
| ST11 | P3 | The About screen is inlined in `ui/window.rs` while the other four apps have `ui/about.rs`; the screen is the kit's, only the plumbing differs. | `src/ui/window.rs:2362-2470` | Extract `ui/about.rs`. |
| ST12 | P3 | Accessibility and type: a bare spinner helper names nothing (`azure_tab.rs:887` vs the correct `:1145`); the template body is a raw 16 px `Editor` outside `field::*`; the app tooltip's comment says "9.5px" and it draws at 13. | `src/ui/azure_tab.rs:887`; `src/ui/settings.rs:1855`; `src/ui/mod.rs:71-105` | `Role::Status` + label; `field::bare_area`; fix the comment or use the kit tooltip. |
| ST13 | P3 | Test gaps and vacuous skips: no probe for ST1/ST2/ST3; `git_parity` skips without `.git`; `code_search_net_probe` skips without `rg`; `merge_probe` sets `HOME` but not `USERPROFILE`/`XDG_CONFIG_HOME`. | `crates/warp-station-core/tests/git_parity.rs:8-30`; `tests/code_search_net_probe.rs:14-20`; `tests/merge_probe.rs:22-34` | Explicit ignores + CI checks that they ran; one probe per ST1–ST3. |
| ST14 | P3 | Render-path `expect`s remain at 3 sites; all are currently guaranteed by an earlier statement, but the rule is "no unwrap in render". | `ui/readme.rs:277`, `ui/summary.rs:417`, `ui/changes.rs:1228` | Convert to `let Some(..) else` with a state row. |

## warp-agent

Best-covered app for probes (15) and the cleanest of the five on literals; the
door is where the risk is.

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| AG1 | P1 | The door's reader is `read_line` inside `select!` beside the outgoing broadcast (`biased`, so the push branch is polled first). Tokio documents `read_line` as **not** cancel safe: a request interleaved with a push loses its head, the tail parses as a bad frame, and `run-prompt` has no answer timeout — the client waits forever. | `src/ipc.rs:211-256`, `:296-305` | A reader task with `read_until`/`LinesCodec` feeding an mpsc, or hold the future across iterations. |
| AG2 | P2 | `run` is the **per-connection** request id but stored in one global `ipc_runs` map: two Station windows both start at id 1, so the second insert drops the first reply ("cancelled") and `cancel` targets the wrong run. | `src/ipc.rs:471`; `src/store/ipc.rs:642,697,731`; peer `warp-station-core/src/warp.rs:386` | Mint runs server-side (`run_seq`) and return the id; key by connection otherwise. |
| AG3 | P2 | `cancel` is a no-op when the run has no session yet and skips the abort until `running_by_session` reports busy, so a cancelled turn can keep streaming with no watcher. † | `src/store/ipc.rs:731-759` | Keep a "cancel requested" set until the session lands. |
| AG4 | P2 | Quit dispatches `StopServer` and returns `async {}`, so the process can exit before `opencode serve` / `dsh web` are dead; the net `JoinHandle` is dropped and a panic in the net thread is not noticed. | `src/lib.rs:199-205`, `:60` | Block quit on a bounded stop (or kill synchronously); supervise the net thread. |
| AG5 | P2 | `subscribe` advertises a `run` filter that no `harness-event` frame can match. † | `src/ipc.rs:346-350` vs `src/store/ipc.rs:916-940` | Stamp `run` on the frame, or remove the filter from the contract. |
| AG6 | P2 | No door probe: the only coverage is inline fake-store tests, so AG1/AG2 cannot regress visibly. | `tests/` | `tests/door_probe.rs`: a real store + door, two connections, a push between the bytes of one request. |
| AG7 | P2 | `save_state()` (JSON + shared-doc lock + atomic rename) runs on the GPUI main thread from the event pump. † | `src/store/mod.rs:894-919`; `src/store/events.rs:512` | Coalesce and write on the background executor. |
| AG8 | P3 | The SSE reconnect ladder gives up after 10 attempts while the health poll still reports ready — "connected but frozen". † | `src/harness/opencode.rs:181-245` | Keep retrying at the max backoff; surface "stream down" in the head. |
| AG9 | P3 | `AGENTS.md` and `harness/registry.rs` still say the old `oc.rs`/`dsh.rs` paths run the app; they only route through adapters. | `AGENTS.md:34-37`; `src/harness/registry.rs:29-31` | Rewrite the two paragraphs. |
| AG10 | P3 | Most `handle_stream_event` arms are unreachable now that typed events go elsewhere; two vocabularies for one stream. † | `src/store/streaming.rs:17-241` | Keep the live arm, delete the rest. |
| AG11 | P3 | `theme.rs` carries colour aliases (not only layout constants) and two 4 px radii off the 6/8/10 ladder. | `src/theme.rs:53-74`; `src/ui/tile.rs:1614`; `src/ui/window.rs:1252` | Read the kit directly; use 6. |
| AG12 | P3 | At the tight tile density the running spinner has a tooltip and aria label but no visible word, so "never motion alone" rests on the tooltip. | `src/ui/tile.rs:2850-2872` | Print a short word while running. |

## warp-flow

Architecturally the strongest (one path builder, one action planner, one door
vocabulary); the blocker is the red gate and the run it has parked.

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| FL1 | P1 | See G4: revision 3 of the shipped workflow never updated its own probes. | as G4 | Reconcile in one commit; add a probe that the shipped template and the expected step list share one source. |
| FL2 | P2 | An instance-lock **error** is logged and the app boots anyway, while "already running" exits — a filesystem error can put two windows behind one door. | `src/main.rs:37-42` | Treat `Err` like `Ok(None)`: exit with a sentence. |
| FL3 | P2 | Door connections are unbounded and never joined; `Inner.writers` grows per connection and is only drained at close, so a client that connects and never authenticates parks a thread. † | `src/door.rs:404-458` | Handshake read timeout; prune writers; cap connections. |
| FL4 | P2 | Every driving run row uses the constant element id `flow-run-row-spinner`, so N running rows collide. † | `src/ui/runs.rs:526-534` | Interpolate the run key (as `run.rs:1190` does). |
| FL5 | P2 | `state_word` exists twice with different words (`waiting` vs `waiting on you`). † | `src/store.rs:402-408` vs `src/ui/repos.rs:536-545` | One owner. |
| FL6 | P2 | `AGENTS.md`/`GLOSSARY.md`/`README.md` do not mention attachments (shipped in `new_run.rs`), `approve-result`, or the cleanup's real dependency. † | docs; `.flow/workflow.toml:187-198` | Fold the landed shape back in. |
| FL7 | P3 | The activity phrase can read "Driving 2" — a count with no word, against the design's count-plus-word. † | `src/host.rs:319-334` | `Driving 2 runs`. |
| FL8 | P3 | `EMPTY_GLYPH = 28.` used as an icon size: off the `icon_*` ladder and unscaled. † | `src/ui/screens/workflow.rs:148,3225` | `theme::icon_large()` (or add a step). |
| FL9 | P3 | The run-row spinner has no accessible name of its own. † | `src/ui/runs.rs:526-534` | `aria_label("Running")` on the status span. |
| FL10 | P3 | `skills/bump.md` ships and is listed, but no shipped workflow can name it (`bump` is a gate). † | `crates/warp-flow-core/src/skill.rs:30-45` | Drop it, or let gates carry a skill. |
| FL11 | P3 | The working tree holds a half-run: task 01 is re-implemented though its commit is on `main`, 01's branch is unmerged, task 02 never dispatched. | `git status`; `.scratch/request-…/issues/01…md` | Decide with D8; reset or merge before resuming. |

## warp-notes

The family reference for keyboard navigation and the live editor — and the two
places where it stops being that are the pinned scope and the find bar.

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| NT1 | P2 | The Pinned scope is mouse-only: `handle_tree_key` returns before any cursor move and the pinned list has no focus handle, so the app's own scope switch leaves the keyboard behind. | `src/ui/notes.rs:6692-6696`; `6292-6325` | Give the pinned list its own focus and the same key map. |
| NT2 | P2 | Find hits are computed only when the term changes or the bar opens; any document change (format bar, undo, reload, external edit) leaves the count and the walked ranges stale. | `src/ui/notes.rs:1896-1936` (call sites 523, 3496, 3527) | Recompute on editor revision change; clear hits when the note changes. |
| NT3 | P2 | Whole-store walks run on the UI thread: activation refresh, quick open and the per-frame `list_counts()`/`note_count()`. † | `src/ui/notes.rs:775-780, 1562, 1725, 6336-6349` | Cache the walk with the tree; move quick open to the background executor. |
| NT4 | P2 | The tab strip copies the whole note text every frame, against the file's own refcount-only rule. † | `src/ui/notes.rs:3717` vs `3360-3364` | Compare refs/`SharedString`. |
| NT5 | P2 | Only the shortcut sheet restores focus when a dialog closes; prompt, Trash, row and tab menus leave the keyboard nowhere. † | `src/ui/notes.rs:4981-4988` vs `3506-3513` | One `restore_focus()` used by every close. |
| NT6 | P2 | `--version` iterates `std::env::args()`, which panics on non-UTF-8 argv — the failure `parse_launch`'s `args_os` avoids. | `src/main.rs:48-51` vs `:23-28` | `args_os()` in both. |
| NT7 | P2 | `--store` is never persisted and the Settings row tells the user to edit `notes_store_path` in Warp Station — false for a desktop-entry launch with no Station. † | `src/ui/notes.rs:486-499`; `src/ui/settings.rs:182-199` | Persist the launch store, or state that launch wins and is not remembered. |
| NT8 | P3 | Icon sizes are arithmetic on steps (`icon_small()-1`, `icon_large()+8`, `-2`, `-4`), which breaks at a non-1 text factor. † | `src/ui/notes.rs:6243,6266,7309,3835,3858,4361,5930,7035,7134,7358` | Use the ladder; add `icon_nano`/`icon_xl` getters if needed. |
| NT9 | P3 | A sanitized-name collision surfaces a raw OS error ("File exists (os error 17)") while folder creation reports a sentence. † | `src/notes_store.rs:158-166,216-226`; `src/ui/notes.rs:2095` | Pre-check and name the sanitized name. |
| NT10 | P3 | No watcher: external edits appear only on activation or the refresh button. † | `src/ui/notes.rs:844-934` | Watch the scope root or poll on a timer. |
| NT11 | P3 | Search caps (2000 files, 2 MB per note, 200 backlinks) are silent; "Collapse all" is not remembered; menu rows are ~34 not 32. † | `src/notes_store.rs:13`; `src/ui/notes.rs:6255-6261,3248-3272` | Mark capped results; remember the fold; adopt `controls::menu_row`. |
| NT12 | P3 | The activity chip paints its text and spinner in `theme::BEHIND` (a git entity hue) instead of `accent_ink()`/`text_muted()`. † | `src/ui/notes.rs:5795,5810,5426,4041` | Token pass. |

## warp-pomodoro

The most disciplined small app; one P1 is real, the rest is polish and guard
rails.

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| PM1 | P1 | Suspend is not counted. The tick subtracts `Instant` (CLOCK_MONOTONIC on Linux, QPC on Windows — neither includes system sleep), yet `timer.rs` says "a busy or sleeping UI reports several transitions at once". A laptop asleep through a phase end wakes to a frozen phase and no chime. | `src/timer.rs:7-8`; `src/ui/window.rs:150-153,560` | Reconcile with `SystemTime` at each edge: advance by `max(monotonic, wall)`; fix the doc. |
| PM2 | P2 | Plain keys (`Space`, `m`, `p`, `esc`) are handled without the `in_field` guard used for `?`, so typing a space in the sound-path field toggles the timer. | `src/ui/window.rs:962-1028` | Gate every plain key on `!in_field` (or bind actions with an `"Input"` context). |
| PM3 | P2 | See ST8: Station's 400 ms read races this app's 250 ms tick. | `src/ipc.rs:365` | Answer `status` from a published snapshot. |
| PM4 | P2 | A door bind failure is a warning only; there is no single-instance guard, so `--start` can open a second timer and two writers race `state.json`/`ipc.port`. | `src/ipc.rs:209-215`; `src/main.rs:42-44` | Lock file, or a focus-only fallback that refuses a second timer. |
| PM5 | P2 | The sound-path field saves on every keystroke — the cost the volume slider is built to avoid. † | `src/ui/window.rs:254-261` vs `265-282` | Dirty flag, flush on tick/blur. |
| PM6 | P2 | Up to six blocking `hyprctl` calls on the UI thread per mode switch (≈50–200 ms), inside PM3's budget. † | `src/topmost.rs:165-201`; `src/ui/window.rs:385-391` | One cached `clients` read on the background executor. |
| PM7 | P2 | The window floor (300×92) is below the fixed card (360×108), so the card can be shrunk under its design and its nowrap lines overflow. † | `src/ui/window.rs:44-46`; `src/theme.rs:41-42`; `src/ui/mini.rs:110-139` | Floor = card size; truncate the meta lines. |
| PM8 | P3 | A fresh window's OS title reads **"Paused 25:00 — Warp Pomodoro"** (live-confirmed on launch), claiming a paused session that never started. | `src/ui/window.rs:625-635` | Track "has run since launch". |
| PM9 | P3 | Always-on-top is reported as taken in full mode without asking the platform; the mini pin fills accent even when the compositor refused it. † | `src/ui/window.rs:417-433`; `src/ui/mini.rs:44,167-177` | One capability probe feeding both surfaces. |
| PM10 | P3 | Endpoint files are truncate-then-write, so a 1 Hz poll can read `"12"` from `"12345"`; token-first ordering keeps it safe, not correct. | `src/ipc.rs:99-103` | Temp + rename (as `sound.rs` already does). |
| PM11 | P3 | `theme.rs` carries dead constants and aliases (`background`/`overlay`/`text_faint` shadowing the kit's fainter reader). | `src/theme.rs:26,31,112-120` | Delete; call the kit. |
| PM12 | P3 | Door protocol is `1` where the family's is `3`; intentional per its own comment, but undocumented outside the file. | `src/ipc.rs:25-28` | Record it in `README.md#cross-app-contracts`. |
| PM13 | P3 | A pre-versioning `history.json` is silently dropped and overwritten; settings has an importer, history does not. † | `src/history.rs:81` | Mirror the settings import branch. |
| PM14 | P3 | No probe covers the OS title/chip, reduce motion, `Space`/`?`, the door answer budget, or the history cap. | `tests/` | Add title/keys probes. |

## warp-snapit

A careful port; the failure surface and the gates are the weak part.

| ID | Sev | Finding | Evidence | Fix |
|---|---|---|---|---|
| SN1 | P2 | `Settings::default()` disagrees with the shipped seed on four values (`drag_by_title` true/false, `mouse_button` left/middle, theme `opacity` 0.2/0.6, `overlay_color` #960000FF/#32FFFFFF). The seed is only found at `<exe dir>\settings\snapit`, so the README's `target\release` path snaps by dragging anywhere in a window with a nearly invisible overlay. | `src/settings.rs:339-360` vs `packaging/windows/settings/snapit/settings.json` | Make the defaults equal the seed; log a missing seed folder. |
| SN2 | P2 | `SetWindowPos`/`ShowWindow` results are discarded and "drop on window …" is logged **before** the move, so the advertised diagnostic cannot tell a snap from a no-op (`SWP_ASYNCWINDOWPOS` makes a success return not proof either). | `src/win32.rs:311-329`; `src/engine.rs:453-464,573-578` | Return the result, log after the move. |
| SN3 | P2 | A plain click posts `DRAG_START`+`DRAG_END` and logs "selected no zone" — one log line per click with the default left button. † | `src/hooks.rs:185-198`; `src/engine.rs:425-434` | Log only a real drag. |
| SN4 | P2 | One unknown key (or a non-integer `schema_version`) resets every setting to the defaults above, with only a log line — and there is no window, toast or tray anywhere; Station launches it with `CREATE_NO_WINDOW`, so `main`'s `eprintln!` is invisible. | `src/settings.rs:953-977`; `src/main.rs:34-48` | Surface the failure (D7); at minimum a named line in `--dump-zones`. |
| SN5 | P2 | No `WM_DPICHANGED` handling; a Windows scale change can leave zones and DIB at the old DPI until restart. † | `src/engine.rs:657-666`; `src/app.rs:207-215` | Handle it → `display_changed()`. |
| SN6 | P2 | No panic hook: a panic in the window proc, hook thread or engine writes nothing to `snapit.log`, the file its own docs call the field diagnostic. | `src/main.rs:5-32`; `src/log.rs` | Install a hook before `Config::load`. |
| SN7 | P2 | CI never compiles the Windows modules (ubuntu-only), so the engine is unlinted and untype-checked until release. | `.github/workflows/ci.yml` | Add the check from the gate table (passes today). |
| SN8 | P2 | The hovered merged zone's own mini preview is skipped, contradicting the comment and hiding the handle under the cursor; the test only covers a different overlay's mini. † | `src/render.rs:255-283,344-366` | Draw every mini; extend the test. |
| SN9 | P3 | `parent_watch` returns `false` for OpenProcess *and* thread-spawn failure, so "access denied" is reported as "parent process not found". † | `src/parent_watch.rs:16-52`; `src/app.rs:126-140` | A reason enum. |
| SN10 | P3 | `log::line` `expect`s the mutex (a poisoned log poisons the panic path) and the file never rotates. † | `src/log.rs:12-23` | Swallow poison; cap/rotate. |
| SN11 | P3 | `write_atomically` deletes the destination before the retry rename. † | `src/settings.rs:899-925` | `ReplaceFile`/`MoveFileEx(REPLACE_EXISTING)`. |
| SN12 | P3 | `--dump-zones` runs the legacy import and settings seed first, and takes the instance mutex after `Config::load()`. † | `src/app.rs:81-91` | Read-only dump; guard first. |
| SN13 | P3 | A stale first monitor key shadows a valid second in `layout_for`. † | `src/settings.rs:1108-1134` | Try every key. |
| SN14 | P3 | Doc drift: `config` missing from AGENTS' module list; "Station reads the same layouts" overstates it (layouts only); the log lives in `~/.warp/snapit/` not the family's `~/.warp/logs/`; `reports/` is empty. † | `AGENTS.md:16-19,39-45` | Correct the doc or the code. |

## Fix program

Phase 0 restored the gates; Phase 1 fixed the correctness bugs. Both are
**landed** (2026-11-28). The sections below are therefore a record of what
landed and an ordered list of what did not; the state of every row is also in
its own table above.

### Phase 0 — gates green ✅ landed

| Item | What landed |
|---|---|
| G1 | `kits/warpui-kit-core/src/controls.rs` formatted (the only red fmt hunk). |
| G2 | the unused `warpui-kit-worktree` line left `[workspace.dependencies]`; the member and the `[patch]` entry stay, with a comment saying why. |
| G4 | the rev-3 workflow and its own probes agreed **before this pass** (Flow moved to `0.1.90`); re-verified green. |
| G5 | `warp-agent/src/ui/window.rs` needless borrow dropped. |
| G6 | `warp-flow-core/src/run.rs` `newest_row` reads `.rev().find(…)`. |
| G7 | `warp-notes/tests/about_probe.rs` sets `PATH` to the scratch bin only, so it is hermetic on a machine with the suite installed. |
| G8 | new `.github/workflows/suite-ci.yml` (fmt, pin-table tag check, manifests, docs, kits clippy + tests) and a `windows-latest` clippy/test job in SnapIt's CI. |

### Phase 1 — correctness ✅ landed

| Item | What landed |
|---|---|
| AG1 | the door reader is its own task feeding an mpsc (cancel safe); probe `a_push_between_the_bytes_of_a_request_does_not_lose_it` fails on the old code and passes now. |
| AG2 | the door mints run ids from `RUN_ID_BASE = 1 << 32`; the client's id stays in `id`, the minted one is `run`, and outgoing frames are rewritten per connection, so warp-station needed **no** change. |
| AG3 | `ipc_cancel_pending` latches a cancel until the session lands. |
| AG4 | `NetCommand::Shutdown { ack }` is awaited on quit with a 150 ms cap and the net handle is joined. |
| AG5 | `harness-event` frames are stamped with `run`, so the documented filter matches. |
| AG6 | `tests/door_probe.rs` + `door_support/`: a real store, a real door, two connections, a push inside one request. |
| PM1 | `TickClock` reconciles `Instant` with `SystemTime`; a wall-only gap past `SUSPEND_GAP` (2 s) counts, an NTP correction does not. Five tests, one of them a 26-minute suspend closing a work phase. |
| PM2 | one `shortcut_takes_key` guard covers `?`, `Space`, `m`, `p`, `Esc`. |
| PM4 | `src/instance.rs`, a lock file; a second launch still forwards `focus`. |
| PM5 | the sound-path field saves on the tick/blur, not per keystroke. |
| PM7 | the window floor is the card's own box; the meta lines truncate. |
| PM8 | a fresh window titles itself `Warp Pomodoro`, not `Paused 25:00` (live-verified). |
| ST8 / PM3 | the door answers `status` from a snapshot the tick publishes; **measured 0.1 ms live** against the old 250 ms frame wait, and Station's budget went 400 ms → 1 s. |
| ST1 | `solo_group` and `toggle_group_collapse` reconcile the selection; two new `repos_probe` cases. |
| ST2 | the Worktrees tab shows for every selected repository (so its empty state is reachable) and `refresh_inner` kicks the listing. |
| ST3 | the list scan honours `repos.max_scan_depth`, clamped at `MAX_SCAN_DEPTH = 8`; measured 3 ms at depth 3 on this machine's roots. |
| ST4 | the merge editor seeds and re-checks on the background executor. |
| ST5 | the ten icon-arithmetic sites use real steps (plus a named `EMPTY_MARK_ICON`). |
| NT1 | the Pinned scope has its own focus handle, key map, `pane_nav` entry and cursor scrolling. |
| NT2 | `keep_find_current` recomputes on the editor revision, so the count follows an edit. |
| NT3 | quick open and the refresh walk run on the background executor; notes paths and folder counts are cached with the tree. |
| NT4 | the tab strip compares a `SharedString`, not a copy. |
| NT5 | one `restore_focus()` for every dialog and menu; Trash gained the focus handle its Escape handler needed. |
| NT6 | `--version` uses `args_os`; `tests/version_probe.rs` drives the real binary with invalid UTF-8. |
| NT7 | a launch `--store` is remembered in `UiPrefs`, and Settings says so. |
| FL2 | a lock **error** exits like "already running". |
| FL3 | a 3 s handshake timeout, a 64-connection cap with a sentence, pruned handles; two new door probes. |
| FL4 | per-run spinner and status element ids; a unit test pins distinctness. |
| FL5 | `Column::state_word()` is the one vocabulary. |
| FL9 | the run-row status span carries `Role::Status` + `"Running"`. |
| SN1 | the defaults equal the shipped seed, pinned by a test that parses the seed. |
| SN2 | `move_window` returns its result and the outcome is logged after the move. |
| SN3 | a plain click no longer logs. |
| SN4 | a failed load names the file and the parse error, and `--dump-zones` prints it. |
| SN5 | `WM_DPICHANGED` (engine and overlay) rebuilds. |
| SN6 | a panic hook writes `snapit.log` before `Config::load`. |
| SN7 | SnapIt CI runs a `windows-latest` job. |
| SN8 | every mini preview draws, including the hovered one. |

### Phase 2 — family UI ✅ landed (except the release step below)

Everything in this phase landed on 2026-11-29 and is committed:

- **X12 — the zoom control.** Two bugs, both found live. First: a floating
  760×720 window called its button "Restore", because Hyprland reports
  `maximized` for a floating surface — `shell::is_window_maximized` now takes
  the flag **and** the geometry. Second, and worse: pressing Maximize on a
  floating window did nothing at all (measured: 760×720 in, 760×720 out),
  because a floating Wayland surface has no maximize state and Hyprland offers
  no `maximize` dispatcher. The owner chose to hide the control there.
  `ZoomControl` answers Show/Hide/Unknown, where only a compositor `Some(true)`
  hides — `None` is ignorance, not proof, so a window never loses its controls
  on the pre-map frame. `zoom_control_in_render` takes the answer at most once
  every two seconds and asks for a frame while it is unknown; verified live:
  floating → no control, tiled → "Maximize" back.
- **X1 — one window control.** The four private `window_button` /
  `window_button_glyph` copies are gone from Station, Notes, Pomodoro and Flow;
  each app calls `shell::window_button` / `window_close_button` /
  `window_control`. The remaining `warp-notes::ui::window_button` is a thin
  asset-path wrapper, not a shape. Net: −170 lines of duplicated geometry, and
  every app's control now sizes with the text scale.
- **X2/ST6 — one card, one primary button.** Three Station card helpers (two
  fills, heads at 40 and 44) and five `primary_button` builders (disabled
  opacity 0.4 vs 0.45) collapsed onto `shell::card()` / `card_head()` and
  `controls::button`. This was a defect as well as duplication: cards on
  `surface()` moved to the design's `panel()` and heads to 44 scaled.
  `controls::button_with_icon` exists because collapsing them first **dropped
  the glyph** from the two "open elsewhere" actions — caught in review, fixed
  in the kit rather than papered over in the app.
- **X3 — Notes' OS title** states running work now (`activity → note → app`),
  which is the third level of the motion contract, missing in this one app.
- **X5 — Station's titlebar** follows the text size (`theme::titlebar_h()`);
  at Larger it is 57.5 like the rest of the family, not 46.
- **X6/X7/X9** — the About SnapIt label, "Open Warp Notes"/"Open Warp Agent"
  instead of binary names, and one punctuation rule for empty states (a
  fragment takes no period, a sentence does).

### Phase 3 — release truth ✅ landed

1. **The kit tag exists.** `scripts/build/kit-build.sh` produced the 0.2.153
   artifacts (2.0 MB tarball, `kits.toml`, checksums — verified with
   `sha256sum -c`), the annotated tag `kits-v0.2.153` is on the remote, and
   `main` is pushed with it.
2. **Every app pins it.** All five GPUI apps moved from the two stale
   generations (Station and Agent on `kits-v0.2.112`, the other three on
   `0.2.135`) to `kits-v0.2.153` in one window, since the kits share one
   graph. Verified the way their CI will: each app copied out, its
   machine-local `.cargo/config.toml` path-override removed, `[workspace]`
   added, and `cargo check` run — all five resolve and compile **from the
   tag alone**. (warp-notes was checked first, in full.)
3. **The pin table follows**, and `suite-ci.yml` refuses a pin whose tag is
   missing — the check that would have caught the original drift.
4. Suite release tags (`v0.2.x`) and the app release tags are still the
   owner's call: this pass moved sources, not releases. When the next suite
   release is cut, `suite.toml`'s app tags move as those releases land.

### Phase 4 — the probe that keeps it fixed ✅ landed

`tests/family_shapes_probe.rs` exists in all five GPUI apps. It reads the
app's own sources (`include_str!`, so a compile-time dependency rather than a
path guess) and fails on a hand-rolled window control — the 36 px box beside
the bar's height — or on a local `fn card_head(` / `fn primary_button(`.
Negative-tested: adding a `fn window_control` to Notes fails it with the file
and line; removing it passes. A thin wrapper that only resolves an asset path
is allowed on purpose.

## Not verified

- **Windows runtime.** Only a type-check of `warp-snapit`; the move/DPI/hook
  paths are read, not exercised. The GPUI apps were not built for Windows.
- **Pixels.** No contrast, spacing or glyph inspection: this session's model has
  no image input. The colour and type claims are source-level; the live claims
  come from AT-SPI and window state.
- **A real maximize.** Hyprland gives a floating surface no maximize state, so
  the "Restore" branch of the zoom control could only be checked through the
  kit's probe, not on the live desktop. This is also why the button's no-op
  (#1 under Still open) is a product question rather than a one-line fix.
- **GitHub/Azure-backed surfaces** (PR detail, issues with rows, pipelines with
  runs) — no `gh`/PAT in the scratch home.
- **macOS and stock-Wayland-only paths** (always-on-top, drag), and Paint/drag
  behaviour under a pointer.
- Rows marked † were found by reading the source and are not reproduced; each
  carries the fix and the file, so it can be confirmed at fix time.

## Reproduce

```sh
# suite gates
cd "$(git rev-parse --show-toplevel)"   # the warp-suite checkout
cargo fmt --all --check
python3 scripts/meta/check-manifests.py
python3 scripts/meta/check-docs.py
cargo clippy --all-targets -p warpui-kit-core -p warpui-kit-diff \
  -p warpui-kit-markdown -p warpui-kit-picker -p warpui-kit-platform \
  -p warpui-kit-worktree -p warpui-kit-build -- -D warnings
cargo test -p warpui-kit-core -p warpui-kit-platform   # etc.

# the six apps, from their own checkouts (or `-p <app>` from here)
for a in warp-station warp-agent warp-flow warp-notes warp-pomodoro warp-snapit; do
  ( cd ../$a && cargo fmt --all --check \
    && cargo clippy --locked --all-targets -- -D warnings \
    && cargo test --locked ) || echo "FAILED: $a"
done
cargo test -p warp-station-core -p warp-flow-core

# the Windows half SnapIt's Linux job cannot compile
( cd ../warp-snapit && cargo clippy --target x86_64-pc-windows-msvc --all-targets -- -D warnings )

# the version contract
for b in warp-station warp-agent warp-flow warp-notes warp-pomodoro warp-snapit; do
  .build/target/debug/$b --version
done

# the door's latency budget (ST8): start the app on a scratch HOME, then poll
python3 - <<'EOF'
import socket, json, pathlib, time
d = pathlib.Path.home() / ".warp/pomodoro"
port = int((d / "ipc.port").read_text())
token = (d / "ipc.token").read_text()
s = socket.create_connection(("127.0.0.1", port), timeout=3)
f = s.makefile("rwb")
f.write((json.dumps({"auth": token}) + "\n").encode()); f.flush(); f.readline()
t0 = time.perf_counter()
f.write((json.dumps({"id": 1, "cmd": "status"}) + "\n").encode()); f.flush()
print(f.readline(), f"{(time.perf_counter()-t0)*1000:.1f} ms")
EOF
```
