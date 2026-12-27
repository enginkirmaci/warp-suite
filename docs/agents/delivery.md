# Delivery: build, publish and install through warp-installer

`warp-installer` is the suite's one delivery engine. Agents do not hand-roll
`cargo build` + copy + tar + install steps for a deliverable: they pick the
subcommand that matches the intent, run it from a warp-suite checkout, and read
its output. This guide maps intent to command and explains when the engine is
allowed to skip work.

The exit status is the contract: `0` means every selected step succeeded, any
other value prints `warp-installer: <cause>` on stderr. `--help` is grouped by
workflow, and `warp-installer --version` names the engine build.

## Know which checkout you are in

- **warp-suite checkout** — the suite root (`suite.toml`, `kits/`, `apps/*`
  links). Suite-mode commands run here; `--root DIR` points at another one.
- **app checkout** — an app repository (`apps/<name>` is a link to the sibling
  clone). `build --standalone` runs here or with `--root`.

One-time per machine:

```sh
cargo build --release -p warp-installer            # the engine comes from this repo
./.build/target/release/warp-installer setup       # clone missing apps, links, target/kit links
python3 scripts/meta/version.py install-hooks      # suite version hook
```

`warp-installer sync` fast-forwards the suite and the linked app checkouts on
`main`; it never merges, rebases, resets or stashes, and leaves dirty, diverged
or non-`main` trees alone and reported.

## Choose the command by intent

| Intent | Command | Writes |
|---|---|---|
| Tight inner loop | `cargo build -p <app>` | `.build/target` |
| Suite-local package of one app | `warp-installer build --app <app>` | `dist/<platform>/<app>/` |
| Package only what changed | `warp-installer build --changed` | `dist/…` and `.build/warp-suite-build.json` |
| Preview the changed-only decision | `warp-installer build --changed --dry-run` | nothing |
| One app's release asset (app repo) | `warp-installer build --standalone` | `<app>/dist/` (flat) |
| Kit source snapshot | `warp-installer kit build` | `dist/kits/` |
| Publish changed apps to the team | `warp-installer channel publish [name]` | the channel repository |
| Publish local builds without sync | `warp-installer channel publish [name] --local` | the channel repository |
| Install locally built payloads | `warp-installer install --local [--build]` | `~/.local`, `~/.warp/*.json` |
| Install a combined bundle | `warp-installer install --bundle <dir>` | prefix, registry, bundle state |
| Update a team machine | `warp-installer update --channel <name>` | prefix, registry, channel state |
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
path = "plugins/pomodoro"
requires = ["app:warp-pomodoro"]
```

Each `[plugins.<name>]` entry names exactly one source:

- `path` is a package directory containing `plugin.json`, relative to the
  suite checkout (or an absolute local directory). The first-party
  `plugin:pomodoro` package is the manifest-only directory
  `plugins/pomodoro`: it is app-backed, declares no executable, and relies on
  Station's built-in Pomodoro adapter with `app:warp-pomodoro` as its package
  dependency. A `path` entry is not a pin, so setting `tag` on it is rejected.
- `repo` with `tag` pins a plugin repository whose checkout lives at
  `plugins/<name>` in the suite checkout, mirroring an app pin's `apps/<name>`
  checkout. `warp-installer setup` clones a missing checkout to the sibling
  source directory and links it; `warp-installer sync` fast-forwards it, and
  `--plugin <name>` narrows the sync run to named plugin entries. Builds read
  the linked checkout; no clone happens during a build. `.gitignore` ignores
  other `plugins/*` checkouts and keeps the tracked first-party
  `plugins/pomodoro` package visible. Entry names are lowercase slugs so they
  are safe path components.

`requires` repeats the canonical package ids in the package's `plugin.json`
(order aside); the build refuses a missing, self-referential, duplicated or
mismatched requirement, a duplicate plugin id, and any manifest or executable
that fails the Station plugin-manifest rules.

For a git checkout, a plugin package is its **tracked files only**: ignored
and untracked files, a root `.git` file and nested `.git` metadata are never
packaged or fingerprinted, and `plugin.json` plus any declared executable must
be tracked. A local non-git package directory packages its regular files while
still skipping `.git` entries. Symlinks are refused. The manifest version also
becomes part of the archive name, so path separators, Windows-hostile
characters and trailing dots or spaces are rejected before both `--dry-run`
and a real build.

```sh
warp-installer build                      # all apps and all configured plugins
warp-installer build --plugin pomodoro    # one plugin, leaving apps alone
warp-installer build --changed --dry-run  # report app and plugin rebuilds
```

Plugin packaging writes `dist/<platform>/plugins/<id>/`:

- `<id>-<version>-linux.tar.gz` (top-level payload directory) or
  `<id>-<version>-windows-x64.zip` (flat payload), with `plugin.json` at the
  package root plus any assets and, for a standalone plugin, its executables;
- the staged payload directory of the same base name beside the archive.

`build --changed` records plugin fingerprints (keyed by suite entry name) in
`.build/warp-suite-build.json`'s `plugins` map. A plugin fingerprint is a hash
of the packaged files and manifest metadata, the host platform and the plugin
packaging version; unlike an app fingerprint it is not tied to a repository
commit, so a commit elsewhere in the suite does not repackage an unchanged
plugin. Reference builds still refuse a dirty package checkout unless
`--allow-dirty` is passed. `build --plugin <name>` validates only the selected
plugin entries; a full build validates every configured entry and a missing
repo checkout tells the user to run `warp-installer setup`.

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
- **One install mode at a time.** A combined bundle and `install --local`
  cannot coexist; uninstall the bundle (`uninstall --bundle`) or the local app
  first.
- **Running suite apps are closed only with approval.** Before `install`,
  `update` or `uninstall` replaces or removes files, it lists any suite apps
  and CLI companions (`warp-agent-cli`, `warp-flow-cli`, `warp-scribe-cli`, …)
  running from them and asks before closing them. `--yes` approves closing
  without the question; without an interactive terminal the command refuses to
  continue while they run. `--dry-run` never closes anything.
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
| `no channel configured` | `warp-installer channel set <name> <repo> --default` once |
| `left running: …` or `stdin is not interactive` | close the listed apps/CLIs and retry, or pass `--yes` so the engine closes them |
| `channel publish` fails with `unable to access 'https://github.com/...'` | it synced app checkouts first; use `--local` to publish existing dist payloads, or `--no-sync` to build the current clean checkouts without fetching |

## Where the rest lives

- [`versioning.md`](versioning.md) — the three lines, tags and release order.
- [`local-setup.md`](local-setup.md) — cloning, links, the dev loop, daily
  cargo commands.
- [`build-times.md`](build-times.md) — before treating a slow build as normal.
- [`../../README.md`](../../README.md#team-channel) — the channel model and
  the combined suite release.
- [`../../tools/warp-installer/README.md`](../../tools/warp-installer/README.md)
  — the command reference.
