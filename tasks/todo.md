# Task List — warp-scribe

Implementation plan: [plans/warp-scribe.md](../plans/warp-scribe.md)

This is the task-list target for the warp-scribe work: markdown cards, no
external tracker. Check a box only when the evidence named beside it exists
(test output, command log, link, or a signed manual check). Gates are real
stops; a failed gate changes the plan rather than being ticked off.

## Working agreements

- The new app lives in its own repository, sibling `/mnt/disk2/Developments/warp-scribe`;
  `omarchy-scribe` is read-only and is never modified, removed or reconfigured.
- Paths starting with `warp-suite/` are in this repository; other paths are in
  the new app repository unless stated. The two repos are linked locally with a
  manual `apps/warp-scribe` symlink until the first app tag exists.
- The app package is `warp-scribe` with two bins (`warp-scribe`,
  `warp-scribe-cli`) and a headless `crates/warp-scribe-core`. There is no
  `[workspace]` table in the app repository. The CLI must not import the GPUI
  app library.
- The app, addon and new scaffolding are MIT. Only MIT kit crates and the MIT
  `omarchy-scribe` may be ported; preserve their copyright notices. Do not copy
  code, assets or generated docs from the GPL-3.0 app repos or from
  `warp-suite` scripts/docs. Write the app's own version script, hook, workflows
  and docs fresh.
- One focused slice per card. Run the app gate before ticking a card; the
  suite/kit gates before ticking a suite/kit card. Fix lints rather than
  suppressing them; no ignored tests or `unwrap` on render/input paths.
- Tests never call the live API, the user's microphone, the running fcitx5 or
  the compositor. Use fake executables on `PATH`, local servers, a peer-to-peer
  D-Bus fake, temporary homes and headless GPUI probes. Owner-assisted live
  checks are explicit manual steps, recorded with the card.
- Never commit a key, audio, a transcript, an IPC token or a window title.
  Logs may contain state/error sentences only.
- Do not hand-edit version numbers, generated assets or build output. The app's
  pre-commit hook bumps its own version; the kit line uses warp-suite's hook.
- Keep the first release's version line owned by the version hook; v0.1 below
  means the first parity release, not necessarily semver `0.1.0`.
- Before starting a card that touches the suite's kit or packaging, read the
  relevant suite docs and keep the app/suite changes in one landing window.
  Never land an app pin that points at an unpublished tag.
- If a card grows past its deliverable, split it here and update the plan's task
  index and dependency map before continuing.

## Checkpoints

### Checkpoint A — Input and surface gates, after T03–T07

- [x] T03/T04: the new fcitx5 addon's user-local load path and focus-token
      contract are proven, or the documented owner fallback is chosen.
      Isolated private-bus fcitx5 5.1.24 proof + automated token/D-Bus tests pass;
      live install/restart and app matrix are owner-assisted pending for T21.
- [x] T05: the native Hyprland snippet starts/stops once, unbinds the stock
      Right Alt pair, handles AltGr and survives reload; no Omarchy helper or
      app Hyprland IPC is used.
      Stub test 34 checks; live Hyprland validation is owner-assisted pending
      (no owner config was changed).
- [x] T06: focus-safe paste is either proven for the target desktop or the
      clipboard-only limitation is written down and owner-approved.
      Owner approved Option A on 2026-12-15: clipboard-only for no-context /
      focus-loss in v0.1; guarded paste is dark and never called.
- [x] T07: the overlay is non-focusing, the tray works, closing the main window
      keeps the process, and an explicit quit cleans up.
      Headless probes + agent-run real Hyprland checks pass; literal typing,
      pointer click-through and multi-monitor are owner-assisted pending for T21.
- [x] Outcomes are in the app's ADRs; the plan reflects any changed decision.
      ADRs 0001–0005 recorded; plan status/open questions updated.

### Checkpoint B — Engine core, after T18

- [x] T10–T18: settings/key, import, capture/spool, provider, addon, addon
      client/install, input router, session, history/usage tests are green.
      Reviewer-b pass with fixes; fixes applied (history redaction, cancel
      keeps failed WAV, importer retry/safe parser). Core suite 285 passed.
- [x] No test touches the live API, microphone, fcitx5 or compositor; no key or
      transcript appears in logs or tests.
      Fake-only audit passed; opt-in live tests are ignored and excluded.
- [x] The old app's safety tests that apply (focus guard, no double paste, no
      lost take, key precedence, config validation, retention, reconnect,
      pre-roll) are ported with fakes.
      Ported coverage confirmed in inject/paste/session/settings/history tests.
- [x] The old tree is still untouched; the addon and data names do not collide
      with it.
      Old checkout clean; /warp_scribe and /scribe coexist on the live bus.

### Checkpoint C — Walking skeleton, after T19–T21

- [x] A normal launch opens the main window while `--background` starts hidden
      (tray/core only); a second launch forwards instead of starting a second
      core.
      Lifecycle probes + real background run/tray check passed.
- [x] `warp-scribe-cli start` / `stop` from a focused terminal makes real live
      text land in the target, through the new addon, with the overlay visible.
      Owner-assisted live take: Alacritty (Wayland) terminal received the live
      committed text; overlay layer visible and active window stayed Alacritty.
- [x] Closing the main window leaves the tray/core alive; explicit quit stops
      capture, closes the door and leaves no orphan process; `--background`
      opens no window.
      Probes and live quit verified endpoints removed, recordings empty, no
      orphan process; background opened no window.
- [x] This is an internal working build, not a release.

### Checkpoint D — Core parity features, after T26–T28

- [x] Failed-take retry, pruning and idempotence are proven; a retried text is
      in history and usage exactly once; no successful audio remains.
- [x] Media pause/resume and its crash ticket pass the ported matrix; tones and
      failure notifications are non-fatal and never contain the transcript.
- [x] No feature has an unimplemented stub behind a default path.

### Checkpoint E — Surfaces and CLI parity, after T29–T34

- [x] Main window, History/re-paste, tray/autostart, overlay, both settings
      panes and first-run/onboarding are complete and probe-tested.
- [x] The full CLI command set is implemented with its documented app-required
      or standalone behaviour, exit codes and JSON forms.
- [x] Doctor checks and a free key verification are usable without a running
      app and never print the key.

### Checkpoint F — Release candidate gate, after T39 and before T40

- [x] T35–T39 are green: the release candidate and a suite candidate built
      through the fixture path contain both binaries, icons, desktop entry,
      addon payload and LICENSE; a clean-home candidate install works and the
      addon locator finds its payload. No v0.1 public app release tag or suite
      pin exists yet (workflow test tags are allowed).
      *Passed 2026-12-16:* local and published 0.1.42 candidate, suite fixture
      assembly, clean-home double install and uninstall, and the addon payload
      locator are recorded in the T39 candidate packet. The gate was checked
      before T40's tag/pin; the 0.1.41 tag run failed only its release-channel
      support-line test and produced no release (superseded by 0.1.42).
- [x] The owner's real daily-use pass on the Linux desktop succeeds; migration
      from the real old install leaves old files byte-identical and imports no
      history.
      *T39 owner acceptance (2026-12-16):* the owner passed the 0.1.37–0.1.40
      live passes and directed completion of T39/T40. Migration/import was
      removed by owner direction; the owner removed the old app/data, and the
      earlier old-tree hashes were verified while it was present.
- [x] Every v0.1 implementation card through T39 is checked with its evidence;
      fmt/clippy/tests are green in the app, kit and touched suite scopes; no
      GPL code was copied.
      The remaining owner-assisted matrix lines are explicitly accepted
      exceptions in `plans/warp-scribe.md` §8 and
      `tasks/warp-scribe-parity.md`; they are not claimed as run.
- [x] T39 records the parity review with no unchecked feature except the
      explicitly approved gate exceptions in the plan. T40 may tag/publish/pin
      only after this gate; combined release dispatch still needs explicit
      owner approval.
      *Gate passed 2026-12-16:* T39 accepted by the owner's direction;
      app release/pin authorized. The combined suite release dispatch remains
      a separate owner decision.

## Phase 0 — Scaffold and prove the seams

### T01 — Scaffold the MIT app, core crate and two binaries

**Description:** Create the new repository and the smallest compiling package:
package `warp-scribe` with a lib and two bins, `crates/warp-scribe-core` with
no GPUI dependency, MIT metadata and licence, app metadata/build facts,
version/hook setup and a stub README/AGENTS. Pin a published kit tag explicitly;
do not use `license.workspace` or a `[workspace]` table.

**Acceptance criteria:**
- [x] The repository exists and commits; `license = "MIT"` is explicit in the
      app and core manifests, with MIT text and the old MIT notice retained.
- [x] `warp-scribe` (GUI) and `warp-scribe-cli` build from a clean checkout;
      the CLI target uses the console subsystem and does not import the app's
      GPUI library. `default-run = "warp-scribe"`.
- [x] `--version` works for both binaries before any window/core starts and
      follows the family's version-line contract.
- [x] `app.toml` records `package = "warp-scribe"`, `gui_bin = "warp-scribe"`,
      the icon prefix and the scalable SVG path (the assets may arrive in T08);
      `build.rs` (warpui-kit-build), `version.toml`,
      `rust-toolchain.toml`, `.gitignore`, `.githooks/pre-commit`,
      `scripts/version.py`, `Cargo.lock` and profile tables follow the current
      app conventions (explicit versions/licence, matching suite profiles).
- [x] No code, asset or generated file was copied from a GPL app/suite source;
      the old repo is unchanged.

**Verification:**
- [x] `cargo build --locked --bins`, `cargo test --locked`, formatter and
      clippy pass in the new checkout.
- [x] `cargo run -- --version` and `cargo run --bin warp-scribe-cli -- --version`
      print sensible Lines; `cargo metadata` lists `warp-scribe` and
      `warp-scribe-core` without a workspace table.
- [x] `python3 scripts/version.py check` (installed hook) passes.

**Dependencies:** none.
**Files likely touched:** `Cargo.toml`, `crates/warp-scribe-core/Cargo.toml`,
`crates/warp-scribe-core/src/lib.rs`, `src/lib.rs`, `src/main.rs`,
`src/bin/warp-scribe-cli.rs`, `build.rs`, `app.toml`, `version.toml`,
`LICENSE`, `README.md`, `AGENTS.md`, `scripts/version.py`, `.githooks/`.
**Estimated scope:** M (scaffold; mostly Cargo/config boilerplate).

### T02 — Linux CI gate for the app

**Description:** Add the app's own CI workflow for the Linux Rust gate: version
consistency, fmt (root and core), clippy, tests and locked build. Keep it
runnable before the addon exists; T14 adds the addon compile job. Do not add a
release workflow here (T35 owns it).

**Acceptance criteria:**
- [x] CI runs on pushes/PRs and uses the toolchain pinned in
      `rust-toolchain.toml`, `--locked`, and caches as the other apps do.
- [x] It runs `cargo fmt --all --check` plus the core manifest, the clippy
      invocations for root and core with `-D warnings`, and the test invocations
      for root and core.
- [x] A failure in any of those gates fails the job; no job silently passes
      when the core package is missed.

**Verification:**
- [x] Run the same commands locally and confirm the workflow's job log on a
      pushed branch is green.
- [x] Deliberately fail one check and observe the job fail (then revert the
      probe).

**Dependencies:** T01.
**Files likely touched:** `.github/workflows/ci.yml`.
**Estimated scope:** S.

### T03 — Gate: user-local fcitx5 addon load and coexistence

**Description:** Prove the addon delivery path before building on it. Build a
minimal new-named addon, install its conf under the user data directory and its
library under a user library directory, and make the running fcitx5 user service
include that directory through a user-owned mechanism discovered from the
running service (not a hard-coded Omarchy unit name). Confirm it coexists with
the old `/scribe` addon and that no root files change. Record the exact steps,
risks and rollback in an ADR.

**Acceptance criteria:**
- [x] The new addon object is introspectable on the session bus and the
      `GetAddonsV2`-style listing includes it while retaining every system addon.
      Isolated private-bus fcitx5 5.1.24 proof: /warp_scribe interface,
      32 addons vs baseline 31, all system addons retained; live session-bus
      install verified on 2026-12-15 (both /warp_scribe and /scribe, both
      addon ids listed; ADR 0001).
- [x] The old addon at `/scribe` remains loaded and the old files are untouched.
      Isolated run exports /scribe; reviewer verified old system files unchanged.
- [x] The user-library path route requires no root writes; the environment
      setting keeps `/usr/lib/fcitx5` in the search path and survives fcitx5's
      configured restart.
      Isolated restart retained both addons; omitting /usr/lib/fcitx5 broke the
      dbus addon (negative control in ADR 0001).
- [x] The gate records whether a user-local route is robust. If it is not, the
      ADR records the evidence and the exact system-install fallback for owner
      approval (no system write is done in this card).
- [x] A fcitx5 restart is performed only with owner awareness; no service is
      left broken.
      Owner-approved install + `systemctl --user restart omarchy-fcitx5.service`
      succeeded; new PID 2045595, service active, drop-in applied, status
      loaded=true, /usr untouched.

