# Implementation Plan: warp-scribe

Status: **completed — historical record** (v0.1 Linux released 2026-12-16; the
Windows follow-on T41–T45 was owner-accepted and committed 2026-12-17). The
app's current release line is **0.1.72** (`version.toml`/`Cargo.toml`);
`suite.toml` pins `v0.1.72`. This file records the v0.1 design and ordering;
the original v0.1 release status follows.

**v0.1 Linux was released as 0.1.42** (tag
[`v0.1.42`](https://github.com/enginkirmaci/warp-scribe/releases/tag/v0.1.42),
commit `b34792fd7c6f69e810a8271f2bc174767522c811`). T01–T40 are complete for
the app release and suite pin; the combined suite release dispatch remains a
separate owner decision. The final release carries the 2026-12-16
owner-directed changes: the old `omarchy-scribe` importer/migration was removed
completely, and the five-second overlay watchdog with the two-second
quiet-session heartbeat was added. The T01–T38 code baseline remains 0.1.36
(`006cb29`); 0.1.37 `afec6f2` (docs/version), 0.1.38 `f81e4b9` (owner UI
follow-ups), 0.1.39 `ffcca95` (titlebar/close-to-tray), 0.1.40 `80bdd9d`
(overlay live text), 0.1.41 `f395cc3` (import removal + watchdog; tag attempt
failed only the release support-line test, no release published) and 0.1.42
`b34792f` (release-channel test fix) are the commit history. The app's suite
pin is `warp-suite` commit `1ce3fc8b`, `[apps.warp-scribe] tag = "v0.1.42"`.
Suite CI run `49827532071` on that pin completed success.
Final gate: **131 app tests; 426 core tests + 3 opt-in live ignored**; fmt,
clippy, locked bins; app CI run `49824742487` success; release run `49825477010`
success; downloaded release tarball 23,700,686 bytes, SHA256
`10ee65808c183e9598052a9f1937b0e281366d3443d8aba1376a838219d8a2fd`, checksums
verified, both binaries print `Warp Scribe 0.1.42 (b34792f) · stable`. The
owner accepted T39 by the 2026-12-16 direction after the 0.1.37–0.1.40 live
passes (0.1.38 re-test 8/9; the titlebar and overlay follow-ups were then
fixed and passed on 0.1.39/0.1.40) and confirmed removing the old
`omarchy-scribe` install/data. The full owner-assisted matrix was not separately
re-run; the accepted exceptions are listed in §8 and
`tasks/warp-scribe-parity.md`: T04 full live matrix, T05 live snippet
logging/AltGr/reload, T06 live matrix under Option A, T07 literal
typing/pointer/multi-monitor, T23 real login/SNI restart, T24
primary-display/click-through, T29 separate `doctor --online`, and T32
fresh-HOME live walkthrough. Old migration (O2) is removed, not waived.
The old install/data was removed by the owner on 2026-12-16; the old repo
remained clean at `2ffc0df` and the earlier 15-file old-tree manifest digest
`160fbc7d496cd59c0ac5c261431a3b5d6ecd9cdd228bc21c8de2bcfa77f4b17b` was verified
while it was present.

The Windows follow-on (T41–T45) is planned separately in
[`warp-scribe-windows.md`](warp-scribe-windows.md) and in the T41.1–T45.5
subtask checklists in [tasks/todo.md](../tasks/todo.md). It was owner-accepted
and committed on 2026-12-17 and is implemented: the
Windows-capable app releases `v0.1.55` and `v0.1.72` published the portable
Windows ZIP, and `suite.toml` pins `v0.1.72`. Evidence and remaining caveats
are in `warp-scribe-windows.md` and the T41–T45 cards.

The implementation tasks, acceptance evidence and candidate packet are
authoritative in [tasks/todo.md](../tasks/todo.md),
[tasks/warp-scribe-parity.md](../tasks/warp-scribe-parity.md) and
[tasks/warp-scribe-t39-candidate.md](../tasks/warp-scribe-t39-candidate.md);
this file is the design and ordering record. Check a box only against the
evidence the task names.

Source: the owner-approved concept from the 2026-12-15 refinement session. There
is no repository spec yet; the locked decisions and the research that corrected
the one-pager are restated here.

## 1. The outcome

A Linux user can install Warp Scribe through warp-suite, hold **Right Alt** in a
text app, speak, and see words land at the cursor while speaking — the overlay
shows the same live text, the tray shows the phase, and closing the main window
leaves the app in the tray. History, search and re-paste, all recognizer and
injection settings, recovery of failed takes, media pause, tones, diagnostics,
API-key handling, autostart and the console CLI all ship in the first
release. The first release is **full parity with `omarchy-scribe` v0.2 on
Linux**; it is not called a prototype or a preview. Windows follows on the same
core.

The old `omarchy-scribe` checkout stays read-only and untouched (the owner
removed the old install/data on 2026-12-16, see the status note). Warp Scribe
owns its own surfaces and files, and depends on Hyprland only for the key
binding.

## 2. Locked decisions

- **Name and repository:** `warp-scribe`, display name **Warp Scribe**, new
  repository `enginkirmaci/warp-scribe`, sibling checkout next to
  `warp-suite`. Suite app name `warp-scribe`, data folder `~/.warp/scribe`.
- **Licence:** MIT for the app, addon and new scaffolding. The shared kit crates
  are MIT; the old `omarchy-scribe` is MIT and its code/addon may be ported with
  its notices. Existing GPL-3.0 app repositories are read for patterns only.
- **Order:** Linux first and complete; Windows next on the same headless core.
  The first public app release requires every Linux parity item.
- **Provider:** ElevenLabs Scribe is the only provider. Live dictation is
  Scribe Realtime; Scribe's batch endpoint stays available for failed-take
  retries and `transcribe --file` because the old app's recovery and file tool
  use it. No local model or second provider.
- **Input:** hold-to-talk, default **Right Alt**; live text goes through a new
  fcitx5 addon named for Warp Scribe. Separate binaries: GUI `warp-scribe`,
  console `warp-scribe-cli`.
- **Surfaces:** normal GPUI main window (History, Settings, About), desktop
  entry, StatusNotifier tray with a left-click main window and right-click
  menu, and an in-app live-transcription overlay with states and the animated
  voice display. New icon and suite visual language; the old icon and old
  Quickshell UI are not reused.
- **History and recovery:** history stores text + metadata, never audio paths;
  successful audio is not kept; failed takes are kept in the private spool for
  `retry-last`; old history is not imported.
- **Migration:** none (T11 retired 2026-12-16). The owner removed the old
  install/data; Warp Scribe imports neither settings, key, history nor audio.
- **Lifecycle:** start at login (default true) and closing the main window
  leaves the app in the tray (default true). Both are settings.
- **Scope exclusions:** no Quickshell, Omarchy OSD, `omarchy-dictation` backend,
  Hyprland window rules/IPC, local model, meeting transcription, mobile or
  macOS in this programme.

## 3. What the research changed

These are facts from the existing checkouts and this desktop, not preferences.
They replace assumptions in the earlier one-pager.

- **Right Alt does not need Omarchy's `o.bind_hold`.** Hyprland's native Lua
  binding API has press/release, transparent, `non_consuming` and
  `ignore_mods`; Omarchy's helper is Lua over those same APIs plus a reload
  marker. A standalone snippet can unbind the stock `ALT + Alt_R` pair, bind
  `warp-scribe-cli start`/`stop`, survive modifier changes and handle an AltGr
  layout. It must be loaded after Omarchy's defaults. No `o.*` helper is needed.
- **fcitx5 user addon configuration is supported, but user library loading is
  not the default.** On fcitx5 5.1.24 a user `.conf` in
  `~/.local/share/fcitx5/addon` is found; a shared library in a user directory
  is only found if `FCITX_ADDON_DIRS` includes it (and that variable replaces
  the compiled-in directory, so `/usr/lib/fcitx5` must be included). The old
  app installed its addon system-wide. The preferred rootless route therefore
  adds a user directory through a user-owned fcitx5 environment mechanism; it
  must be proved in a gate. If it cannot be made reliable, the fallback is one
  explicit admin installation of the addon, which needs owner approval because
  the suite installer is otherwise rootless.
- **There is no cross-desktop active-window API for an ordinary Wayland
  client.** The fcitx5 addon can supply the focused *input-context* identity and
  make every commit/preedit conditional on it; that is the primary focus guard
  and fixes the old check-then-act window guard's TOCTOU gap. The old app's
  paste path (`omarchy-clipboard-paste-text` / `hyprctl o.universal_paste`) is
  gone. On this Hyprland 0.57 session the generic wlroots protocols
  `zwlr_foreign_toplevel_manager_v1` and `zwp_virtual_keyboard_manager_v1` are
  advertised, so a guarded Ctrl+V/Ctrl+Shift+V fallback is testable; it is not
  available on every compositor, and a fixed chord has XWayland/terminal
  caveats. Without a safe target check, the fallback is clipboard-only rather
  than a blind paste.
- **Scribe batch is not a second provider.** `retry-last` and
  `transcribe --mode batch` use Scribe's batch endpoint; removing it would
  either break recovery parity or require reimplementing file retry over
  Realtime. It stays inside the Scribe provider. Key verification no longer
  needs an audio upload: the Realtime `session_started` handshake proves the
  key for free.
- **The family About screen is currently hard-wired for six GPL apps.** Its
  `AppId`/`SUITE` list and the legal line say GPL-3.0. An MIT app cannot use it
  correctly without a small kit change (per-app licence, `AppId::Scribe`, the
  row and new mark/glyph assets) and a new kit tag. This plan includes that
  work rather than shipping an incorrect licence label.
- **The suite cannot currently ship this app's shape.** The build stages only
  the first Cargo binary, the assembler/installer preserve only
  `bin/`, `applications/` and `icons/`, and the Windows local build has no
  Linux-only skip. Warp Scribe needs both binaries, the addon payload and
  `LICENSE` to flow through the app release and the suite bundle. Those are
  suite-level tasks, not app-local hacks.
- **GPUI supports the overlay and the process can survive with no windows.**
  `WindowKind::LayerShell` with `KeyboardInteractivity::None` is in the pinned
  `gpui-pre 0.3.11`; `QuitMode::Explicit` lets a tray app keep running after the
  last window is closed. The tray precedent is `ksni 0.3.x`; layer-shell options
  are creation-time, there is no hide API, and a layer surface must never take
  keyboard focus. These need a real Hyprland gate, not just a headless probe.
- **The tray has no suite precedent.** Autostart exists in Warp Station, a
  single-instance lock and loopback door existed in the since-retired separate
  Warp Pomodoro app (today a Station plugin), and KwmSwitcher
  (MIT only in pattern; its checkout has no licence file) shows the ksni
  pointer; the new app owns these modules, using the MIT kit for the shared
  pieces.

## 4. Architecture

### 4.1 One process, one core, two binaries

`warp-scribe` is a tray-first GPUI application. Its process owns the headless
dictation core (a separate `crates/warp-scribe-core` with no GPUI dependency),
the app-level state, the tray, the overlay and the main window. It uses
`QuitMode::Explicit`; closing the main window removes that window, not the
process. A second normal launch forwards "open" to the live instance. Autostart
passes `--background`, which starts the core and tray without opening a window.
The app quits only through its explicit quit path, which stops capture, flushes
history, drops the door, stops the tray and lets GPUI exit.

`warp-scribe-cli` is the second binary of the same package and a thin client of
the core. It does not own a daemon. The core serves the suite-style,
token-authenticated loopback door (`~/.warp/scribe/ipc.port` +
`ipc.token`) on its own thread so `status`/`start`/`stop` stay fast even while
the UI is busy; `open` and `quit` are relayed to the GUI host. `ping`/`status`
answer from the core snapshot. The CLI binary links the core, not the GPUI app
library. A separate headless crate also makes a future daemon extraction a
packaging change, not a rewrite.

**Hold commands never auto-launch the app.** If the tray process is not running,
`start`, `stop` and `toggle` report "Warp Scribe is not running" (and exit 1).
Auto-launching on press creates an unavoidable race with the release event,
which can leave a take recording after the user let go. The app starts at login
by default and stays in the tray; closing it is explicit. This matches the old
adapter's behaviour (it did not start the daemon either). Opening the main
window from a launcher/tray is a UI operation, not a CLI-does-everything path.

The old CLI's `daemon` verb disappears with the daemon. `quit` stays as an
explicit control of the running app. `start`/`stop` stay distinct so
`hold_live` and the hold binding keep their meaning; `toggle` remains available
for users who bind it. Read-only/independent commands (`history`, `usage`,
`config`, `copy-last`, `media`, `doctor`, `verify-key`, `transcribe`) can work
without the running app; commands that need the live session or the app's
stores (`start`, `stop`, `toggle`, `status`, `quit`, `settings`,
`history clear`, `retry-last`, `paste-last`) require the door. Exact exit codes
and flags are ported from the old CLI where the semantics survive.

### 4.2 Linux text insertion and the addon

The new addon is a separate fcitx5 module, not a second input method. Names are
distinct from the installed old addon: addon id `warp_scribe_commit`, library
`libwarp_scribe_commit.so`, D-Bus object `/warp_scribe`, interface
`io.github.enginkirmaci.WarpScribe1`. It is C++ and MIT, derived from the old
MIT addon with the notice preserved. It exposes the old commit/preedit
operations plus a **focus-token** API:

- `GetFocusToken() -> s` returns an opaque identity for the focused input
  context (empty when none).
- `SetPreeditFor(token, text) -> b` and `CommitStringFor(token, text) -> b`
  operate only if the focused context still matches the token; otherwise they
  return false and touch nothing.
- Commit/preedit happen inside fcitx5's event loop, so focus cannot change
  between the check and the insertion. The ticketed session keeps its token for
  the whole take; a focus move never silently retargets text.
- Preedit remains best-effort (client preedit when supported, input panel
  otherwise); commit is the guarantee. Focus-out clears Warp Scribe's own
  preedit, never another client's.

The addon is called over the session bus (zbus in the core). It is detected at
first use and diagnosed by `doctor`; "fcitx5 down", "addon missing", "no focused
text input" and "focus changed" are distinct states. A missing addon does not
prevent recording or the fallbacks.

### 4.3 Injection modes and focus safety

The old mode names stay. The mechanism changes because the old paste helper
belongs to Omarchy and Hyprland:

| Setting | With a focused fcitx5 context at start | Without one |
|---|---|---|
| `auto` (default) | Live preedit/commits through the token. | Record; at stop, insert once only into a target still provably the same, else copy (and say so). |
| `live` | Live only. On addon loss, focus change or commit failure, clear preedit and copy the remainder; never paste. | Copy at stop; never paste. |
| `deferred` | Never live; at stop insert the whole text once through the token. | Same target-verified single insertion or copy as `auto`. |

A "target-verified single insertion" means either a token-checked fcitx5 commit
when the same target still has a context, or, only if gate T06 proves it, a
guarded virtual-keyboard paste after the active toplevel is confirmed to be the
same external target. The old clipboard-paste fallback is not replaced with a
blind one. If neither proof is possible, the text is copied and the overlay/tray
says so. A failed insertion never loses text and never retries into a different
window. No successful take is ever pasted twice.

The router never injects into a Warp Scribe window (main window, overlay or
own tray popups). It remembers the external target when a take starts and uses
the addon's token for as long as it exists. For the history view's "Paste"
action, the app first hides its own window, waits for the previous external
target to regain focus, confirms it, and only then inserts; if it cannot confirm
the target it copies the text instead. This preserves the old re-paste feature
without stealing a different app's focus.

Clipboard behavior stays text-only: `keep` leaves the transcript, `restore`
puts back the prior text (best effort); images/other types are untouched.
Permissions (0600/0700), paste settle delay and the no-duplicate guarantee are
ported and tested.

### 4.4 The Right Alt binding

The app supplies a standalone native Hyprland Lua snippet; it does not call
Omarchy helpers and does not use Hyprland IPC. The snippet:

- unbinds the stock `ALT + Alt_R` press/release pair first, so
  `omarchy-dictation` cannot also start or stop;
- binds press → `warp-scribe-cli start` and release → `warp-scribe-cli stop`
  with release/transparent, non-consuming and modifier-independent flags;
- keeps a hold marker so a config reload mid-hold sends the missing stop;
- has an AltGr variant (`ISO_Level3_Shift`, `long_press`, non-consuming press)
  for layouts where Right Alt types characters;
- uses the installed CLI path and never touches `~/.config/hypr/*`.

The app's onboarding generates the matching snippet under its own data
directory and shows the one line the owner adds to the Hyprland config (or the
snippet can be pasted directly). The app writes no Hyprland config and reloads
nothing. `doctor` reports what it can verify without IPC and gives the manual
check. `Alt + Space` is not installed by default; the CLI `toggle` remains for
a user-chosen toggle binding.

### 4.5 Addon build, payload and installation

The addon is built by the app repository (CMake against fcitx5 5.1.x headers),
not by Cargo. The app-owned hook `scripts/build-addon`, declared in `app.toml`
as `linux_extra_build`, receives a bundle root and writes the library and
metadata to `share/warp-scribe/fcitx5/libwarp_scribe_commit.so` and
`share/warp-scribe/fcitx5/warp_scribe_commit.conf`; `share/warp-scribe/LICENSE`
carries the app notice. The app release and the suite's local build call the
same hook. The suite installer copies `share/warp-scribe` to
`~/.local/share/warp-scribe`; the app's addon setup locates its payload in this
order: `WARP_SCRIBE_ADDON_DIR` (development/test override), the installed
`$XDG_DATA_HOME/warp-scribe/fcitx5`, then
`<executable-dir>/../share/warp-scribe/fcitx5` for a directly extracted release.
That layout and locator are tested end-to-end after installation.

The install command is idempotent and reports exactly what it changes. It
defaults to the user-local route: write the `.conf` to
`~/.local/share/fcitx5/addon`, the library to a user directory, and make that
directory part of fcitx5's loader through a user-owned mechanism discovered
from the running fcitx5 service (never a hard-coded Omarchy unit name). It
keeps `/usr/lib/fcitx5` in the search list and restarts fcitx5 only with the
owner's action. If T03 shows that this cannot be robustly done, the documented
fallback is one explicit administrator installation of the library/config into
the system fcitx5 directories; that is the one possible departure from the
suite's per-user promise and needs owner approval. The old addon and its D-Bus
object remain untouched and coexist.

### 4.6 Storage, migration and history

Everything user-owned lives under `~/.warp/scribe` and the shared
`~/.warp/logs`; the suite's versioned JSON store and atomic private writes are
used. The layout is:

```
~/.warp/scribe/
  settings.json          versioned settings (flat, old names kept)
  history.json           versioned history envelope (no audio paths)
  api-key                0600, entered or from the environment (never imported)
  recordings/            private temporary/failed WAVs (0700 dir, 0600 files)
  media-pause.json       crash-safe MPRIS ticket
  cues/                  generated tone files
  ipc.port / ipc.token   door endpoint, 0600
  instance.lock          single-instance lock
  hyprland/warp-scribe.lua     generated, owner-installed snippet
```

`settings.json` is flat snake_case with `schema_version: 1`. All old settings
with a direct equivalent keep their names: `model`, `language`, `commit`,
`vad_silence_threshold_secs`, `keyterms`, `secondary_languages`,
`filter_background_audio`, `multilang_mode`, `keepalive_interval_ms`,
`reconnect_context`, `inject`, `live_preedit`, `hold_live`,
`commit_timeout_ms`, `clipboard`, `paste_settle_ms`, `tones`, `pause_media`,
`max_session_secs`, `history`, `history_retention_days`,
`history_retention_entries`. `osd` becomes `show_popup`; `keep_audio` and
`key_file` are removed; `start_at_login`, `close_to_tray`, `reduce_motion` and
window state are new. The app clamps/validates the same ranges and reports bad
values; a broken file never takes the app down at login. Settings changes from
the UI or CLI apply without restart; while a take is running only `keyterms`
may change, as before.

**Owner direction (2026-12-16): the T11 importer and all migration/import
surfaces were removed completely.** Earlier revisions of this plan described a
one-time importer, `import-omarchy-scribe.json`, `needs_confirmation` and old
TOML/key sources; none of that ships. Warp Scribe reads no old
`omarchy-scribe` config, key, history, language or state path. The only key
sources are `ELEVENLABS_API_KEY` and `~/.warp/scribe/api-key`; `language =
"auto"` means "let Scribe detect" and is never resolved from a desktop file.
The owner removed the old install/data; the app asserts in its onboarding and
Diagnostics probes that old data is ignored and no import surface is rendered.

History remains text + metadata (id, timestamps, model, language, text,
duration; optional result/error fields), with atomic private writes, retention
clamps and Turkish-lenient search. The old history is not imported. A transcript
recovered by `retry-last` **does** enter the new history (and therefore usage),
with a small source marker; the old app only wrote a sidecar and did not add it
to history. That is a deliberate improvement required by the "history is text +
metadata" decision. Successful audio is not kept: every take is spooled while
in progress for crash safety, then its WAV is deleted on success; failed takes
stay for retry. The spool prunes at the old 7 days/200 MB limits, always keeping
the newest failed take. Empty takes delete their WAV.

### 4.7 Provider boundary

`crates/warp-scribe-core` owns a transcription-provider seam: one Scribe
implementation of a realtime session, a batch file path and a realtime key
verification handshake.
The session state machine, UI, history and CLI depend on that seam, not on
Scribe wire details. The live path is Scribe Realtime with the old URL options,
model fallback, commit strategies, VAD/keyterms/language/secondary-language
behavior, reconnect context and bounded drain. File retry and
`transcribe --file` use Scribe batch; `verify-key` uses a free realtime
handshake. No other provider exists in v0.1.

### 4.8 UI and lifecycle

The main window is a normal suite window with the family titlebar and a rail:
**History** (default), **Settings** (pinned bottom), **About** above Settings.
The titlebar/wordmark and About use the family kit once T09's kit tag is pinned;
About reports MIT for this app, the family version line, installed sibling
versions and the full licence. The History pane has search, newest-first rows,
full text/detail, copy, paste (the target handoff above), delete and two-step
clear, plus usage. Settings covers all old UI-editable settings (the 14 the old
panel imposed) and the old config-only settings where they are user-visible,
grouped into General, Appearance, Dictation/recognizer, History and Feedback;
text size and palette are shared suite controls, while reduce motion is an
app-owned switch with the other settings. Changes apply live; rejected values
leave the running config and file untouched.

The tray (ksni 0.3.x) has phase icons (idle, recording, transcribing, error),
a status tooltip with the phase and a bounded plain-text last transcript (as the
old bar tooltip did), left-click opens the main window, and
a menu for Start/Stop, History, Settings, status, Retry failed take when one
exists, Resume media while players are held, and Quit. It updates from the same
core state on the app-level pump.
The overlay is a separate GPUI layer-shell window created per take and removed
when done (`KeyboardInteractivity::None`, `focus: false`, transparent,
bottom-centre, small so it does not block pointer input). It shows preparing,
listening (live partial text and the 13-band level display), transcribing, done
or copied, no speech and error states, with the old timing feel, reduce-motion
support and no fake success. A compositor without layer-shell gets a documented
fallback (a non-focusable normal/floating window where possible, else no
overlay); it is not allowed to steal keyboard focus. If the default layer-shell
output does not follow the focused monitor, the owner's display choice is a
setting; the app does not use Hyprland IPC to find the active monitor.

The first run is a guided setup in the main window: cost/privacy disclosure,
key entry/verification (no import), addon status/install, generated Hyprland
snippet and a manual-check instruction, and autostart default.
It can be reopened from Settings. `doctor` is available from the main window
and from `warp-scribe-cli doctor [--json] [--online]`; checks cover key/config,
fcitx5/addon/focus probe, capture, clipboard, wlroots protocols, spool/history,
autostart, app state, and replace the old Omarchy/Hyprland checks. It
never prints a key, even if an endpoint echoes one.

### 4.9 Suite and licence integration

The app is a first-class suite member. The plan includes:

- a kit change to make the family About's licence/copyright per-app and add
  `AppId::Scribe` + the suite row + mark/glyph assets, then a new `kits-v…` tag;
  the app pins it. Other apps move to that kit tag in their own release windows;
  Warp Scribe appearing in their About lists is not a v0.1 requirement;
- an app release tarball with **both** binaries, the desktop entry, new icon,
  `LICENSE` and the addon payload; `SHA256SUMS`; no Windows asset in the first
  release;
- suite build support for all bin targets of a package, `gui_bin` selection for
  the desktop entry, a per-app `share/` payload, the `linux_extra_build` addon
  hook, and a `windows_skip` knob for the local Windows build until the Windows
  slice exists; the documented Linux build prerequisites include CMake and
  fcitx5 5.1 headers for the hook;
- suite assembly and install preserving payloads and licences, install into
  `~/.local/share/<app>/`, uninstall recorded paths, and `suite.toml` membership
  only after the app tag exists;
- README/app table, local-setup, settings-schema and data-layout docs updated;
  the old app is never changed.

The app is MIT and sits alongside the GPL-3.0 suite, so it reuses only MIT kits
and the MIT old app. New scaffolding (version script, hooks, workflows,
packaging) is written fresh rather than copied from GPL app/suite sources. The
old app's copyright notice is retained in the app's MIT `LICENSE`/notices. The family
About's per-app label is corrected in the same kit change; no screen may call
Warp Scribe GPL-3.0.

## 5. Scope and parity bar

**v0.1 (Linux) includes, and is not complete without:**

- live dictation through the new fcitx5 addon, with auto/live/deferred modes,
  focus-safe insertion, clipboard policy, pre-roll, reconnect, bounded stop,
  leave-live handling and the full Scribe Realtime option set;
- all old recognition controls, including keyterms, secondary languages,
  background filter, multilingual mode, keepalive, reconnect context, commit and
  VAD thresholds;
- API-key handling (env, new file, verify), config diagnostics and
  health/doctor checks;
- failed-take spool, `retry-last`, pruning, no double paste, no lost recording;
- history with text + metadata, search, retention, re-paste, copy/paste
  commands, usage, and empty/corrupt handling;
- media pause ticket, tones, desktop notification/retry path and their settings;
- the full CLI command set except `daemon`; app-required semantics documented;
- the main window, tray, overlay, first-run/onboarding, autostart, close-to-tray,
  single instance, new icon and suite visual language;
- the settings mapping for existing keys (`osd` → `show_popup`; `keep_audio`
  and `key_file` removed), with no import surface or report;
- both binaries, addon payload and license in the Linux app release and the
  suite bundle, with the app's docs in its repository.

**Deliberate changes from `omarchy-scribe`** (each is explained, not an
accident):

- injection fallback uses a token-checked fcitx5 commit and/or guarded generic
  paste instead of Omarchy's helper/`hyprctl`; if T06 fails, no-context auto
  paste becomes clipboard-only and requires owner sign-off;
- the Right Alt binding is generated for the owner to load; the app never
  edits Hyprland config. The user has to add it once;
- `keep_audio` and successful-audio retention are gone; `key_file` is removed
  as a setting and is not a key source (only `ELEVENLABS_API_KEY` and
  `~/.warp/scribe/api-key`); old history and old failed audio are not imported;
- retried transcripts enter history/usage (old only wrote a sidecar);
- Scribe batch remains for retry/file transcribe while live is Realtime;
  `verify-key` is a free realtime handshake;
- `daemon` is removed; live CLI commands require the tray process and hold
  commands never auto-launch; `quit` remains; `toggle` remains a CLI verb;
- `retry-last`, `history clear`, `settings` and `paste-last` go through the
  running app (the old CLI could do some of these without a daemon); the
  read-only files/commands still work without it. This is a deliberate
  lifecycle simplification, documented in the CLI docs;
- there is no Omarchy clipboard-history integration: `keep` leaves the
  transcript on the standard Wayland clipboard, and whatever clipboard manager
  the desktop uses may still record it. `restore` remains text-only/best-effort;
- the Quickshell bar/card/HUD and Omarchy OSD are replaced by the tray, main
  window and GPUI overlay. The old 13-band display and state language are
  carried into the overlay, not the old QML;
- the old user-facing strings only had English/Danish/Arabic tooltip
  translations; v0.1 is English, consistent with the suite.

**Explicitly out of scope:** Windows in this release, local/alternative
providers, meeting transcription/diarization, LLM editing, cloud sync, mobile
and macOS, automatic rewriting of user config, and packaging-policy changes
outside this app's Linux addon exception.

**Windows follow-on (tasks T41–T45, after v0.1):** the plan in
[`warp-scribe-windows.md`](warp-scribe-windows.md) (2026-12-16) was
owner-accepted and committed on 2026-12-17 and is implemented: `v0.1.55` and
`v0.1.72` publish the portable Windows ZIP, and `suite.toml` pins `v0.1.72`.
The T41–T45 cards in [tasks/todo.md](../tasks/todo.md) own
acceptance and carry the T41.1–T45.5 work breakdown. Same headless core and
provider seam; Win32 global hold hook, live text insertion, focus guard, WASAPI
capture, notification-area tray, non-activating topmost overlay, autostart,
Windows media/tones, both binaries (GUI/console) and packaging. The AltGr/Right
Alt conflict is a Windows-specific risk; the plan records the owner decisions
D1–D9 and the T41 go/no-go gate.

## 6. Implementation order

The cards in [tasks/todo.md](../tasks/todo.md) are authoritative for
dependencies, acceptance criteria, verification, files and size. The order is:

1. **Phase 0 — Scaffold and prove the seams (T01–T07).** Create the MIT app and
   its core crate/CI; prove addon loading, focus-token safety, native Hyprland
   binding, no-context focus/paste and the GPUI tray/overlay/lifecycle on the
   real desktop. **Checkpoint A:** gates recorded; if T03 or T06 forces an
   owner-level tradeoff, stop and bring the options back before building parity.
   *Outcome (2026-12-15):* T03 isolated private-bus proof, T04 token contract,
   T05 snippet stub test and T07 GPUI probe pass; T03 live install/restart, T04
   live matrix, T05 live Hyprland test and T07 literal typing/pointer/multi-
   monitor checks are owner-assisted pending for the joint T21 session. T06
   owner sign-off: Option A clipboard-only for v0.1; guarded paste stays
   compiled behind the seam and is never called. Reviewer A verdict: pass with
   fixes (recorded in the ADRs and test evidence).
2. **Phase 1 — Core and walking skeleton (T08–T21).** Icon and family-About
   membership, settings (the T11 importer was later retired), capture, Scribe provider, production addon,
   input router, session, history/usage, controller/door and CLI lifecycle, then
   the tray/overlay host that makes a real take land at the cursor. **Checkpoint
   B** closes the engine core (after T18); **Checkpoint C** is an internal working
   build (after T21), not a release.
   *Outcome (2026-12-15):* T08/T09 brand and kit (kits-v0.2.193) landed; Checkpoint
   B reviewed pass-with-fixes and fixes landed (history error redaction, failed
   WAV preservation on cancel, and importer fixes that were later retired; core
   suite 292 passed). Checkpoint C reviewed pass-with-fixes; live settings apply
   and lock-first startup fixes landed, plus redacted token Debug, forward
   timeout, accept-loop recovery and T21 host deferred/input-region hardening.
   Owner-assisted live trial passed: Zenity GTK3 entry and Alacritty Wayland
   terminal received live committed text through the new addon, overlay stayed
   non-focusing, focus-change take refused and copied, tray Start/Stop worked,
   and explicit quit left no endpoints/process/recordings; old tree hashes
   unchanged and logs contain no key/transcript. Full T04 multi-app matrix, T05
   live Hyprland Right Alt snippet and T07 pointer/multi-monitor checks remain
   owner-assisted pending. The live capability probe is one-shot at startup and
   Connecting/Finalising phases are not yet surfaced in the door cache (T24/T29).
3. **Phase 2 — Parity features and surfaces (T22–T34).** Main window, history
   UI and re-paste, tray/autostart, overlay states, settings panes, recovery,
   media, feedback, doctor, onboarding and the remaining CLI commands.
   **Checkpoint D** closes the core parity features (after T28); **Checkpoint E**
   closes all surfaces and CLI parity (after T34).
   *Outcome (2026-12-16):* T22–T34 landed (0.1.26 → 0.1.34; settings/onboarding
   in 0.1.30, T34 in 0.1.27). Checkpoint D reviewer pass-with-fixes → fixes
   landed (desktop notifier for lost-live copies, session-owned cue timing,
   empty metadata-only retry marker, stale spool clear, media release when
   paused during the delay, extra tests) → re-verified **PASS**. Checkpoint E
   reviewer pass-with-fixes → fixes landed (missing-tracker history paste
   copies, window_box through serialized door/controller command, error card
   does not re-show after dismissal, History view external-refresh, T06-honest
   doctor hints, Injection probes, Box::leak removed, serialized settings
   writes) → re-verified **PASS pending owner-assisted live checks**.
   App gate: 125 app tests + 452 core tests (3 opt-in live ignored) + clippy +
   fmt + version check green. The owner-assisted lines left open here were
   resolved or accepted at T39 (2026-12-16).
4. **Phase 3 — Integration, audit and release (T35–T40).** App release pipeline,
   suite packaging/install support, documentation, parity audit and the first
   v0.1 release pinned in the suite. **Checkpoint F** is the pre-publication
   release gate after T39; T40 tags, publishes and pins only after it passes.
   *Outcome (2026-12-16, final):* T35–T38 landed: app release workflow plus
   safe `workflow_dispatch` dry run, `scripts/stage-release`; suite multi-bin/
   `gui_bin`/`share`/extra-build/windows_skip support (suite commit `5215037a`,
   suite 0.2.195); suite assembly/install payload support with exact uninstall;
   final app docs/README/AGENTS (links checked, no secrets). T39 accepted the
   owner-directed import removal and five-second watchdog; Checkpoint F passed
   before T40. **T40 published Warp Scribe 0.1.42** (tag `v0.1.42`, commit
   `b34792f`, release run `49825477010`), pinned it in `suite.toml` at suite
   commit `1ce3fc8b`, and verified the pinned build, full assembly
   (`0.2.132` bundle checked against its SHA256SUMS) and a clean-home
   install/uninstall. Earlier dry-runs `49659695296` / `49668531487` and CI
   history remain recorded. The combined suite release dispatch was not
   approved separately and remains for the owner.

Parallelism: T08/T09 (icon/kit), T10 (settings; T11 importer retired), T12/T13
(capture/provider) and some CLI/UI work can proceed while the gates run; the
task cards name the exact edges. No task that touches the shared About or suite
packaging should land without its tests and a new kit/app tag. Checkpoints are
listed in the task list; do not check multiple phases at once.

### Task index

| Phase | Cards |
|---|---|
| 0 — seams and scaffold | T01 scaffold · T02 CI · T03 addon load · T04 focus token · T05 Hyprland binding · T06 focus/paste · T07 GPUI tray/overlay |
| 1 — core and walking skeleton | T08 icon · T09 kit About · T10 settings/key · T11 retired (importer removed) · T12 capture/spool · T13 provider · T14 addon production · T15 addon client/install · T16 input router · T17 session · T18 history/usage · T19 controller/door · T20 CLI lifecycle · T21 app host |
| 2 — parity | T22 main window · T23 tray/autostart · T24 overlay · T25 history UI/re-paste · T26 recovery · T27 media · T28 tones/notifications · T29 doctor · T30 settings A · T31 settings B · T32 onboarding · T33 CLI A · T34 CLI B |
| 3 — release | T35 app release · T36 suite build · T37 suite assembly/install · T38 docs · T39 parity audit · T40 v0.1 release |
| later | T41–T45 Windows slice |

## 7. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| fcitx5 addon needs an admin step or a fragile service environment | High — live typing is the core | Gate T03; user-local conf + loader directory via a discovered, reversible user mechanism; fallback explicit system install with owner approval; consistent diagnostics |
| No reliable focus-safe generic paste on Wayland | High — auto/deferred parity gap | Focus-token primary; guarded wlroots+virtual-keyboard fallback in T06; copy-only is the safe default; owner decision if the gate fails |
| Native Right Alt binding conflicts with stock Omarchy bindings or AltGr | Medium — duplicate/stuck takes | T05 snippet unbinds stock, uses release/non-consuming flags, reload marker and AltGr variant; user loads it once; doctor/hand-holding instructions |
| Full parity is much more than a dictation core | High — schedule and completeness | Parity checklist and task cards derive from old app; walking skeleton early; release gate after all features; no prototype release |
| Suite build/release cannot carry two binaries/payload yet | Medium — app may work standalone but not in the suite | T35/T36/T37 explicit suite changes and scratch-HOME install test; no overloading `bin/` with addon payloads |
| MIT licensing vs GPL suite docs/apps and fixed About | Medium — release may mislabel or copy code | Only MIT kits/old app ported; fresh scaffolding; T09 per-app About + kit tag; T38/T39 licence/notice audit; ship `LICENSE` |
| GPUI layer-shell/tray/zero-window behaviour differs from headless tests | Medium — overlay may steal focus or app exits | T07 real-desktop gate; overlay never takes keyboard focus; `QuitMode::Explicit`; no hide API assumed; fallback documented |
| ~~Migration changes behaviour silently~~ **Retired 2026-12-16** | — | No importer or migration surface ships; old paths are not read, so there is no transform to explain. Kept as history only. |
| Keyless/hold behavior when app is not running | Medium — Right Alt appears broken | Autostart default; hold CLI verbs never auto-launch; explicit error/notification; docs explain keeping the app in the tray |
| Windows input (AltGr/hooks) | Later — unknown | T41 spike before Windows implementation; same core; detailed cards provisional |

## 8. Verification and definition of done

The app's own gate, run from the app checkout (and with the suite workspace when
linked):

