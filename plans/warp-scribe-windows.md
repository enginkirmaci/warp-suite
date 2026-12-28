# Implementation Plan: warp-scribe Windows (T41–T45)

Status: **completed — historical record.** Owner-accepted 2026-12-17
(D1–D9 owner-accepted) and implemented/committed that day. The Windows slice
shipped after that acceptance: app tags `v0.1.55` (2026-12-17) and `v0.1.72`
(2026-12-22) publish the portable Windows ZIP, `suite.toml` pins `v0.1.72`,
and suite `v0.2.231` (2026-12-22) pins it. `v0.1.42` was the released public
baseline at acceptance time; it is not the current version. Evidence below
still distinguishes executed automated/real-API checks from owner-confirmed
checks and caveats not independently run (such as a separate clean VM and
remote Linux CI).
Automated evidence recorded on the Windows 11 x64 build host: core **437 passed,
0 failed, 7 ignored** across 23 suites after the live Notepad/WASAPI/SMTC/cue/toast probes; app
**130 passed, 0 failed** (62 library + 68 integration; includes 2 new pure packaging invariant tests);
Windows app/core clippy `-D warnings` passed; final release binaries rebuilt
after that fix and staged into a portable ZIP with verified entries/checksums/
PE subsystems. The user's signed local Inno Setup 6.7.3 compiler was found outside PATH; with its directory prepended, the real stage script also compiled the per-user installer. Silent current-user install/uninstall on this host passed, including installed GUI/CLI lifecycle and Start Menu/uninstall registration. A found dangling-autostart gap was fixed with uninstall-only Inno Pascal cleanup; rebuilt installer created no Run value at install and its uninstaller removed the app-created HKCU Run value. Installer SHA256 6a4a0e1ef2806698a15bde24b73b68eb14321e335341a4fa864f73fdbcfe3e3f. A separate clean VM/reboot is not yet verified. Live CLI-door settings toggles on the running final release removed/recreated/removed the exact HKCU Run value while the host stayed alive; graceful quit with it disabled left none. Following the owner's physical Right Alt report, diagnostics proved vk=165/scan=56 long holds already emitted Start/Stop (~357/366 ms) while quick clean taps were silently dropped below 350 ms. Hold mode now also emits one Toggle on a clean quick tap; chords still cancel. The owner physically confirmed two quick-tap Toggles and long-hold Start/Stop on the updated diagnostic build. Core 437/7 ignored and app 130 passed, clippy clean; final ZIP/installer rebuilt and retested. Owner accepted D1-D9 and confirmed validations complete. Normal hooks bumped app feature commit 711f388 to 0.1.43 and suite feature commit c7e3c583 to 0.2.198; concurrent user commit ab2d8df (docs/ideas) is preserved on top and bumped the app to 0.1.44. App evidence docs commit bc03eea follows. Final 0.1.44 artifacts rebuilt from HEAD ab2d8df: ZIP SHA256 0c047ae76e4a6f07350caae5f576c74ea79c75c76c2b4a3b83c64e966eb52077 (15,117,240 bytes); installer SHA256 6a4a0e1ef2806698a15bde24b73b68eb14321e335341a4fa864f73fdbcfe3e3f (11,918,635 bytes); final installer install/GUI/uninstall retested. Suite evidence follow-up preserves feature commit c7e3c583. Owner then confirmed the rebuilt extracted release works with their real profile; status showed committed outcome with no error and logs recorded Start→recording→Stop→idle. Residual GPUI non-fatal move/resize RefCell diagnostics still appear when the overlay is shown and need cleanup/interactive verification. Opt-in live probes using the production engine found silent
Notepad rich-text burst corruption, fixed it with per-UTF-16-unit SendInput
pacing (15 ms), and then read back the exact mixed sample from modern Notepad
5/5 and an isolated Edge textarea; a disposable Windows Terminal command ran
and a classic WinForms edit matched. An opt-in live WASAPI probe also captured 14 complete 1600-sample PCM16 chunks
(22,400 samples) from the default Line In endpoint in a bounded 1.5 s session;
samples were shape-checked and dropped without logging. Real physical Right
Alt/AltGr, real UIPI refusal, audio-quality/hot-plug/device-loss and
real-microphone end-to-end dictation remain untested for the live desktop matrix.
Further opt-in T41.3 probes passed: real SMTC enumerated a playing isolated
Edge MSEdge session and observed Playing→Paused→Playing with volume untouched;
real PlaySoundW accepted all generated cues plus the quiet path (~652 ms);
the real WinRT SystemNotifier accepted one plain harmless toast with no action.
Human audibility, visible Action Center presentation and other players remain
owner-confirmed. Real release-binary smoke covered
normal/background launch, onboarding window, hook startup, notification-area
registration, second-launch forwarding and explicit quit. A read-only privacy/
security audit was completed and its high/medium findings were fixed
(CSPRNG IPC bearer, unconditional elevated/UIAccess refusal, honest cleanup
failure handling, sanitized remote error controls, notices in local suite
staging). Details: `warp-scribe/docs/adr/0007-windows-platform.md` and
`warp-scribe/docs/windows-parity.md`.