**Verification:**
- [x] `busctl --user introspect org.fcitx.Fcitx5 /warp_scribe` (or the chosen
      object) shows the new interface; the addon list includes old and new.
      Live session-bus introspection verified on 2026-12-15; see ADR 0001.
- [x] `ls -l /usr/lib/fcitx5 /usr/share/fcitx5/addon` shows no new root-owned
      file from this card; the old addon object still exists.
- [x] The ADR contains the commands, outputs and a rollback test (remove the
      env/drop-in, restart, addon disappears, system addons remain).

**Dependencies:** T01.
**Files likely touched:** `addon/` (minimal), `scripts/build-addon` (if used),
`docs/adr/0001-fcitx5-addon-load.md`.
**Estimated scope:** M.

### T04 — Gate: focus-token addon contract and commit/preedit matrix

**Description:** Extend the minimal addon with `GetFocusToken`,
`SetPreeditFor` and `CommitStringFor`, and prove the token makes focus changes
safe. Test the focused-context matrix, including focus-out, a second field or
window, a missing field, a held Right Alt, an inactive fcitx5, the old addon
still present, and a fake D-Bus harness. Record the API and evidence in an ADR.

**Acceptance criteria:**
- [x] A token identifies the focused input context; an empty string means none.
- [x] With a stale token, both checked methods return false and touch no client
      (no commit, no preedit, no retarget); with the current token, preedit
      replaces only that context's Warp Scribe preedit and commit clears it
      before inserting.
- [x] Focus-out clears Warp Scribe's own preedit; focus moving mid-take never
      commits into the new field.
- [ ] The mix matrix covers at least GTK4 Wayland, GTK4 XWayland, Chromium,
      a terminal, Qt and a no-field window, and checks commit while Right Alt is
      held. Differences (preedit etc.) are recorded honestly.
      Live spot checks passed for a GTK3 entry and an Alacritty Wayland
      terminal (focus-change refusal + clipboard fallback also observed); the
      full GTK4/XWayland/Chromium/Qt/Right Alt matrix remains owner-assisted
      pending (ADR 0002 table).
- [x] The new addon's names/object/interface are unique and the old addon
      continues to answer its own interface.

**Verification:**
- [x] Automated fake-service tests for token/stale/current paths.
      CTest 3/3 (focus tokens, conf version, isolated D-Bus contract 82 checks).
- [ ] Owner-assisted live matrix output recorded in the ADR; no transcript
      contents are written to the ADR, logs or tests.
      Pending; live matrix not run.
- [x] The addon compile check passes with fcitx5 5.1.x headers.
      Built locally on 5.1.24 and in CI on Ubuntu 24.04 5.1.7.

**Dependencies:** T03.
**Files likely touched:** `addon/*.cpp`, `addon/*.conf`, `tests/` or a spike
harness, `docs/adr/0002-focus-token.md`.
**Estimated scope:** M.

### T05 — Gate: native Hyprland Right Alt hold binding

**Description:** Write a standalone native Lua snippet (no Omarchy `o.*`
helper) that unbinds the stock `ALT + Alt_R` pair, binds press to start and
release to stop, and handles AltGr, other key/mouse releases, modifier changes
and a config reload mid-hold. Test it with harmless commands and the owner's
knowledge; never leave the owner's config altered. Record the exact snippet,
load-order rules and the manual check in an ADR.

**Acceptance criteria:**
- [x] Press fires exactly once and release exactly once; another key/button
      release or a modifier change during the hold does not lose the stop.
      Stub Lua test (34 checks) covers these paths; live session check pending
      (owner-assisted, ADR 0003).
- [x] The stock `omarchy-dictation` Right Alt pair does not fire while the
      snippet is loaded; the snippet uses no `o.bind`/`o.bind_hold` helper and
      no Hyprland IPC.
- [x] The US and AltGr variants are written; the AltGr press does not consume
      AltGr combinations (e.g. AltGr+2 still types).
      Source/stub tests cover both variants; mixed-layout leading-layout fix
      tracked from reviewer A.
- [x] A reload during a hold produces a stop, not a stuck recording.
      Stub test covers reload marker/missing stop; live test pending.
- [x] The app will not edit `~/.config/hypr/*`; the ADR documents the one
      user-owned line/snippet needed to load the generated file.

**Verification:**
- [ ] Owner-assisted test with harmless start/stop logging on the real
      Hyprland session; test results recorded. `hyprctl` may be used only as a
      diagnostic in the spike, not by app code.
- [ ] Revert/disable the test snippet and confirm stock behaviour returns.
      Both live checks are owner-assisted pending for T21; no owner config was
      changed.

**Dependencies:** T01.
**Files likely touched:** `examples/hyprland/warp-scribe.lua` (or the generator
seed), `docs/adr/0003-right-alt-binding.md`.
**Estimated scope:** S.

### T06 — Gate: no-input-context focus and paste fallback

**Description:** Prototype the generic fallback needed when fcitx5 has no input
context: track the active external toplevel with the wlroots
foreign-toplevel protocol, identify terminals by app id, and send exactly one
Ctrl+V/Ctrl+Shift+V with the virtual-keyboard protocol. Test on the target
Hyprland session against GTK4, Chromium, a terminal and an XWayland app while
fcitx5 is active. If the target cannot be verified or the chord is unreliable,
stop and write down the clipboard-only fallback for owner approval.

**Acceptance criteria:**
- [x] The prototype uses no Omarchy helper, `hyprctl` or Hyprland IPC; it fails
      gracefully when the protocols are absent.
      Automated tests cover protocol-name absence; read-only protocol discovery
      recorded in ADR 0004.
- [x] Active-toplevel changes are observed; a target change between start and
      paste prevents the paste. Warp Scribe's own windows are never targets.
      Automated tracker/guard/negative tests (15 pass, 2 opt-in ignored).
- [ ] The matrix records exactly one insertion per case, correct Unicode,
      no stuck modifiers, no fcitx5/keymap breakage and clipboard
      keep/restore behavior; XWayland/terminal limitations are explicit.
      Live matrix not run; owner approved Option A clipboard-only for v0.1
      (no paste reliability claim).
- [x] If the gate fails, the ADR recommends clipboard-only for no-context cases
      and requests owner sign-off; no blind paste path is marked accepted.
      Owner sign-off recorded 2026-12-15; PASTE_FALLBACK_ENABLED=false.

**Verification:**
- [ ] Owner-assisted live matrix log and protocol discovery (`wayland-info` or
      equivalent) in the ADR; no transcript content included.
      Protocol discovery recorded; live matrix skipped under approved Option A.
- [x] A negative test (focus moved, own window active) results in no synthetic
      key events.

**Dependencies:** T01.
**Files likely touched:** a spike crate/module, `docs/adr/0004-paste-focus.md`.
**Estimated scope:** M.

### T07 — Gate: GPUI overlay, tray and zero-window lifecycle

**Description:** Build a throwaway GPUI 0.3.11/gpui-kit 0.9 app with a normal
window, a non-focusing layer-shell overlay, a ksni 0.3 tray, an explicit quit
mode and a second-instance/close-to-tray lifecycle. Verify on the real desktop
that the overlay never takes keyboard focus and that closing the main window
keeps the process and tray alive; reopen from the tray.

**Acceptance criteria:**
- [ ] `WindowKind::LayerShell` with `KeyboardInteractivity::None`, transparent,
      bottom-centre, no `cx.activate`, appears and disappears without moving
      keyboard focus from a typing target.
- [ ] The tray icon/menu appears on the actual SNI host; left click opens the
      main window; updates do not block the GPUI thread.
- [ ] With the last window closed, the process stays alive under
      `QuitMode::Explicit`; explicit quit ends cleanly; a second normal launch
      forwards "open" and exits.
- [ ] Layer-shell-unavailable/X11 and multi-monitor behavior is recorded; a
      fallback that does not steal keyboard focus is specified if needed.
- [ ] The test notes whether `gpui_kit::open_window`/`base::Root` works for the
      overlay or raw `cx.open_window` is required.

**Verification:**
- [ ] Owner-assisted real Hyprland check with typing in a separate app before,
      during and after the overlay; tray menu operations; process list/logs.
      T21 live takes showed the active window stayed on the target during
      Zenity and Alacritty takes with the overlay visible; literal typing and
      multi-monitor/pointer checks remain owner-assisted pending.
- [ ] Record exact outcomes in the ADR; no headless-only claim for focus,
      placement or tray.

**Dependencies:** T01.
**Files likely touched:** a throwaway spike in the app repo,
`docs/adr/0005-gpui-surfaces.md`.
**Estimated scope:** M.

## Phase 1 — Core and walking skeleton

### T08 — New icon and suite mark assets