```sh
cargo fmt --all --check
cargo fmt --all --manifest-path crates/warp-scribe-core/Cargo.toml --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets -p warp-scribe-core -- -D warnings
cargo test --locked
cargo test --locked -p warp-scribe-core
```

The addon is compiled against fcitx5 5.1.x headers in CI and by the app's
release job; its static checks and the build are part of the same gate. Tests
never call the live API, the microphone, the user's fcitx5 or the compositor:
fakes on `PATH`, local WebSocket/HTTP servers, a peer-to-peer D-Bus fake, temp
directories and headless GPUI probes are used. One opt-in live smoke test may
exist, never in CI. The suite's own checks are run for the suite files touched:
the kit gates and version/pin checks, `scripts/build/build.sh --app
warp-scribe` through a scratch suite fixture while the real pin does not exist
yet, `suite-assemble.sh` over fixture/candidate artifacts, and
`bundle-install.sh` into a scratch HOME. The real pinned run is T40 after
Checkpoint F.

The release gate (Checkpoint F) required all of these and **passed on
2026-12-16 before T40's tag/pin**. The owner's direction removed the migration
requirement, added the T24 watchdog and accepted the listed owner-assisted
exceptions:

- every v0.1 implementation card through T39 checked with the evidence it
  names; tests, fmt and clippy green in the app and touched suite/kit scopes;
