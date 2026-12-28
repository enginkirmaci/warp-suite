# warp-installer

The delivery engine for warp-suite: clone and sync app and pinned plugin
checkouts, build, package, install and remove app and plugin packages, publish
and update team channels, and assemble releases.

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
repository commit; a native plugin also hashes its `Cargo.toml`/`Cargo.lock`,
source files, pinned toolchain and native build rules. Configured plugin
sources live in `[plugins.<name>]` in `suite.toml` (see
`docs/agents/delivery.md`).

## Plugin packages

Plugin packages are configured beside the apps in `suite.toml`:

```toml
[plugins.pomodoro]
app = "warp-station"
path = "plugins/pomodoro"
requires = []
```

Each `[plugins.<name>]` entry names one source:

- `path` is a package directory containing `plugin.json` (relative to the
  suite checkout or absolute);
- `app` with `path` names a package directory inside an existing
  `[apps.<name>]` checkout (`apps/<name>/<path>`); the path must be relative
  and stay inside that checkout, and `warp-installer setup` provisions it with
  the app checkout. The first-party `plugin:pomodoro` package lives at
  `plugins/pomodoro` inside the Station checkout;
- `repo` with `tag` pins a plugin repository whose checkout lives under
  `plugins/<name>`.

`app` and `repo` are mutually exclusive and an app source requires `path`.
`warp-installer setup` clones and links missing pinned plugin checkouts and
`sync` fast-forwards them; path and app packages live in an existing checkout
and have no separate checkout to sync. The entry's `requires` must match the
package manifest.

`plugin.json` (schema version 1) declares `id`, `name`, `version`, optional
`description`/`window`, optional `surface` (`"rail"` default or `"tools"`),
optional `platforms` (non-empty array of `linux`/`windows`; absent means both),
`requires`, and exactly one runtime source:

- `executable` keyed `linux`/`windows` for a process plugin;
- `library` keyed `linux`/`windows` plus `abi_version: 1` for a native plugin.
  `abi_version` is required with `library`, only `1` is accepted, and
  `window: true` is rejected. `requires` may be empty;
- neither runtime file for an **app-backed** package, whose `requires` must be
  non-empty.

`platforms` limits which host platforms a package supports. On a platform the
manifest does not list, `build` (without an explicit `--plugin`), channel
`publish` and staging skip the package (reporting `not built on <platform>`);
an explicit `warp-installer build --plugin <name>` or `channel publish
--plugin <name>` selection fails with `not available on <platform>`. The
first-party suite declares five `surface: "tools"` plugins from the Station
checkout — `formatters`, `clipboard-password`, `nuget-local` and the
Windows-only `snapit` (requiring `app:warp-snapit`) and `keep-awake` — in
`suite.toml` beside `pomodoro`.

`requires` lists canonical `app:`/`plugin:` package ids with no self-reference
or duplicates; the Installer rejects dependency cycles at publish and install
time. Library paths must be relative and stay inside the package, and the
current platform's library is checked as a regular file in installed payloads
(Unix execute bits are not required). A git checkout packages only its
tracked files, including `plugin.json` and any declared executable; symlinks
and untracked files are excluded.

A native plugin source is a Cargo package with exactly one `cdylib` target
(an additional `rlib` target is fine) and its own lockfile. `build --plugin`
compiles it in release mode with `--locked` using the suite's shared target
directory and pinned toolchain, and stages only `plugin.json` and the current
platform's library at its declared path; Cargo and source files never enter
the payload. The source tree does not need the library to exist before the
build.

Plugin packages build and publish like apps: `build --plugin <name>` packages
one plugin under `dist/<platform>/plugins/<id>/`, `build --changed` records
content-based fingerprints, `channel publish` adds them to the manifest's
`plugins` section with their own `artifacts/plugins/...` tag namespace and
retention window, and `suite assemble` places them under `plugins/<id>/` in
the combined bundles and package index. `install --bundle` installs them to
`~/.warp/station/plugins/<id>/` (preserving `~/.warp/station/plugin-data/<id>/`
on removal), and `update` updates channel plugins unless `--app` selects apps
only. `suite assemble` stages a native plugin from `dist/<platform>/plugins/<id>/`
for each platform bundle, building the host platform on demand. The combined
suite release builds, in its Linux and Windows jobs, every configured plugin
package supported on that platform (Linux job: Linux-supported packages;
Windows job: Windows-supported packages) and hands those payloads to
`suite assemble`. See
`docs/agents/delivery.md#plugin-packages` for the full contract.

## Local build and install