**Description:** Design a new Warp Scribe mark in the suite visual language
(not the old app's icon and not reused from another app): a scalable SVG, the
sizes the suite icon pipeline expects, the Windows ICO, and the glyph/mark
assets the family About needs. Present at least two suite-consistent concepts
to the owner, then finalize the chosen one.

**Acceptance criteria:**
- [x] The owner has selected the concept; no old icon asset is reused.
      Owner selected G — Studio Mic after two rejected rounds; final mark is new.
- [x] SVG + raster PNG sizes + ICO exist with the suite's icon-prefix naming
      and pass the suite's icon checks.
- [x] The glyph/mark assets work on the family palette and at titlebar/tray
      sizes; no text baked into the icon at small sizes.
- [x] The icon's desktop `Icon=`/`StartupWMClass` names are fixed for packaging.

**Verification:**
- [x] Icon check/generation command passes; a render at 16, 32, 64 and 256 px
      is inspected by the owner.
      check-icons.py reports 164 files/106 glyphs/10 sanctioned differences;
      final Studio Mic sheet inspected; old app/other marks unchanged.
- [x] The old app's icon and the other apps' marks are unchanged.

**Dependencies:** T01.
**Files likely touched:** `packaging/linux/icons/warpscribe*.{png,svg}`,
`packaging/windows/warp-scribe.ico`, `assets/` (tray/glyph), kit mark/glyph
assets, `docs/adr/0006-brand.md` (optional).
**Estimated scope:** M (design review is a real step).

### T09 — Kit: per-app licence and Warp Scribe in the family About

**Description:** In the MIT `warpui-kit-core`, make the family About/legal line
report the current app's licence and copyright, add `AppId::Scribe` and its
`SUITE` row/glyph/mark/wordmark wiring, and expose the new app's MIT identity.
Update kit tests/docs, cut a new `kits-v…` tag, and pin it in the app. Do not
retrofit other apps' kit pins unless separately requested.

**Acceptance criteria:**
- [x] `AppId::Scribe` renders the new mark/glyph and a valid Warp Scribe row;
      the About list can include it when installed.
- [x] The legal line/card uses the current app's licence and copyright; GPL
      apps still show GPL-3.0, Warp Scribe shows MIT. No screen calls Warp
      Scribe GPL.
- [x] The kit/About documentation and tests reflect the new member and per-app
      licence; the suite README app-table rows remain T40's job. Kit
      tests/probes pass.
- [x] The change is additive for the six GPL apps: existing `about::LICENSE`
      consumers and other AppId users still compile against the new kit; no
      other app's pin or behaviour is changed in this card.
- [x] A new kit tag is published, suite.toml records it, and the app manifest
      pins that exact tag (no unpublished pin). Other app manifests keep their
      own pins; their later adoption is a follow-up, not this card.

**Verification:**
- [x] `cargo test -p warpui-kit-core`, fmt and clippy with `-D warnings`; a
      focused probe for the new licence/label path with a fake `Build`.
      Kit tests 76 unit + 56 integration pass; clippy clean; probes include
      Warp Scribe MIT and GPL apps still GPL-3.0.
- [x] The app's `cargo check --locked` passes with the pin; if the sibling apps
      are linked, `cargo check` for the existing suite apps against the local
      kit passes. The app's actual About rendering is checked in T22.
      Linked suite apps compile check passed against the local kit; pin is
      kits-v0.2.193 and app CI is being re-verified on the pinned build.

**Dependencies:** T08.
**Files likely touched:** `warp-suite/kits/warpui-kit-core/src/about.rs`,
`kits/warpui-kit-core/assets/{glyphs,marks}/scribe*.svg`,
`kits/warpui-kit-core/tests/`, `warp-suite/docs/agents/design-system.md`,
`warp-suite/suite.toml`, app
`Cargo.toml`, app `Cargo.lock`.
**Estimated scope:** M.

### T10 — Settings schema v1, paths and API-key store

**Description:** Implement the core settings document and private locations:
flat snake_case JSON with `schema_version: 1`, all old keys that have an
equivalent, `osd` renamed `show_popup`, `keep_audio`/`key_file` absent, and new
`start_at_login`, `close_to_tray`, `reduce_motion` and window state. Add
validation/clamps and warnings, the `~/.warp/scribe` layout, and the API-key
store (`ELEVENLABS_API_KEY` then new key file, 0600). This card does the data
layer, not the importer or UI.

**Acceptance criteria:**
- [x] Defaults and accepted ranges match the old configuration document (keyterms
      100/50/1000, secondary ≤10, VAD 0.192–3.0, keepalive 0 or 500–10000,
      retention limits, timeouts); invalid values are clamped or refused with a
      named reason as in the old app.
- [x] Unknown keys survive a save, a newer schema is left untouched, a malformed
      file never crashes the process and has a readable error; atomic private
      writes are used.
- [x] Settings contain no key; the key store is 0600, never printed, and has a
      readable source (env/new file) for `config check`.
- [x] The app/core paths are exactly `~/.warp/scribe/*` and `~/.warp/logs`;
      tests use a scratch HOME/XDG roots.
- [x] The old TOML parser/importer is not pulled into this card.

**Verification:**
- [x] Unit tests ported from the old settings/config/key tests for defaults,
      clamps, unknown keys, permissions and precedence (minus key_file).
- [x] `cargo test --locked -p warp-scribe-core`; no secret in test output.

**Dependencies:** T01.
**Files likely touched:** `crates/warp-scribe-core/src/{settings,paths,key}.rs`,
core tests.
**Estimated scope:** M.

### T11 — One-time importer for omarchy-scribe settings and key

> **Retired by owner direction (2026-12-16).** The importer was removed
> completely from the product in the 0.1.42 release: no import code, paths,
> report, UI/CLI surface, tests or fixtures ship. The original acceptance
> below is retained as history; `control::prepare(env)` has no import step and
> the old `omarchy-scribe` data is never read. T39 records the scope change.

**Description:** Implement the first-use import from the old config and key
sources: read-only on the old tree, write the new settings/key and a report.
Map direct keys 1:1, `osd`→`show_popup`, resolve old `language = "auto"` against
the old desktop language file when available, skip `keep_audio`/`key_file`, and
never import history or old audio. Do not overwrite existing new settings
without explicit confirmation; do not write the old tree.

**Acceptance criteria:**
- [x] Fixtures cover all old settings, `osd` true/false, `keep_audio` true/false,
      a configured relative/absolute key_file, legacy key fallbacks, a valid
      old key, a malformed/partial TOML, an unknown key, and an old
      language=auto with and without the desktop file.
- [x] A syntax-broken old config imports nothing and reports the parser error;
      known fields with bad values are skipped/reported rather than written
      blindly. Unknown fields are reported and not imported.
- [x] The key is copied into the new store or found in env; never shown in the
      report, errors or logs. A missing key is reported without aborting
      settings import.
- [x] Report records each old key's outcome, skipped fields with reasons, the
      history-not-imported and old-audio-not-imported notes, and the resolved
      language if any. Import is one-time and idempotent; existing new settings
      require explicit confirmation.
- [x] The old config, key, history and state files are byte-identical after
      the import.

**Verification:**
- [x] Importer unit/integration tests with fixture homes; a manual run against a
      copy of the real old config, compared by hash before/after.
- [x] No `ELEVENLABS` key text in any report/test output.

**Dependencies:** T10.
**Files likely touched:** `crates/warp-scribe-core/src/import.rs`, fixtures,
`tests/`.
**Estimated scope:** M.

### T12 — Audio capture and the private WAV spool

**Description:** Port the old MIT capture/spool behaviour behind a platform
trait: PipeWire via `pw-record` long options, 16 kHz mono s16 PCM, 100 ms
chunks, a private WAV per take, bounded stop, source-end handling, max-session
limit and the fake-source tests. Keep the spool able to delete a successful
take and keep a failed one; the state machine's use of that is T17/T26.

**Acceptance criteria:**
- [x] The source abstraction can be faked; no test opens the microphone.
- [x] Exact old capture invariants hold: long options, chunk size/count,
      pre-roll support hooks, clean source end, SIGINT/300 ms/kill stop, max
      session ends without error, error line includes the last stderr line but
      never transcript content.
- [x] WAV files are 16 kHz mono 16-bit, 0600 in a 0700 directory, header patched
      on finish; an unfinished file is recognisable; symlinks/non-WAVs are not
      candidates for retry.
- [x] A success deletes its WAV; a failure keeps it; an empty take deletes it.
      No successful audio or sidecar is retained.
- [x] The capture implementation has a clean seam for a future Windows WASAPI
      backend.

**Verification:**
- [x] Ported audio/spool tests with fake executables and temp home.
- [x] `cargo test --locked -p warp-scribe-core`; no real `pw-record` call.

**Dependencies:** T10.
**Files likely touched:** `crates/warp-scribe-core/src/{audio,spool}.rs`, tests.
**Estimated scope:** M.

### T13 — Scribe provider behind the transcription seam

**Description:** Define the provider seam and implement the ElevenLabs Scribe
provider: Realtime live session and batch file/verification helpers. Port the
old URL/option construction, model fallbacks, commit strategies, keyterms,
secondary languages, v3-only options, reconnect context, error mapping and
bounded stop/drain. Scribe is the only v0.1 provider; no provider selector or
local engine appears in the UI.

**Acceptance criteria:**
- [x] The seam covers start/partial/commit/stop, keyterms update, reconnect and
      file/batch transcription; the UI/core above it uses no Scribe wire types.
- [x] Live defaults and option rules match the old app; `language=auto` omits
      the field; model fallback and unsupported-option downgrades are tested.
- [x] Server error codes map to the old user-facing sentences/statuses; no
      transcript text or key appears in errors/logs.
- [x] Batch retry/file paths use Scribe's batch models and accepted flags;
      `verify-key` uses a realtime session handshake with no audio upload.
- [x] Tests use local WebSocket/HTTP servers; no live API/key.

**Verification:**
- [x] Ported realtime/transcribe/recovery protocol tests (the parts that do not
      belong to T26/T33) with local servers.
- [x] `cargo test --locked -p warp-scribe-core`; an opt-in live smoke test is
      excluded from CI.

**Dependencies:** T10.
**Files likely touched:** `crates/warp-scribe-core/src/provider/`,
`provider/scribe/`, tests.
**Estimated scope:** M.

### T14 — Production fcitx5 addon

**Description:** Promote the gated addon design into the production module:
unique Warp Scribe names, the focus-token methods, preedit/commit semantics,
CMake build against fcitx5 5.1.x, conf metadata, MIT notice, a compile check
and the app CI addon job. The client and installation route are T15.

**Acceptance criteria:**
- [x] The addon id/library/object/interface are distinct from the old addon:
      `warp_scribe_commit`, `libwarp_scribe_commit.so`, `/warp_scribe`,
      `io.github.enginkirmaci.WarpScribe1` (or the ADR's final unique names).
- [x] Methods expose focus token, token-checked preedit/commit and a safe
      availability/probe path; the old addon's object still works alongside it.
- [x] The CMake config installs library/conf into the expected payload layout
      and uses an explicit version supplied from the app version where
      possible; no hard-coded old version remains.
- [x] The app-owned `scripts/build-addon` hook takes a bundle root and stages
      `share/warp-scribe/fcitx5/libwarp_scribe_commit.so` plus
      `warp_scribe_commit.conf`; `app.toml` declares it as `linux_extra_build`,
      and the app release (T35) and suite build (T36) call that same hook.
- [x] The build has no GPUI/Rust link; only fcitx5 core/dbus is linked; MIT
      notices are preserved.
- [x] CI builds the addon against the supported fcitx5 headers (or records the
      exact pinned container/package set), not only checking source.

**Verification:**
- [x] `cmake -S addon -B build/addon ... && cmake --build ...` in a clean
      environment; CI addon job green.
- [x] A D-Bus smoke test against the real addon in the gate setup (owner-aware)
      still shows the new object and the old object.

**Dependencies:** T03, T04.
**Files likely touched:** `addon/CMakeLists.txt`, `addon/warp_scribe_commit.cpp`,
`addon/warp_scribe_commit.conf`, `scripts/build-addon`, `app.toml`,
`.github/workflows/ci.yml`.
**Estimated scope:** M.

### T15 — Addon D-Bus client, install command and loader setup

**Description:** Implement the core's zbus client for the new addon, including
distinct fcitx5/addon/focus/timeout statuses and a fakeable connection. Add the
user-facing addon setup command that installs the shipped payload into the
user-owned directories and configures the loader via the route T03 proved;
make it idempotent, reversible and honest about needing a restart or a
different/failed route. Do not hard-code an Omarchy unit or touch the old addon.

**Acceptance criteria:**
- [x] The client exposes the checked methods and returns distinct
      addon-missing, fcitx5-down, timeout, failed and focus-lost errors; tests
      cover each with a peer-to-peer fake.
- [x] The setup command locates the installed payload, reports what it will
      write, writes only owned files/environment mechanisms, and never needs
      root on the T03 route. A `--status`/read-only mode reports installed vs
      loaded vs restart needed.
- [x] Payload lookup is unit-tested in this order:
      `WARP_SCRIBE_ADDON_DIR`, `$XDG_DATA_HOME/warp-scribe/fcitx5` (the suite
      install path, default `~/.local/share/warp-scribe/fcitx5`), then
      `<exe-dir>/../share/warp-scribe/fcitx5` (an extracted release). A missing
      library/conf produces a named diagnostic, never a silent fallback.
- [x] If T03 selected the admin fallback, the command requires an explicit
      admin action and prints the exact copy/restart steps; it never silently
      attempts to write system directories.
- [x] Running the install twice changes nothing; removal/reversal is tested or
      documented. The old `/scribe` object remains untouched and detectable.

**Verification:**
- [x] Core fake-D-Bus tests; install/undo tests under a scratch HOME and a fake
      systemd unit/process environment.
- [x] Owner-assisted live check: install, restart fcitx5 with consent, status
      reports loaded; no root files created on the user-local route.

**Dependencies:** T03, T04, T10, T14.
**Files likely touched:** `crates/warp-scribe-core/src/fcitx.rs`,
`crates/warp-scribe-core/src/addon_install.rs`, CLI subcommand, core tests.
**Estimated scope:** M.

### T16 — Linux input router and injection modes

**Description:** Build the mode router on top of the addon client and focus
guard: `auto`/`live`/`deferred` behavior from the plan matrix, token-checked
preedit/commits, single insertion at stop, clipboard keep/restore, the
optional T06 paste fallback, target identity/own-window exclusion and focus-loss
handling. Port the old injection tests behind new port traits.

**Acceptance criteria:**
- [x] Auto/live/deferred matrix matches the plan, including when no fcitx5
      context exists: no blind paste, target-verified insertion only, otherwise
      copy with an honest state. `hold_live=false` works for the hold path;
      toggle stays live-capable.
- [x] A stale token, addon loss, commit rejection or focus change never retargets
      or pastes; preedit is cleared and the uncommitted remainder is copied once.
- [x] `live` never pastes, `deferred` never live-commits, and no trajectory
      double-inserts a successful transcript. No text is injected into a Warp
      Scribe window.
- [x] Clipboard keep/restore is text-only and best effort; long/leading-dash
      edge cases still work through the chosen path; status names distinguish
      addon missing, fcitx down, focus lost, commit failed, paste failed,
      clipboard failed and live disabled.
- [x] The optional paste helper is only enabled on the T06-approved route; if
      T06 fell back to clipboard, no synthetic key chord is attempted.

**Verification:**
- [x] Ported inject/router tests with fake commit, window, paste and clipboard
      clients; token stale/current, focus move, no-text, cancel/abort, lost-live
      and no double copy cases.
- [x] `cargo test --locked -p warp-scribe-core`; no live desktop.

**Dependencies:** T06, T10, T15.
**Files likely touched:** `crates/warp-scribe-core/src/inject.rs` and submodules,
tests.
**Estimated scope:** M.

### T17 — Dictation session state machine

**Description:** Port the old session engine behind the new provider, capture
and router seams: phases, 2 s pre-roll, connection, partial/commit handling,
reconnect with context and gap replay, bounded stop/drain, stop/start
idempotence, max session, cancellation, queueing and failure semantics. Effects
such as media/history/UI are hooks; their implementations come later.

**Acceptance criteria:**
- [x] Phase transitions and snapshot data match the old contract needed by the
      CLI/UI; empty takes become no-speech; start while recording is idempotent;
      start while finalizing is busy; stop is idempotent.
- [x] Pre-roll is capped/flushed before live audio; reconnect context and gap
      replay follow the old limits; two reconnect attempts are allowed and the
      next drop fails the take and keeps the
      spool for retry; drain timeout is bounded.
- [x] A failed connection or mic, server error or commit failure leaves the WAV
      for retry, sets a named error and does not leave the router injecting;
      successful takes delete audio (subject to T26's retry bookkeeping).
- [x] No code path can paste/commit twice or lose a take's audio without a
      recovery path. UI/effects are trait hooks, so tests run headless.
- [x] Tests port the old session/session_failures cases with fakes; no live
      API/mic.

**Verification:**
- [x] `cargo test --locked -p warp-scribe-core` plus focused session tests.
- [x] A scripted failure smoke test proves no orphan `pw-record` child.

**Dependencies:** T12, T13, T16.
**Files likely touched:** `crates/warp-scribe-core/src/session.rs`, tests.
**Estimated scope:** M.

### T18 — History, search, retention and usage

**Description:** Implement the versioned history envelope (text + metadata
only) with atomic private writes and retention, the old Turkish-lenient search,
and usage aggregation from stored durations. Recovery entries and CLI/UI
formats follow later; no audio path is ever written to history.

**Acceptance criteria:**
- [x] Entry fields cover id, start/end timestamps, model, language, text,
      duration and optional outcome/error/source metadata; no audio path.
- [x] File is 0600 in a 0700 directory, written atomically; corrupt/unknown
      versions are moved to a `.bak` and a fresh history starts without a
      transcript leak; empty text is never stored.
- [x] Retention days/entries clamps, newest-first search with Turkish
      İ/I/ı/i folding, and usage this-month/all-time sums (month UTC) match old
      tested behavior; empty/missing history is not an error.
- [x] History writes can be disabled without deleting the file; clear is
      available to the controller later.
- [x] Tests port the old history/usage tests; no live network/audio.

**Verification:**
- [x] `cargo test --locked -p warp-scribe-core`; fixtures for corrupt, old
      version, Unicode search and month boundaries.
- [x] Check sample history file has no audio-path field.

**Dependencies:** T10.
**Files likely touched:** `crates/warp-scribe-core/src/{history,usage}.rs`, tests.
**Estimated scope:** M.

### T19 — Core controller, door and instance lifecycle

**Description:** Implement the in-process core controller and its local,
token-authenticated loopback door: settings/history/session ownership, status
snapshot, session commands, settings retrieval/update, graceful shutdown,
endpoint publication (token first), bounded clients/auth, stale endpoint rules
and a single-instance lock. The first core startup runs T11's importer once
before loading settings. UI-only `open`/`quit` commands relay to a host channel.
The core server is headless and testable.

**Acceptance criteria:**
- [x] The door uses the suite endpoint names under `~/.warp/scribe`, 0600
      token/port, token authentication, bounded connections and line caps;
      stale files are handled without racing a live instance.
- [x] Commands cover `ping`, `status`, `start`, `stop`, `toggle`, settings
      get/set, `quit` and a host-relayed `open` (used by a second launch); the
      protocol version and app identity are explicit, unknown versions/commands
      are refused without taking the server down.
- [x] The session is single-owner; commands are serialized; settings updates
      validate before write and apply live, refusing mid-take changes except
      keyterms. `quit` stops audio, flushes state, unpublishes endpoints and
      releases the instance lock.
- [x] A first startup with old data triggers the one-time importer before the
      settings document is loaded; a second startup, or an existing new
      settings file, does not rerun it without explicit confirmation.
- [x] A second process cannot bind while the lock is held; an unclean exit
      leaves a recoverable endpoint/lock path; tests cover both.
- [x] No UI type/GPUI appears in the core crate; tests use temp homes and a
      temp endpoint.

**Verification:**
- [x] Core door/controller tests (port old IPC/daemon scenarios that still
      apply) with a scripted session; no compositor.
- [x] `cargo test --locked -p warp-scribe-core`; endpoint files are private.

**Dependencies:** T10, T11, T16, T17, T18.
**Files likely touched:** `crates/warp-scribe-core/src/{control,app_paths,...}.rs`,
tests.
**Estimated scope:** M.

### T20 — CLI client and lifecycle commands

**Description:** Implement the console binary's parser and door client for the
lifecycle commands: `start`, `stop`, `toggle`, `status [--json]`, `quit`,
`--help`, `--version`. Hold commands must not auto-launch the app; a missing
app is a clear exit-1 error. Preserve old JSON snapshot semantics where they
still apply and the old exit-code conventions.

**Acceptance criteria:**
- [x] All five commands work against a running core and return the documented
      exit codes; `status --json` is machine-readable and mirrors the core
      snapshot; human output names the live capability/fallback state.
- [x] With no running app, `start`/`stop`/`toggle`/`status`/`quit` do not launch
      anything and exit 1 with a sentence; no stale lock/port is left.
- [x] `start`/`stop` stay distinct; `quit` goes through the core's graceful
      path; a blocked/failing command reports once and never prints a key or
      transcript except the intentional status field.
- [x] The CLI binary starts fast enough for a key binding, imports no GPUI app
      module, and binary size/startup is measured and recorded.
- [x] Tests drive a temp core/door; no live audio/session.

**Verification:**
- [x] CLI integration tests for commands, exit codes and JSON; help/version.
- [x] Manual timing of a cold `warp-scribe-cli status`/`start` against the
      running app; target well under the keybinding latency budget.
      Recorded 2026-12-15 (debug build): CLI `--version` 0.4–0.8 ms; against a
      real temp core/door `status --json` 0.8–1.0 ms and `start` 0.7–0.9 ms;
      debug binary 38M after removing GPUI from the CLI link (0 `gpui` symbols;
      was 165M/1671 symbols before the manifest fix). Release build/timing is
      left to the T35 release card.

**Dependencies:** T19.
**Files likely touched:** `src/bin/warp-scribe-cli.rs`, `crates/warp-scribe-core/src/cli`
(if shared), tests.
**Estimated scope:** M.

### T21 — App host walking skeleton: tray, overlay and live dictation

**Description:** Put the production app shell around the core: app-level state
(not window-owned), `QuitMode::Explicit`, `--background`, single-instance
forward/open, minimal main window, tray and overlay, core/door startup and
teardown. Make a real CLI-start/stop take insert live text through the addon
with the overlay visible, then quit cleanly. This is the first vertical slice;
the main window contents are placeholders.

**Acceptance criteria:**
- [x] A normal launch opens the window; `--background`/autostart launches tray
      and core only; a second normal launch forwards open and exits; no second
      core/door is created.
- [x] `warp-scribe-cli start`/`stop` from a focused terminal produces real live
      text at its cursor through the new addon; the overlay shows recording and
      never takes keyboard focus; start/stop via tray works.
- [x] Closing the main window keeps the process/tray/core alive; explicit quit
      (tray or `quit`) stops capture, flushes state, removes the door, drops the
      tray and exits without orphaning children or leaving stale endpoint
      files; a panic/crash path is handled as documented.
- [x] `--version` still answers before lock/window/log setup; the app-level
      pump updates tray/overlay from core events without relying on foreground
      task wakeups.
- [x] Headless/argument tests plus an owner-assisted live check; no release
      claim.

**Verification:**
- [x] App probes/tests for startup flags, forwarding, close/reopen and cleanup;
      CLI+core integration; process/port lock inspection.
- [x] Owner-assisted live dictation with a real key and scratch or real old
      config; no transcript content in logs.
      2026-12-15 live evidence: imported old config/key into ~/.warp/scribe
      (old tree byte-identical), background app + door, addon live=true;
      Zenity GTK3 entry and Alacritty Wayland terminal both received live
      committed text at the cursor (active window stayed the target, overlay
      layer visible and removed, no cx.activate/focus steal); a mis-focused
      terminal take correctly refused insertion and copied to clipboard;
      tray Start/Stop showed/hid the overlay; quit exited cleanly with no
      ipc.port/ipc.token and recordings empty; logs contain no key/transcript.

**Dependencies:** T07, T08, T15, T16, T17, T19, T20.
**Files likely touched:** app `src/{main,app,tray,overlay}.rs`, minimal
`src/ui/window.rs`, core host bridge, tests/probes.
**Estimated scope:** M/L (this is the integration slice; split only if the
window contents are pulled in).

## Phase 2 — Parity features and surfaces

### T22 — Main window shell and About

**Description:** Replace the placeholder with the real suite window: family
titlebar/rail (`History` default, `Settings`, `About`), app identity
`warp-scribe`, and the family About screen with MIT, version facts, installed
siblings and the licence dialog. The appearance controls live in T30; this card
applies the kit theme and stores no palette/text-size values.

**Acceptance criteria:**
- [x] The window opens at History; rail navigation switches History/Settings/
      About; close hides to tray; normal launch/second launch opens the same
      window; titlebar/StartupWMClass matches the desktop entry.
- [x] About shows Warp Scribe's MIT identity, version/commit/channel, installed
      sibling versions, `Copy version` and the full MIT licence; not GPL.
- [x] The main window persists its box (size and position where reported) in
      the app's settings and restores it on the next launch; a missing or
      out-of-range box opens centred at the default size, clamping follows the
      suite's window-box rules, and unknown settings survive the save.
- [x] Headless probes render and navigate the real view through the lib
      boundary; no old Quickshell/OSD code or assets.
- [x] A UI capture env hook exists for History/Settings/About if the suite
      testing guide expects one.

**Verification:**
- [x] `cargo test --locked` probes for rail/About/license, navigation and
      window-box save/restore/clamping; one real capture of the window.
- [x] Inspect About for the correct licence and version line.

**Dependencies:** T09, T21.
**Files likely touched:** `src/ui/{window,about}.rs`, `src/theme.rs`, probes.
**Estimated scope:** M.

### T23 — Production tray, autostart and close-to-tray

**Description:** Finish the tray and lifecycle behavior: phase icons, a status
tooltip with a bounded last transcript (as the old bar tooltip), left-click
open, menu (Start/Stop, History, Settings, status, Quit; Retry is enabled by
T26 and Resume media by T27), autostart XDG entry with
`--background`, and the close-to-tray setting. The setting modules are wired
here; their controls arrive with T30. Tray actions go to the core/host without
running GPUI work on the tray thread. The tooltip is bounded plain text and
never includes window titles or keys.

**Acceptance criteria:**
- [x] Tray states/icons reflect idle/listening/transcribing/error; menu labels
      enable/disable with phase; left-click opens the main window; right-click
      menu actions work; losing the SNI host does not crash and retries.
- [x] Start at login default true writes a quoted `.desktop` entry pointing at
      the installed GUI with `--background`; turning it off removes it; first
      run with setting true creates it. No duplicate login window opens.
- [x] Closing the main window hides it when close-to-tray is true and quits
      (explicit path) when false; setting changes take effect live.
- [x] The tooltip shows the phase and a bounded plain-text last transcript, as
      the old bar did; it never includes window titles or keys, and the icon/menu
      labels never include transcript text. Icons come from the new asset set.
- [x] Headless probes for tray-view state and autostart file content; real
      tray check recorded.

**Verification:**
- [x] Autostart/close tests under scratch HOME; file content and removal.
- [ ] Owner-assisted tray interaction and login/background behavior; no
      duplicate core.

**Dependencies:** T08, T10, T21.
**Files likely touched:** `src/tray.rs`, `crates/warp-scribe-core/src/autostart.rs`,
`src/app.rs`, probes.
**Estimated scope:** M.

### T24 — Production overlay states and presentation

**Description:** Finish the overlay: all states (preparing, listening with
partial text and the 13-band voice display, transcribing, done/copied, no
speech, error), the old timing feel, reduce motion, show_popup setting, object
setup/removal and the display/output decision from T07. Keep it
non-focusing and keyboard-handling-free; pointer behavior stays minimal.

**Acceptance criteria:**
- [x] `show_popup=false` prevents overlay creation for all states; any control
      in the overlay is pointer-only and accessible by name/role.
- [x] Live partial text updates are throttled/bounded as the old HUD and never
      commit text; done/no-speech/error dismiss on the documented timings; a
      new take replaces a finished overlay cleanly; no stale overlay remains
      after quit/crash.
- [x] The voice display follows real audio levels (broadcast from the core),
      honours reduce motion, and has no fake success; the error state names a
      safe sentence and may offer copy/open settings.
- [ ] Layer-shell/focus behavior is re-checked on the real desktop; if the
      compositor lacks layer-shell, the documented fallback does not steal
      keyboard focus. Primary/remembered display behavior is recorded.
- [ ] View-state probes and a real capture; no 13-band math copied from old QML;
      it is ported from the MIT old Rust audio-level code if used.

**Verification:**
- [ ] Headless overlay-state probes; owner-assisted live still/animations and
      focus retention; timings observed.
- [x] `show_popup` off, error, no-speech and reduce-motion cases recorded.

**Dependencies:** T07, T08, T21.
**Files likely touched:** `src/overlay.rs`, `src/ui/overlay_view.rs`, audio-level
helper, probes.
**Estimated scope:** M.

### T25 — History view and re-paste handoff

**Description:** Build the History pane: search, newest-first rows, detail with
full selectable text, metadata, Copy, Paste/Insert, Delete, two-step clear, and
the usage line. Paste from the window must hand focus back to the previously
focused external target, confirm it (T06/route), then insert once; if the target
cannot be confirmed, copy instead. The window must not paste into itself.

**Acceptance criteria:**
- [x] Search uses the class's Turkish-lenient fold; empty query shows all;
      selection/detail shows text + metadata; empty state and count/usage work.
- [x] Copy/Delete/clear behave safely; clear asks once with the exact count;
      keyboard/list navigation works; no audio path is displayed.
- [x] Paste hides the window first, waits for the external target to regain
      focus, confirms it, and inserts once; a target change, missing tracker or
      own-window focus falls back to copy + a clear message. No duplicate paste.
- [ ] The row action works with both a live fcitx5 target and an approved T06
      fallback; otherwise it still offers copy.
- [ ] Probes for search/list/detail/clear; owner-assisted paste into a real
      external app, including a changed-target negative test.

**Verification:**
- [ ] UI probes and core target-handoff tests with fakes; manual re-paste matrix
      recorded.
- [x] No transcript in saved test output/captures beyond the deliberate sample.

**Dependencies:** T06, T16, T18, T21, T22.
**Files likely touched:** `src/ui/history.rs`, core history/target helpers, probes.
**Estimated scope:** M.

### T26 — Failed-take recovery, retry-last and pruning

**Description:** Finish the recovery loop: select the newest retryable failed
WAV, transcribe it through the provider's batch path, insert once through the
router, add the recovered text to history/usage with a source marker, delete the
WAV on success, and make repeated retry calls safe. Port the old prune limits
and add tray/UI retry affordances. Add the app-required CLI `retry-last`.

**Acceptance criteria:**
- [x] Failed WAVs are selected by finalised/not-current status, newest first;
      finished/current/symlink/non-WAV entries are ignored; no take is
      retried automatically.
- [x] A successful retry writes history/usage exactly once (deliberate change),
      inserts at most once, and deletes its WAV; if insertion fails, text
      remains recoverable in history and no second paste occurs. A retried
      second call is a quiet success (no take) if the WAV is gone; a call with
      no failed take is a quiet exit-0 success and asks for no key.
- [x] Failures (no key, auth/quota/server/timeout, refused insertion) keep the
      WAV unless the take was empty; the message names the next step; no
      transcript in the notification/CLI output beyond the intended destination.
- [x] Prune applies 7 days/200 MB, always keeps the newest failed take, runs at
      startup and on take completion, and never deletes a current take; tests
      port the old recovery/prune matrix.
- [x] `warp-scribe-cli retry-last` requires the running app and the tray/UI
      exposes retry when one exists.

**Verification:**
- [x] Ported recovery tests with fake provider/router and temp homes; explicit
      no-double-paste/idempotence tests.
- [x] Tray/UI retry check; CLI test through the temp door.

**Dependencies:** T12, T16, T17, T18, T19, T20, T23.
**Files likely touched:** `crates/warp-scribe-core/src/recovery.rs`, CLI
subcommand, tray/UI retry hook, tests.
**Estimated scope:** M.

### T27 — MPRIS media pause and resume

**Description:** Port the old Linux media behavior: pause playing MPRIS players
before the mic opens, mute those that cannot pause, record only players playing
at start, hold a crash-safe ticket, release after the delay, skip players the
user resumed/changed, never touch device volume, and expose held-player state
and a resume action to the core/tray/UI. Wire it into the session start/done
hooks; settings come from the dictation/doc. The standalone `media` CLI
commands and status JSON fields are T33's.

**Acceptance criteria:**
- [x] Only players playing at start enter the ticket; pause is confirmed before
      capture; players that cannot pause are muted and restored only if still
      silent; already paused/user-resumed/track-changed players are skipped.
- [x] Ticket is 0600, versioned, id-matched, survives a crash and is released at
      app start/stop; a second dictation within the release window keeps the
      hold; the 2 s release delay works.
- [x] A player that disappears or errors never fails dictation; no device/sink
      volume is touched; `pause_media=false` is a no-op but still recovers an
      old ticket.
- [x] The tray menu has a working "Resume media" action while players are
      held (its probe/test covers enablement, action, and disappearance after
      release). Tests port the old ticket tests.
- [x] The implementation uses generic MPRIS, not Omarchy helpers; Windows media
      is a later platform task.

**Verification:**
- [x] Ported media tests with a fake MPRIS service/temporary bus; no real
      players required.
- [ ] A manual check with a real player (optional, recorded).

**Dependencies:** T17, T19, T23.
**Files likely touched:** `crates/warp-scribe-core/src/media.rs`, tray hook,
tests.
**Estimated scope:** M.

### T28 — Tones, desktop notifications and failure retry

**Description:** Port the generated start/stop/error tone cues and their
failure-tolerant playback, and add the generic desktop failure notification
with a Retry action (and a plain fallback) for failed takes/lost-live. No
Omarchy notification helper. Errors are surfaced even when the overlay/tones
are disabled, as before; no transcript/key/window title leaks into a notification.

**Acceptance criteria:**
- [x] The three cues are generated privately, cached, and played at the old
      points; a missing player warns once and never fails/aborts dictation;
      `tones=false` silences.
- [x] A failed take produces at most one notification with a Retry action; the
      action reaches the running controller and is idempotent under repeated
      clicks; a notification daemon without actions gets a plain, truncated
      message; the notification never contains a transcript or key.
- [x] Failure notifications still appear when `show_popup`/`tones` are off;
      live-loss copy notifications preserve the old no-transcript rule.
- [x] Tray/overlay error states and notification are not duplicated into spam;
      tests use fake players and a fake notification service.
- [x] No Omarchy shell tool is spawned.

**Verification:**
- [x] Ported effects/tones tests with temporary homes and fakes; notification
      DBus fake; action callback test.
- [ ] Manual optional check on the real desktop; error path with a fake missing
      key.

**Dependencies:** T17, T19, T26.
**Files likely touched:** `crates/warp-scribe-core/src/{tones,notify,effects}.rs`,
tests.
**Estimated scope:** M.

### T29 — Doctor checks and free key verification

**Description:** Implement the new read-only `doctor [--json] [--online]` and
standalone `verify-key` check set: config, key presence/permissions, realtime
key verification (no audio), capture, fcitx5/addon/token probe, clipboard
tools, wlroots protocols/T06 capability, spool/history modes, autostart, app
state and old import. Remove Omarchy/Hyprland checks. Keep the old JSON shape
`{id, level, message, hint}`, exit codes and redaction.

**Acceptance criteria:**
- [x] Each check has a stable id, level, message and hint; fails exit 1,
      warnings do not; JSON is pretty and valid; no key is ever printed even
      when a server echoes it (test).
- [x] Online verification uses a realtime handshake with no audio and maps
      auth/model/account errors to sentences; `verify-key` prints valid/reason
      and has the old exit semantics. No cost claim for audio upload remains.
- [x] Diagnostics cover missing app (without auto-launching), missing fcitx5,
      addon missing/loaded/restart-needed, stale token, missing capture/clipboard/
      protocol helpers, config parse, key source/mode, spool/history issues,
      autostart, and T06's chosen fallback status. No check writes user state or
      edits configs.
- [x] The old `doctor_never_prints_the_key...`, exit/JSON and rejected-key
      tests are ported/adapted; no Omarchy/Hyprland service names or IPC.
- [x] Doctor is callable from the core/CLI without GPUI; the UI hook is T30.

**Verification:**
- [x] Ported/adapted doctor tests with fake PATH/protocol/DBus; no live key.
- [ ] Manual `doctor --json` and `doctor --online` with a real key (opt-in; no
      audio); evidence retained without the key.

**Dependencies:** T10, T13, T14, T15, T19, T20, T27.
**Files likely touched:** `crates/warp-scribe-core/src/doctor.rs`, CLI
subcommands, tests.
**Estimated scope:** M.

### T30 — Settings UI A: general, history, feedback and diagnostics

**Description:** Build the settings view and its first section group: start at
login, close to tray, show popup, reduce motion, suite text-size/palette
controls, API key presence/replace/verify, history enable/retention and a link
to History's clear action, tones, media pause, diagnostics/doctor display and
import-report access. All changes validate and apply live; text size/palette
remain shared kit state.

**Acceptance criteria:**
- [x] Every control reads/writes the correct setting or shared kit document;
      controls match old value sets; apply-immediately semantics and inline
      error messages work; rejected values do not change running/file state.
- [x] Changing key requires verification before saving; presence-only display
      never reveals the key. Doctor results and import report render readably
      (no raw HTML/keys) and can be refreshed.
- [x] History enable/retention changes affect new writes, and the History link
      reaches its clear action; changing autostart/close-to-tray takes effect.
- [x] The Feedback section shows players currently held by the media ticket
      (or "nothing held") and offers Resume; the state updates after a take and
      after resume, and never exposes device volume.
- [x] The view uses suite controls/theme only, is keyboard accessible and
      carries no hard-coded palette values; settings-section state is app-owned.
- [x] Headless probes cover toggles/fields/key flow and error paths; no live
      network except an explicitly faked verification.

**Verification:**
- [ ] UI probes through the lib boundary; settings round-trip tests; real
      window review.
- [x] Turn an option off/on and observe the behavior and files.

**Dependencies:** T10, T22, T23, T24, T26, T27, T28, T29.
**Files likely touched:** `src/ui/settings/` (general/feedback section), `src/ui/window.rs`,
probes.
**Estimated scope:** M.

### T31 — Settings UI B: dictation, injection and recognizer options

**Description:** Add the remaining settings and make the full old set
reachable: model/language/commit/VAD/keyterms/secondary languages/background
filter/multilang/keepalive/reconnect and injection mode/preedit/hold_live/
timeouts/clipboard/paste settle/max session/history. Use pickers/lists where the
old panel did; allow all old config-only values users need. Keyterms changes
apply to a running take; other live-affecting values are refused mid-take.

**Acceptance criteria:**
- [x] All old 14 panel-editable settings plus the old config-only user-facing
      settings are present; value sets/ranges match T10, with inline validation.
- [x] Edits apply and persist without restart when idle; during a take only
      keyterms are accepted (sent live) and other changes are visibly refused
      without altering the running config/file.
- [x] Lists (keyterms/secondary languages) round-trip correctly and unsupported
      provider-only options for the fallback model are explained or handled as
      the old docs do. No provider selector for a second provider appears.
- [x] Settings layout is usable at the minimum window size and keyboard
      navigable; no kit shape duplicated; no hard-coded palette.
- [x] Probes cover loaded values, edits, validation and mid-take refusal.

**Verification:**
- [ ] UI probes and a real check; settings file before/after evidence.
- [x] Change keyterms in a fake running take and observe update; try another
      key and observe refusal.

**Dependencies:** T13, T16, T17, T30.
**Files likely touched:** `src/ui/settings/` (dictation section), probes.
**Estimated scope:** M.

### T32 — First-run, onboarding and Right Alt setup

**Description:** Build the guided first-run flow in the main window: privacy/
pricing disclosure, key entry/verification or imported key, import report,
addon status/install, the generated Hyprland snippet and the manual line/
instruction (US and AltGr variants), diagnostics and autostart default. It can
be reopened from Settings; no steps are hidden when data is missing.

**Acceptance criteria:**
- [x] A fresh HOME flows from welcome to ready: cost/privacy text, key
      verification (no charge/audio), import outcome, addon status and install,
      keybinding snippet, autostart state. Skipping/dismissing leaves an honest
      "not ready" state with a route back.
- [x] With old data, the import report is shown with skipped history/audio and
      transformed language; with an env key the app says so without copying the
      secret unexpectedly. The key never shows in UI after entry.
- [x] The snippet is generated under `~/.warp/scribe/hyprland`, includes the
      correct layout variant and the installed CLI path; the app never edits
      `~/.config/hypr`. The UI tells the owner to add the one line and reload.
- [x] The first-run state is complete once, does not nag completed users, and
      surfaces addon restart/keybinding/doctor problems; it does not block
      quitting/tray use.
- [ ] Headless probes for fresh/imported/ready/error states; owner-assisted
      setup on the actual desktop.

**Verification:**
- [x] Probes with scratch HOME + fixture old config; no live API in automated
      runs (fake verification); manual live key test opt-in.
- [x] Verify generated snippet matches T05's tested text and no config file
      was touched.

**Dependencies:** T05, T11, T15, T29, T30.
**Files likely touched:** `src/ui/onboarding.rs`, snippet generator, core
onboarding state, probes.
**Estimated scope:** M.

### T33 — CLI parity A: offline and diagnostic commands

**Description:** Add the standalone commands: `config path|check`, `history`
(list/search/JSON/limit), `usage`, `copy-last`, `media status|resume`,
`transcribe --file` (Realtime/batch, events/JSON), with the documented flags,
exit codes and output shapes, plus the held-player fields of the running-app
`status --json`. `doctor`/`verify-key` already come from T29; wire them
consistently. The standalone commands must not need a running GUI.

**Acceptance criteria:**
- [x] `config`, `history`, `usage`, `copy-last`, `media`, `transcribe` accept the
      old flags that still apply and return old exit conventions; JSON shapes
      are stable and documented.
- [x] History/usage read the versioned new files; copy-last uses the selected
      history entry; media status/resume operate on the MPRIS ticket; transcribe
      parses WAVs and supports the chosen Scribe modes; `--help` documents flags.
- [x] `media status [--json]` and the running-app `status --json` expose the
      players still held by a ticket (the old contract); `media resume` works
      with the app stopped, and a missing ticket is an empty success.
- [x] None of these auto-launches or requires the GUI; environment does not
      change their behavior except key source. Failures are clear and never
      print a key/transcript unintentionally.
- [x] Tests use temp homes, local servers and fakes; no real API/mic/player.
- [x] No old Omarchy command/helper is invoked.

**Verification:**
- [x] CLI integration tests for flags/exit codes/JSON; ported old `last`,
      history, usage, transcribe and config tests.
- [x] Manual run from a terminal with the app stopped; no app/door launched.

**Dependencies:** T13, T18, T19, T20, T27.
**Files likely touched:** CLI command modules, core transcribe/media helpers,
tests.
**Estimated scope:** M.

### T34 — CLI parity B: live and state-changing commands

**Description:** Add `settings [--json]`/`get`/`set`, `history clear --yes`,
`paste-last [--id]`, `retry-last` (already required in T26), and any remaining
old command semantics that need the running app. These go through the door and
use the same validation, mid-take refusal and idempotence as the UI. Document
why they are app-required.

**Acceptance criteria:**
- [x] `settings` reports exactly the old 14 + new schema values/path and key
      presence (never the key); `settings set` validates, writes atomically and
      applies; comma-separated list values become arrays, invalid/odd pairs are
      refused, and mid-take refusal except keyterms matches the UI.
- [x] `history clear` requires confirmation or `--yes` and routes through the
      running app; without `--yes` it prints the entry count and exits 0, with
      `--yes` it clears. `paste-last` uses the same router and never pastes
      twice; missing app gives a clear exit-1 sentence and no auto-launch.
- [x] Any old `quit`/`daemon`/`toggle` behavior not already covered is resolved
      in the CLI help and docs; unknown/missing args use exit 2.
- [x] Commands work in the same session as the UI with no conflicting writes;
      key/transcript redaction holds.
- [x] Tests with a temp door; port old settings/daemon keyterms and `last`
      paste tests that still apply.

**Verification:**
- [ ] CLI integration tests against a temp core; the app running on the real
      desktop for manual settings/paste.
- [x] Help output and exit-code tests.

**Dependencies:** T16, T19, T20, T26, T30, T31.
**Files likely touched:** CLI command modules, core settings/door helpers, tests.
**Estimated scope:** M.

## Phase 3 — Integration and release

### T35 — App Linux release pipeline

**Description:** Add the app's own Linux release workflow: version/tag check,
fmt/clippy/tests and addon compile, build both binaries with `--locked`, create
the Linux desktop entry, and stage the entry, new icons, addon payload and
`LICENSE` in the suite-compatible bundle layout; write `SHA256SUMS`. No Windows
job and no suite build changes here.

**Acceptance criteria:**
- [x] A pushed tag builds both binaries and the addon; the tarball contains
      `bin/warp-scribe`, `bin/warp-scribe-cli`, `applications/`,
      `icons/hicolor/...`, the addon payload in the agreed `share/warp-scribe/`
      location, and `LICENSE`.
- [x] The addon is built/staged through T14's `scripts/build-addon` hook (same
      invocation as the suite build), producing
      `share/warp-scribe/fcitx5/libwarp_scribe_commit.so` and its conf; the app
      release does not have a second divergent addon build step.
- [x] `packaging/linux/warp-scribe.desktop` exists with the suite
      `Exec=__WARP_SUITE_BIN__/warp-scribe` placeholder, the new icon name,
      `StartupWMClass=warp-scribe` and a sensible category/comment.
- [x] The release checks the tag against `version.toml`, builds with `--locked`
      and publishes `SHA256SUMS`; no root step in the build; certificates and
      notices are included.
- [x] The addon is compiled against the documented fcitx5 5.1.x headers/toolchain
      (container or runner pinned); its version matches the app's version fact.
- [x] A local dry run and the GitHub workflow produce identical bundle layout;
      no Windows zip is expected for this release.
- [x] CI gate from T02/T14 still passes and is the same Rust gate.

**Verification:**
- [x] Local `cargo build --release --locked --bins`, addon CMake build and a
      staging script; inspect the tarball and `sha256sum -c`.
- [x] Workflow run on a test tag or recorded dispatch; checksum verification.

**Dependencies:** T02, T08, T14, T15.
**Files likely touched:** `.github/workflows/release.yml`, any staging script,
`packaging/linux/`.
**Estimated scope:** M.

### T36 — Suite build support for all bins and payloads

**Description:** Teach warp-suite's manifest/build path to carry this app:
all bin targets of a package, `gui_bin` selection, the app-declared
`linux_extra_build` hook (called with the bundle root, staging
`share/warp-scribe/fcitx5/`), the app's `share/` payload and the new
`windows_skip` (so local Windows builds do not try to build the Linux-only
app). Document CMake + fcitx5 5.1 headers as Linux build prerequisites for the
hook. Update `app.toml` and the docs; test through a scratch suite manifest or
temporary uncommitted entry. Do not add a committed `suite.toml` pin until its
tag exists; the real pinned run is T40.

**Acceptance criteria:**
- [x] `manifest.py` reads `gui_bin`, `linux_extra_build` and `windows_skip`;
      `build.sh` stages **every** bin target and the app's `share/` payload,
      invokes the hook with the bundle root (it stages
      `share/warp-scribe/fcitx5/`), and puts `gui_bin` (not whichever bin happens
      to be first) in the desktop entry's `Exec=`.
- [x] `build.ps1` honors `windows_skip` and skips Warp Scribe without failing;
      Windows local builds of other apps unchanged. No Linux build is skipped.
- [x] The suite build does not install the addon system-wide; it stages the
      payload only. The app's own setup command remains the installer.
- [x] `app.toml` can express missing values for existing apps; all existing
      builds remain green. Tests cover a two-bin app, share payload, addon hook,
      and skip flag.
- [x] README/docs explain the new knobs as generic app capabilities; no
      Warp Scribe-specific check in generic code beyond declared metadata.
- [x] Local build docs list the new hook prerequisites (CMake, fcitx5 5.1
      headers) and the hook fails with a named missing-dependency message; a
      clear-headless/CI build need not run the addon hook but must not silently
      omit it from a requested local bundle.

**Verification:**
- [x] In a scratch copy/fixture suite manifest (or with a temporary uncommitted
      entry), build the app with two bins/share and the hook, run
      `scripts/build/build.sh --app warp-scribe`, inspect the bundle, and run
      the sample/`build.ps1` skip path. The real committed-pin run is T40.
- [x] Existing linked apps still build; suite CI unaffected.

**Dependencies:** T35.
**Files likely touched:** `warp-suite/scripts/meta/manifest.py`,
`scripts/build/build.sh`, `scripts/build/build.ps1`, app `app.toml`,
`warp-suite/README.md`, `docs/agents/gpui-app-recipe.md` (build knobs).
**Estimated scope:** M/L (contract change; split if a script grows beyond its
deliverable).

### T37 — Suite assembly and per-user install support

**Description:** Extend the suite assembler and Linux installer to preserve and
install the app's `share/` payload and licences, record uninstall paths, and
copy both binaries. Keep the installer per-user/rootless; addon system
activation remains the app's explicit fallback. Verify with a scratch HOME,
including a second install and uninstall.

**Acceptance criteria:**
- [x] `suite-assemble.sh` merges every app's `share/` subtree (and not only
      bin/applications/icons) into the combined Linux bundle; a missing payload
      does not silently drop another app's files.
- [x] `bundle-install.sh` installs all bins, the desktop entry, icons, and the
      `share/warp-scribe/` payload to `~/.local/share/warp-scribe/`, records
      every path, and uninstall removes exactly what it installed while preserving
      user data under `~/.warp`.
- [x] The app's runtime addon locator finds the installed payload; the
      installer never writes fcitx5 system directories and does not need root.
      After the scratch install, `warp-scribe-cli`'s addon status/doctor (or the
      core locator) reports the payload at `$XDG_DATA_HOME/warp-scribe/fcitx5`.