**Final implementation notes (2026-12-28).** Two design points changed after
the acceptance: the Windows trigger is now a `RegisterHotKey` toggle (default
`ctrl+shift+space`; no low-level Right Alt hook, no hold-to-talk, no AltGr
consumption by the app — see `warp-scribe/docs/windows-parity.md`), and the
per-app Inno Setup installer was retired; Windows installation, shortcuts and
uninstall go through `warp-installer`. The v0.1.55/v0.1.72 release evidence
and the app's privacy/security audit fixes live in the app repository.

Owner-assisted checks that were not independently re-run remain recorded
caveats: physical microphone/API dictation and hot-plug, real
Notepad/Edge/terminal AltGr/SendInput/focus/UIPI checks, real clipboard, SMTC
players/toasts/audible cues, tray clicks/menu/Explorer restart, overlay visual
click-through/non-activation/multi-monitor, installed autostart sign-in,
second-user DPAPI/ACL checks, and a separate clean VM/reboot. Checked todo
breakdown cards mean their automated implementation is complete, not that these
owner gates were waived. D1–D9 are accepted and the tag/release/pin work
completed (`v0.1.55`, `v0.1.72`; suite pin `v0.1.72`).
## Decisions — owner-accepted (D1–D9, 2026-12-17)

| ID | Decision | Accepted outcome | When / owner |
|---|---|---|---|
| D1 | Supported Windows baseline | Windows 11 x64 primary; no ARM64 in this slice | T41.1 / owner |
| D2 | Test environment | A real Windows desktop session with a microphone and audio output, a tray, at least one Chromium-based browser, Notepad and a terminal; a VM is useful for packaging only, not for focus/hook/audio claims | T41.1 / owner |
| D3 | Partial text and `live_preedit` | Partial text is overlay-only; final segments are typed with `SendInput` Unicode; `live_preedit` is unsupported/inert. No in-target TSF/preedit | T41.2 / T41.5, owner |
| D4 | Elevated (UIPI) windows and secure desktop | Warp Scribe runs unelevated; elevated targets, UAC prompts and lock screen are not injection targets. A lost target copies the remainder once to the clipboard; never inject blindly | T41.2 / owner |
| D5 | Media pause scope | Pause/resume Windows media sessions exposed through SMTC where reliable; leave players without a session alone and record the coverage limit. Device volume is never touched | T41.3 / owner |
| D6 | Retry action in notifications | Plain WinRT toast (no action advertised) plus tray/CLI Retry; the actions-unsupported fallback is recorded | T41.3 / T42.5, owner |
| D7 | Code signing / SmartScreen | Unsigned portable ZIP and suite installation, with a README note; no signing certificate supplied | T44/T45, owner |
| D8 | Installer scope | Portable ZIP always; per-app Inno Setup was retired after acceptance — Windows installation goes through `warp-installer` (suite bundle) | T44.2 / owner |
| D9 | Linux-only CLI surfaces | Shared commands keep their names, exit codes and JSON; `addon ...` and Hyprland-snippet commands are omitted or return a clear unsupported result on Windows | T41.5 / T45.1, owner |