- a real Right Alt take on the target desktop inserts Turkish and English text
  live at the cursor through fcitx5, the overlay stays non-focused and the tray
  survives window close;
- fallback modes behave as the matrix says, including no double paste, no lost
  recording, focus-change safety and clipboard restore;
- migration from the real old install was a gate requirement until the owner
  direction of 2026-12-16 removed the importer completely: the old app/data was
  removed by the owner, no old path is read, and 0.1.42 ships no migration,
  report or import UI/CLI. The earlier old-tree hashes were verified while the
  tree was present (`160fbc7d496cd59c0ac5c261431a3b5d6ecd9cdd228bc21c8de2bcfa77f4b17b`);
- the CLI parity suite, doctor JSON/exit codes, config checks, history/usage,
  media ticket and retry-last tests are green;
- both binaries, new icons, desktop entry, addon payload and `LICENSE` are in
  the release-candidate app tarball and a suite candidate bundle assembled
  through the T35–T37 fixture path, and the T38 docs are complete; installing
  the candidate from a clean bundle in a scratch HOME works and its addon
  locator finds the payload;
- no GPL code was copied, no key is printed/logged, no successful audio is
  retained, and the old `omarchy-scribe` tree and its config/service are
  untouched;
- the owner's real daily-use pass and T39 acceptance are recorded from the
  0.1.37–0.1.40 live passes and the owner's 2026-12-16 direction to complete
  T39/T40; the unexercised matrix lines (T04/T05/T06/T07, T23 login/SNI, T24
  primary-display/click-through, T29 separate `doctor --online`, T32 fresh-HOME
  live walkthrough) are accepted exceptions, not claimed passes. T39 records
  the parity review; Checkpoint F passed before T40's tag/publish. No v0.1
  public app tag/pin existed at the gate; `v0.1.42` followed it.