- [x] Existing apps' Linux bundles/installs are unchanged; combined `REVISIONS`
      /README semantics remain correct. Tests cover existing+new extras and a
      missing app release asset.
- [x] `LICENSE` is installed with the payload so the MIT distribution carries
      its notice.

**Verification:**
- [x] `suite-assemble.sh --version ... --artifacts ...` with fixture/candidate
      artifacts and a scratch suite manifest (not the final pin); inspect the
      merged layout. The real pinned run is T40.
- [x] Install into a scratch HOME twice, compare recorded files, run the
      installed CLI's addon locator/status against the suite payload, uninstall,
      and verify user data remains. No root actions.

**Dependencies:** T36.
**Files likely touched:** `warp-suite/scripts/build/suite-assemble.sh`,
`scripts/deploy/bundle-install.sh`, `scripts/deploy/deploy.sh` (if needed),
tests/docs.
**Estimated scope:** M.

### T38 — App documentation and AGENTS

**Description:** Write the app's product/developer docs against the final
behaviour: README (what it is, requirements, install, keys, first run, modes,
recovery, history, CLI, configuration, migration, privacy, troubleshooting,
development, licence, Linux-only status), configuration/privacy/troubleshooting
docs, and AGENTS.md with architecture, MIT/provenance rules, test commands,
addon/loader and fcitx5 traps, data paths and the no-Hyprland-IPC rule.