Release numbering was settled at T45: `v0.1.55` and `v0.1.72` were published
with the Windows ZIP; the suite pins `v0.1.72`. The combined suite release
dispatch remains a separate owner decision.

## Scope

Target: single-user dictation on Windows with parity to Linux v0.1.42 where the
platform allows it — hold/toggle input, live final text insertion, focus safety,
clipboard fallback, History/re-paste, Settings, onboarding, doctor, CLI, tray,
non-focusing overlay, autostart, media, tones, notifications, protected key
storage and both binaries. Per-user install, no administrator rights, no import
of old `omarchy-scribe` data.

Out of scope for this slice: ARM64, MSI/Microsoft Store distribution, automatic
updates, macOS, new dictation features, local/alternative providers, in-target
TSF/preedit unless D3 changes, injecting into elevated windows or secure
desktop, and any change to Linux v0.1 behavior. The combined suite release and
its tag remain separately gated.

## What exists and what is Linux-only

| Area | Existing foundation | Windows gap |
|---|---|---|
| Settings, history, usage, provider, session, router, recovery | Headless `warp-scribe-core`, schema v1 JSON, tests and fakes; provider/session state machine is platform-neutral | Needs a Windows test gate and platform module split; no import and no old data |
| Capture | `SoundSource`/`CaptureBackend` seam in `audio.rs`, Linux `pw-record` backend | WASAPI capture, resampling to 16 kHz mono PCM16, device changes/errors, spool tests |
| Input/focus/clipboard | Token-checked fcitx5 addon, Hyprland snippet, wl-copy/wl-paste, foreground guard | Global Right Alt hook, AltGr coexistence, `SendInput` Unicode, foreground/own-window/UIPI guard, Win32 clipboard |
| Overlay | Non-focusing Wayland layer-shell overlay with 13 bands and watchdog | Topmost non-activating window, click-through, DPI/multi-monitor; raw Win32 fallback if GPUI cannot meet it |
| Tray | SNI tray via `ksni` | Notification-area icon/menu/tooltip/left-click, Retry/Resume, Explorer-restart handling |
| Media/tones/notifications | MPRIS over D-Bus; `pw-play` cues; D-Bus notifications with action | SMTC media, likely kit `alert`/PlaySoundW cues, WinRT toast and action feasibility |
| Lifecycle/IPC | XDG autostart, explicit quit, single-instance file lock, loopback token door, background mode | HKCU Run/Start Menu autostart, Windows single-instance/door primitive, cleanup without Unix signals |
| Key/data paths | `~/.warp/scribe` JSON/0600/spool; kit `paths::home()` already prefers `USERPROFILE` on Windows | ACL/DPAPI key protection, ACL private directory, trim XDG assumptions; data layout stays `%USERPROFILE%\.warp\scribe` |
| Reuse | `warpui-kit-platform` has Windows `USERPROFILE` paths, WinRT notifications and `PlaySoundW` helpers; other suite apps build on Windows | Use or wrap the helpers where parity matches; do not fabricate an addon equivalent |
| Packaging | App `.ico`, `build.rs` resource hook, GUI `windows_subsystem` attribute; suite Windows build/install scripts | `windows_skip = true`; release workflow is Linux-only; `build.ps1` stages one bin; `bundle-install.ps1` hardcodes the app list; no `.iss` |

Linux-only crates/modules that must be gated or replaced include fcitx5/D-Bus
plumbing (`zbus`), `ksni`, Wayland/layer-shell dependencies, MPRIS, PipeWire
commands, wl-clipboard, and XDG autostart. The Windows target must compile
without silently pulling Unix-only imports.

