# Warp Scribe — final T39/T40 candidate evidence and owner acceptance packet

Status: **T39 accepted and T40 app release/suite pin complete (2026-12-16)** —
historical record. The T39/T40 release was **Warp Scribe 0.1.42**, tag
[`v0.1.42`](https://github.com/enginkirmaci/warp-scribe/releases/tag/v0.1.42),
commit `b34792fd7c6f69e810a8271f2bc174767522c811`. The owner's 2026-12-16
direction removed the old `omarchy-scribe` import/migration completely, added
the five-second overlay watchdog, and instructed completion of T39/T40. The
combined suite release dispatch remains a separate owner decision and was not
dispatched. **Current state (2026-12-28):** the app's current release is
`0.1.72` and `suite.toml` pins `v0.1.72`; `v0.1.55` and `v0.1.72` publish the
Windows portable ZIP (the T41–T45 follow-on, owner-accepted 2026-12-17). This
packet's evidence remains the 2026-12-16 record.

This file is the final evidence and acceptance record. The detailed inventory
is in [warp-scribe-parity.md](warp-scribe-parity.md); task state is in
[todo.md](todo.md); the design and gate record is in
[../plans/warp-scribe.md](../plans/warp-scribe.md).

## Owner decision and acceptance (2026-12-16)

The owner reported the 0.1.37 live passes (Right Alt mixed Turkish/English
dictation, media pause/resume + transcription, History, Settings) and reviewed
the UI artifacts. The fixes and later re-tests are recorded below. The owner
passed all six 0.1.40 follow-up checks:

1. short live dictation shows larger live text;
2. a long live take wraps to two lines without overflowing;
3. the 13-band display remains visible in the heading row;
4. the Hyprland titlebar shows only X;
5. X leaves the app in the tray;
6. Close to tray off still exits the app.

Earlier, the owner's 0.1.38 re-test passed 8 of 9 checklist items (dictation,
rounded overlay, tray menu, X quit with close-to-tray off, focus safety, History
Paste, failed Retry/notification/tones, real-key verification) and found the
two titlebar defects fixed in `ffcca95`; the larger live-overlay text was fixed
in `80bdd9d`. The owner also confirmed removing the old `omarchy-scribe`
install/data.

The owner then directed, in the session of 2026-12-16: remove the
`omarchy-scribe` import completely (no such feature ships), add the five-second
overlay watchdog, and then complete T39/T40. This is recorded as the T39
acceptance and the T40 approval for the app tag/release and suite pin. It does
not approve dispatching the combined suite release.

### Accepted T39 owner-assisted exceptions

These matrix lines were not separately exercised and are accepted exceptions,
not claimed passes:

- T04 full live GTK4/XWayland/Chromium/Qt/held-Right-Alt matrix;
- T05 live test-snippet logging/AltGr/reload-mid-hold;
- T06 full live insertion matrix under the approved Option A;
- T07 literal typing/pointer/multi-monitor/re-raise;
- T23 real login/SNI-host restart;
- T24 primary-display/click-through live checks;
- T29 separate `doctor --online` CLI run (the owner verified the key via the
  Settings route);
- T32 fresh-HOME live setup walkthrough.

O2 old-install migration is removed, not waived. All evidence that was actually
run is recorded below and in the parity record. No transcript contents, API
keys, window titles or `media status --json` output are included in this packet.

## Final release identity