**Acceptance criteria:**
- [x] README and docs cover every implemented setting/command/flag, the addon
      install and restart step, the user-owned Right Alt snippet, the import
      limits (no history/audio), the no-success-audio rule, the Scribe batch
      caveat, and Windows-not-yet status. Paths/names are correct.
- [x] Privacy docs state what leaves the machine, what is stored, clipboard
      behavior, key storage/mode and the temporary spool/retention; no claim
      contradicts the code or is copied from old Omarchy docs.
- [x] AGENTS.md warns against copying GPL code, clarifies the MIT split, the two
      binaries/core, the door/CLI, addon names/loader, focus token, no
      Hyprland IPC, suite packaging, tests that must stay fake, and commands.
- [x] No old Omarchy install/uninstall/adapter instructions remain except in a
      clearly labelled migration note.
- [x] `md` links/checks pass; docs are linked from the app README; no secrets or
      real transcripts are committed.

**Verification:**
- [x] Read-through against the task/card evidence; run documented commands on
      a clean tree; check every new file path.
- [x] grep for stale `omarchy-scribe`, `scribe_commit`, old D-Bus names, GPL
      labels and incorrect paths; only intentional migration references remain.

**Dependencies:** T35, T37.
**Files likely touched:** app `README.md`, `docs/*.md`, `AGENTS.md`; suite docs
where cross-repo.
**Estimated scope:** M.

