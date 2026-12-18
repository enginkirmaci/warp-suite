# Version numbers

Three independent lines, one per kind of repository:

| Line | Source | Tag | Covers |
|---|---|---|---|
| Kit | warp-suite `version.toml` | `kits-v<version>` | the seven `warpui-kit-*` crates |
| App | the app repository's `version.toml` | `v<version>` | that app's binary |
| Suite | [`suite.toml`](../../suite.toml) | `v<suite version>` | the pin table: one app tag per app plus the kit tag |

## Rules

- `scripts/meta/version.py` is the only writer in warp-suite; each app
  repository carries its own copy at `scripts/version.py`.
- A pre-commit hook bumps PATCH on every commit in that repository, never
  resets, and keeps that repository's `Cargo.toml` and `Cargo.lock` in step.
- MINOR/MAJOR move by hand (`version.py bump minor` / `bump major`).
- `WARP_VERSION_SKIP=1 git commit ...` skips the bump for an amend, a rebase or
  an emergency.

## What the facts are

| Fact | Source |
|---|---|
| `version` | the repository's `version.toml` (`CARGO_PKG_VERSION` in the binary) |
| `commit` | `git rev-parse --short=7 HEAD`, `-dirty` when the tree differs |
| `channel` | `stable` only when HEAD carries the repository's release tag |
| `released` | the tag's commit date in a tagged build, otherwise `not released` |

## Where the facts appear

| Surface | Shows |
|---|---|
| `Copy version` | the selected installed member's line |
| `<app> --version` | `Warp Station 0.1.1 (d904edc) · dev` |
| About list | only installed members, each with its own version |
| About Build card | Version, Commit, Channel, Released (running app), Runtime |
| Windows `FILEVERSION` / `PRODUCTVERSION` | `<version>.0`; 16-bit fields, revision 0 |
| `REVISIONS.txt` | the suite pin table: every app tag, its commit and the kit tag |

`kits/warpui-kit-build` reads the `WARP_SUITE_*` environment that the
`warp-installer` engine injects from `version.toml` and the checkout's git facts;
a plain `cargo build` has none, so it reports `dev` / `unknown` /
`not released`. The version itself is always the package version, which the
pre-commit hook keeps in step with `version.toml`; a plain `cargo build` in an
app checkout therefore reports that app's version.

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
python3 scripts/meta/version.py check
```

An app repository is the same with `scripts/version.py`.

## Releasing

Kit line:

```sh
python3 scripts/meta/version.py bump minor      # only when MINOR/MAJOR moves
git commit -m "chore(kits): release the kit line"
git tag -a "kits-v<version>" -m "warpui-kits <version>"
git push origin main "kits-v<version>"           # apps consume the tag
```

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
sources. For the kit artifacts themselves, `warp-installer kit build` writes the
snapshot, facts and checksums under `dist/kits/`.

## CI

- `suite-release.yml` publishes the combined release when dispatched.
- Each app's `ci.yml` calls the reusable `app-ci.yml` gate, and its
  `release.yml` calls the reusable `app-release.yml` pipeline, which builds
  and packages the app through `warp-installer build --standalone`.
- The reusable app workflows are referenced at `@main`; push this repository's
  changes before relying on them from an app.
