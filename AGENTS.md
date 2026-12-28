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

The Rust `warp-installer` binary (`tools/warp-installer`) is the one delivery
engine: setup, sync, changed-only app and plugin-package builds, packaging,
channel publish/update, install/uninstall, status, kit output, combined-suite
assembly, and the shared package registry (`~/.warp/packages.json`) with
`packages list/on/off` over channels, suite bundles, local builds and recorded
local plugins; installing never activates anything in Warp Station. App
repositories keep source, manifests and packaging assets, and call the reusable
workflows in this repository.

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
6. Windows process spawns route through `warpui-kit-platform`'s
   `process::hide_console` (`CREATE_NO_WINDOW`, `0x0800_0000`), so no console
   flashes and the apps share one definition; packaged exes hide it with the
   `windows_subsystem` cfg instead.

## Workspace, pins, toolchain

Three traps. First, cargo resolves the whole suite from the root `Cargo.toml`,
the `apps/*` member glob and the `[patch]` table, so an app checkout carries no
`[workspace]` table of its own on purpose. Second, pin the official crates.io
`gpui` and `gpui-kit` together in the root `[workspace.dependencies]`, and keep
`gpui_platform` in step in any app that uses it, or the linked build will not
resolve. Third, every app's `[profile.dev] debug` must
match this repo's root profile, or the shared graph compiles twice.

One [`Cargo.lock`](Cargo.lock) serves the kits and the linked apps; a linked app
build extends it locally, and that extension is not committed. Suite CI runs
without `--locked` for that reason, while the app repositories keep `--locked`
on their own lockfiles. [`.cargo/config.toml`](.cargo/config.toml) sends every
build to `.build/target`; `dist/`, `.build/` and `target/` are build output,
never edited by hand. [`rust-toolchain.toml`](rust-toolchain.toml) pins the
channel CI reads: patch releases flow, so bump the channel deliberately, in one
edit.

[`suite.toml`](suite.toml) is the pin table: the newest published kit tag, one
tag per app, and each configured plugin package source (`[plugins.<name>]`: a
`path` package in the suite checkout, `app` + `path` inside an app checkout, or
`repo` + `tag`). The suite line lives in [`version.toml`](version.toml) and
`scripts/meta/version.py` mirrors it into `suite.toml [suite].version` (kept
equal; the suite release tag `v<version>` and `suite assemble` use it). Each
app's `Cargo.toml` pins the kit tag it was built against and moves that pin when
it needs new kit API, so the pin table may name a newer kit than some apps carry
(the local `[patch]` build always uses `kits/`). App build knobs live in each
app's `app.toml`; [`scripts/meta/manifest.py`](scripts/meta/manifest.py) reads
both.

## Commands and gates

Use the package selector from the repo root; the app directory also works
because cargo walks up to the suite workspace. `cargo build -p <app>` needs
`warp-installer setup` to have linked that app; with no links the workspace
is kit-only, which is what CI builds.

```sh
cargo build -p warp-notes            # one linked app, against the local kits
cargo test -p warp-station -p warp-station-core
cargo test -p warpui-kit-core        # one kit, and the same for all seven
cargo fmt --all
```

One package selector links every test target that package owns: Warp Station's
`tests/*_probe.rs` are its probes, and `warp-station-core` runs its own tests;
iterate with `--test <probe>`, and read
[`build-times.md`](docs/agents/build-times.md) before treating a slow build as
normal.

`.github/workflows/suite-ci.yml` runs the suite gate: the pinned-kit-tag check,
`check-pins.py`, `version.py check`, `cargo fmt --all --check`,
`check-manifests.py`, `check-docs.py`, `check-residue.py`, `check-icons.py`,
`check-ui.py`, clippy with `-D warnings` and `cargo test` on the seven kit crates
and the `warp-installer` engine; each app's own `ci.yml` runs its fmt, clippy and
tests. Run the same gate locally for the crates you touched. Fix clippy instead
of silencing it; where a lint genuinely does not apply, use
`#[expect(clippy::..., reason = "...")]` on that one item. Run `cargo fmt --all`
to fix formatting. If `cargo` is missing, prepend `PATH="$HOME/.cargo/bin:$PATH"`.

## Cross-app contracts

The apps talk to each other across repositories, and these interfaces must move
together: land both sides in the same change window, then let the suite pin
table and each app's CI carry the pair. The full text is in
[`README.md#cross-app-contracts`](README.md#cross-app-contracts), which is the
only copy — this file keeps the index: the app registry, the Warp Agent
runtime/companion CLI and protocol-4 door, warp-flow's door, SnapIt settings,
the notes store, the Pomodoro native plugin, the per-user `~/.warp` layout, settings and caches,
the shared `ui.json`, and version facts.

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
(`packaging/linux/{*.desktop,icons}`, `packaging/windows/{*.ico,settings}`)
and its build knobs (`app.toml`). Its `ci.yml` and `release.yml` are thin calls
to `.github/workflows/app-ci.yml` and `app-release.yml`; they no longer contain
packaging logic. The shared engine owns the build and packages: Linux tarball,
Windows portable ZIP. Windows installation, shortcuts and uninstall go through
`warp-installer`; single-app Windows releases ship no setup exe. The
reusable app release checks out this repository at `main` and runs
`warp-installer build --standalone`. The combined release
(`suite-release.yml`) builds the engine and every configured plugin package
supported on each platform, then runs `warp-installer suite assemble` over the
pinned app releases without rebuilding them. Kit output is
`warp-installer kit build`; team publication/update is `warp-installer channel publish`
and `warp-installer update`. Channels record allowed platforms (new channels
default to the current host; publish/update refuse a mismatched host), and
each suite release carries standalone `warp-installer` binaries for clean team machines.
The scripts under `scripts/deploy/` are bootstrap
shims for the combined bundle; `warp-installer` performs placement, registration,
shortcuts and the recorded uninstall. Keep the desktop entry's
`Exec=__WARP_SUITE_BIN__/...` placeholder; the build resolves it at install
time. The internal channel repository URL is local configuration
(`~/.warp/channels.json`), never committed here.

Agents drive all of this through `warp-installer`, never by hand:
[`docs/agents/delivery.md`](docs/agents/delivery.md) maps an intent (inner
loop, package, publish, install, update) to the exact command, states the
change-detection contract, and lists when the engine may skip a build.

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
| Build, package, publish, install | [`delivery.md`](docs/agents/delivery.md) |
| A version bump, a release | [`versioning.md`](docs/agents/versioning.md) |
| A slow build | [`build-times.md`](docs/agents/build-times.md) |
| Cloning, links, app checkouts | [`local-setup.md`](docs/agents/local-setup.md) |
| Where a document belongs | [`doc-layout.md`](docs/agents/doc-layout.md) |
| A kit shape | [`kits/README.md`](kits/README.md) |
| Build, deploy, contracts | [`README.md`](README.md) |
| Issues, triage, domain | [`issue-tracker.md`](docs/agents/issue-tracker.md), [`triage-labels.md`](docs/agents/triage-labels.md), [`domain.md`](docs/agents/domain.md), `GLOSSARY.md` |