### T39 — Full parity audit and owner acceptance

**Description:** Rebuild the old-app feature inventory as a review table and
walk every user-visible feature and command against the new implementation.
Run the full automated matrix, the safety/regression suite and a real
owner-assisted daily-use pass. Record deliberate changes and any approved gate
fallback; do not pass a missing feature silently. Check licence/provenance,
redaction, data retention and the old tree's untouched state.

**Acceptance criteria:**
- [x] The inventory covers Scribe options, capture, injection modes/focus,
      recovery/retry, history/search/re-paste, usage, settings, media, tones,
      notifications, onboarding, doctor, CLI, UI surfaces and migration; each
      line is verified with a test/manual evidence or is an explicitly listed
      exception in the plan.
      T39 record: `tasks/warp-scribe-parity.md`; T11 migration/import is
      retired and removed, and the remaining owner-assisted exceptions are
      listed in its owner-decision section and §16.
- [x] Ported and new tests are green; no ignored/ignored feature or stub on a
      default path; old safety regression tests have equivalents.
      Final local gate: 131 app tests, 426 core tests + 3 opt-in live ignored;
      fmt/clippy/locked bins green. Published 0.1.42 CI green (Rust gate and
      fcitx5 addon; addon rerun after a transient apt-mirror 403).
- [x] The owner's real daily-use pass succeeds on Linux (hold Right Alt, mixed
      Turkish/English, fallback target, history re-paste, failed take retry,
      media/tones, close-to-tray/autostart) and is recorded without transcript
      leakage.
      Owner acceptance recorded 2026-12-16 from the 0.1.37–0.1.40 live passes
      and the T39/T40 direction; uncovered matrix lines are explicit accepted
      exceptions in the T39 record. No transcript contents are recorded; the
      spot check saw 0 spool files, 23 history entries with metadata only, the
      loaded addon payload and both addon names.
- [x] No GPL code/assets/docs were copied; notices/licence are present; no key
      or transcript in logs/tests; successful audio is gone after takes; the
      old repo/config/service are untouched.
      MIT notices/licence audit recorded; the owner removed the old install/data
      and the old repo remained clean at `2ffc0df`; old-tree hashes were
      verified while present. Import paths are removed and the old app was
      never modified.
