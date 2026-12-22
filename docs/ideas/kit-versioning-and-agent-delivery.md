# Kit Line Versioning and an Agent-Facing Delivery CLI

## Problem Statement

How might the suite version its kit line and its delivery engine independently
of the per-commit suite PATCH, so the installer can skip an app whose bytes
cannot have changed, and give agents one reliable `warp-installer` surface for
build, publish and install?

## Evidence

- `scripts/meta/version.py` rewrites `[workspace.package] version` in the root
  `Cargo.toml` on every commit, bumping PATCH.
- `fingerprint_suite` hashes the root `Cargo.toml` verbatim, so a docs-only
  commit changes every app's fingerprint; `build --changed` and
  `channel publish` rebuild everything.
- The seven kit crates use `version.workspace = true`, so their version — and
  the `KIT_VERSION` that `warpui-kit-core::about` embeds in every app binary —
  also moves on every commit. The kit line has no version of its own.

## Recommended Direction

The kit line owns a version again. `version.toml` grows `[kit] version` (the
`kits-v<version>` tag line), `[kit.crates]` (one semver per kit crate) and
`[engine] version` (the delivery engine's own line). Each kit manifest and the
engine manifest carry a literal version; the root `Cargo.toml` stops carrying
the suite version at all, so a normal commit no longer rewrites any Cargo file.

Versions move only when the thing they describe moves:

- the suite PATCH moves on every commit (unchanged, and it now touches
  `version.toml` alone);
- `version.py bump-kit` bumps the kit crates that changed since the last
  `kits-v*` tag plus the kit line version, then refreshes `Cargo.lock`; a crate
  version is therefore truthful about the bytes an app compiles and embeds;
- `version.py bump-engine` moves the engine line by hand when the CLI or the
  manifest schema changes.

The fingerprint keeps hashing the kit manifests — `warpui-kit-core` embeds its
own version, so a kit version bump genuinely changes app bytes — but hashes the
root manifest with the workspace version normalized out. That normalization is
belt-and-braces: the churn is gone at the source, and a release-time manifest
edit still cannot invalidate every app.

Agents get one documented surface: `docs/agents/delivery.md` maps a task
(develop, package, release, publish, install, inspect) to the exact command and
its preconditions; `warp-installer help` is regrouped by workflow instead of
alphabet; `warp-installer --version` names the engine; `warp-installer build
--dry-run` previews what `--changed` would rebuild without building.

## Key Assumptions to Validate

- [ ] A docs-only commit no longer changes any app fingerprint — unit test
      over the fingerprint inputs plus a local `build --changed --dry-run`.
- [ ] The literal kit versions resolve the same graph the `kits-v0.2.224` tag
      resolves — `cargo metadata` and `kit build` after the migration.
- [ ] `version.py check` catches a drifted kit/engine manifest and a version
      that crept back into the root `Cargo.toml` — CI runs it.
- [ ] An agent finds the right command from `AGENTS.md` in one hop — the docs
      gate resolves the new links and a read-through confirms the map.

## MVP Scope

- The new `version.toml` shape, its writer and its checks in
  `scripts/meta/version.py`; literal versions in the seven kit manifests and
  the engine manifest; no suite version in the root `Cargo.toml`.
- Fingerprint normalization of the root manifest, with regression tests.
- Workflow-shaped CLI help, `--version`, and `build --dry-run`.
- The agent delivery guide plus updates to `AGENTS.md`, `README.md`,
  `docs/agents/versioning.md`, `docs/agents/local-setup.md`, `kits/README.md`
  and `tools/warp-installer/README.md`.
- A `version.py check` step in `suite-ci.yml`.

## Not Doing (and Why)

- **One git tag per kit crate** — the app manifest pins one tag for the whole
  line; seven tags would multiply pins without buying a different resolution.
- **Hashing `Cargo.lock` into the fingerprint** — a linked app build extends
  the suite lockfile, so the hash would jitter for reasons that do not change
  an app's own graph; dependency pins already live in the manifests.
- **Normalizing the kit manifests' versions out of the fingerprint** — the
  core kit embeds its version, so that bump is a real byte change.
- **JSON output for every command** — the human-readable lines are already
  stable; agents parse the exit status and the `unchanged`/`built` prefix.
- **Auto-bumping kit versions per commit** — a kit version describes a
  released state; between releases the working version may lag the source.
- **Rewriting the app repositories' `version.py`** — each app owns its line.

## Open Questions

- Does the engine line need to reach release notes, or is `REVISIONS.txt` plus
  the suite tag enough provenance?
- Should the kit tag and the working `[kit] version` be allowed to differ for a
  whole release window, or should the tag and the `suite.toml` pin move in one
  commit?