```sh
warp-installer install --local --build --app warp-notes  # Build Warp Notes without an archive and install it locally.
warp-installer install --local --build --plugin pomodoro  # Build and install one configured plugin natively.
warp-installer install --local --build  # Build and install all supported apps and configured plugins locally.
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

`--plugin NAME` selects configured plugins from `suite.toml` (with `build`
semantics: no selector selects all apps and configured plugins, `--app` alone
selects apps only, `--plugin` alone selects plugins only). Plugin builds write
the payload under `dist/<platform>/plugins/<id>/`; installing a local plugin
copies that payload into `~/.warp/station/plugins/<id>/` and records a
`local-build` package in `packages.json`. `packages on plugin:<id> --source
local-build` reinstalls one from a built or recorded local plugin payload, and
`packages off plugin:<id>` removes its installed files while keeping the
recorded local source.

On Windows, installing an app creates its Start Menu shortcut natively through
the Windows shell COM interfaces (no PowerShell is spawned) and records it in
the installed files so uninstall removes it. Pass `--no-shortcut` to `install`
(local or bundle), `update` or `packages on` to skip creating shortcuts for
that run. Running-process detection, graceful and forced termination, and HKCU
Run autostart cleanup also use native Windows APIs, so no installer command
spawns PowerShell, `tasklist` or `taskkill`.

## Packages

```sh
warp-installer packages list  # Installed and available app and plugin packages.
warp-installer packages list --installed  # Only what is installed on this machine.
warp-installer packages list --available --kind plugin --channel team  # Available plugins from team.
warp-installer packages on app:warp-notes  # Install a package (and its missing dependencies).
warp-installer packages on plugin:pomodoro --dry-run  # Show the plan; change nothing.
warp-installer packages on app:warp-notes --source local-build  # Pick a source when several offer it.
warp-installer packages off plugin:pomodoro  # Remove a package's owned files and registration.
warp-installer packages off app:warp-notes --yes  # Approve closing a running process.
```

`packages` uses canonical ids `app:<slug>` and `plugin:<slug>` and one set of
sources: `channel` (the selected channel manifest), `suite` (the installed
combined suite bundle's package index and recorded bundle directory),
`local-build` (a suite-local payload under `dist/`, for apps or built plugins) and
`local-plugin` (a plugin folder recorded as a local source, plugins only). None
of the `packages` commands takes `--root`; suite-local builds are discovered
from the current directory's warp-suite checkout. A `local-plugin` source
rejects native `library` manifests (the Station Add plugin flow rejects them
too); native plugins install from a channel, suite bundle or `local-build`
payload, while process plugins also keep working from a local folder.

`packages list` is read-only (it may fetch the configured channel manifest) and
merges every known source into one line per canonical id: state (`installed` /
`not installed`), kind, name, version, platform, `requires` and the source
labels. A source offering another version shows `@version`; an unavailable
source shows its reason. `--installed` and `--available` are exclusive
(`--available` is every not-installed entry, even when its source currently
reports unavailable), `--kind app|plugin` filters, and `--channel NAME` selects
a configured channel instead of the default or sole one. Broken sources print
`unavailable <source>: <reason>` lines without failing the listing; a corrupt
`~/.warp/packages.json` is an error and is never rewritten. A package a channel
retired is shown as a channel source unavailable with `retired from channel
<name>`; `packages on` refuses it, and `warp-installer update` removes an
installed copy when that channel installed it.

`packages on <id>` installs the package and its missing dependencies, with
dependencies first. With one available source it picks it automatically; when
several offer the package it stops with an ambiguity error that lists them and
asks for `--source channel|suite|local-build|local-plugin`. An explicit
`--source` must suit the package kind (`local-plugin` only for plugins) and be
available. `--channel NAME` selects the
manifest a `channel` source resolves against and cannot be combined with an
explicit non-channel `--source`. Missing dependencies are resolved from the
requiring package's source when that source uniquely offers them, otherwise from
their single available source; ambiguity in either step, a missing dependency or
a dependency cycle aborts before anything changes.

- **Idempotence.** `on` of an installed package prints `already installed` with
  its version and source and changes no package state (a pending legacy
  channel-state migration may still be recorded once; change source with `off`,
  then `on`). `off` of an absent package prints `already off` and succeeds.
- **Removal and dependents.** `off` refuses while another installed package
  requires the target, names the dependents and suggests turning them off
  first; there is no cascade. Removing a dependent never removes its
  dependency. `off` removes only the package's owned files, its app registry
  entry (apps), channel-state entry, bundle membership and package record.
  Empty plugin folders are pruned; unowned files, plugin data
  (`~/.warp/station/plugin-data/<id>/`), local source records and Station
  activation preferences stay.
- **Dry run.** When there is work, `--dry-run` prints `would install`,
  `would update` or `would remove` lines and ends with
  `dry run: no files or settings were changed`; an idempotent no-op prints its
  `already installed` or `already off` line instead. It installs, writes,
  removes and closes nothing (resolving a channel source still reads the
  channel manifest).
- **Close prompts.** `on` and `off` check for processes running from the files
  they will replace or remove (suite apps, CLI companions and plugin
  executables) and ask before closing them. `--yes` (`-y`) approves closing
  without asking and is required in a non-interactive session while such
  processes run; declining aborts before any change.
- **Modes.** App packages from a combined suite bundle cannot be mixed with
  `channel`/`local-build` app packages: an indexed bundle install refuses while
  channel/local app packages are installed, `on` of a channel/local app refuses
  while a bundle is installed, and a `suite` source needs the installed bundle.
  Plugin packages are independent of that app split; an indexed bundle install
  still refuses a plugin id already installed from channel or `local-plugin`.
- **Installation is not activation.** `packages on/off` never writes Warp
  Station's activation settings; enabling or disabling an installed package is
  Station's own action.
- **Persistence and migration.** `~/.warp/packages.json` is the shared package
  registry (`schema_version` 1) written by the Installer and by Station's Add
  plugin flow for its `local-plugin` record only; `~/.warp/channel-state.json`
  keeps its channel digest/file cache with an optional `plugins` map, and
  `~/.warp/bundle-install.json` records bundle files, app registrations,
  package membership and the bundle source. Legacy channel-state installs are
  mirrored into the registry when a mutating command touches package state
  (existing records win, idempotently), and `packages list` shows them without
  writing. A combined bundle with a `package-index.json` records its packages
  and can be toggled per package; an older bundle without one is reported as
  having no package index and only supports whole-bundle install/uninstall.

Schemas, ownership and field-by-field rules are in
`docs/agents/settings-schema.md#package-registry`.