| Item | Value |
|---|---|
| Final app tree | `/mnt/disk2/Developments/warp-scribe`, HEAD `b34792fd7c6f69e810a8271f2bc174767522c811` (`fix(release): make the support-line channel test build-channel aware`), clean |
| Version | `0.1.42` in `Cargo.toml`, `crates/warp-scribe-core/Cargo.toml` and `version.toml` |
| Feature commit | `f395cc3` (`release: v0.1.41 with no old-app import and a five-second overlay watchdog`): T11 importer removed and watchdog added; 131 app tests, 426 core + 3 ignored; CI `49821924438` green |
| Release-test fix | `b34792f`: the support-line probe now matches the channel the build was compiled with (`stable` under the release workflow, `dev` locally) instead of assuming `dev`; docs version stamps updated to 0.1.42 |
| Aborted 0.1.41 attempt | Tag `v0.1.41` (commit `f395cc3`) triggered release run `49822830038`, which failed only at `about_lists_installed_siblings_copies_version_and_opens_the_mit_license` (`... · stable` vs expected `dev`). No GitHub release was created; the tag was deleted and superseded by 0.1.42. |
| GitHub release | https://github.com/enginkirmaci/warp-scribe/releases/tag/v0.1.42 (release run `49825477010`, Linux job success) |
| Release asset | `warp-scribe-0.1.42-linux.tar.gz`, 23,700,686 bytes, SHA256 `10ee65808c183e9598052a9f1937b0e281366d3443d8aba1376a838219d8a2fd` |
| Release checksums | `SHA256SUMS`, 98 bytes, digest `sha256:dd339a96befbf3cf5d355f0093d05be7ddcc87e9187cca48d59f3c7d3647d2f5`; `sha256sum -c` verified |
| Release support line | `Warp Scribe 0.1.42 (b34792f) · stable` (both binaries from the downloaded release) |
| Local staged candidate | `warp-scribe-0.1.42-linux.tar.gz`, 23,703,174 bytes, SHA256 `4fc83b25a2d311d70f78863f66a53af53e7d85874dafdfba72bf2e91737ea503`; support line `... · dev` |
| Suite fixture (local candidate) | App-only 0.1.42 fixture bundle `warp-suite-0.2.132-linux.tar.gz` SHA256 `3ab81cd7f857a5e1dae572ac6c0cff8b4fe4ccff7031f395cf2e06fdafa819c4` |
| Suite fixture (published asset, owner install) | App-only bundle SHA256 `2e51c433f928b78ef62ed5ab158673000420fac83e85eb8c379379eefe4fba39`; its addon subtree was removed before the owner install so the already-loaded addon payload stayed untouched |
| Suite pin | `warp-suite` commit `1ce3fc8bf5cf11df3face8f5ef5d95adc3f463a8`, `[apps.warp-scribe] repo = "enginkirmaci/warp-scribe" tag = "v0.1.42"`; suite release line `0.2.132`, kit pin `kits-v0.2.193`, workspace version after the hook `0.2.196`; current suite pin (2026-12-22) is `v0.1.72` |
| Owner account | 0.1.42 app files installed (`~/.local/bin/warp-scribe`, `warp-scribe-cli`, desktop entry, icons, `share/warp-scribe` licences); 69-path suite record; loaded fcitx5 payload unchanged; old 0.1.40 process stopped, new 0.1.42 running tray-only (pid 549183); phase idle, addon loaded |
| Older live evidence | 0.1.38 commit `f81e4b9`, 0.1.39 `ffcca95`, 0.1.40 `80bdd9d`; earlier candidates are historical |

## Verification evidence

1. **Local app gate at final tree.** At `b34792f`, fmt (app/core), clippy
   `-D warnings` (app/core), `cargo test --locked` (**131 app tests**),
   `cargo test --locked -p warp-scribe-core` (**426 passed, 3 opt-in live tests
   ignored**), `cargo build --locked --bins`, and `scripts/version.py check`
   passed. The support-line test was also run with the release workflow's
   stamped `stable` facts and passed.
2. **CI.** Run `49824742487` on `b34792f` completed success on attempt 2:
   Linux Rust gate success; fcitx5 addon success after rerunning a transient
   `packages.microsoft.com` apt 403 in the first attempt. Run `49821924438` on
   `f395cc3` had already passed the same gate. Release run `49825477010`
   completed success (gate, stage, checksum/upload, GitHub release).
3. **Import removal.** The core `import` module, `tests/import.rs`, all import
   fixtures, `OldPaths`/`Paths.old`/`import_report_file`, `control::prepare`'s
   import flag, the import report in onboarding/Diagnostics and `config path`,
   and the direct `toml`/`toml_edit` dependencies are gone. No old
   `omarchy-scribe` path is read; the old install/data was removed by the owner;
   `~/.warp/scribe/import-omarchy-scribe.json` was deleted during the 0.1.42
   owner install. Probes assert old data is ignored and no import surface is
   rendered, and `config path` prints exactly five lines.
4. **Overlay watchdog.** `host::OVERLAY_WATCHDOG = 5 s`; the recording session
   heartbeats via `CoreUpdate::Heartbeat` every 2 s. An active card with no
   report for 5 s hides (clearing partial, bands and level); a fresh report
   restores it. Probes
   `the_overlay_watchdog_hides_an_overdue_active_card_until_the_core_reports_again`
   and `quiet_recording_heartbeats_keep_the_active_overlay_alive` pass, plus
   the AppEffects heartbeat assertion.
