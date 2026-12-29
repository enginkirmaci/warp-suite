# Delivery: build, publish and install through warp-installer

`warp-installer` is the suite's one delivery engine. Agents do not hand-roll
`cargo build` + copy + tar + install steps for a deliverable: they pick the
subcommand that matches the intent, run it from a warp-suite checkout, and read
its output. This guide maps intent to command and explains when the engine is
allowed to skip work. The same engine owns package-level install and removal
for apps and plugin packages (`packages list/on/off`); the guides below cover
the build and publish side first and the package lifecycle after.

The exit status is the contract: `0` means every selected step succeeded, any
other value prints `warp-installer: <cause>` on stderr. One deliberate
exception: `channel publish` exits `0` when a selected package is `unavailable`
(for example a dirty or non-`main` checkout), keeping its previous artifact and
recording `source_available: false`; build failures (`failed`) still exit
non-zero. `--help` is grouped by workflow, and `warp-installer --version` names
the engine build.

## Know which checkout you are in

- **warp-suite checkout** — the suite root (`suite.toml`, `kits/`, `apps/*`
  and `plugins/*` links). Suite-mode commands run here; `--root DIR` points at
  another one.
- **app checkout** — an app repository (`apps/<name>` is a link to the sibling
  clone). `build --standalone` runs here or with `--root`.

One-time per machine:

```sh
cargo build --release -p warp-installer            # the engine comes from this repo
./.build/target/release/warp-installer setup       # clone missing apps, links, target/kit links
python3 scripts/meta/version.py install-hooks      # suite version hook
```

`warp-installer sync` fast-forwards the suite and the linked app and pinned
plugin checkouts on `main`; it never merges, rebases, resets or stashes, and
leaves dirty, diverged or non-`main` trees alone and reported.

## Choose the command by intent

| Intent | Command | Writes |
|---|---|---|
| Tight inner loop | `cargo build -p <app>` | `.build/target` |
| Suite-local package of one app | `warp-installer build --app <app>` | `dist/<platform>/<app>/` |
| Package only what changed | `warp-installer build --changed` | `dist/…` and `.build/warp-suite-build.json` |
| Package one configured plugin | `warp-installer build --plugin <name>` | `dist/<platform>/plugins/<id>/` |
| Preview the changed-only decision | `warp-installer build --changed --dry-run` | nothing |
| One app's release asset (app repo) | `warp-installer build --standalone` | `<app>/dist/` (flat) |
| Kit source snapshot | `warp-installer kit build` | `dist/kits/` |
| Publish changed apps and plugins to the team | `warp-installer channel publish [name]` | the channel repository |
| Withdraw an app or plugin from a channel | `warp-installer channel publish [name] --retire <package-id>` | the channel repository |
| Publish local builds without sync | `warp-installer channel publish [name] --local` | the channel repository |
| Install locally built payloads | `warp-installer install --local [--build] [--app NAME]... [--plugin NAME]... [--no-shortcut]` | `~/.local`, `~/.warp/*.json` (plugins under `~/.warp/station/plugins/`) |
| Install a combined bundle | `warp-installer install --bundle <dir> [--no-shortcut]` | prefix, registry, bundle state |
| Install or remove one package from any source | `warp-installer packages on <id> [--no-shortcut]` / `packages off <id>` | prefix, registries, package state |
| List installed and available packages | `warp-installer packages list` | nothing |
| Update a team machine, removing retired channel installs | `warp-installer update --channel <name> [--no-shortcut]` | prefix, registry, channel state |
| Remove what an engine installed | `warp-installer uninstall …` | prefix, registry, state |
| Let apps launch each other in dev | `warp-installer register --bundle .build/target/release` | `~/.warp/apps.json` |
| Inspect the configured state | `warp-installer status`, `warp-installer doctor` | nothing |

Daily development:

```sh
warp-installer build --changed --dry-run   # what would rebuild?
warp-installer build --changed             # rebuild only that
warp-installer register --bundle .build/target/release
warp-installer install --local --build --app warp-notes
```

