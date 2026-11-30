# warp-suite — agent instructions

This is the entry point for any agent working in this repo. Read it first, then
the app's own `AGENTS.md` when the work is in one app (it wins over this file
for app-specific facts), then the deep guides in `docs/agents/`.

## What this repo is

warp-suite is the kit and release repository: the shared `warpui-kit-*` crates
live under `kits/`, and each app lives in its own repository, pins a kit tag and
repeats the kit pins in its own manifest. Locally `apps/<name>` is a symlink to
the sibling checkout, and the root workspace builds the kits plus whatever apps
are linked. The app table, the repositories and the tags are in
[`README.md`](README.md) and [`suite.toml`](suite.toml).

## Before you edit

1. Read the app repository's `AGENTS.md` when the work is in one app; it wins
   over this file for app-specific facts.
2. Read the root [`Cargo.toml`](Cargo.toml), [`Cargo.lock`](Cargo.lock) and the
   touched crate's `Cargo.toml` before adding a dependency.
3. For a gpui or gpui-kit API you are not certain about, read the pinned
   registry source first; do not guess GPUI from general Rust or web UI
   knowledge.
4. Reuse the shared kit crates instead of writing a second version of a shape.
5. The working tree is often dirty. Never revert or reformat unrelated changes,
   and stage only the paths your task touched — never `git add -A`.
6. Windows process spawns use `CREATE_NO_WINDOW` (`0x0800_0000`), so no console
   flashes; packaged exes hide it with the `windows_subsystem` cfg instead.

## Workspace, pins, toolchain

Three traps. First, cargo resolves the whole suite from the root `Cargo.toml`,
the `apps/*` member glob and the `[patch]` table, so an app checkout carries no
`[workspace]` table of its own on purpose. Second, pin `gpui` (`gpui-pre`),
`gpui-pre-platform` where an app uses it, and `gpui-kit` together in the root
`[workspace.dependencies]`, or the linked build will not resolve; the crates.io
`gpui` is stale, never add it. Third, every app's `[profile.dev] debug` must
match this repo's root profile, or the shared graph compiles twice.

One [`Cargo.lock`](Cargo.lock) serves the kits and the linked apps; a linked app
build extends it locally, and that extension is not committed. Suite CI runs
without `--locked` for that reason, while the app repositories keep `--locked`
on their own lockfiles. [`.cargo/config.toml`](.cargo/config.toml) sends every
build to `.build/target`; `dist/`, `.build/` and `target/` are build output,
never edited by hand. [`rust-toolchain.toml`](rust-toolchain.toml) pins the
channel CI reads: patch releases flow, so bump the channel deliberately, in one
edit.

[`suite.toml`](suite.toml) is the pin table: the newest published kit tag and
one tag per app. Each app's `Cargo.toml` pins the kit tag it was built against
and moves that pin when it needs new kit API, so the pin table may name a newer
kit than some apps carry (the local `[patch]` build always uses `kits/`). App
build knobs live in each app's `app.toml`;
[`scripts/meta/manifest.py`](scripts/meta/manifest.py) reads both.

## Commands and gates

Use the package selector from the repo root; the app directory also works
because cargo walks up to the suite workspace. `cargo build -p <app>` needs
`scripts/dev/link-apps.sh` to have linked that app; with no links the workspace
is kit-only, which is what CI builds.

```sh
cargo build -p warp-notes            # one linked app, against the local kits
cargo test -p warp-station -p warp-station-core
cargo test -p warpui-kit-core        # one kit, and the same for all seven
cargo fmt --all
```

One package selector links every test target that package owns (Warp Station
has 28 probes, plus 3 in `warp-station-core`): iterate with `--test <probe>`,
and read [`build-times.md`](docs/agents/build-times.md) before treating a slow
build as normal.

`cargo fmt --all --check`, clippy with `-D warnings` on the seven kit crates and
`cargo test` on them are what `.github/workflows/suite-ci.yml` runs, along with
the manifest, documentation and icon checks; each app's own `ci.yml` runs its fmt,
clippy and tests. Run the same gate locally for the crates you touched. Fix
clippy instead of silencing it; where a lint genuinely does not apply, use
`#[expect(clippy::..., reason = "...")]` on that one item. Run `cargo fmt --all`
to fix formatting. If `cargo` is missing, prepend `PATH="$HOME/.cargo/bin:$PATH"`.