5. **Release asset.** `sha256sum -c SHA256SUMS` passed on the downloaded
   `v0.1.42` assets. The tarball contains both ELF binaries, desktop entry,
   hicolor icons (16–512 px + scalable), `share/warp-scribe/fcitx5` payload,
   root `LICENSE`/`NOTICE` and `share/warp-scribe` licences; both binaries print
   `Warp Scribe 0.1.42 (b34792f) · stable`. There is no Windows asset in
   `v0.1.42` (the Windows slice first ships in `v0.1.55`; see
   [../plans/warp-scribe-windows.md](../plans/warp-scribe-windows.md)).
6. **Suite fixture (T39 gate).** The app-only fixture assembled from the local
   0.1.42 candidate; in a scratch HOME it installed 16 files, a second install
   produced an identical record and hashes, its addon dry-run located
   `$XDG_DATA_HOME/warp-scribe/fcitx5` (`payload.source = data_home`), and
   uninstall removed every recorded file while preserving a `~/.warp/scribe`
   marker.
7. **Pinned suite build.** At the pinned pin: `cargo build -p warp-scribe` from
   the linked suite completed (debug binaries built); `build.sh --app
   warp-scribe` completed and staged both binaries, desktop entry, icons and the
   fcitx5 payload (local workspace version 0.2.195, dirty local tree). Suite
   meta checks passed for pins (7 apps), manifests (7 members) and icons;
   `check-docs.py` reports only the pre-existing `apps/warp-notes/AGENTS.md`
   `javascript:` link when app links are present (CI has no app links).
   `tests/test_release_tooling.py`: 12 passed, 1 skipped (`build.ps1` needs
   `pwsh`).
8. **Full pinned suite assembly (T40).** `suite-assemble.sh --version 0.2.132`
   over all pinned releases produced:
   - `linux/warp-suite-0.2.132-linux.tar.gz` 138,485,771 bytes, SHA256
     `b333ea4accba0cd5987e2e77d8320403846bef00128469c124218b472067f9e1`;
   - `windows/warp-suite-0.2.132-windows-x64.zip` 80,785,086 bytes, SHA256
     `23480ae71abf1a893e85a07ab1735be377578039074591f34f2a245eb9cbf036`;
   - `SHA256SUMS` verified. The Linux bundle includes both Warp Scribe binaries,
     desktop entry, icons, `share/warp-scribe/fcitx5/{libwarp_scribe_commit.so,warp_scribe_commit.conf}`
     and licences; `REVISIONS.txt` names `app warp-scribe v0.1.42` alongside the
     other pins. The Windows ZIP contains no Warp Scribe entry.
9. **Clean pinned bundle install/uninstall.** In a fresh scratch HOME the
   pinned suite bundle installed 69 files twice with identical records and
   hashes; installed Warp Scribe and CLI printed the stable 0.1.42 line;
   `config path` had five lines; the addon dry-run located the payload under
   `$XDG_DATA_HOME/warp-scribe/fcitx5`; uninstall removed all 69 recorded files
   and preserved a marker under `~/.warp/scribe`.
10. **Owner account install.** The app-only fixture from the published asset
    was installed over the previous 0.1.40 app files: 69 recorded paths, the
    other 55 files' checksums unchanged, both binaries print the stable line,
    phase idle and addon loaded after relaunch. The loaded addon payload was
    untouched. The obsolete import report was removed; no import surface or
    path remains.
11. **Provenance/licence audit.** App/addon `LICENSE` files are MIT and
    `NOTICE` retains the old MIT provenance. No GPL code/assets/docs were
    copied. No old QML/icon assets remain; old-name references in production are
    provenance statements only. No production Hyprland IPC/`hyprctl` calls.
    The old repository stayed clean at `2ffc0df`; the old tree's earlier
    15-file manifest digest
    `160fbc7d496cd59c0ac5c261431a3b5d6ecd9cdd228bc21c8de2bcfa77f4b17b`
    was verified while present and the owner removed the old install/data on
    2026-12-16.
12. **Final T39/T40 records.** `tasks/todo.md` marks Checkpoint F, T39 and T40
    complete; the T11 card carries the owner-retirement note; Checkpoints A–F
    are checked. `tasks/warp-scribe-parity.md` records the owner decision,
    accepted exceptions and final dispositions. Suite CI run `49827532071` on
    pin commit `1ce3fc8b` completed success.

## Release gate status

- **T39:** accepted by the owner's 2026-12-16 direction. T24 watchdog closed by
  implementation; T11 importer removed; remaining differences and matrix
  exceptions recorded in `plans/warp-scribe.md` §8 and the parity record.
- **Checkpoint F:** passed before the T40 tag/pin.
- **T40:** app tag/release published and verified; suite pin committed; pinned
  suite build/assembly/clean-home install verification passed. **Combined suite
  release dispatch: not authorized separately and not done.**