Suite-local builds (`build` and `install --local --build`) compile kits from
`kits/` via the root `[patch]` table and redirect git fetches of the kit
repository URL to the local suite checkout (`insteadOf`), so Cargo's tag-ref
lookup never contacts GitHub. Standalone builds keep resolving the pinned git
tag normally. A kit tag that an app pins must exist as a tag in the local
warp-suite checkout for a fresh lockfile resolve.

Release-shaped work:

```sh
# in an app checkout, from its release workflow or by hand
warp-installer build --standalone --allow-dirty   # local check only; the release job omits --allow-dirty

# in warp-suite
warp-installer kit build
warp-installer channel publish team --dry-run
warp-installer channel publish team
warp-installer channel publish team --local        # local dist payloads only, no sync or build
warp-installer suite assemble --version <suite version>
```

`channel publish --local` is the producer-side offline path. It packages what
`install --local --build` (or `build`) already left under
`dist/<platform>/<app>/` and publishes it without syncing the suite or app
checkouts and without running cargo. A dirty or non-`main` checkout is allowed;
the manifest fingerprint covers the payload bytes and app facts, so an
unchanged payload is reused and a rebuilt one is republished. Use it when the
app origins are unreachable or when the intent is to ship exactly the builds
installed locally. The normal `channel publish` still syncs and builds from
source for release-shaped publishing.

## The change-detection contract

