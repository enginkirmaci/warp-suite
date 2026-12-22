# Version numbers

The suite carries four version lines across three kinds of repository:

| Line | Source | Tag | Covers |
|---|---|---|---|
| Kit | warp-suite `version.toml` `[kit].version` and `[kit.crates]` | `kits-v<kit version>` | the seven `warpui-kit-*` crates, one version each |
| App | the app repository's `version.toml` | `v<version>` | that app's binary |
| Suite | warp-suite `version.toml` `version` | `v<suite version>` | the pin table: one app tag per app plus the kit tag |
| Engine | warp-suite `version.toml` `[engine].version` | ships inside suite releases | the `warp-installer` engine's CLI and published schemas |

The kit line and the suite line are independent on purpose. The suite PATCH
moves on every commit; the kit versions move only when a kit release ships
changed kit bytes. That is what lets the installer skip an app whose inputs did
not change: see the change-detection contract in
[`delivery.md`](delivery.md#the-change-detection-contract).

## Rules

- `scripts/meta/version.py` is the only writer in warp-suite; each app
  repository carries its own copy at `scripts/version.py` for its own line.
- The pre-commit hook bumps the suite PATCH on every commit, never resets it,
  and stages `version.toml` **only**. It does not rewrite `Cargo.toml` or
  `Cargo.lock`, so an ordinary commit touches no Cargo file and cannot
  invalidate an app's fingerprint.
- The root `Cargo.toml` must carry no version under `[workspace.package]`.
  Each kit manifest and the engine manifest carry a literal version, written
  by `version.py` from `version.toml`; `version.py check` fails on drift and
  fails when a workspace version reappears.
- The kit line (`[kit].version`) and the crates that changed since the newest
  `kits-v*` tag move together in one kit release (`version.py bump-kit`). A
  crate's version is therefore truthful about the bytes an app compiles, and
  `warpui-kit-core`'s embedded `KIT_VERSION` changes only with the core kit.
- The engine line moves by hand (`version.py bump-engine`) when the CLI surface
  or a published schema changes; it is not the suite version.
- MINOR/MAJOR move by hand (`version.py bump minor` / `bump major`).
- `WARP_VERSION_SKIP=1 git commit ...` skips the bump for an amend, a rebase or
  an emergency.

## What the facts are

| Fact | Source |
|---|---|
| `version` | the repository's `version.toml` (`CARGO_PKG_VERSION` in a binary) |
| `commit` | `git rev-parse --short=7 HEAD`, `-dirty` when the tree differs |
| `channel` | `stable` only when HEAD carries the repository's release tag |
| `released` | the tag's commit date in a tagged build, otherwise `not released` |
| kit line / crate versions | `version.toml` `[kit]` and `[kit.crates]` |
| engine version | `version.toml` `[engine]` |

## Where the facts appear

| Surface | Shows |
|---|---|
| `Copy version` | the selected installed member's line |
| `<app> --version` | `Warp Station 0.1.1 (d904edc) · dev` |
| About list | only installed members, each with its own version |
| About Build card | Version, Commit, Channel, Released (running app), Runtime |
| `KIT_VERSION` / About kit row | the core kit's own version (`warpui-kit-core`) |
| `warp-installer --version` | the engine line |
| Windows `FILEVERSION` / `PRODUCTVERSION` | `<version>.0`; 16-bit fields, revision 0 |
| `dist/kits/kits.toml` | the kit line, its commit, the tag and `[kit.crates]` |
| `dist/kits/warp-suite-kits-<version>.tar.gz` | named by the kit line, not the suite version |
| `REVISIONS.txt` | the suite pin table: every app tag, its commit and the kit tag |

`kits/warpui-kit-build` reads the `WARP_SUITE_*` environment that the
`warp-installer` engine injects from the app's `version.toml` and the
checkout's git facts; a plain `cargo build` has none, so it reports `dev` /
`unknown` / `not released`. The version itself is always the package version;
for an app, `scripts/version.py` keeps that in step with the app's
`version.toml`, and for a kit crate `version.py sync`/`bump-kit` keeps it in
step with `[kit.crates]`.

`warpui_kit_platform::sibling` decides what "installed" means: the suite app
registry (`~/.warp/apps.json`) must name an executable that still exists. The
probe reads the registry only; a launch may ask the bundled `warp-installer`
engine's `ensure` to repair a missing or stale entry, and the app never writes
the registry. About probes each installed sibling's `--version` once per app
start, on a background thread, and keeps the version, commit and channel it
printed; the running app's facts come from its own build script, so its row
exists on the first frame before that scan lands.

## One-time setup per clone

```sh
python3 scripts/meta/version.py install-hooks   # warp-suite
python3 scripts/version.py install-hooks        # each app repository
```

## Commands

warp-suite:

```sh
python3 scripts/meta/version.py show [--json] [--next]
python3 scripts/meta/version.py bump {patch|minor|major}
python3 scripts/meta/version.py bump-kit [patch|minor|major] [--crate NAME]... [--dry-run]
python3 scripts/meta/version.py bump-engine {patch|minor|major}
python3 scripts/meta/version.py sync            # rewrite derived manifest versions + lock
python3 scripts/meta/version.py check [--history]
```

`bump-kit` with no `--crate` finds the crates that differ from the newest
`kits-v*` tag; it fails when nothing changed rather than cutting an empty
release. It writes the new crate versions into the kit manifests, bumps the
kit line, refreshes `Cargo.lock`, stages the result and prints the tag/push
commands. `sync` is the repair path when a manifest or the lockfile drifted.

An app repository is the same with `scripts/version.py` for its own line.

## Releasing

Kit line:

```sh
# land the kit changes, then in warp-suite:
python3 scripts/meta/version.py bump-kit --dry-run   # which crates and versions
python3 scripts/meta/version.py bump-kit             # writes, stages, prints the tag
git commit -m "chore(kits): release the kit line"
git tag -a "kits-v<kit version>" -m "warpui-kits <kit version>"
git push origin main "kits-v<kit version>"           # apps consume the tag
```

Then move the consumers in their own repositories: `suite.toml [kits].tag`
here, and the `tag = "kits-v…"` pin on every kit dependency line in each app's
`Cargo.toml`. `suite-ci.yml` checks that the pinned tag exists and that the
pin never runs ahead of the working kit line.

App line:

```sh
# in the app repository
git commit -m "chore(release): v<version>"
git tag -a "v<version>" -m "<app> <version>"
git push origin main "v<version>"                # release.yml publishes it
```

Suite line: put the app tags and the kit tag into `suite.toml`, tag this repo
with the suite version, and dispatch `suite-release.yml`. The engine's
`suite assemble` merges the pinned app releases; it never rebuilds app
sources. For the kit artifacts themselves, `warp-installer kit build` writes
the snapshot, facts and checksums under `dist/kits/`.

Engine line: run `version.py bump-engine` when the CLI surface or a manifest
schema changed, before the suite release that ships it.

## CI

- `suite-ci.yml` runs `version.py check` (plus fmt, clippy, tests, the
  manifest, documentation, residue, icon and UI checks).
- `suite-release.yml` publishes the combined release when dispatched.
- Each app's `ci.yml` calls the reusable `app-ci.yml` gate, and its
  `release.yml` calls the reusable `app-release.yml` pipeline, which builds
  and packages the app through `warp-installer build --standalone`.
- The reusable app workflows are referenced at `@main`; push this repository's
  changes before relying on them from an app.