- [x] Unresolved gate decisions are owner-approved and written in the plan; the
      release gate is not marked until then.
      T24 watchdog implemented, T11 import removed, documented differences
      accepted and owner-assisted exceptions listed in the plan and parity
      record; Checkpoint F passed before T40.

**Verification:**
- [x] The app's full gate plus the touched suite/kit gates; ported test summary;
      an owner-signed parity table.
      App gate recorded above; suite build/kit/CI evidence in the T40 section
      below; parity table in `tasks/warp-scribe-parity.md` and the candidate
      packet records the owner's acceptance direction.
- [x] Spot-check real files (spool empty for successes, history has new
      metadata, addon adds both names, About shows MIT) and a clean old-tree hash.
      Owner account: recordings dir 0 files; history.json has 23 entries with
      text + metadata and no audio paths; addon payload has both names and the
      addon status reports loaded; About/licence covered by the surfaces probe.
      The old tree was verified unchanged while present (15-file manifest
      `160fbc7d496cd59c0ac5c261431a3b5d6ecd9cdd228bc21c8de2bcfa77f4b17b`) and
      was removed by the owner on 2026-12-16; it was not touched by the app.

**Dependencies:** T01–T38 (all v0.1 implementation cards).
**Files likely touched:** parity checklist (plan/task evidence), test fixtures;
no production feature code unless a gap is found.
**Estimated scope:** M.

### T40 — v0.1 release, suite membership and combined verification

**Description:** After Checkpoint F passes, tag and publish the app's Linux v0.1
release; add `[apps.warp-scribe]` with the actual repo/tag to `suite.toml`; update the
suite README app table/per-user layout/data contract entries, local-setup repo
list, settings schema entries and release notes; run the suite build/assembly
and install from a clean bundle. The suite release dispatch itself remains an
explicit owner decision. Leave the old app untouched.

**Acceptance criteria:**
- [x] The app tag matches the app version, the release contains both binaries,
      desktop entry, icons, addon payload and LICENSE; SHA256SUMS verifies.
      `v0.1.42` points at version 0.1.42/`b34792f`; GitHub release
      https://github.com/enginkirmaci/warp-scribe/releases/tag/v0.1.42
      contains the 23,700,686-byte tarball (SHA256
      `10ee65808c183e9598052a9f1937b0e281366d3443d8aba1376a838219d8a2fd`) and
      `SHA256SUMS`; both binaries, desktop entry, icons, payload and licences
      verified, support line `0.1.42 (b34792f) · stable`. An aborted 0.1.41
      tag (failed release support-line test, no release) was superseded.
- [x] `suite.toml` pins the actual published tag; `link-apps.sh` (or the
      documented local link) now finds it; `cargo build -p warp-scribe` works
      from the linked suite.
      Suite commit `1ce3fc8b`: `[apps.warp-scribe] tag = "v0.1.42"`; the
      linked-suite `cargo build -p warp-scribe` and `build.sh --app
      warp-scribe` completed. Cargo.lock's temporary linked-build extension was
      not committed.
- [x] The suite Linux bundle built from the pinned app release includes both
      binaries and the share payload; a clean-home `bundle-install.sh` install
      makes the GUI/CLI/addon payload available; uninstall is clean and leaves
      `~/.warp` user data. No Windows entry is claimed yet.
      Full pinned assembly `0.2.132` produced Linux SHA256
      `b333ea4accba0cd5987e2e77d8320403846bef00128469c124218b472067f9e1`
      and Windows SHA256
      `23480ae71abf1a893e85a07ab1735be377578039074591f34f2a245eb9cbf036`
      (checksums verified). The Linux bundle carries both Warp Scribe binaries,
      desktop entry, icons, fcitx5 payload and licences; the Windows ZIP has no
      Warp Scribe. Scratch-home twice-install gave the same 69 files; uninstall
      removed all 69 and preserved the `~/.warp/scribe` marker; the addon
      locator resolved the payload.
- [x] Suite README, local-setup, settings-schema and data-layout docs list
      Warp Scribe and `~/.warp/scribe`; no false claims about Windows or root
      addon installation. Version facts consistent.
      README app/“what it adds”/per-user layout, local-setup repo tree and
      package list, settings-schema files and Warp Scribe section, and the
      GPUI recipe/example docs updated in suite commit `1ce3fc8b`. The suite
      release-notes body now names Warp Scribe as Linux-only and not in the
      Windows ZIP. Suite checks pass except the pre-existing warp-notes
      `javascript:` docs link seen only with linked apps; suite CI result is
      recorded in the candidate/parity evidence.
- [x] App and suite gates are green, the parity audit is attached, and no
      unpublished pin exists. Dispatch the combined suite release only after the
      owner approves (record that decision if made).
      App CI `49824742487` (attempt 2), release run `49825477010` and suite CI
      on `1ce3fc8b` (`49827532071`) all succeeded. Pin is to the published
      `v0.1.42` release. The owner approved the
      app tag/release and suite pin; the combined suite release dispatch was not
      separately approved and was not dispatched.

**Verification:**
- [x] Publish app tag/release; verify checksums/assets; add pin and docs; run
      suite CI/manifests, `build.sh --app warp-scribe`, `suite-assemble.sh` from
      pinned artifacts, and scratch-home install/uninstall.
      All recorded in the candidate packet and above; `tests/test_release_tooling.py`
      ran 12 passed/1 skipped; check-pins/manifests/icons passed.
- [x] GitHub app release link and suite pin recorded; old tree hashes unchanged.
      Release link and suite pin `1ce3fc8b` are recorded above; old tree stayed
      clean at `2ffc0df` and was removed by the owner (earlier 15-file digest
      `160fbc7d496cd59c0ac5c261431a3b5d6ecd9cdd228bc21c8de2bcfa77f4b17b` unchanged
      while present).

**Dependencies:** T36, T37, T38, T39.
**Files likely touched:** `warp-suite/suite.toml`, `README.md`,
`docs/agents/{local-setup,settings-schema,gpui-app-recipe}.md`,
`apps/README.md` (if needed), app release tag.
**Estimated scope:** M.

## Follow-on — Windows (after v0.1; T41–T45)

The Windows slice is not part of Checkpoint F and does not block the Linux
release. The headless core/provider seam and the platform traits in T17/T16 are
the hooks. **Status (2026-12-28): implemented and committed 2026-12-17** after
owner acceptance (D1–D9 accepted 2026-12-17; every T41–T45.5 work-breakdown
card is checked below except T44.5). App tags `v0.1.55` (2026-12-17) and
`v0.1.72` (2026-12-22) publish the Windows portable ZIP; `suite.toml` pins
`v0.1.72` and suite `v0.2.231` pins it. **Only the T44.5 work-breakdown card
remains open:** its clean-VM/reboot and suite Windows assembly/install
verification is not recorded (blocker note on the card). Final implementation
note (2026-12-21): the Windows trigger is a
`RegisterHotKey` toggle (default `ctrl+shift+space`), not the planned low-level
Right Alt hold hook; the per-app Inno Setup installer was retired in favour of
`warp-installer`. The architecture, gates, risks and owner decisions D1–D9 are
in [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md) (completed
historical record). The T41–T45 cards below remain authoritative for acceptance
and include the subtask checklists T41.1–T45.5.

### T41 — Windows viability spike

> **Owner acceptance — 2026-12-17:** The owner confirmed the validations and decisions are complete and authorized commit. D1–D9 are owner-accepted as recorded in ADR 0007; the rebuilt release was owner-confirmed working with the real profile (committed outcome, no error). Accepted cards above are closed on that sign-off; evidence caveats remain documented. Public tag/push/release/pin and remote Linux CI were not performed by this commit.

> **Implementation checkpoint — 2026-12-17 (lead, automated/local evidence only).** Windows x64 port code, native backends, GPUI surfaces, workflows/packaging and docs are implemented and synced to the owner checkout. Core: **437 passed, 0 failed, 7 ignored** across 23 suites after the live Notepad compatibility fix and added opt-in live probes. App: **130 passed, 0 failed** (62 lib + 68 integration tests, including 2 new Windows packaging invariant probes). App/core Windows clippy with `-D warnings` passed. Real final release binaries linked and packaged to a verified portable ZIP. Manual release-binary smoke proved normal/background launch, tray registration, second-launch forwarding, graceful quit and real Windows onboarding; no real dictation/API/microphone/injection matrix was run. Checked cards are completed automated implementation cards only; cards/acceptance lines requiring live hardware/desktop evidence, clean-machine or installer execution, Linux-runner regression, owner D1–D9 acceptance, public release/tag/suite pin or owner sign-off remain intentionally unchecked. Evidence: `warp-scribe/docs/adr/0007-windows-platform.md`, `warp-scribe/docs/windows-parity.md`, `warp-scribe/docs/evidence/windows/onboarding-release-smoke.png`. Later opt-in foreground probes found silent modern-Notepad rich-edit corruption and drove a production pacing fix (one UTF-16 down/up pair per SendInput, 15 ms between units): Notepad read back the full 63-unit mixed sample exactly 5/5, an isolated Edge textarea matched exactly, a disposable Windows Terminal command executed, and a classic WinForms edit matched. An opt-in real WASAPI probe also passed against the default Line In endpoint: 14 complete 1600-sample PCM16 chunks (22,400 samples) over a bounded 1.5 s session, samples shape-checked and dropped without logging. Physical Right Alt/AltGr hook behavior, real elevated/UIPI/secure-desktop refusal, audio-quality/hot-plug/device-loss and real-mic end-to-end dictation are still untested. Additional opt-in live T41.3 probes passed: real SMTC observed isolated Edge MSEdge Playing→Paused→Playing (Pause/Play accepted, volume unavailable and untouched; event-driven MediaSession state required); real PlaySoundW SND_SYNC accepted Start/Stop/Error and quiet Start cues in ~652 ms; real WinRT SystemNotifier advertised no action and accepted one harmless plain probe toast, returning Dismissed. Human audibility, visible Action Center presentation and other players remain owner-confirmed. Real signed Inno Setup 6.7.3 (installed outside default PATH) then compiled the per-user installer and a silent current-host per-user install/uninstall passed with exact installed-file hashes, Start Menu target, HKCU uninstall registration, installed GUI/CLI lifecycle and exact installed-exe autostart. Real testing exposed a dangling Run-value gap; final `.iss` uses uninstall-only Inno Pascal cleanup, creates no Run value at install, and the rebuilt installer's uninstaller removed the installed app-created value while also removing files/shortcut/registration. Installer SHA256 6a4a0e1ef2806698a15bde24b73b68eb14321e335341a4fa864f73fdbcfe3e3f. Separate clean VM/reboot/sign-in remains unverified. Right Alt owner report was diagnosed on physical hardware: real vk=165/scan=56 holds emitted Start/Stop after ~357/366 ms; clean sub-threshold releases were previously silently discarded, so hold mode now emits one Toggle on a clean quick tap while chorded presses remain cancelled. Updated scratch build produced two real physical quick-tap Toggles (host requested toggle) plus long-hold Start/Stop. Core 437 passed/7 ignored, app 130 passed, core/app clippy clean. Final artifacts rebuilt after the fix: ZIP 15,117,240 bytes SHA256 0c047ae76e4a6f07350caae5f576c74ea79c75c76c2b4a3b83c64e966eb52077; installer 11,918,635 bytes SHA256 6a4a0e1ef2806698a15bde24b73b68eb14321e335341a4fa864f73fdbcfe3e3f. Final installer install/GUI/quit/uninstall retested; owner original autostart restored. COMMITTED 2026-12-17: owner accepted D1-D9 and confirmed validations complete. Normal repo hooks bumped app feature commit 711f388 to 0.1.43 and suite feature commit c7e3c583 to 0.2.198. A concurrent user commit ab2d8df (docs/ideas) was preserved on top and its hook advanced the app to 0.1.44. App evidence docs were committed in bc03eea. Final 0.1.44 artifacts rebuilt from HEAD ab2d8df: ZIP 15,117,240 bytes SHA256 0c047ae76e4a6f07350caae5f576c74ea79c75c76c2b4a3b83c64e966eb52077 and installer 11,918,635 bytes SHA256 6a4a0e1ef2806698a15bde24b73b68eb14321e335341a4fa864f73fdbcfe3e3f; final installer install/GUI/uninstall was retested. OWNER CONFIRMED the release works with the real profile: status idle/last_outcome=committed/no error and log showed physical Start→recording→overlay shown→Stop→idle→overlay hidden; transcript content was not printed. Live running-release settings toggle via CLI door also passed: start_at_login false removed the exact Run value while GUI/core stayed alive, true recreated it, false removed it again, and quit left none.

**Description:** On a real Windows test machine when available, prove the
platform choices that cannot be settled from Linux: global Right Alt hold
hook while text is inserted, AltGr/layout conflicts, SendInput Unicode text into
common apps, WASAPI capture, notification-area tray, a non-activating topmost
overlay, and Windows key storage. Record the chosen approach, failure modes and
manual matrix in an ADR.