`build --changed` and `channel publish` compute one fingerprint per app and
build only when the fingerprint, the build record and (for a publish) the
channel manifest disagree. Plugin packages have their own content-based
fingerprints in the same build record (see [Plugin packages](#plugin-packages)).
An app fingerprint covers:

- the app commit and whether the app checkout is dirty;
- the host platform and the engine's `FINGERPRINT_VERSION`;
- the workspace `Cargo.toml` **with `[workspace.package] version` normalized
  out**, `rust-toolchain.toml`, `.cargo/config.toml` and the `rustc` version;
- the app's `app.toml`;
- every kit crate that app actually compiles, byte for byte, including each
  kit manifest's version (the core kit embeds it in the binary).

It deliberately does **not** cover:

- `version.toml` — the suite, kit and engine lines are release facts, not build
  inputs, and the suite PATCH moves on every commit;
- the root `Cargo.toml` version line — there is none any more, and a stale one
  is ignored;
- `Cargo.lock` — a linked app build extends the lockfile for reasons that do
  not change that app's own graph.

What that means in practice:

| Change | Effect |
|---|---|
| a docs-only or app-version commit in warp-suite | no app rebuilds |
| a commit in one app checkout | that app rebuilds |
| a kit source change | every app whose kit closure includes that kit rebuilds |
| a kit release (`version.py bump-kit`) | same set rebuilds once, because the kit manifest version is an input |
| `FINGERPRINT_VERSION` bump in the engine | one full rebuild, then skips again |
| a channel manifest already recording the same fingerprint | `reuse`, no build, no upload |

The first publish after the kit-versioning migration rebuilds every app once:
the kit manifests carry new versions. After that, an unchanged second publish
does zero builds and zero uploads.

## Plugin packages

Plugin packages are configured beside the apps in
[`suite.toml`](../../suite.toml):

```toml
[plugins.pomodoro]
app = "warp-station"
path = "plugins/pomodoro"
requires = []
```

Each `[plugins.<name>]` entry names exactly one source:

- `path` is a package directory containing `plugin.json`, relative to the
  suite checkout (or an absolute local directory). A `path` entry is not a pin,
  so setting `tag` on it is rejected.
- `app` with `path` names a package directory inside an existing
  `[apps.<app>]` checkout at `apps/<app>/<path>`. The path must be relative and
  stay inside the checkout; `app` and `repo` are mutually exclusive and an app
  source requires `path`. The first-party `plugin:pomodoro` package lives at
  `plugins/pomodoro` inside the Station checkout and is built from there;
  `warp-installer setup` already provisions the Station checkout, so no
  separate Pomodoro checkout exists. A missing app checkout tells the user to
  run `warp-installer setup`.
- `repo` with `tag` pins a plugin repository whose checkout lives at
  `plugins/<name>` in the suite checkout, mirroring an app pin's `apps/<name>`
  checkout. `warp-installer setup` clones a missing checkout to the sibling
  source directory and links it; `warp-installer sync` fast-forwards it, and
  `--plugin <name>` narrows the sync run to named plugin entries. Builds read
  the linked checkout; no clone happens during a build. `.gitignore` ignores
  `plugins/*` checkouts and keeps no first-party package in this repository.
  Entry names are lowercase slugs so they are safe path components.

`requires` repeats the canonical package ids in the package's `plugin.json`
(order aside); the build refuses a missing, self-referential, duplicated or
mismatched requirement, a duplicate plugin id, and any manifest or executable
or native library that fails the Station plugin-manifest rules.

A plugin package root carries `plugin.json` (schema version 1). Its `requires`
lists canonical `app:`/`plugin:` package ids (no self-reference, no duplicates;
the engine rejects dependency cycles before publishing or installing).
Optional `surface` (`"rail"` default or `"tools"`) tells Station where the
plugin's page lives; optional `platforms` (non-empty unique list of
`linux`/`windows`; absent means both) limits the hosts the package supports.
Builds without an explicit `--plugin`, channel `publish` and suite-bundle
staging skip a package whose `platforms` excludes the host; an explicit
selection fails with `<id> is not available on <platform>`. Station reads the
same field: on an unsupported host the package stays visible but activation is
blocked with `plugin '<id>' is not available on <platform>`.
The runtime source is exactly one of:

- `executable`, a process plugin: the current platform's entry is required,
  must resolve inside the package and must be executable on Unix;
- `library` plus `abi_version`, a native plugin: `abi_version` is required and
  only `1` is accepted, `window: true` is rejected, `requires` may be empty,
  and the current platform's library path is required and must resolve inside
  the package as a regular file (Unix execute bits are not required);
- neither runtime file, a legacy **app-backed** package: `requires` must be
  non-empty. Station registers no built-in adapters, so this form is currently
  not runnable; native library plugins are the supported in-process runtime.

The first-party `plugin:pomodoro` package is a native plugin with
`library`, `abi_version: 1` and no `requires` dependency. The five first-party
tool plugins (`formatters`, `clipboard-password`, `nuget-local`, `snapit`,
`keep-awake`, all `surface: "tools"`) follow the same contract; `snapit`
requires `app:warp-snapit` and both it and `keep-awake` declare
`platforms: ["windows"]`. The full manifest contract is in
[`settings-schema.md#plugin-manifest`](settings-schema.md#plugin-manifest).

For a process plugin in a git checkout, a plugin package is its **tracked
files only**: ignored and untracked files, a root `.git` file and nested `.git`
metadata are never packaged or fingerprinted, and `plugin.json` plus any
declared executable must be tracked. A local non-git package directory
packages its regular files while still skipping `.git` entries. Symlinks are
refused. The manifest version also becomes part of the archive name, so path
separators, Windows-hostile characters and trailing dots or spaces are rejected
before both `--dry-run` and a real build.

A native plugin source is a Cargo package with its own `Cargo.toml`,
`Cargo.lock` and exactly one `cdylib` target (an additional `rlib` target is
fine). The Installer builds it for the host platform in release mode with
`--locked`, using the suite's pinned toolchain and shared `.build/target`
directory. The built library filename must match the basename of the
manifest's current-platform `library` path. The source manifest does not need
the library file to exist before the build; the library is checked after the
build and in installed payloads.

```sh
warp-installer build                      # all apps and all configured plugins
warp-installer build --plugin pomodoro    # one plugin, leaving apps alone
warp-installer build --changed --dry-run  # report app and plugin rebuilds
```

Plugin packaging writes `dist/<platform>/plugins/<id>/`:

- `<id>-<version>-linux.tar.gz` (top-level payload directory) or
  `<id>-<version>-windows-x64.zip` (flat payload), with `plugin.json` at the
  package root plus any assets and, for a process plugin, its executables;
- the staged payload directory of the same base name beside the archive.

For a native plugin the payload contains **only** `plugin.json` and the
current platform's library at its declared relative path; source files,
`Cargo.toml`, `Cargo.lock` and `target/` are never packaged.

`build --changed` records plugin fingerprints (keyed by suite entry name) in
`.build/warp-suite-build.json`'s `plugins` map. A plugin fingerprint is a hash
of the packaged files and manifest metadata, the host platform and the plugin
packaging version; unlike an app fingerprint it is not tied to a repository
commit, so a commit elsewhere in the suite does not repackage an unchanged
plugin. A native plugin fingerprint also covers its `Cargo.toml`,
`Cargo.lock`, source files, pinned toolchain and native build rules. Reference
builds still refuse a dirty package checkout unless `--allow-dirty` is passed.
`build --plugin <name>` validates only the selected plugin entries; a full
build validates every configured entry and a missing repo or app checkout tells
the user to run `warp-installer setup`.

### Publishing, updating and bundling plugins

- `channel publish [name]` publishes configured plugins beside apps: with no
  selector it publishes both kinds, `--app` narrows to apps and `--plugin`
  narrows to plugins (both may be given). `--local` verifies the staged plugin
  payload against its configured package before publishing. Plugin entries go
  in the channel manifest's optional `plugins` map (keyed by bare plugin id,
  then platform) with `name`, `requires`, optional `executable`, version,
  digest, size, format, archive and tags; the manifest stays at
  `schema_version` 1 and older clients ignore the section. Plugin artifacts use
  their own tag namespace `artifacts/plugins/<plugin>/<platform>/<sha256hex>`,
  separate from apps, and each plugin keeps its own last-three retention window.
  `channel update` installs and updates channel-sourced plugins together with
  their missing dependencies; `--app` narrows update to apps only.
- **Retiring a package.** A full `channel publish [name]` reconciles the current
  platform's active manifest entries with the configured suite: an app or
  plugin that is no longer configured is retired instead of silently dropped.
  `--retire <package-id>` (repeatable) retires named packages explicitly, can
  be combined with `--app`/`--plugin`, and by itself builds and syncs nothing.
  Retirement removes the active entry, keeps the artifact tags, and records the
  last active entry in the manifest's `retired` map, so republishing can reuse
  the artifact and its retention window. Publishing a package again clears its
  tombstone; an explicit `--retire` on a package still in the configuration is
  temporary because the next full publish publishes it again. Retiring a
  package that an active package still requires fails the manifest check;
  retire the dependents too or keep their dependency active. Older clients
  ignore `retired` and never remove an installed copy. New clients remove only
  copies this channel installed, dependents before dependencies; local,
  suite-bundle and other-channel installs stay and are reported. With `--app`,
  retired plugins that depend (directly or transitively) on a selected retired
  app are removed with it. Retirement runs before the run installs or updates
  anything, so a blocked removal fails before other packages change.
  `--only-missing` reports retired installs without removing them, and
  `--dry-run` prints the plan.
- `suite assemble` stages each configured plugin into every platform bundle it
  supports, under `plugins/<id>/`, and adds a package-index entry that owns
  those `plugins/<id>/...` files (plus the platform executable when declared).
  Native plugins are staged from their built payload under
  `dist/<platform>/plugins/<id>/`; the host platform is built on demand when
  that payload is absent, while another platform's payload must have been
  built on that platform and staged there before assembly. The native payload
  in the bundle contains only `plugin.json` and the platform library; shared
  or colliding bundle files stay unowned. `REVISIONS.txt` records
  `plugin <entry> <tag or manifest version>`.
- `install --bundle` on an indexed bundle installs plugins to
  `~/.warp/station/plugins/<id>/`, records them in `~/.warp/packages.json` and
  the bundle state, and reports the plugin count. `uninstall --bundle` removes
  them; `packages off plugin:<id>` removes one plugin and its bundle membership
  while the bundle's apps and other plugins stay. User data under
  `~/.warp/station/plugin-data/<id>/` is never touched by either command.

## Packages

`warp-installer packages` is the package-level front end over every app and
plugin source. `on` installs on this machine, `off` removes, and neither
activates anything in Warp Station. Canonical package ids are `app:<slug>` and
`plugin:<slug>` (lowercase ASCII, digits and single hyphens, at most 40
characters).

```sh
warp-installer packages list
warp-installer packages list --installed
warp-installer packages list --available --kind plugin --channel team
warp-installer packages on plugin:pomodoro --dry-run
warp-installer packages on app:warp-notes --source local-build
warp-installer packages off app:warp-notes --yes
```

`packages list` is read-only (it may fetch the selected channel manifest). It
lists every installed package, even when its source is gone or another channel
is selected, plus available packages from the selected channel manifest, the
installed suite bundle's package index, suite-local `dist/` payloads and
recorded local sources, merged once per canonical id. `--installed` and
`--available` are exclusive; `--kind` and `--channel` filter; `--available` is
every not-installed entry, even when its source currently reports unavailable.
Each line shows the state (`installed` or `not installed`), id, kind, name,
version, platform, `requires` and source labels; a source offering another
version shows `@version`, and an unavailable source is listed with its reason.
Unreadable sources print an `unavailable <source>: <reason>` line without
failing the listing; a corrupt package registry is an error and is never
rewritten. A package retired on the selected channel is listed as an
unavailable channel source with `retired from channel <name>`; `packages on`
refuses it. `warp-installer update` removes an installed copy when that channel
installed it and leaves other sources alone.

The flags belong to their commands: `packages list` takes `--installed`,
`--available`, `--kind` and `--channel`; `packages on` takes the package id,
`--source`, `--channel`, `--dry-run`, `--no-shortcut` and `--yes` (`-y`);
`packages off` takes only the package id, `--dry-run` and `--yes` (`-y`).

Sources and what `on` / `off` do:

| Source | Kinds | Where it comes from | `on` | `off` |
|---|---|---|---|---|
| `channel` | app, plugin | selected channel manifest (`--channel`, else default or sole channel) | fetch, verify and install the artifact | remove the installed copy |
| `suite` | app, plugin | installed combined suite bundle's package index and recorded bundle directory | install that package from the index | remove only that package's owned files and membership |
| `local-build` | app, plugin | suite checkout's staged payload (`dist/<platform>/<app>/` for apps, `dist/<platform>/plugins/<id>/` payload for plugins) | install the payload | remove the installed copy; local source stays recorded |
| `local-plugin` | plugin only | folder recorded as a `local-plugin` source | reinstall from the folder | remove the installed copy; source record and data stay |

None of the `packages` commands takes `--root`; suite-local builds are read from
the current directory's warp-suite checkout. A `local-plugin` source rejects a
native `library` manifest (the Station Add plugin flow rejects it too); native
plugins install from a channel, suite bundle or a `local-build` payload
(`warp-installer install --local --build --plugin <entry>` builds and installs
it directly), while process plugins also work from a local `local-plugin`
folder.

`install --local` (with or without `--build`) takes `--app` and `--plugin`
selectors with the same scope rules as `build`: no selector installs all
supported apps and configured plugins; `--app` alone narrows to apps only and
`--plugin` alone to plugins only. Local plugin installs copy the staged payload
to `~/.warp/station/plugins/<id>/`, record a `local-build` package in
`~/.warp/packages.json` and never change Station activation. App channels and
local apps still refuse to mix; a local plugin install refuses a plugin id
managed by a channel or suite bundle. Station binaries must carry a
`warpui-kit-platform` version that allows `local-build` plugin records (older
Station builds read such a `packages.json` as unreadable until rebuilt against
it). A plugin-only run (`--plugin` without `--app`) is allowed while an
installed bundle is present; a bare `install --local` (no selectors) installs
apps too and therefore still refuses an installed app bundle. Without
`--plugin` selectors, a plugin managed by a channel or bundle is skipped with
its reason printed and the remaining plugins are still installed; with
explicit `--plugin` it fails with the same reason. If some package builds fail
during `install --local --build`, the packages that did build are installed and
the failed builds are reported before exiting non-zero.

- **Source selection.** With one available source, `on` selects it
  automatically. Multiple available sources are an ambiguity error listing
  them and telling the caller to pass `--source channel|suite|local-build|local-plugin`;
  no available source is an error listing each source's reason. An explicit
  `--source` must match the package kind (the Installer also refuses an
  incompatible source) and be available. `--channel` selects the manifest used
  when the source is `channel` and is rejected together with an explicit
  non-channel `--source`. Missing dependencies are resolved first from the
  requiring package's source when it uniquely offers them, otherwise from their
  single available source; an ambiguous or unavailable dependency fails before
  anything is changed.
- **Dependencies.** `on` installs missing `requires` packages before the
  requested package (a dry run prints them in that order). A missing
  dependency or a dependency cycle is an error and changes nothing. `off`
  refuses while another installed package requires the target and names the
  dependents; there is no cascade. Turning a dependent off never removes its
  dependency; switch the dependent off first, then the package it required.
  An app-backed plugin installs its app dependencies first and keeps them when
  the plugin is turned off later; the first-party native `plugin:pomodoro`
  package has no dependencies.
- **Idempotence.** `on` of an installed package prints `already installed` with
  its version and source and changes no package state (a pending legacy
  channel-state migration may still be recorded once); change source by turning
  it off first. `off` of an absent package prints `already off` and succeeds. A
  package that belongs only to a legacy index-less bundle is refused instead
  (see below).
- **`--dry-run`.** When there is work it prints the resolved plan (`would install`,
  `would update` or `would remove`) and ends with `dry run: no files or settings
  were changed`; an idempotent no-op prints its `already installed` or
  `already off` line instead. It exits without installing, writing, removing or
  closing anything (resolving a channel source still reads the channel
  manifest).
- **Close prompts.** Before `on` or `off` replaces or removes files, it lists
  processes running from those target files (apps, CLI companions and plugin
  executables) and asks before closing them. `--yes` (`-y`) approves closing
  without asking; from a non-interactive session `--yes` is required while such
  processes run; a declined prompt aborts before any change. `--dry-run` never
  closes anything, and `packages list` never asks.
- **Start Menu shortcuts.** On Windows, installing an app from any source
  creates its Start Menu shortcut under the `warp-suite` programs folder and
  records it in the installed files so uninstall removes it. The shortcut is
  written natively through the Windows shell COM interfaces; running-process
  detection, graceful and forced termination, and HKCU Run autostart cleanup
  likewise use Windows APIs. No installer command spawns PowerShell,
  `tasklist` or `taskkill`. Pass `--no-shortcut` to `install`, `update` or
  `packages on` to skip creating shortcuts for that run. An update installed
  with `--no-shortcut` drops the shortcut recorded by the previous install.
- **What `off` removes and keeps.** It removes the package's owned files (empty
  plugin folders are pruned; a folder holding unowned files stays), the app
  registry entry for an app, the channel-state entry, the bundle membership and
  the package record. It keeps user data (including
  `~/.warp/station/plugin-data/<id>/` and app settings), recorded local sources
  and Station activation preferences.