## Architecture (provisional until the T41 ADR)

1. **One core, platform backends.** Keep the dictation state machine, provider,
   history/usage, recovery and settings schema shared. Add `cfg(windows)`
   implementations behind the existing seams and gate Linux-only modules; do
   not fork the provider or transcript semantics. Task T42.1.
2. **Data and key protection.** The layout remains
   `%USERPROFILE%\.warp\scribe` through `warpui-kit-platform` (`settings.json`,
   `history.json`, `onboarding.json`, `api-key`, transient `recordings/`,
   door/lock files). Protect the key with DPAPI and an owner-only ACL (or the
   spike's equivalent); never put it in settings/logs. No old-app import.
   Task T42.2.
3. **Capture.** A WASAPI backend behind `SoundSource`/`CaptureBackend` supplies
   16 kHz mono PCM16 for the existing session/spool; it owns resampling and
   device-change/error handling. No successful-take audio is retained. Task
   T42.3.
4. **Input, focus and clipboard (the riskiest part).** A low-level keyboard
   hook detects Right Alt for hold-to-dictate without turning AltGr combinations
   into recordings. The T41 matrix must prove start/stop exactly once, correct
   Unicode output through `SendInput`, no self-retrigger from injected keys, and
   AltGr/layout coexistence. The foreground window is checked at start and
   before every insertion; Warp Scribe's own windows are never targets. A lost
   or non-injectable target copies the remainder once with a safe notice; no
   synthetic paste chord and no blind injection. Partials stay in the overlay;
   committed final segments are typed live under the D3 default. The mapping for
   `inject`, `hold_live` and `live_preedit` is recorded in T41.5. Task T42.4.
5. **Surfaces.** The notification-area tray carries phases, Start/Stop, History,
   Settings, Retry, Resume while held and Quit. The overlay is topmost,
   transparent, click-through and never activates; it keeps state language,
   timings, `show_popup`, `reduce_motion`, DPI and multi-monitor behavior. The
   main window keeps History/Settings/About; onboarding replaces fcitx5,
   Hyprland and addon steps with Windows microphone, key, privacy, background
   and autostart guidance. Tasks T43.1–T43.4.
6. **Media, tones and notifications.** SMTC supplies best-effort pause/resume;
   unpausable/no-session players are documented limits. Cues use the generated
   WAVs and a Windows playback path. Toasts never include transcript text or
   track titles/keys; the Retry action follows D6. Task T42.5.
7. **Lifecycle and IPC.** `warp-scribe.exe` is GUI-subsystem with no console;
   `warp-scribe-cli.exe` stays console. A single-instance lock and local token
   door let a second launch forward open/quit and let the CLI talk to the app.
   Explicit quit removes the overlay/tray/IPC state; close-to-tray follows the
   setting; autostart is a per-user HKCU Run entry (removed on uninstall/toggle)
   with `--background`. Tasks T42.6, T43.5.
8. **Packaging and suite.** Release a Windows ZIP with both exes, LICENSE/NOTICE
   and icon; add an optional Inno Setup script where useful. CI and the release
   workflow get a `windows-latest` job; Linux jobs and the fcitx5 addon job stay
   unchanged. Suite `build.ps1` stages all bins, `bundle-install.ps1` adds the
   Warp Scribe shortcut, docs list it and `windows_skip` is removed. Tasks
   T44.1–T44.5.

## Task breakdown

The T41–T45 cards in [todo.md](../tasks/todo.md) remain authoritative for
acceptance criteria; the checklists below are the same subtasks stored in those
cards. Sizes are rough and may be revised by T41.5.

### T41 — Windows viability spike

| ID | Subtask | Output / evidence | Size |
|---|---|---|---|
| T41.1 | Confirm the Windows target and test environment; build the throwaway spike harness and toolchain | Target version/architecture, harness output, prerequisites and CI feasibility | S |
| T41.2 | Prove the hold hook/AltGr coexistence, `SendInput` Unicode, focus/own-window/UIPI guard and insertion policy | Input section of the ADR; redacted matrix across Notepad, browser and terminal; D3/D4 outcomes | M |
| T41.3 | Prove WASAPI capture, SMTC media pause, cue playback and WinRT notifications/Retry feasibility | Capture/media/notification section of the ADR; coverage limits and fallbacks (D5/D6) | M |
| T41.4 | Prove the tray, topmost non-activating overlay/click-through/DPI, single instance/autostart and DPAPI/ACL key storage | Surface/lifecycle/key notes and capture evidence; chosen Win32/GPUI path | M |
| T41.5 | Write the ADR, confirm owner decisions D1–D9 and revise T42–T45 estimates | Accepted ADR; Linux gates still green; go/no-go recorded | S |

T41 must not change production app behavior beyond shared seams needed for the
spike; it needs the real Windows test environment in D2.

### T42 — Windows platform ports in the core

| ID | Subtask | Output / evidence | Size |
|---|---|---|---|
| T42.1 | Add the Windows module split/cfg gates for Unix-only dependencies and the initial Windows compile/test job | Windows target compiles; Linux unchanged; no Unix-only imports | M |
| T42.2 | Implement Windows data paths, ACL/DPAPI key storage, doctor/key/privacy checks and the no-import layout | Core key/path tests, ACL/DPAPI proof, doctor checks, no secret in output | M |
| T42.3 | Implement WASAPI capture with resampling/device-change handling behind the audio seams | Fake-device tests plus a live Windows capture; spool/privacy tests | M |
| T42.4 | Implement the input engine: hook state machine, `SendInput`, focus guard, clipboard fallback and setting mapping | Input/focus/clipboard tests and live matrix; D3 mapping documented | L |
| T42.5 | Implement SMTC media, cue playback and notifications with the approved fallbacks | Unit/integration tests; privacy checks; D5/D6 limits recorded | M |
| T42.6 | Add Windows single-instance/door/IPC and console CLI behaviour with the D9 platform-only command policy | CLI parity tests; no Unix-only runtime dependencies | M |
| T42.7 | Add fake-device/network tests, doctor expectations and the Windows CI/Linux regression gate for the core | Windows and Linux CI green; docs before T43 | M |

### T43 — Windows GUI surfaces and lifecycle

| ID | Subtask | Output / evidence | Size |
|---|---|---|---|
| T43.1 | Add the app Windows platform split and GPUI/Win32 host; compile the GUI and console bins | Both bins build on Windows without Linux-only modules; `windows_skip` still true | M |
| T43.2 | Build the notification-area tray with phases, menu actions, tooltip, left-click open and Explorer-restart handling | Tray probes and real-desktop check; no focus steal/secret leakage | M |
| T43.3 | Build the non-activating topmost overlay with click-through, DPI/multi-monitor, timings, `reduce_motion` and `show_popup` | Overlay tests and real captures; focus/position evidence | M |
| T43.4 | Port History, Settings, About and Windows onboarding (replacing fcitx5/Hyprland/addon steps); refocus-aware re-paste | UI probes; key handling; no import/old-data reads | M |
| T43.5 | Add background launch, second-launch forwarding, close-to-tray, explicit quit, console-free GUI and HKCU Run autostart | Lifecycle/autostart tests and clean smoke | M |
| T43.6 | Add Windows GUI/lifecycle probes and the real-desktop smoke pass; keep Linux gates green | Probe report, manual tray/overlay/focus evidence, Linux regression | M |

### T44 — Windows packaging and suite support

| ID | Subtask | Output / evidence | Size |
|---|---|---|---|
| T44.1 | Add the Windows app CI and release workflow job: both exes, version stamp, checksums and dry-run artifact path | Workflow dry run; checksummed Windows artifact; Linux jobs untouched | M |
| T44.2 | Package the portable ZIP (both exes, LICENSE/NOTICE, icon) and optional Inno Setup installer/settings seed | Clean-machine portable/installer run; D7/D8 decisions | M |
| T44.3 | Extend suite `build.ps1` for all bins and Warp Scribe; add its shortcut to `bundle-install.ps1`; update `README-windows.txt`; remove `windows_skip` | Suite Windows build/install/uninstall; Linux suite unchanged | M |
| T44.4 | Update suite README, local-setup, settings-schema/data layout and release notes for the Windows slice | Consistent docs/version facts; Linux-only addon boundary clear | S |
| T44.5 | Run workflow dry runs, clean-machine ZIP/installer checks, suite Windows assembly/install and Linux regressions | Checksums, install records, uninstall checks, green gates | M |

### T45 — Windows parity audit and release

| ID | Subtask | Output / evidence | Size |
|---|---|---|---|
| T45.1 | Build the Windows parity matrix against Linux v0.1 with tests/manual evidence or explicit owner-accepted exceptions | Parity table with D3–D6 exceptions; no silent gaps | M |
| T45.2 | Run the owner-assisted daily-use matrix on the real Windows desktop | Redacted pass/fail record: hold/AltGr, mixed language, focus fallback, History/re-paste, retry, media/tones/toasts, tray/overlay, autostart, clean install | L |
| T45.3 | Privacy/security/provenance audit of the Windows slice | Key protection, logs/notifications, spool, clipboard, no import, MIT notices, no secrets in evidence | M |
| T45.4 | Publish the owner-approved Windows app release/tag, pin the suite and verify the Windows suite artifact; run Linux regressions | Release link, checksums, suite pin/assembly, owner approval record; combined suite release separately gated | M |
| T45.5 | Record owner acceptance/sign-off, close the Windows cards, remove Windows-unsupported claims and archive evidence | Completed tasks and final parity/release record | S |

## Gates and dependency order

| Gate | After | Must be true to proceed |
|---|---|---|
| W0 | T41 | ADR accepted; D1–D9 settled; real Windows environment available; Linux gates green; go/no-go recorded |
| W1 | T42 | Windows core compiles and tests; live capture/hook/focus/clipboard proof; Linux regression gate |
| W2 | T43 | Both Windows bins run; real tray/overlay/lifecycle/focus smoke passes; Windows CI green |
| W3 | T44 | Clean-machine Windows ZIP/installer and suite Windows bundle install/uninstall; checksums; Linux suite green; no public Windows tag yet |
| W4 | T45 | Windows parity matrix and owner acceptance; privacy/provenance audit; Windows release/pin and Linux regression; combined suite release only with separate owner approval |

Order: T41.1 first; T41.2/T41.3/T41.4 may share the test machine; T41.5 closes
the spike. T42.2/T42.3/T42.5/T42.6 can proceed in parallel after T42.1 and the
relevant T41 outcomes; T42.4 needs T41.2; T42.7 closes the core gate. T43 is
blocked on T42; T43.2–T43.5 can proceed in parallel after T43.1; T43.6 closes
the GUI gate. T44.2/T44.3 can be prepared once T42/T43 decisions are known;
T44.1/T44.5 validate packaging. T45 follows T44; its audits may run in
parallel. No Windows app tag, suite pin or combined suite release is created
before W4 owner acceptance; the app release itself is T45.4. (W4 acceptance
was given 2026-12-17; the tags/pins followed — see Status.)

## Verification

Automated on both platforms (app and core):

```sh
cargo fmt --all --check
cargo fmt --all --manifest-path crates/warp-scribe-core/Cargo.toml --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets -p warp-scribe-core -- -D warnings
cargo test --locked
cargo test --locked -p warp-scribe-core
cargo build --locked --bins
python3 scripts/version.py check
```

The Windows runner adds the same gate over the Windows target/build; the Linux
runner keeps the fcitx5 addon CMake/CTest job, app/core tests and suite gates.
Tests use fakes for devices/network; no live key, microphone or network is
required in CI. An opt-in live smoke test may exist but is never part of the
automatic gate.

Manual matrix (owner-assisted, redacted pass/fail; never record transcript
contents, API keys, window titles or media output):

- Right Alt hold starts/stops once; AltGr+number/symbol combinations still type;
  mixed Turkish/English dictation lands at the cursor in Notepad, a browser and
  a terminal; toggle mode works.
- Focus changes, own windows, no-context targets, elevated/UIPI windows and
  secure desktop: no blind insertion; clipboard fallback copies once with notice.
- `auto`/`live`/`deferred`, `hold_live`, `live_preedit` (per D3), clipboard
  keep/restore labels, long/leading-dash text, no double insertion or lost take.
- History search/detail/copy/paste/delete/clear/usage and refocus-aware re-paste;
  failed retry and idempotence; media pause/resume and limits (D5); tones and
  notifications/fallback (D6).
- Tray phases/actions/Retry/Resume, overlay non-activation/click-through/DPI and
  multi-monitor, close-to-tray, explicit quit, second-launch forwarding,
  `--background`, autostart on/off and clean uninstall.
- Portability/install: portable ZIP run, optional installer, Start Menu shortcut,
  uninstall removes recorded paths while preserving `%USERPROFILE%\.warp`;
  no admin/UAC; no Windows addon/root installation.
- Key/data privacy: DPAPI/ACL protection, no key or transcript in logs,
  notifications or evidence, successful audio removed, old app data never read.

## Risks and fallbacks

| Risk | Handling |
|---|---|
| Right Alt vs AltGr conflict | T41.2 matrix first; hook state machine cancels on chords; if no reliable behavior exists, owner chooses toggle-only/alternative binding or defers instead of shipping broken AltGr |
| Elevated/UIPI targets, secure desktop | Treated as non-injectable; clipboard fallback and explicit docs; no elevation of Warp Scribe |
| GPUI Windows overlay/tray limitations | Use app-owned Win32 behind cfg; if neither GPUI nor Win32 meets non-activation/focus, stop at W2 and re-scope with the owner |
| In-target preedit/TSF | Not promised unless T41 proves it; D3 records the overlay-only difference or adds a scoped TSF task with owner approval |
| SMTC/notification coverage | Record per-app limits and approved fallbacks (D5/D6); never pause/restore blindly or put content in toasts |
| WASAPI device changes/latency | Device-change/error handling and tests; record Bluetooth/device-switch behavior; no retained success audio |
| Unsigned binaries / SmartScreen | D7 owner decision; README documents unsigned status; no unverified signing claims |
| No real Windows test environment | Was a planning risk; resolved when the owner provided the Windows 11 x64 test host. Do not fake live evidence; Linux v0.1.42 was current at planning time (today the suite pins `v0.1.72`) |
| Linux regressions | Shared cfg gates, Linux gates at every Windows gate, and untouched Linux-only modules |

## Outcome and remaining work

T41–T45 were implemented and committed on 2026-12-17 after the owner accepted
D1–D9 and the validations (W0–W4 gated as planned; see [todo.md](../tasks/todo.md)).
The Windows slice shipped in app tags `v0.1.55` (2026-12-17) and `v0.1.72`
(2026-12-22), both with the portable Windows ZIP; `suite.toml` pins `v0.1.72`
and suite `v0.2.231` pins it. The combined suite release dispatch remains a
separate owner decision.

Remaining recorded caveats are the owner-assisted/clean-environment checks
listed above (notably a separate clean VM/reboot and the live hardware matrix);
the todo cards T44.5 and T45.4 carry the final disposition. This plan is the
design and decision record; the app repository (`warp-scribe/docs/`) owns the
current Windows parity matrix.