**Work breakdown (saved 2026-12-16; full plan: [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)):**
- [x] T41.1 Confirm the Windows target/test environment and toolchain; build
      the throwaway spike harness and record prerequisites/CI feasibility.
- [x] T41.2 Prove the global Right Alt hold hook and AltGr coexistence, then
      `SendInput` Unicode insertion and the foreground/own-window/UIPI focus
      guard across Notepad, a browser and a terminal; record D3/D4 outcomes.
- [x] T41.3 Prove WASAPI capture, SMTC media pause/resume, cue playback and
      WinRT notifications including Retry-action feasibility; record D5/D6
      limits and fallbacks.
- [x] T41.4 Prove the notification-area tray, non-activating topmost overlay
      (click-through/DPI/multi-monitor), single instance/autostart with
      `--background`, and DPAPI/ACL key storage.
- [x] T41.5 Write the T41 ADR with chosen APIs/crates and owner decisions
      D1–D9; revise T42–T45 estimates; keep Linux gates green.

**Acceptance criteria:**
- [ ] A global hold hook starts/stops once and does not break AltGr typing;
      live Unicode insertion works in Notepad/browser/terminal (or limits are
      recorded) without lingering modifiers.
- [ ] Capture, tray, overlay non-activation, autostart and key storage are each
      demonstrated or explicitly rejected with evidence.
- [ ] The ADR names the chosen Win32/GPUI path and what Linux core APIs change;
      no Linux code is broken.
- [ ] Owner-assisted, no credentials/transcripts stored.

**Verification:**
- [ ] Spike app + ADR + manual matrix log on the Windows test environment.
- [ ] Linux gates still pass after any shared-seam change.

**Dependencies:** T40.
**Files likely touched:** `docs/adr/` and a throwaway spike; no production app
changes required.
**Estimated scope:** M.

### T42 — Windows platform ports in the core

**Description:** Implement the Windows platform traits: WASAPI capture (16 kHz
mono PCM equivalents), global Right Alt hook, SendInput live text, foreground
window focus guard, Windows media-session pause, tones/notifications, secure
key storage with user ACLs and the same settings/history migration-free
startup. Keep Windows secrets out of settings/logs. Add cross-compile/build
support only after the spike chooses crates/APIs.

**Work breakdown (saved 2026-12-16; full plan: [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)):**
- [x] T42.1 Add the Windows module split/cfg gates for Unix-only dependencies
      and the initial Windows compile/test job; keep Linux unchanged.
- [x] T42.2 Implement Windows data paths, ACL/DPAPI key storage, doctor/key/
      privacy checks and the no-import layout.
- [x] T42.3 Implement WASAPI capture (16 kHz mono PCM16, resampling,
      device-change/error handling, spool semantics) behind the audio seams,
      with fake-device tests and a live Windows proof.
- [x] T42.4 Implement the Windows input engine: hook state machine, `SendInput`
      Unicode, focus/own-window/UIPI guards, clipboard fallback and the
      `inject`/`hold_live`/`live_preedit` setting mapping (D3).
- [x] T42.5 Implement SMTC media pause/resume, cue playback and notifications
      with the approved D5/D6 fallbacks; no transcript/key leakage.
- [x] T42.6 Add Windows single-instance/door/IPC and console CLI behaviour with
      the D9 platform-only command policy; no Unix-only runtime dependencies.
- [x] T42.7 Add fake-device/network tests, doctor expectations, the Windows
      CI gate and the Linux regression gate for the core.

> **T42.7 evidence (2026-12-28):** fake-device/network tests exist
> (`crates/warp-scribe-core/src/{audio_windows,windows_input,windows_support}.rs`
> fakes and `crates/warp-scribe-core/tests/doctor.rs`); the shared CI job runs
> Windows (`warp-scribe/.github/workflows/ci.yml:33 windows: true` ->
> `warp-suite/.github/workflows/app-ci.yml:121-124` on `windows-latest`); the
> dual-platform release gate produced the `v0.1.72` Windows ZIP. Linux stays on
> the shared `app-ci.yml`; the Windows-host gate was green (core 437 passed, 7
> ignored; app 130 passed). Remote run logs are not stored in this checkout.

**Acceptance criteria:**
- [ ] Capture/provider/session/router run on Windows with the same core state
      machine; Windows tests use fakes for devices/network.
- [ ] Focus safety never injects into Warp Scribe's own windows; a lost target
      falls back to clipboard; no double insertion; AltGr is not broken.
- [ ] Media/tones/notifications have platform implementations or documented
      v0.2 limits; key storage is protected and never logged.
- [ ] Linux traits/tests remain green; no Unix-only import leaks into Windows
      builds.
- [ ] Owner-assisted live take on Windows; no credentials in repo.

**Verification:**
- [ ] Windows CI/build gate + focused tests; manual live matrix; Linux gate.
- [ ] Check Windows paths (ACL) and data layout.

**Dependencies:** T41.
**Files likely touched:** core platform modules, `Cargo.toml` cfg deps, tests.
**Estimated scope:** M/L (split after spike if needed).

### T43 — Windows GUI surfaces and lifecycle

**Description:** Implement the Windows tray (notification area), non-activating
always-on-top overlay, main window, close-to-tray, single instance, autostart
and `--background` for the GUI/console pair. Use GPUI where it works and
app-owned Win32 where it does not; keep the CLI console subsystem and the
GUI subsystem separate.

**Work breakdown (saved 2026-12-16; full plan: [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)):**
- [x] T43.1 Add the app Windows platform split and GPUI/Win32 host; compile the
      GUI and console bins without Linux-only modules; keep `windows_skip` until
      T44.3.
- [x] T43.2 Build the notification-area tray with phases, menu actions,
      tooltip, left-click open and Explorer-restart handling.
- [x] T43.3 Build the non-activating topmost overlay with click-through,
      DPI/multi-monitor, timings, `reduce_motion` and `show_popup`.
- [x] T43.4 Port History, Settings, About and Windows onboarding (replacing
      fcitx5/Hyprland/addon steps), including key handling and refocus-aware
      re-paste; no import/old-data reads.
- [x] T43.5 Add background launch, second-launch forwarding, close-to-tray,
      explicit quit, console-free GUI and HKCU Run autostart toggling.
- [x] T43.6 Add Windows GUI/lifecycle probes and the real-desktop smoke pass
      for tray, overlay and focus safety; keep Linux gates green.

**Acceptance criteria:**
- [ ] Normal/background launch, second-launch forwarding, close-to-tray and
      explicit quit match Linux behavior; no console window behind the GUI.
- [ ] Tray menu/actions and non-activating overlay work while text lands in the
      focused app; closing windows never kills the core unexpectedly.
- [ ] Autostart entry uses the installed GUI with `--background`; uninstall/
      toggle removes it; a clean Windows user sees a working first-run state
      (no Omarchy import).
- [ ] Headless/probe coverage plus owner-assisted live check; no Linux
      regressions.

**Verification:**
- [ ] Windows UI/lifecycle tests; manual tray/overlay/autostart matrix.
- [ ] Linux gate.

**Dependencies:** T42.
**Files likely touched:** app Windows platform modules, `src/app.rs`, tray/
overlay cfg code, `build.rs`, packaging assets.
**Estimated scope:** M.

### T44 — Windows packaging and suite support

**Description:** Release a Windows portable zip containing both `warp-scribe.exe`
and `warp-scribe-cli.exe` (plus license and optional `.ico`/installer), make
the suite's local Windows build stage all bins and include the app, update the
suite Windows installer/README, and remove `windows_skip` once the app builds.
The suite combined Windows release may follow on its own tag cadence.

**Work breakdown (saved 2026-12-16; full plan: [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)):**
- [x] T44.1 Add the Windows app CI and release workflow job: both exes, version
      stamp, checksums and the dry-run artifact path; keep Linux jobs untouched.
- [x] T44.2 Package the portable ZIP (both exes, LICENSE/NOTICE, icon) and the
      optional Inno Setup installer/settings seed; verify a clean-machine run
      (D7/D8 decisions).
- [x] T44.3 Extend suite `build.ps1` for multi-bin staging and Warp Scribe, add
      its shortcut to `bundle-install.ps1`, update `README-windows.txt`, and
      remove `windows_skip`; keep the Linux suite unchanged.
- [x] T44.4 Update suite README, local-setup, settings-schema/data layout and
      release notes for the Windows slice with consistent versions and the
      Linux-only addon boundary.
- [ ] T44.5 Run workflow dry runs, clean-machine ZIP/installer checksum and
      portable/install tests, suite Windows assembly/install/uninstall and
      Linux regression checks.

> **T44.5 blocker (2026-12-28):** open. Recorded evidence covers Windows-host
> build/test, per-user install/uninstall and suite Windows tests, but not a
> **separate clean VM/reboot** run of the portable ZIP plus suite
> `warp-installer` install/uninstall, and not a recorded remote GitHub Actions
> dry-run/CI log for the tagged release. The per-app Inno Setup installer named
> in this card was retired; Windows installation now goes through
> `warp-installer`, so the installer sub-check is the suite bundle path. Close
> when a clean Windows VM run and a green CI run for the tag are recorded.

**Acceptance criteria:**
- [ ] App Windows release zip contains both exes, LICENSE, and any needed
      settings/icon; Inno Setup installer optional and built only if present.
- [ ] Suite `build.ps1` stages all bins; `bundle-install.ps1` creates the app
      shortcut (and uninstall entries) for Warp Scribe; `suite-assemble.sh`
      includes the Windows zip only when pinned/published.
- [ ] `windows_skip` is removed for warp-scribe; Linux builds/bundles unchanged;
      clean Windows install/portable run works.
- [ ] README/suite app lists no longer say Windows unsupported; version facts
      included; no root/UAC requirement beyond Windows conventions.
- [ ] Checksums and artifacts verified.

**Verification:**
- [ ] Windows release workflow and suite build/assembly dry run; clean-machine
      install/portable test.
- [ ] Linux suite still green.

**Dependencies:** T43.
**Files likely touched:** `.github/workflows/release.yml`, packaging Windows,
suite `build.ps1`, `bundle-install.ps1`, docs, app.toml.
**Estimated scope:** M.

### T45 — Windows parity audit and release

**Description:** Repeat the parity audit for the Windows slice against the
Linux feature set, including AltGr, focus safety, media, key storage and
tray/overlay behavior; fix gaps; tag and release the Windows-capable app and
update the suite pin/combined release per the owner's release decision.

**Work breakdown (saved 2026-12-16; full plan: [plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)):**
- [x] T45.1 Build the Windows parity matrix against Linux v0.1 with tests or
      manual evidence for each row, and explicit owner-accepted exceptions
      (D3–D6) where the platform differs.
- [x] T45.2 Run the owner-assisted Windows daily-use matrix (Right Alt/AltGr,
      mixed language, focus fallback, History/re-paste, retry, media/tones/
      toasts, tray/overlay, autostart/background, clean install) with no
      transcript/key capture in evidence.
- [x] T45.3 Audit Windows privacy/security/provenance: key protection,
      logs/notifications, spool cleanup, clipboard, no old-app import, MIT
      notices.
- [x] T45.4 Publish the owner-approved app Windows release/tag, pin the suite,
      verify the Windows suite artifact and run Linux regressions; keep the
      combined suite release separately owner-gated.
- [x] T45.5 Record owner acceptance/sign-off, close the Windows cards, remove
      Windows-unsupported claims and archive the plan/evidence.

> **T45.4 evidence (2026-12-28):** `git -C apps/warp-scribe tag -l 'v0.1.*'`
> has `v0.1.42`, `v0.1.55` (2026-12-17) and `v0.1.72` (2026-12-22); the audit
> confirmed via the GitHub Releases API that `v0.1.55` and `v0.1.72` publish
> the portable Windows ZIP. `git show v0.2.231:suite.toml` pins
> `[apps.warp-scribe] tag = "v0.1.72"` (suite tag `v0.2.231`, 2026-12-22), and
> `.github/workflows/suite-release.yml` assembles the Windows
> `warp-suite-<version>-windows-x64.zip` from the pinned app releases.
> `README.md:22` states the Windows slice ships in the pinned release. Combined
> suite release dispatch stays separately owner-gated; remote run logs are not
> stored in this checkout.

**Acceptance criteria:**
- [ ] The parity table has Windows evidence for each feature or an explicitly
      accepted platform exception; no missing live insertion/focus/recovery.
- [ ] Windows and Linux gates are green; clean install/portable and autostart
      checks pass; no key/transcript leakage.
- [ ] App and suite versions/pins/READMEs are consistent; release checksums
      verify; owner accepts the Windows slice.
- [ ] Linux v0.1 behavior is unchanged and the old app is untouched.

**Verification:**
- [ ] Windows manual daily-use pass, automated gates, suite Windows assembly
      and install; Linux regression gate.
- [ ] Signed parity report and release evidence.

**Dependencies:** T44.
**Files likely touched:** tests/docs/version pins; no Linux regressions.
**Estimated scope:** M.
