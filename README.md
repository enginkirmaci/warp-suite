# warp-suite

The kit and release repository for Engin's connected apps. The seven
`warpui-kit-*` crates live under `kits/`; every app lives in its own repository
and pins a kit tag. warp-suite owns the shared kits, the pin table and the one
delivery engine: the `warp-installer` binary does setup, sync, changed-only
builds and packaging for apps and plugin packages, team-channel publish/update,
package install/remove (`packages list/on/off`), install/uninstall and the
combined suite assembly. App repositories keep their source, manifests and
packaging assets, and call reusable CI and release workflows from this
repository.

## The suite

Currently in the suite:

| App | Repository | What it is |
|---|---|---|
| warp-station | [warp-station](https://github.com/enginkirmaci/warp-station) | Repository workbench (Rust/GPUI) |
| warp-agent | [warp-agent](https://github.com/enginkirmaci/warp-agent) | Headless runtime + `warp-agent-cli` and a GPUI chat client; owns the protocol-4 door (Rust/GPUI) |
| warp-snapit | [warp-snapit](https://github.com/enginkirmaci/warp-snapit) | Rust port of the SnapIt zone snapper (Windows-only, portable zip) |
| warp-flow | [warp-flow](https://github.com/enginkirmaci/warp-flow) | Workflow engine — a request to merged code through harness sessions on Warp Agent's CLI-owned runtime (Rust/GPUI) |
| warp-notes | [warp-notes](https://github.com/enginkirmaci/warp-notes) | Per-repo markdown notes with a live editor (Rust/GPUI) |
| warp-scribe | [warp-scribe](https://github.com/enginkirmaci/warp-scribe) | Tray-first dictation at the cursor with a live overlay, History, Settings and (Linux) an fcitx5 addon (Rust/GPUI); its Windows slice (GUI + console client, native Windows backends) ships in the pinned release |

Pomodoro is no longer a separate app: it is the first-party native
`plugin:pomodoro` package, built from the Station checkout's
`plugins/pomodoro` Cargo crate and loaded by Warp Station.

The C#/.NET SnapIt repo ([enginkirmaci/SnapIt](https://github.com/enginkirmaci/SnapIt))
stays excluded — the Rust port above is the suite's zone snapper.
See [Adding an app](#adding-an-app).

## Screenshots

The apps running with sample data:

**Warp Station** — the repository workbench, with the repository rail and a
split Changes diff.

![Warp Station](docs/screenshots/warp-station.png)

**Warp Agent** — an agent chat answering from the open repository.

![Warp Agent](docs/screenshots/warp-agent.png)

**Warp Flow** — a running `session-refresh` run, its step-by-task matrix, and
the runs board.

![Warp Flow](docs/screenshots/warp-flow.png)

**Warp Notes** — the live editor rendering a design note, with its properties
and a highlighted code block.

![Warp Notes](docs/screenshots/warp-notes.png)

Warp SnapIt is Windows-only, so it has no capture here; its
[repository](https://github.com/enginkirmaci/warp-snapit) carries the portable
zip and the zone layouts.

## Delivery

There are three delivery surfaces, all built by the same engine:

- independent app GitHub releases, published by tag push in each app repository;
- the team channel, a configurable internal Git repository with a manifest on
  `main` and one orphan artifact tag per payload; the Windows work computer is
  the reference producer, and team machines fetch only changed apps and plugin
  packages;
- the combined suite release, assembled from the pinned app releases without
  rebuilding an app, with configured plugin packages staged into the same
  bundles.

### Build and install warp-installer

The repository root's `.cargo/config.toml` puts the build in `.build/target`:

```sh
cargo build --release -p warp-installer
# Linux:   .build/target/release/warp-installer
# Windows: .build\target\release\warp-installer.exe

# Linux: put the command on your PATH in the same place the combined installer uses
install -Dm755 .build/target/release/warp-installer ~/.local/bin/warp-installer
warp-installer --help
```

`~/.local/bin` is also where the combined installer puts the command. If your
shell does not search it, add `export PATH="$HOME/.local/bin:$PATH"` to your
shell profile.

All delivery commands are subcommands of `warp-installer`. It is the only
writer of `~/.warp/apps.json`; the registry commands (`register`, `ensure`,
`set`, `list`, `doctor`) remain available alongside the engine commands.
`warp-installer --help` groups the engine commands by workflow (develop,
release, publish, install), and `warp-installer --version` names the engine
build. [`docs/agents/delivery.md`](docs/agents/delivery.md) is the
intent-to-command map agents follow for every build, publish and install.
The same engine owns the shared package registry (`~/.warp/packages.json`) and
the `packages list/on/off` commands, which install, remove and list app and
plugin packages from channels, suite bundles, local builds and recorded local
plugins; they never activate anything in Warp Station.

Combined bundles also carry a legacy `warp-suite` / `warp-suite.exe` copy next
to `warp-installer` so app releases built before the rename can still ask the
bundled engine to repair the registry. Use `warp-installer`; the old name is
kept only for that compatibility window.

Clean team machines do not need Rust to get `warp-installer`. Every suite
release carries `warp-installer-<version>-windows-x64.exe` and
`warp-installer-<version>-linux-x64` (the same binaries as the combined
bundles, listed under `helper/` in `SHA256SUMS`). Download the one for the
machine, put it on `PATH` (rename the Windows file to `warp-installer.exe`),
and run it. It needs Git only.

### App releases and CI

Each app repository owns its source, `version.toml`, `app.toml` and real
packaging assets. Its CI and release workflows are thin calls to the reusable
workflows in this repository:

- `.github/workflows/app-ci.yml` is the common Linux/Windows Rust gate
  (version check, fmt, clippy, tests, an optional extra core crate, optional
  locked bin build, optional extra apt packages and environment).
- `.github/workflows/app-release.yml` checks the tag against `version.toml`,
  builds the app with `warp-installer build --standalone` from an engine
  checkout under the app's gitignored `target/`, writes one `SHA256SUMS` and publishes
  the independent GitHub release. It uploads the Linux tarball and Windows
  portable ZIP; Warp Scribe keeps its manual dry-run dispatch.

The reusable workflows are referenced from the app repositories at `@main`, so
they become callable once the suite changes land on `main`. The app checkout
stays clean for the engine's clean-checkout guard; the engine is built in
`target/warp-installer-helper` (all apps ignore `target`). App-specific gates that
cannot be a reusable input (Warp Scribe's fcitx5 addon job) stay inline in the
app's `ci.yml`.

### Team channel

The work computer is the reference producer; the team channel carries Windows
payloads only for now. The channel repository URL is local configuration, not
part of this repository. Channels live in `~/.warp/channels.json`; the first
command that needs one asks for the repository URL and stores it, and
`warp-installer channel set` supplies it without a prompt.

A channel also records the platforms it accepts. A newly created channel
defaults to the current host's platform; an existing channel keeps its platform
list unless `channel set ... --platform ...` is given. `channel publish` and
`update` both refuse a host whose platform is not listed. Older channel files
with no platform list stay unrestricted. Set the team channel explicitly on the
Windows work computer so a Linux checkout cannot publish to it:

On the work computer, once:

```sh
warp-installer setup                         # clone missing apps/plugins, links and target/kit links
warp-installer channel set team <repo-url> --platform windows-x64
# or let the first publish/update ask; a new channel then defaults to this host
```

For every publish:

```sh
warp-installer channel publish team          # sync main, build only changed apps and plugins, push
warp-installer channel publish team --dry-run
warp-installer channel publish team --app warp-notes
warp-installer channel publish team --plugin pomodoro
warp-installer channel publish team --retire plugin:example  # withdraw a package from the channel
warp-installer channel publish team --local  # publish local dist payloads, no sync or build
```

`channel publish` fast-forwards each linked app and pinned plugin checkout's
`main` first (a dirty, non-main or diverged checkout is left alone), computes
the fingerprint and builds only changed apps and plugin packages. With no
selector it publishes both kinds; `--app` narrows to apps and `--plugin` narrows
to plugins (both may be given). A checkout that is missing or unusable keeps its
previous entry in the manifest and is marked `source_available: false`; a
package never published at all is reported missing. A build failure is reported
and makes the command exit non-zero. App fingerprints cover the app
commit/dirty state, the workspace config with the suite version normalized out,
the kit crates that app actually compiles byte for byte (each kit manifest
version included), the toolchain, the app manifest and config, the platform and
the packaging schema. A plugin fingerprint covers the package's tracked files
and `plugin.json` metadata, the platform and the plugin packaging version. The
suite's own version line is not an input, so a docs-only commit in warp-suite
rebuilds nothing, and a kit change rebuilds only the apps whose kit closure
includes it.

Retiring a package removes it from the channel instead of merely dropping it
from the manifest. A full publish (no `--app`/`--plugin`/`--retire` selector)
automatically retires any active package for the current platform that is no
longer configured in `suite.toml` or `[plugins]`; `--retire <package-id>` does
the same explicitly and can be combined with publishing other packages. A
retire-only publish builds nothing. The artifact tags are kept, and the package
is recorded in the manifest's `retired` section as its last active entry, so
new clients can remove it and a later publish can reuse its artifact and
retention window; it is no longer offered for installation, and retiring a
package that an active package still requires is refused. Publishing the
package again clears its tombstone. An explicit `--retire` on a package that is
still configured is temporary: the next full publish publishes it again, so
remove the package from the configuration to keep it retired.
`warp-installer update` removes an installed copy only when this channel
installed it; local, suite-bundle and other-channel installs stay in place and
are reported. `--only-missing` leaves a retired install alone and reports it.
Removal stops
running processes through the normal close prompt and keeps user data and
Station activation preferences.

`channel publish --local` publishes the payloads that local builds already
produced under `dist/<platform>/<app>/` and `dist/<platform>/plugins/<id>/`
(the same payloads `install --local` installs for apps). It never syncs or
fetches the app and plugin checkouts and never starts cargo: the checkout may
be dirty or on any branch, and the manifest fingerprint records the payload
bytes and app facts so an unchanged local payload is reused while a rebuilt one
is published. A staged plugin payload is verified against its configured
package before publishing. Only the channel repository itself is contacted.
Use it when the local machine cannot reach the app origins (for example GitHub
is unreachable on the work computer) or when the whole point is to ship exactly
what was built and installed locally.

The channel repository has no LFS. `main` holds only `manifest.json`; each
app payload is one orphan commit behind its own tag
`artifacts/<app>/<platform>/<sha256hex>`, and each plugin payload behind
`artifacts/plugins/<plugin>/<platform>/<sha256hex>`. Plugin entries live in the
manifest's optional `plugins` map, keyed by bare plugin id then platform, with
their name, version, `requires`, optional `executable`, digest, size, archive
and tag; older manifest readers ignore the section and `schema_version` stays 1.
Withdrawn packages live in the optional top-level `retired` map, keyed by
canonical `app:<id>`/`plugin:<id>` and then platform; older readers ignore that
section too, so they simply stop seeing new installs and never remove an
existing one.
Artifact tags are pushed before the manifest. The publisher keeps the last three
versions of each app and of each plugin package, and deletes older tags after
the manifest push. A client fetches the manifest first, then only the artifact
tags it needs with `--depth 1`, and verifies size and SHA-256 before installing.

On a team machine (Git + warp-installer; no Rust required):

```sh
warp-installer channel set team <repo-url> --platform windows-x64
warp-installer update --channel team         # install missing apps/plugins, update changed digests
warp-installer update --channel team --only-missing  # leaves retired installs alone
warp-installer update --channel team --adopt # adopt unmanaged installs
warp-installer update --channel team --app warp-notes --dry-run
warp-installer packages list --installed     # installed packages and their sources
warp-installer packages on plugin:pomodoro   # install the native Pomodoro plugin package
warp-installer packages off app:warp-notes
warp-installer status
warp-installer uninstall --app warp-notes
```

The installed state is `~/.warp/channel-state.json` (app, channel, platform,
version, commit, digest, format, mode, executable and recorded files; its
optional `plugins` map carries the same channel metadata for channel-installed
plugins) and `~/.warp/packages.json`, the canonical package registry shared with
Warp Station (package records and local sources; no activation state). A digest
that matches is not downloaded or reinstalled; a different digest updates the
package. A package the channel retired is removed from this machine when
`update` runs and this channel installed it; `packages list` shows a retired
not-installed package as an unavailable channel source, and `packages on`
refuses it. Unmanaged registry entries are skipped unless `--adopt`. The manifest
is the only mutable ref and the last three retained versions are the rollback
window. Locally built apps installed with `install --local` use the same state
with channel and mode `local`. `warp-installer packages list/on/off` reads and
updates the package registry; `update` updates channel-sourced plugins with
their missing dependencies unless `--app` narrows it to apps.

### Combined suite release

A suite release is the pin table in `suite.toml`: the kit tag, one tag per app,
and the configured plugin package sources (`path` packages from the suite
checkout, `repo` + `tag` pins from their checkouts). Each app release is built
and published in its own repository; this repository's `suite-release.yml`
downloads those pinned releases, verifies their `SHA256SUMS`, builds
`warp-installer` for Linux and Windows and every configured plugin package
supported on each platform, and runs the engine's `suite assemble`. It never
rebuilds an app; the assembler stages every configured plugin package into the
platform bundles it supports (under `plugins/<id>/`) and writes each bundle's
`package-index.json` ownership map.

Tag this repository with the suite version and dispatch. The suite line lives
in `version.toml`, and `scripts/meta/version.py` mirrors it into
`suite.toml [suite].version` (kept equal), so no manual `suite.toml` edit is
needed:

```sh
git tag -a "v<version>" -m "warp-suite <version>"
git push origin "v<version>"
gh workflow run suite-release.yml --ref "v<version>" -f version=<version>
```

The engine merges the Linux bundles, portable Windows zips, configured plugin
packages and `warp-installer` into `warp-suite-<version>-linux.tar.gz` and
`warp-suite-<version>-windows-x64.zip`, with `SHA256SUMS` and `REVISIONS.txt`
recording the app pins and each `plugin <entry> <tag or manifest version>`.
All app repositories are public, so `GITHUB_TOKEN` is enough.

### Install the combined suite

- **Linux** — download `warp-suite-<version>-linux.tar.gz`, extract it and run
  `./bundle-install.sh`. The small shim invokes the bundled `warp-installer`
  (`warp-installer install --bundle .`), which copies the binaries, desktop
  entries, icons and `share/` payloads into `~/.local`, registers the apps and
  records the installed files in `~/.warp/bundle-install.json`. On an indexed
  bundle it also installs plugin packages under
  `~/.warp/station/plugins/<id>/`, records every package in
  `~/.warp/packages.json` and the bundle state, and reports the app and plugin
  counts when plugin packages are present. No root is needed.
  `./bundle-install.sh --uninstall` (or the installed
  `warp-installer uninstall --bundle`) removes exactly the recorded files and the
  registry entries that point at those installed copies, leaving user data
  (for example `~/.warp` state and `~/.warp/station/plugin-data/`) alone.
- **Windows** — download `warp-suite-<version>-windows-x64.zip`, extract it and
  run `install.cmd`. The shim calls
  `warp-installer.exe install --bundle <extracted folder>`, which installs under
  `%LOCALAPPDATA%\Programs\warp-suite`, creates the `warp-suite` Start Menu
  folder (pass `--no-shortcut` to skip creating shortcuts), registers the apps,
  installs indexed plugin packages under
  `%USERPROFILE%\.warp\station\plugins\<id>\` and records what it wrote. Use
  `uninstall.cmd` (or
  `%LOCALAPPDATA%\Programs\warp-suite\warp-installer.exe uninstall --bundle`)
  to remove it; Windows cannot unlink a running `warp-installer`, so delete it
  after the command exits if you used the installed copy. The same
  ZIP is portable: run the executables under `apps\` without installing; the
  `warp-installer.exe` at the bundle root serves `register` and `ensure`.

After an indexed bundle is installed, its packages can be managed one at a
time: `warp-installer packages list` shows them, `packages off app:<id>` or
`packages off plugin:<id>` removes only that package's owned files, app
registration, channel-state entry and bundle membership while the other
packages and the bundle source stay, and `packages on <id>` reinstalls from the
recorded bundle directory (or another source). `uninstall --bundle` removes the
whole bundle. An older bundle without `package-index.json` keeps whole-bundle
behavior: it installs and uninstalls as one unit (plugin payloads in its
`plugins/` folder included), `packages list` reports that it has no package
index, and `packages on/off` cannot toggle its packages. Plugin user data under
`~/.warp/station/plugin-data/<id>/` is never removed.

Each app also ships on its own from its repository's release: the Linux
tarball and the Windows portable ZIP. A standalone app release does not ship
`warp-installer` or register itself, so Windows users install through the
combined suite, the team channel or `install --local`; the portable ZIP can be
extracted and run without installing.

### Development setup

Requires Rust (the channel in `rust-toolchain.toml`), Git, Python 3.11+ for the
version/manifest helpers, and the GPUI build packages on Linux
(`build-essential pkg-config jq libwayland-dev libxkbcommon-dev
libxkbcommon-x11-dev libxcb1-dev libvulkan-dev libfontconfig1-dev`). Warp
Scribe's addon hook also needs CMake and the fcitx5 5.1.x development packages
at build time; its CI and release workflows list them. A Windows build host
needs the MSVC C++ build tools and CMake for the C++ app builds (Warp Scribe's
bundled whisper.cpp): `winget install Microsoft.VisualStudio.2022.BuildTools`
(with the C++ workload) and `winget install Kitware.CMake`. No LLVM/libclang
is needed.

```sh
cargo build --release -p warp-installer
./.build/target/release/warp-installer setup
# On Windows: .build\target\release\warp-installer.exe setup
```

`setup` clones every missing app repository and repository-pinned plugin
checkout named in `suite.toml` to the sibling directory (or `--source DIR`),
checks Git and the pinned Rust toolchain, creates `apps/<name>` links and
`plugins/<name>` links for pinned plugin entries, links each app's `target/`
at `.build/target`, and writes each app's gitignored
`.cargo/config.toml` with the local kit paths. `--check` reports, `--dry-run`
prints, `--no-clone` only links, and `--replace-target` moves a real app
`target/` aside. Run `python3 scripts/meta/version.py install-hooks` and each
app's `python3 scripts/version.py install-hooks` once to enable the version
pre-commit hooks. App-sourced plugins such as `plugin:pomodoro` live inside
their app checkout and need no separate plugin checkout.

Daily work:

```sh
cargo build -p warp-notes                          # direct cargo build, local kits
warp-installer sync                                    # fast-forward suite, linked apps and pinned plugins
warp-installer sync --app warp-notes --check
warp-installer sync --plugin pomodoro --dry-run
warp-installer build --changed --dry-run               # report what would rebuild
warp-installer build --app warp-notes                  # suite-local build + package
warp-installer build --plugin pomodoro                 # one plugin package under dist/
warp-installer build --changed                         # only apps and plugins whose fingerprint changed
warp-installer build --standalone --root ../warp-notes # app-repo release build
warp-installer kit build                               # kits snapshot under dist/kits/
```

`sync` fast-forwards the warp-suite checkout itself and every linked app and
repository-pinned plugin checkout on `main`; `--app` and `--plugin` narrow the
run to the named entries. It never merges, rebases, resets or stashes: dirty
checkouts, other branches and diverged histories are reported and left alone.
A `path`-sourced plugin is part of the suite checkout and has no checkout to
sync. After a local build,
register the binaries for app-to-app launches with
`warp-installer register --bundle .build/target/release` (debug:
`.build/target/debug`); a plain `cargo build` does not do that. The combined
bundle's installer and the channel updater register the apps themselves.

A kit release moves only the crates it describes; the suite line and an
ordinary commit never touch the kit versions:

```sh
python3 scripts/meta/version.py bump-kit --dry-run   # which crates changed since the last tag
python3 scripts/meta/version.py bump-kit             # bump them plus the kit line, print the tag
```

### Install locally built apps and plugins

`warp-installer build` writes suite-local payloads under
`dist/<platform>/<app>/` and `dist/<platform>/plugins/<id>/`. Install what you
just built into `~/.local` (and the app menu) or Station's plugin folder with:

```sh
warp-installer build --app warp-notes --allow-dirty
warp-installer install --local --app warp-notes

# Or install every app that has a matching local build:
warp-installer install --local

# Build and install in one command (uncommitted dev trees allowed):
warp-installer install --local --build --app warp-notes
warp-installer install --local --build --plugin pomodoro
# With no --app/--plugin selector, builds and installs all supported apps and configured plugins:
warp-installer install --local --build

# Or manage the staged app or plugin payloads as packages:
warp-installer packages list --available --kind app
warp-installer packages on app:warp-notes --source local-build
warp-installer packages on plugin:pomodoro --source local-build
warp-installer packages off app:warp-notes
```

`install --local` reads the current app version's staged payload directory,
copies the binaries, desktop entries, icons and `share/` payload into `~/.local`, records
`LICENSE`/`NOTICE` under `~/.local/share/doc/<app>/`, registers the apps and
records them in the installed state with channel `local`. Re-running it skips
apps whose payload digest matches the installed state, and reports `updated`
only when the payload changes. `--dry-run` previews, `--app NAME` narrows the
selection, and `--root DIR` points at another suite checkout. The apps can then
be launched from the menu or `~/.local/bin`; remove them with
`warp-installer uninstall --app <app>` or `uninstall --all`.
`--build` builds the selected apps before installing them, allows uncommitted
dev trees by default, and skips the `.tar.gz`/`.zip` archive step. Plain
`warp-installer build` still writes archives for channel and release use and
requires a clean tree unless `--allow-dirty` is passed. `--build` and `--dry-run`
are mutually exclusive.

On Windows, installing or updating an app creates its Start Menu shortcut and
records it so uninstall removes it. Pass `--no-shortcut` to `install`, `update`
or `packages on` to skip creating shortcuts for that run.

`install --local`, like the other install/update/uninstall and `packages`
paths, keeps the shared package registry (`~/.warp/packages.json`) in step:
staged suite-local app and plugin payloads appear as `local-build` sources,
`packages list` shows them, and `packages on app:<id>` or `packages on plugin:<id>`
with `--source local-build` installs one without a rebuild (`packages off` removes it while keeping the recorded payload
root). Schema and ownership are in
[`docs/agents/settings-schema.md`](docs/agents/settings-schema.md#package-registry).

Before `install`, `update`, `uninstall`, `packages on` or `packages off`
replaces or removes installed files, it lists any suite apps, CLI companions
(`warp-agent-cli`, `warp-flow-cli`, `warp-scribe-cli`, …) and plugin
executables running from them and asks before closing them. Answering no aborts
before anything changes; Enter or yes closes them. `--yes` approves closing without the question and is
required when the command has no interactive terminal; `--dry-run` never
closes anything.

Local installs are separate from the combined bundle for app packages.
Uninstall a combined bundle (`warp-installer uninstall --bundle`) before using
`install --local`; an app already managed by a channel must be uninstalled
before its local build is installed. Plugin packages are independent of that
app-mode split and install from a channel, suite bundle or recorded local
folder; an indexed bundle install still refuses a plugin id already installed
from a channel or a local plugin source. This command installs suite-local
builds; standalone `build --standalone` output under an app's own `dist/` is
not picked up.

### Packages and plugins

`warp-installer` manages apps and plugin packages from one list. Canonical
package ids are `app:<id>` and `plugin:<id>`; the sources are `channel`, `suite`
(the installed combined bundle's package index), `local-build` (a suite-local
payload under `dist/<platform>/` for apps or built plugins) and `local-plugin` (a local folder
recorded for a plugin). `packages list` merges every source into one read-only
catalog; `packages on <id>` installs the package and its missing dependencies
(preferring the requiring package's source, then the single available source);
`packages off <id>` removes only that package's owned files and refuses while
another installed package still requires it. `on` and `off` are idempotent,
`--dry-run` changes nothing, and installing a package offered by several
sources needs `--source`. Installing is not activation: the Installer never
writes Warp Station's activation settings, and it has no GUI.

Plugins go through the same lifecycle as apps. `plugin.json` (schema version 1)
declares `requires` and one runtime source: `executable` for a process plugin,
`library` + `abi_version: 1` for a native plugin, or neither with a non-empty
`requires` for an app-backed package. The first-party `plugin:pomodoro` is a
native plugin (`library` + `abi_version: 1`, empty `requires`, no `window`):
the Installer builds its single `cdylib` Cargo target with the suite toolchain
and packages only `plugin.json` and the current platform's library. Plugin
sources live in `suite.toml` as `[plugins.<name>]` (`path`, `app` + `path`
inside an existing app checkout, or `repo` + `tag` provisioned by
`setup`/`sync`). Builds use `build --plugin <name>` and the same `--changed`
fingerprints (native fingerprints cover Cargo files, sources, toolchain and
build rules); a channel's `plugins` section and `artifacts/plugins/...` tag
namespace are separate from app artifacts; `suite assemble` puts plugins under
`plugins/<id>/` in the combined bundles (using built native payloads under
`dist/<platform>/plugins/<id>/` and building the host platform on demand) and
records their file ownership in `package-index.json`; `install --bundle` puts
them under `~/.warp/station/plugins/<id>/` and preserves
`~/.warp/station/plugin-data/<id>/` across `off` and uninstall. Locally built
plugin payloads install under `local-build` (`install --local --build --plugin
<entry>` or `packages on plugin:<id> --source local-build`) and need a Station
built with a `warpui-kit-platform` that accepts `local-build` plugin records. A
local folder source (`local-plugin`, including Station's Add plugin flow)
rejects native `library` manifests; process plugins keep that flow.

Installer-installed apps and plugins are recorded in the shared
`~/.warp/packages.json`; Warp Station's Add plugin flow is the one Station
writer (a `local-plugin` record through the same API), and activation is never
stored there. `~/.warp/channel-state.json` stays the channel digest/file cache
(with an optional `plugins` map) and `~/.warp/bundle-install.json` records the
bundle source and package membership; legacy channel-state installs migrate on
the first mutating command that touches package state, and legacy bundles
without a package index keep whole-bundle behavior. See
[`docs/agents/delivery.md`](docs/agents/delivery.md#packages) and
[`docs/agents/settings-schema.md`](docs/agents/settings-schema.md#package-registry)
for the command rules, fields and migration details.

### Packaging rules

The app repository owns its assets (`packaging/linux/<app>.desktop`, icons;
`packaging/windows/` `.ico`, `settings/`) and its `app.toml` knobs:
`package`, `display_name`, `linux_build`, `linux_skip`, `linux_extra_build`,
`gui_bin`, `windows_skip`, `windows_extra`, `icon_prefix`, `scalable_svg`,
`cargo_patch`. `cargo_patch` maps a crates.io package to a path inside the
app checkout and is passed to cargo as `--config patch.crates-io.<crate>.path`
for suite-workspace builds (a workspace ignores a member's own `[patch]`);
standalone builds use the app's `[patch.crates-io]` instead.
The shared engine performs the build and packaging: `warp-installer build` stages
every bin target, copies `share/` and the desktop entry (keeping the
`Exec=__WARP_SUITE_BIN__/...` placeholder for install time), renders icons,
runs `linux_extra_build` with the payload root, and creates the tarball. On
Windows it stages every bin target, `windows_extra` and
`packaging/windows/settings` and creates the portable ZIP; no per-app Inno
setup `.exe` is built. Windows installation, shortcuts and uninstall go
through `warp-installer` (combined suite, team channel or `install --local`).
Linux tarballs and Windows ZIPs both include the app's `LICENSE`/`NOTICE` when
present. A missing declared hook or extra asset fails the build; a build never
silently omits one. Warp Agent's two bins ship together this way: the GUI
`warp-agent` (selected by `gui_bin = "warp-agent"` for the desktop entry) and
the console companion `warp-agent-cli` beside it, which clients resolve through
`warpui-kit-platform::agent` without a `PATH` or neighbour fallback.

`warp-installer build` in the suite home writes `dist/<platform>/<app>/`; the
standalone form (used by app releases) writes flat assets under the app's
`dist/`. The channel publisher builds in suite mode and reads the payload and
fingerprint; the combined suite assembler never rebuilds an app, and for a
native plugin it uses the built payload under
`dist/<platform>/plugins/<id>/` (building the host platform on demand when that
payload is absent). Configured process-plugin packages stage `plugin.json` and
their tracked package files; native plugin packages stage only `plugin.json`
and the built library at its declared path under
`dist/<platform>/plugins/<id>/`. Both publish to the channel's `plugins`
section and are assembled into the combined bundles under `plugins/<id>/`
with package-index entries (see
[`docs/agents/delivery.md`](docs/agents/delivery.md#plugin-packages)).

## Layout

| Path | Purpose |
|---|---|
| `AGENTS.md` | suite-wide agent instructions (pins, gates, contracts, traps) |
| `apps/<name>` | local links to the sibling app checkouts (gitignored), created by `warp-installer setup` |
| `plugins/<name>` | local links to repository-pinned plugin checkouts (gitignored); app-sourced packages live inside their app checkout |
| `plans/` | suite-level plans and proposals (kits, release, cross-app contracts), one file per topic; app plans live in the app repository |
| `docs/agents/` | the agent playbook: design system, app recipe, testing, settings, delivery, versioning, setup |
| `docs/adr/` | the family's contract decisions (the door protocol, the worktree rule); app decisions live in the app's `docs/adr/` |
| `GLOSSARY.md` | the suite's domain vocabulary |
| `suite.toml` | the pin table: the kit tag, one tag per app, and plugin package sources (`[plugins.<name>]`); `[suite].version` mirrors the suite line from `version.toml` |
| `version.toml` | the one source for the suite line (mirrored into `suite.toml [suite].version` by `scripts/meta/version.py`), the kit line with one version per crate, and the engine line; `version.py` writes the literal manifest versions, keeps the mirror equal and keeps `Cargo.lock` in step |
| `scripts/meta/` | manifest, version, pin, documentation, naming and icon checks used by suite CI |
| `.cargo/config.toml` | one cargo target dir for the whole suite: `.build/target` |
| `kits/` | the seven `warpui-kit-*` crates |
| [tools/warp-installer/](tools/warp-installer/README.md) | the `warp-installer` engine: registry commands and the delivery engine (`setup`, `sync`, `build`, `channel`, `update`, `install`, `uninstall`, `status`, `packages list/on/off`, `suite assemble`, `kit build`); command examples in its README |
| `.github/workflows/app-ci.yml` | reusable app CI gate |
| `.github/workflows/app-release.yml` | reusable app release (standalone engine build, one `SHA256SUMS`, GitHub release) |
| `.github/workflows/suite-release.yml` | combined suite release: pinned app releases plus engine `suite assemble` |
| `.github/workflows/suite-ci.yml` | the suite's own gate |
| `scripts/deploy/bundle-install.sh` | Linux combined-bundle bootstrap shim; calls `warp-installer`'s `install --bundle` / `uninstall --bundle` |
| `scripts/deploy/install.cmd`, `uninstall.cmd` | Windows combined-bundle bootstrap shims; call `warp-installer` |
| `scripts/deploy/README-windows.txt` | notes shipped in the combined Windows ZIP |
| `scripts/build/make-icons.py` | icon-set generator helper |

The build, packaging, channel, install and suite-assembly logic lives in
`warp-installer`. The scripts left under `scripts/deploy/` are bootstrap shims only.

## Agent instructions

Agents start at [`AGENTS.md`](AGENTS.md) for the suite-wide rules, then the
app repository's `AGENTS.md`; the deep guides are in `docs/agents/`,
including [`settings-schema.md`](docs/agents/settings-schema.md) and
[`delivery.md`](docs/agents/delivery.md). Builds, publishes and installs go
through `warp-installer`; the delivery guide maps an intent to its command.
Design plans and proposals for the suite go in [`plans/`](plans/), one file per
topic, and are deleted once the work lands; an app's plans live in that app's
`plans/`.

## Cross-app contracts

The apps talk to each other; these are the interfaces that must move
together. When one changes, update the other side in the **same** commit.

- **App registry** (`~/.warp/apps.json`): the active suite's app → absolute
  executable path, versioned snake_case (`schema_version` 1). The
  `warp-installer` engine is the only writer: the combined installer, the channel
  updater and the portable first-run path call `register`, `ensure` or `set`;
  apps read it through `warpui-kit-platform::registry`/`sibling` and never
  write it. A
  missing or stale entry resolves to nothing — there is no `PATH` or
  sibling-folder fallback. `ensure` fills only missing or invalid entries,
  `register` publishes the entries it finds (`--replace` makes them the exact
  active set), and `doctor` reports stale entries. Warp Station's four
  suite-app executable settings (agent, notes, pomodoro, SnapIt) are removed;
  their enable switches, the Notes store path and external-tool paths stay.
  Old hand-entered executable paths are ignored, not migrated.
- **Shared package registry** (`~/.warp/packages.json`): the canonical install
  state for apps and plugins (`schema_version` 1), read and written only through
  `warpui-kit-platform::packages`. `warp-installer` writes every app record and
  every plugin it installs (`channel`, `suite`, or a reinstall from a recorded
  local source); Warp Station writes only the `local-plugin` record created by
  its Add plugin flow through the same API. Records carry the canonical id,
  kind, name, version, platform, source, owned files, executable/plugin install
  dir and `requires`; `local_sources` keeps local build payload roots and local
  plugin folders after the installed record is removed. Activation is never
  stored there: Installer `packages on/off` and every other Installer command
  never enable or disable anything in Station, and the Installer never writes
  Station's settings. Writes are atomic under the sidecar lock; a corrupt or
  foreign-version file is refused and never overwritten.
  `~/.warp/channel-state.json` and `~/.warp/bundle-install.json` stay
  Installer-owned, with the channel-state `plugins` map as channel digest
  metadata and legacy index-less bundles keeping whole-bundle behavior. Schemas:
  [`settings-schema.md#package-registry`](docs/agents/settings-schema.md#package-registry).
- **Warp Agent runtime and protocol-4 door** (`~/.warp/agent/ipc.port` +
  `ipc.token`, token-authenticated NDJSON on `127.0.0.1`, protocol **4**): the
  CLI-owned headless host serves the door; the Warp Agent GUI, Warp Station and
  warp-flow are clients, and no GUI owns a listener, harness child or endpoint
  write. `ping` answers `{version: 4, app: "warp-agent"}`; an old v3/unknown
  owner is refused (never used or replaced). Commands are `ping`, `status`,
  `models`, `run-prompt`, `run`, `runs`, `cancel`, `subscribe`/`unsubscribe`,
  `harness`, `asks`, `settings`/`settings-set`, `shutdown`, `gui-attach`,
  `gui-reply` and the GUI-only `open-workspace`/`new-chat`/`open-session`. One message `info`
  object describes a message on every path — the `harness transcript` answer's
  `messages[].message` and the live `harness-event` `type: "message"` frame
  carry the same `id`, `role`, `time`, `providerID`, `modelID`, optional
  `variant`, `tokens`, `cost` and `error` (additive fields only; a message
  without an effort tier or tokens omits them). `run-prompt`
  answers immediately with a durable `{run, state}`; it also accepts optional
  `attachments` (`[{filename, mime, data}]`, base64 `data`, bounded by the
  door's 8 MB frame; `prompt` may be empty only with attachments or an
  explicit command/skill) for files sent with a chat prompt. `run-prompt` also
  takes optional `command` (`{"name", "text"}` or a name string) or `skill`
  (a skill **id** string plus optional `skill_text`) for composer slash
  commands/skills so those turns run as tracked, runtime-owned runs instead of
  untracked `harness run_command` calls (`command` and `skill` together are
  `invalid:`; omitting both keeps plain-prompt behavior). A client
  idempotency key dedupes, and
  `run`/`runs`/`cancel` and run subscriptions use stable durable
  ids. Run snapshots/summaries never carry prompts or transcripts, and a
  result survives reconnect and host restart. `status` carries
  workspaces/sessions (with `parent`, `origin`, `created_ms`, `updated_ms` and
  `ownership`), enabled harnesses, `gui_attached`, the run summary, `asks` and
  the auto-allow policy; status pushes refresh it. `status.workspaces` omits
  workspace folders that no longer exist on disk. `asks` and `ask` pushes
  (`asked`/`updated`/`resolved`/`reply-failed`) expose pending permissions and
  questions without transcript content; replies stay in the harness namespace
  (`reply_permission`/`reply_form`). A hidden background session stays out of
  status and session listings and suppresses raw harness content, except the
  ask lifecycle events and the `permissions`/`forms`/`reply_permission`/
  `reply_form` methods so a client can resolve its cards.
  `harness create` records an **external** session by default; the GUI's draft
  slash/catalog path passes `"ownership": "runtime"`, `harness fork` inherits
  the parent's ownership and `harness send_prompt` turns are client-owned.
  External/unmanaged sessions are never auto-continued, auto-answered or
  auto-deleted, and `run-prompt` into an external session is `invalid:`.
  `open-workspace`/`new-chat`/`open-session` require an attached GUI: without one they answer
  `gui-required:`, with one the host sends a correlated `gui-call` push and the
  GUI answers with `gui-reply`; a mid-call disconnect is `gui-disconnected:`
  and a timeout `unavailable: gui call timed out`. `open-session` (required
  `session`, optional `harness`/`workspace`/`title`) opens an existing session
  as a live GUI tile without changing its ownership (an external session stays
  external, is not adopted, and stays out of the sidebar and saved open-session
  restore while its live harness events render in the tile, with no GUI
  auto-retry or queue drain); warp-flow uses it
  only when its Settings **Debug mode** (`debug_mode` in
  `~/.warp/flow/settings.json`, default `false`) is on. `gui-attach` is exclusive; a
  second attach gets `gui-already-attached` and the live GUI gets `focus`.
  Closing the GUI detaches it without stopping the runtime.
  The runtime owns harnesses/children, sessions, runs, settings, model caches,
  durable state and auto-allow; `~/.warp/agent/ui.json` and the GUI's
  append-only `prompt_history.jsonl` are the GUI's only owned state. Run files
  under `~/.warp/agent/runs/` are the single source of truth for runs and
  idempotency keys; `runtime.json` keeps only workspaces, sessions, ownership
  and managed children. A pinned session is never pruned; run-record retention
  only removes orphaned terminal runs whose session has left the runtime
  index. `settings`/`settings-set` route settings edits through the
  runtime; invalid input is `invalid:` and changes nothing. `new-chat`/
  `run-prompt` take a folder or `general` for the built-in General workspace
  (the AI wands' workspace; a wand prompt carries its own diff/file tree and
  must not add the repo to the sidebar); a worktree chat's `new-chat` uses the
  checkout folder (`<parent repo>/.worktrees/<slug>`). `models` answers the enabled
  harnesses and each model's variants; `refresh: true` requires `harness` and
  re-reads that backend, while the omitted-harness form is a cache read that
  may refresh on a miss. Error prefixes stay `unknown:`, `disabled:`,
  `unavailable:`, `unsupported:`, `invalid:`, `not-found:`, `gui-required:`,
  `gui-disconnected:` and `gui-already-attached:`. Only runtime-owned prompt
  turns (door `run-prompt`, CLI `run`, GUI chat sends) recover after a host
  restart; recovery is bounded and same-session, never re-sends an accepted or
  completed prompt, never auto-answers a question, and keeps Flow's workflow
  gates outside the auto-allow policy.
- **Warp Agent companion CLI**: `warp-agent-cli` is a console binary staged
  beside the registered `warp-agent` GUI, not a second suite app or desktop
  entry. Clients resolve it only from the verified registered `warp-agent`
  executable's directory (`warp-agent-cli[.exe]`, no `PATH` or neighbour
  fallback) through `warpui-kit-platform::agent`. `probe` is passive; explicit
  actions call `ensure_started`, which spawns detached `warp-agent-cli serve`
  with null stdio and no Windows console, single-flights per process, re-reads
  endpoint/token files and waits for an authenticated protocol-4 ping; it never
  launches the GUI. Watchers and catalog reads stay passive. `serve` holds
  `instance.lock` and live protocol-4 admission; `start` uses the `start.lock`
  flight and converges on one host; `stop` is passive and never kills an old
  owner; `doctor` is standalone and read-only. Endpoint files are private
  (`0600`) and token-first. The suite build stages both Warp Agent binaries
  (`gui_bin = "warp-agent"` selects the desktop entry's executable), and the
  app CI passes `core_crate: warp-agent-core`, `build_bins: true`,
  `windows: true`.
- **One-key inline AI actions** (`warpui-kit-platform::ai_action`): an
  explicit user action in a source app sends a bounded, labeled prompt through
  protocol-4 `run-prompt` (`workspace: "general"`, `background: true`, no
  session/harness/model override, one idempotency key) and polls `run`; the
  runner appends the shared no-tools suffix (prompt-level only — protocol 4
  has no hard tool-free field), returns the terminal `result` or a named
  failure (`waiting` is canceled), honors a cancel token and a 150 s
  whole-action deadline, and reconnects/requeries by durable id with the same
  key. It calls `agent::ensure_started` only on that explicit action, never
  opens the GUI, and uses `agent::companion_path` as the passive install
  check. `ContextRef` and `ActionEffect` live in the kit; each app owns the
  apply policy (a read-only result or one undoable edit; irreversible or
  data-leaving actions still gate). The runner writes no app content and logs
  no prompt, context or answer; Agent's durable run record persists the result
  under `~/.warp/agent/runs/` and the prompt body while the turn may still be
  recovered (an accepted active run keeps its text but not attachment bytes; a
  terminal run drops the prompt body), so clients disclose that. No
  protocol change or new settings; Warp Notes' explicit "Rewrite selection
  with Agent" and Warp Flow's explicit "Explain this failure" are the clients.
  Flow's engine, host driver and CLI keep their no-`run-prompt` rule; only the
  app-level read-only explanation uses the runner, and it changes nothing in
  the run folder. Each app writes one contentless tracing line per terminal
  outcome — action id, outcome and duration only — to its existing log; no
  prompt, answer, context or new file. Warp Notes adds one contentless
  `undone` line when an applied rewrite is undone immediately.
- **warp-flow loopback door** (`~/.warp/flow/ipc.port` + `ipc.token`,
  token-authenticated NDJSON on `127.0.0.1`, warp-flow's own protocol **1**,
  documents at `schema_version` 1): commands `ping`, `runs`, `run`, `answer`,
  `pause`, `resume`, `abandon` and `subscribe`. Framing is the family's through
  `warpui_kit_platform::door` (auth line, then `{"id", "cmd", …}` →
  `{"id", "ok", …}`), and the endpoint files are written token-first, both
  `0600`. `runs` answers the board the app is showing plus the host's live
  runs; `run` takes `issue` (the canonical issue folder) and answers that
  folder's board detail and its live phase; `answer` takes `issue`, `question`
  and `text`, writes the one file the app owns and answers `resumed` or
  `recorded` (a run this window drives continues, one driven elsewhere is only
  recorded); `pause`/`resume`/`abandon` take `issue` and answer the phase,
  carrying the host's own sentence when refused. `subscribe` takes an optional
  `issue` filter, acks, and then pushes `{"push": "run", …}` on a phase, status
  or log change and `{"push": "board"}` — a contentless notification, because
  board content stays pull-only and a subscriber re-asks `runs`. warp-flow owns
  this protocol; warp-agent's Flow sheet is its client (rail row,
  `Ctrl+Shift+F`). Starting a run has no verb on purpose: starting stays
  warp-flow's own action, and a warp-flow that is not running reads as a named
  state on the sheet rather than as an error.
- **SnapIt settings**: [warp-snapit](https://github.com/enginkirmaci/warp-snapit)
  and Warp Station read the same versioned snake_case `~/.warp/snapit`
  `layouts/*.json`; the two settings files (`settings.json`,
  `excluded_applications.json`) belong to warp-snapit alone. Older .NET-shaped
  files are not read or imported; `"x,y"` points and `"#AARRGGBB"` colours stay.
  Warp Station launches the Rust `warp-snapit.exe` named by the app registry;
  there is no SnapIt path setting. SnapIt is a portable-zip deliverable (no
  installer) and skipped in the Linux bundle (`linux_skip = true` in
  `warp-snapit/app.toml`).
- **Shared notes store** (default `~/notes`, `notes_store_path` overrides; one
  repo per folder under `projects/`):
  [warp-notes](https://github.com/enginkirmaci/warp-notes) always gets
  `--store` (Warp Station's resolved `notes_store_path`) and an explicit
  scope — the titlebar toggle and the global-search note hits ask for
  `--root` (the whole store), a repo's launcher pins its folder with
  `--repo` — plus `--note` when a hit names one. Standalone launches root at
  the shared store. Missing warp-notes binary = the notes surfaces fail with
  a toast, nothing else breaks.
- **Pomodoro timer** (native `plugin:pomodoro`):
  the retired separate `warp-pomodoro` app is gone; its timer, settings and
  history live in Station's `plugins/pomodoro` crate and the Installer-built
  native library. Station loads the library into its own process from a
  private cache copy, draws the generic native plugin screen on the Pomodoro
  rail page, and keeps timer data in
  `~/.warp/station/plugin-data/pomodoro/`. The first-party `plugin:pomodoro`
  package has no app dependency; Station activates it in Settings → Plugins
  with the legacy `pomodoro.enable_pomodoro` value as fallback/default. Old
  `~/.warp/pomodoro/` files are not read, migrated or deleted.
- **Per-user layout** (`~/.warp`): every app's own data sits in its own
  folder — `station/` (including installed plugins in `station/plugins/<id>/`
  and their data in `station/plugin-data/<id>/`, plus disposable native load
  copies in `station/plugin-cache/<id>/`), `agent/`, `notes/`, `scribe/` —
  beside the SnapIt settings in `snapit/`, the shared
  `ui.json`, the app registry (`apps.json`, written only by the
  `warp-installer` engine), the shared package registry (`packages.json`), the
  Installer's local channel configuration (`channels.json`) and its
  channel/bundle state (`channel-state.json`, `bundle-install.json`) at the root
  and one `logs/` for every app's rolling daily files, kept for the last 30
  days. Warp Scribe keeps its versioned `settings.json`, private `api-key`
  (`0600`),
  `history.json` and transient
  `recordings/` under `scribe/`; on Windows the same tree is
  `%USERPROFILE%\.warp` (Warp Scribe resolves `USERPROFILE` before `HOME`) and
  private files get an owner-only DACL, with the API key protected per user
  rather than stored as plaintext. It never imports the old `omarchy-scribe`
  data. Station and agent keep regenerable caches in
  `<app>/cache/`; deleting one loses no user setting or repo tag. The notes
  store is user content, not app data, so it stays outside at `~/notes`.
  `warpui_kit_platform::paths` owns the tree. Older layouts are not adopted:
  the apps read and write only these current folders.
- **Settings and caches**: suite-owned JSON is versioned snake_case; the
  contract is in [`docs/agents/settings-schema.md`](docs/agents/settings-schema.md).
  Every app, SnapIt included, reads only its current `schema_version`; a
  pre-versioning or older document is not imported and falls back to
  defaults. The package registry and Installer state files are separate strict
  current-version readers (a corrupt or foreign-version file is an error, never
  rewritten); their schemas are in the same document.
- **Shared text size and palette** (`~/.warp/ui.json`: `text_size` is `small`,
  `normal`, `large` or `larger` — the old `compact` spelling reads as normal —
  and `palette` is `copper`, `plum`, `pine`, `blue` or `gray`):
  `warpui-kit-core` owns the file and the one control that writes each key. A
  click applies in that app at once; the other apps read the value when they
  next start. The apps' old per-app `text_size`/`font_scale` settings only seed
  the file on its first run, so every app must be on the same
  `warpui-kit-core`. Both keys are additive: a file that lacks one keeps the
  other.

- **Version facts**: each repository owns its `version.toml`. In warp-suite the
  suite line moves PATCH on every commit in `version.toml`, and
  `scripts/meta/version.py` mirrors it into `suite.toml [suite].version`
  (`version.py check` fails when the two drift); the kit line and its per-crate
  versions move only in a kit release (`version.py bump-kit`), and the engine
  line moves by hand. Each app line moves PATCH on every commit in its own
  repository. `kits/warpui-kit-build` stamps the app's version, commit, channel
  and released facts into each binary (About, `--version`, the Windows file
  version), and `warpui-kit-core` embeds its own kit version. One `Copy version` line
  (`Warp Station 0.1.8 (d904edc) · dev`) is the family contract;
  `docs/agents/versioning.md` is the rulebook.

## Adding an app

1. Create the app repository; it carries its own `version.toml`, `app.toml`,
   packaging assets, CI and release workflows (calling the reusable workflows
   here), and pins the kit tag in `Cargo.toml`.
2. Add its tag and repository to [`suite.toml`](suite.toml).
3. Run `warp-installer setup`; `apps/<name>` appears next to the others.
4. Add its binary stem to `registry::SUITE_APPS` in `warpui-kit-platform` if it
   is a new suite app, so `warp-installer` scans and registers it.
5. Document its contracts in [Cross-app contracts](#cross-app-contracts).

The app's `app.toml` carries the build knobs (`package`, `display_name`,
`linux_build`, `linux_skip`, `linux_extra_build`, `gui_bin`, `windows_skip`,
`windows_extra`, `icon_prefix`, `scalable_svg`, `cargo_patch`); the engine
reads it through the `apps/<name>` link and existing apps may omit optional
keys. Linux stages
**every** bin target of the package, merges the app's top-level `share/`
payload into the bundle's `share/` tree, and runs `linux_extra_build` with the
payload root when declared. `gui_bin` names the binary in the Linux desktop
entry's `Exec=` line (default: the package-named bin, else the first bin).
Windows also stages **every** bin target of the package (plus
`packaging/windows/settings` and `windows_extra` when present), so Warp Scribe
ships both `warp-scribe.exe` and `warp-scribe-cli.exe`, Warp Agent ships
`warp-agent.exe` and `warp-agent-cli.exe`, and Warp Flow keeps its CLI.
`windows_skip = true` keeps an app out of a Windows host build and
`linux_skip = true` out of a Linux host build (currently only the
Windows-only SnapIt); platform support is per host, and the combined suite
simply has no artifact for a skipped platform. The engine writes a portable
ZIP for Windows; there is no per-app setup exe.

## Notes

- The apps live in their own repositories. `warp-suite` is the kit source, the
  release control plane and the delivery engine; it is not a second source of
  truth for app code.
- `suite.toml` pins one tag per app, one tag per repository-pinned plugin
  package, and the kit tag; `path` plugin packages live in the suite checkout.
  A suite release names exactly those tags and package versions;
  `REVISIONS.txt` records them. Channel entries name the source commit and
  digest reached by the producer build.
- The channel repository and its internal URL are local configuration
  (`~/.warp/channels.json`), never committed here.
- **Kit crates:** the apps pin `warpui-kit-*` by git tag in their own
  `Cargo.toml`; the root `[patch."https://github.com/enginkirmaci/warp-suite"]`
  table swaps that source for the local `kits/` paths in a linked workspace.
  `[workspace.dependencies]` carries only the kit crates shared within this
  workspace (`-core`, `-build`, `-diff`, `-platform`), not every kit. The kits
  live in this repo as members of the one suite workspace (root `Cargo.toml`),
  so a release builds from this repo alone. The suite commit is the kits'
  provenance — no sync step, no second copy. Cargo resolves from the committed
  root `Cargo.lock`; a linked local app build may extend it, and that
  extension is not committed.

## CI

- `suite-ci.yml` runs the suite gate: the pinned-kit-tag check, `check-pins.py`,
  `version.py check`, `cargo fmt --all --check`, the manifest, documentation,
  residue, icon and UI checks, and clippy (`-D warnings`) and tests for the
  kits and `warp-installer`.
- Each app repository's `ci.yml` calls the reusable `app-ci.yml` gate and
  passes only its differences (extra core crate, extra apt packages or
  environment, locked bin build, Windows job). Warp Agent passes
  `core_crate: warp-agent-core`, `build_bins: true`, `windows: true` so both
  binaries build on Linux and Windows and the headless crate's gates run.
  Warp Scribe's fcitx5 addon job stays inline because it is genuinely
  app-specific.
- Each app's `release.yml` calls the reusable `app-release.yml` pipeline. The
  pipeline checks tag vs `version.toml`, builds with the engine's standalone
  form, writes one `SHA256SUMS`, and publishes the independent GitHub release.
  Packaging assets and app-specific hooks stay in the app repository.
- `suite-release.yml` downloads the pinned app releases, verifies checksums,
  and assembles the combined suite with the engine's `suite assemble`. It never
  rebuilds an app.
- The reusable app workflows are referenced at `@main` from the app
  repositories. Push the suite changes first; reusable workflow check-run names
  can differ from the old inline job names.
