# warp-installer

The delivery engine for warp-suite: clone and sync app and pinned plugin
checkouts, build and install payloads, publish and update team channels, and
assemble releases.

Run `warp-installer --help` for the command list grouped by workflow (develop,
release, publish, install), and `warp-installer --version` for the engine line.
Run suite commands from a warp-suite checkout, or pass `--root DIR` to point at
one. The agent-facing intent-to-command map, the change-detection contract and
the safety rules are in
[`docs/agents/delivery.md`](../../docs/agents/delivery.md).

## Setup and sync

```sh
warp-installer setup  # Clone missing repositories and link app/plugin checkouts.
warp-installer setup --check  # Check app links and setup state without changing anything.
warp-installer setup --dry-run  # Show setup operations without applying them.
warp-installer sync  # Fast-forward the suite, apps and pinned plugin checkouts on main.
warp-installer sync --app warp-notes  # Fast-forward only Warp Notes.
warp-installer sync --plugin pomodoro  # Fast-forward one pinned plugin checkout.
warp-installer sync --app warp-notes --check  # Check Warp Notes for updates without modifying the checkout.
warp-installer sync --dry-run  # Show sync operations without updating checkouts.
```

`setup` clones missing app repositories and repository-pinned plugin checkouts,
links them under `apps/` and `plugins/`, and repairs app target and kit links.
`sync` fast-forwards the warp-suite checkout itself and then every linked app
and repository-pinned plugin checkout on `main`; `--app` and `--plugin` narrow
the run to the named entries. It never merges, rebases, resets or stashes, and
leaves diverged or dirty trees alone. Local `path` plugin packages are part of
the suite checkout and have no separate checkout to sync.

## Builds and changed-only builds

```sh
warp-installer build --app warp-notes  # One app: payload and archive under dist/<platform>/<app>/.
warp-installer build --plugin pomodoro  # One plugin package under dist/<platform>/plugins/<id>/.
warp-installer build --changed --dry-run  # Report what would rebuild; build nothing.
warp-installer build --changed  # Build only apps and plugins whose fingerprint changed.
warp-installer build --standalone --root ../warp-notes  # One app's release asset, in its own repository.
```

`build --changed` keeps one fingerprint per app and plugin in
`.build/warp-suite-build.json` and skips a package whose fingerprint and
archive already agree. An app fingerprint covers the app commit and dirty state, the
workspace config with the suite version normalized out, the kit crates that app
compiles (manifest versions included), the toolchain, `app.toml`, the platform
and the engine's `FINGERPRINT_VERSION`. The suite's version line and
`Cargo.lock` are deliberately not inputs, so a docs-only commit rebuilds
nothing. `--dry-run` prints `would build` or `unchanged` without starting
cargo. A plugin fingerprint covers the package contents and `plugin.json`
metadata, the platform and the plugin packaging version instead of a
repository commit; configured plugin sources live in `[plugins.<name>]` in
`suite.toml` (see `docs/agents/delivery.md`).

## Local build and install

```sh
warp-installer install --local --build --app warp-notes  # Build Warp Notes without an archive and install it locally.
warp-installer install --local --build  # Build and install every locally supported app without archives.
warp-installer install --local --app warp-notes  # Install an already-built Warp Notes payload without rebuilding.
```

`install --local --build` builds the selected suite apps as payload-only (no
`.tar.gz`/`.zip` archive) and installs them for the current user with their
desktop entries, icons and `share/` files. Dirty and untracked app checkouts
are allowed by default. `--app` narrows the selection, and `--dry-run` previews
an install. Passing a payload whose digest matches the installed state is
skipped instead of reported as `updated`. Plain `warp-installer build` still
writes archives for channel and release use and requires clean checkouts unless
`--allow-dirty` is passed.

## Running apps and CLIs

`install`, `update` and `uninstall` replace or remove the binaries of the
selected apps. Before they write or delete anything, they look for suite apps
and their CLI companions (`warp-agent-cli`, `warp-flow-cli`, `warp-scribe-cli`,
…) that are running from those files, or from a dev build of the same binary.
Each process is printed and the engine asks
`Close these running suite apps/CLIs and continue? [y/N]`. Answering no (or
Enter) aborts before any file or state is changed. Answering yes closes the
processes — SIGTERM then SIGKILL on Linux, `taskkill` then `taskkill /F` on
Windows — waits for them to exit and then continues. `--yes` (`-y`) approves
closing without asking, which is also the only way to proceed from a
non-interactive session (a script or an agent) while such processes run.
`--dry-run` never closes anything.

## Kit output and versions

```sh
warp-installer kit build  # Snapshot the kits into dist/kits/.
```

`kit build` writes `dist/kits/warp-suite-kits-<kit version>.tar.gz`, a
`kits.toml` recording the kit line's commit, tag and per-crate versions, and
`SHA256SUMS`. The snapshot is named by the kit line (`version.toml [kit]`), not
by the suite version. Versions move only through
`python3 scripts/meta/version.py bump-kit` (changed crates plus the kit line)
and `bump-engine` (the engine line); see
[`docs/agents/versioning.md`](../../docs/agents/versioning.md).

## Channel and update

```sh
warp-installer channel list  # Show configured channels, branches and allowed platforms.
warp-installer channel set team <repo> --branch main --default --platform windows-x64  # Save team as a channel that accepts Windows publishes.
warp-installer channel default team  # Set team as the default channel.
warp-installer channel publish team --app warp-scribe  # Publish changed Warp Scribe artifacts to team.
warp-installer channel publish team --local  # Publish local dist payloads without syncing or building.
warp-installer channel publish team --dry-run  # Show what would be published to team without pushing.
warp-installer update --channel team  # Install team artifacts that differ from the installed state.
warp-installer update --channel team --dry-run  # Show what would be fetched and installed without changing anything.
```

`channel set` saves a named channel repository. New channels default to the
current host platform, and `--platform` lists the platforms allowed to publish
to that channel. `channel publish` syncs and publishes only changed apps,
reusing an artifact whose fingerprint still matches the manifest, and refuses to
run on a platform the channel does not allow. `update` fetches and installs
artifacts whose digest differs from the installed state on a team machine.

`channel publish --local` packages the payloads that local builds already
produced under `dist/<platform>/<app>/` and publishes them without syncing or
building. It accepts dirty and non-`main` checkouts, reads the checkout only
for the facts a manifest entry needs, and reuses a payload whose bytes are
unchanged. Only the channel repository is contacted, so it works when the app
origins are unreachable.

## Inspect

```sh
warp-installer --version  # The engine line, not the suite version.
warp-installer status  # Host platform, configured channels, managed installs.
warp-installer list  # The ~/.warp/apps.json registry this engine owns.
warp-installer doctor  # Fail when a registered path is missing.
```