## Running apps and CLIs

`install`, `update`, `uninstall`, `packages on` and `packages off` replace or
remove the binaries of the selected packages. Before they write or delete
anything, they look for suite apps and their CLI companions (`warp-agent-cli`,
`warp-flow-cli`, `warp-scribe-cli`, …) and plugin executables that are running
from those files, or from a dev build of the same binary.
Each process is printed and the engine asks
`Close these running suite apps/CLIs and continue? [Y/n]`. Answering no aborts
before any file or state is changed; Enter or yes closes the processes — SIGTERM
then SIGKILL on Linux, WM_CLOSE to top-level windows then TerminateProcess on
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
warp-installer channel publish team --plugin pomodoro  # Publish changed plugin packages to team.
warp-installer channel publish team --retire plugin:pomodoro  # Withdraw a package from team on this platform.
warp-installer channel publish team --local  # Publish local dist payloads without syncing or building.
warp-installer channel publish team --dry-run  # Show what would be published to team without pushing.
warp-installer update --channel team  # Install team artifacts that differ from the installed state.
warp-installer update --channel team --dry-run  # Show what would be fetched and installed without changing anything.
```

`channel set` saves a named channel repository. New channels default to the
current host platform, and `--platform` lists the platforms allowed to publish
to that channel. `channel publish` syncs and publishes only changed apps and
plugin packages, reusing an artifact whose fingerprint still matches the
manifest, and refuses to run on a platform the channel does not allow. With no
selector it publishes both kinds; `--app` narrows to apps and `--plugin`
narrows to plugins (both may be given). Plugin entries go in the manifest's
optional `plugins` map, keyed by bare plugin id then platform, and use their
own `artifacts/plugins/<plugin>/<platform>/<sha256hex>` tag namespace; each
package keeps its own newest-three retention window. Older manifest readers
ignore `plugins`, and `manifest.json` stays at `schema_version` 1.

`channel publish` can also withdraw packages. A full publish (no
`--app`/`--plugin`/`--retire` selector) retires every active package for the
current platform that is no longer configured in `suite.toml`/`[plugins]`;
`--retire <package-id>` retires named packages explicitly and can be combined
with publishing other packages. A retire-only publish builds and syncs nothing.
Retiring removes the active entry, keeps its artifact tags, and records a
tombstone in the manifest's optional `retired` map as the package's last active
entry, so a later publish can reuse the artifact and its retention window; an
active package that still requires a retired package makes the publish fail.
Publishing the package again clears the tombstone. An explicit `--retire` on a
package that is still configured is temporary: the next full publish publishes
it again, so remove it from the configuration to keep it retired. `--dry-run`
prints `would retire` without changing the channel.

`update` fetches and installs artifacts whose digest differs from the installed
state on a team machine. It updates channel-sourced plugin packages together
with their missing dependencies; `--app` narrows the update to apps only.
Packages retired on the channel are removed when `update` runs, but only when
this channel installed them; local, suite-bundle and other-channel installs are
reported and left in place. With `--app`, retired plugins that depend (directly
or transitively) on a selected retired app are removed with it. Running
processes are closed through the normal prompt, user data and Station
activation preferences stay, and `--only-missing` reports retired installs
without removing them.

Installed app and plugin state is kept in `~/.warp/packages.json` (canonical)
and `~/.warp/channel-state.json` (channel digest/file cache; its optional
`plugins` map carries channel plugin metadata).

`channel publish --local` packages the payloads that local builds already
produced under `dist/<platform>/<app>/` and `dist/<platform>/plugins/<id>/` and
publishes them without syncing or building. It accepts dirty and non-`main`
checkouts, reads the checkout only for the facts a manifest entry needs, and
reuses a payload whose bytes are unchanged; a staged plugin payload is verified
against its configured package. Only the channel repository is contacted, so it
works when the app origins are unreachable.

## Inspect

```sh
warp-installer --version  # The engine line, not the suite version.
warp-installer status  # Host platform, configured channels, managed installs.
warp-installer list  # The ~/.warp/apps.json registry this engine owns.
warp-installer doctor  # Fail when a registered path is missing.
warp-installer packages list  # Installed and available packages from every source.
```