## Cross-app contracts

The apps talk to each other across repositories, and these interfaces must move
together: land both sides in the same change window, then let the suite pin
table and each app's CI carry the pair. The full text is in
[`README.md#cross-app-contracts`](README.md#cross-app-contracts), which is the
only copy — this file keeps the index: the two doors, SnapIt settings, the notes
store, Pomodoro, the per-user `~/.warp` layout, settings and caches, the shared
`ui.json`, version facts, and the Android bridge. The Android IME and its bridge
live in their own repository, with their own `AGENTS.md`, Gradle build and CI:
the suite never builds them, and they are never a member of this workspace or a
line in `suite.toml`.

## GPUI Kit app conventions

Most of this belongs to `warpui_kit_core`: startup and keybinding order, motion,
text surfaces, keyboard navigation, theme, assets, paths and logging are the
subject of [`design-system.md`](docs/agents/design-system.md) and
[`gpui-app-recipe.md`](docs/agents/gpui-app-recipe.md). Two rules live only
here:

- Stateful kit components own their state in `Entity<State>`; render from the
  entity and mutate through events, and `cx.notify()` when the UI must show a
  change. A panel over a scrim needs `.occlude()` and a mouse-down handler that
  stops propagation. Render paths hold no `unwrap`.
- A long-lived OS child needs a killer from `cx.on_app_quit`; dropping a
  `std::process::Child` leaves it running. This gpui rev does not service
  cross-thread channel wakeups on foreground tasks: poll on a
  `background_executor().timer(..)` or drain on a timer where that matters.

## Testing and captures

UI integration tests are headless probes: `tests/<name>_probe.rs` with
`#[gpui_kit::gpui::test]` (or `#[gpui::test]`), `TestAppContext` /
`VisualTestContext`, real views through the `lib.rs` boundary. A probe that
writes shared state runs under a scratch `HOME`. The skeleton, the import trap,
the env hooks and the capture recipe are in
[`docs/agents/testing-and-captures.md`](docs/agents/testing-and-captures.md).

## Packaging and release

Each app repository owns its packaging assets
(`packaging/linux/{*.desktop,icons}`, `packaging/windows/{*.ico,*.iss,settings}`)
and its `release` workflow: Linux tarball, Windows portable zip and, where a
`.iss` exists, the Inno Setup installer. warp-suite owns the kit build
([`kit-build.sh`](scripts/build/kit-build.sh)), the suite assembler and the
install scripts: [`build.sh`](scripts/build/build.sh) and
[`build.ps1`](scripts/build/build.ps1) build the linked workspace, and
[`scripts/deploy/`](scripts/deploy/) installs the result. Keep the desktop
entry's `Exec=__WARP_SUITE_BIN__/...` placeholder; the build resolves it at
install time.

## Docs map

Read the entry your change lands in; plans go to `plans/<topic>.md` in the
repository the work belongs to (`plans/` here is suite-level) and are deleted
when the work lands. A new app starts at
[`local-setup.md#adding-an-app`](docs/agents/local-setup.md#adding-an-app).

| Change | Guide |
|---|---|
| UI, palette, type, scale, motion, text, keyboard | [`design-system.md`](docs/agents/design-system.md) |
| A new GPUI app | [`gpui-app-recipe.md`](docs/agents/gpui-app-recipe.md) |
| Tests, probes, a capture | [`testing-and-captures.md`](docs/agents/testing-and-captures.md) |
| Settings, a cache, an import | [`settings-schema.md`](docs/agents/settings-schema.md) |
| A version bump, a release | [`versioning.md`](docs/agents/versioning.md) |
| A slow build | [`build-times.md`](docs/agents/build-times.md) |
| Cloning, links, app checkouts | [`local-setup.md`](docs/agents/local-setup.md) |
| Where a document belongs | [`doc-layout.md`](docs/agents/doc-layout.md) |
| A kit shape | [`kits/README.md`](kits/README.md) |
| Build, deploy, contracts | [`README.md`](README.md) |
| Issues, triage, domain | [`issue-tracker.md`](docs/agents/issue-tracker.md), [`triage-labels.md`](docs/agents/triage-labels.md), [`domain.md`](docs/agents/domain.md), `GLOSSARY.md` |
| The Android IME and bridge | [warp-android-scribe](https://github.com/enginkirmaci/warp-android-scribe) |