## 9. Open questions

No product question blocks T01. The gate tasks are deliberately allowed to
return an owner decision before parity work:

1. **T03 (resolved for the route, live install owner-assisted):** the isolated
   fcitx5 5.1.24 proof shows the user-local route is robust: user `.conf` in
   `$XDG_DATA_HOME/fcitx5/addon`, library in `$XDG_DATA_HOME/warp-scribe/fcitx5`,
   and a user-owned systemd drop-in with
   `FCITX_ADDON_DIRS=<payload>:/usr/lib/fcitx5` for the unit discovered from
   `/proc/<pid>/cgroup`. Dropping `/usr/lib/fcitx5` breaks the `dbus` addon and
   the service bus name. The live install/restart on the owner's service is
   owner-assisted pending; the documented administrator fallback remains
   available only with separate owner approval.
2. **T06 (owner-approved):** the owner approved **Option A** on 2026-12-15:
   clipboard-only for no-input-context and focus-loss cases in v0.1; the
   guarded paste prototype stays compiled behind the seam but is never called
   (no synthetic key chord is attempted). Option B (enable guarded paste)
   requires the live matrix in ADR 0004 to pass first; Option C is dropping the
   paste path entirely.
3. **Popup monitor:** if layer-shell's default output cannot follow the focused
   monitor without Hyprland IPC, is "remembered/primary monitor" acceptable or
   should the owner choose a fixed display in settings?

The following plan decisions are open to correction during review and are
flagged because they differ from the old app: keeping Scribe batch for
retry/file transcription, making retried transcripts enter history/usage, and
having the owner load the generated Hyprland snippet instead of the app editing
the config. The Windows slice's detailed plan is intentionally after v0.1; the
headless-core and platform seams are fixed here so it does not require a rewrite.