- **Activation is not installation.** Neither command writes Station's
  activation settings; the Installer has no GUI and does not enable, disable or
  restart anything in Warp Station.

## Package state, install modes and legacy bundles

- **One registry, shared ownership.** `~/.warp/packages.json` is the canonical
  package state and is written only through `warpui_kit_platform::packages`.
  The Installer writes every app record and every plugin it installs; Station
  writes only its `local-plugin` Add plugin record through the same API.
  Activation stays in Station's settings and the Installer never touches it;
  `~/.warp/apps.json` stays the Installer-only app execution registry. Schema,
  atomic/locked writes and field rules are in
  [`settings-schema.md#package-registry`](settings-schema.md#package-registry).
- **Local sources survive removal.** `local-build` payload roots and
  `local-plugin` folders are recorded in `local_sources`; `off` keeps them (and
  never deletes the plugin source folder or user data), so a later `on` can
  reinstall from the recorded source. A missing folder or payload is a
  source-unavailable error; a `local-plugin` manifest must still match its id
  and the plugin manifest contract.
- **Legacy channel state.** Mutating Installer commands that touch package
  state mirror channel-state app installs into the registry; existing records
  win and the migration is idempotent. `packages list` reports legacy installs
  without writing. `channel-state.json` remains the channel digest/file cache
  and keeps an optional `plugins` map for channel-installed plugin metadata;
  every existing Installer install, update, uninstall and `packages on/off`
  keeps it and the registry in step.
- **App install modes.** A combined suite bundle's app packages and
  channel/local-build app packages cannot coexist. An indexed `install --bundle`
  refuses while channel or local app records exist;
  `packages on` of a channel or local-build app refuses while a bundle is
  installed and says to run `uninstall --bundle` first; a suite-source `on`
  requires the installed bundle and a matching bundle path; `install --local`
  still refuses over a bundle. Plugin packages are independent of this app split
  and can coexist with either app mode and with each other, except that an
  indexed `install --bundle` refuses a plugin id already installed from channel
  or `local-plugin`, and a suite plugin source must be the installed bundle.
- **Whole bundle versus per package.** An indexed suite bundle installs and
  records every package with its owned files: `install --bundle` registers them
  all, `packages on/off <kind:id>` toggles one package (removing only its owned
  files, app registration, channel-state entry and bundle membership while the
  other packages and the bundle source stay), and `uninstall --bundle` removes
  the whole bundle. If the extracted bundle directory is gone, `off` still
  works and `on` reports the suite source unavailable. A legacy bundle without
  `package-index.json` keeps whole-bundle behavior: it has no per-package
  records, `packages list` reports that it has no package index,
  `packages on`/`off` refuse its packages, and `install --bundle` /
  `uninstall --bundle` install or remove everything (including any plugin
  payloads under `plugins/`). Plugin user data is never removed either way.

## Version lines and who moves them

`version.toml` holds three independent lines; `scripts/meta/version.py` is the
only writer. See [`versioning.md`](versioning.md) for the full rules.

```sh
python3 scripts/meta/version.py show --json       # suite, kit and engine facts
python3 scripts/meta/version.py bump-kit --dry-run
python3 scripts/meta/version.py bump-kit           # changed crates + kit line
python3 scripts/meta/version.py bump-engine patch  # engine CLI/schema change
python3 scripts/meta/version.py check              # what suite CI runs
```

`bump-kit` bumps only the kit crates that changed since the newest `kits-v*`
tag (or the ones named with `--crate`), plus the kit line version, then
refreshes `Cargo.lock` and prints the tag/push commands. Never edit a kit
manifest or engine version by hand; `check` fails on drift and reports a suite
version that crept back into the root `Cargo.toml`.

## Safety rules

- **A push or install needs the human's request.** `channel publish` pushes
  tags and the manifest; `update`, `install` and `uninstall` change the user's
  machine. Use `--dry-run` first, and never publish from a dirty or non-`main`
  app checkout (the engine refuses; do not work around it).
- **A full publish is also a catalog reconciliation.** It retires active
  packages for this platform that are no longer configured in the checkout, and
  those clients will remove on their next `update`. Publish from a complete,
  up-to-date suite checkout; from a partial checkout use `--app`/`--plugin` or
  `--retire` explicitly.
- **Never edit build output.** `dist/`, `.build/` and `target/` are generated;
  change the source, `app.toml` or the engine instead.
- **`--local` is for the local producer, not a release.** It intentionally
  publishes payloads built from a possibly dirty checkout; never use it for a
  committed reference artifact.
- **A release artifact needs a clean tree.** Plain `build` and `build
  --standalone` refuse dirty checkouts unless `--allow-dirty` is passed; use
  that flag only for a local preview, never for something published.
- **Read the prefix, not the exit status alone.** `unchanged`, `reuse` and
  `skip` are successes; `unavailable`, `missing` and `error` are not silent.
- **App packages use one install mode at a time.** A combined bundle's app
  packages cannot coexist with channel or local-build app packages; uninstall
  the bundle (`uninstall --bundle`) or the channel/local app first. Plugin
  packages are independent of that split and may coexist with either app mode;
  an indexed `install --bundle` still refuses a plugin id already installed
  from channel or `local-plugin`.
- **Running processes are closed only with approval.** Before `install`,
  `update`, `uninstall`, `packages on` or `packages off` replaces or removes
  files, it lists processes running from those files — suite apps, their CLI
  companions (`warp-agent-cli`, `warp-flow-cli`, `warp-scribe-cli`, …) and
  plugin executables — and asks before closing them. `--yes` (`-y`) approves
  closing without the question; without an interactive terminal the command
  refuses to continue while they run. `--dry-run` never closes anything.
- **Do not replace `sync` with `git pull`.** `sync` is the only checkout
  update that refuses to lose local work, and `setup` is the only command that
  clones a missing app.
- **Platform gates are real.** A channel lists the platforms allowed to
  publish; a host that is not listed is refused, and an app that does not
  support the host is `skip`ped (an explicit `--app` on it is an error).

## Failure recipes

| Symptom | Check |
|---|---|
| every app rebuilds on every run | `git status` in warp-suite for an unexpected workspace edit; `python3 scripts/meta/version.py check`; whether `FINGERPRINT_VERSION` changed |
| `app checkout is missing at …` | `warp-installer setup` (the app link is gone) |
| `… has uncommitted or untracked files` | commit the app checkout, or use `--allow-dirty` for a local-only build |
| `Cargo.lock is stale` | `python3 scripts/meta/version.py sync` |
| `channel … only accepts …` | `warp-installer channel set <name> <repo> --platform <host>` on a matching host, or run it there |
| `artifact digest mismatch` | do not install; the manifest and the tag disagree, report it |
| `active … requires retired package …` | the publish would leave an active package needing a withdrawn one; retire the dependent(s) in the same publish or restore the dependency |
| cannot retire `app:x`: required by … | an installed dependent still needs it; `update` stops before changing anything. Remove or turn off the dependent first, or retire it in the same channel update |
| `no channel configured` | `warp-installer channel set <name> <repo> --default` once |
| `left running: …` or `stdin is not interactive` | close the listed apps/CLIs and retry, or pass `--yes` so the engine closes them |
| `channel publish` fails with `unable to access 'https://github.com/...'` | it synced app checkouts first; use `--local` to publish existing dist payloads, or `--no-sync` to build the current clean checkouts without fetching |
| `package … is available from multiple sources` | pass `--source channel\|suite\|local-build\|local-plugin` |
| `cannot remove … required by …` | turn the named dependent(s) off first; `off` never cascades |
| `the installed combined suite bundle has no package index (legacy bundle)` | per-package toggles need an indexed bundle: `uninstall --bundle`, then `install --bundle` a new release |
| `package registry …` parse/schema error, or a source marked `unavailable` | restore or repair the corrupt registry first; never guess around it, and restore a missing bundle or local plugin folder before retrying |

## Where the rest lives

- [`versioning.md`](versioning.md) — the three lines, tags and release order.
- [`local-setup.md`](local-setup.md) — cloning, links, the dev loop, daily
  cargo commands.
- [`build-times.md`](build-times.md) — before treating a slow build as normal.
- [`../../README.md`](../../README.md#team-channel) — the channel model and
  the combined suite release.
- [`../../tools/warp-installer/README.md`](../../tools/warp-installer/README.md)
  — the command reference.
- [`settings-schema.md`](settings-schema.md#package-registry) — the shared
  package registry, Installer state files and delivery document schemas.
