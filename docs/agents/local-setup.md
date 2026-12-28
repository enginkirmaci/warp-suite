# Local setup: one workspace, sibling app checkouts

warp-suite keeps the kits, the delivery engine and the app pin table. The apps
live in their own repositories next to it. On a developer machine
`warp-suite/apps/` holds links (symlinks, or junctions on Windows) into those
checkouts, so the root workspace resolves every app and kit together: one
lockfile, one target directory, one GPUI compile.

The one target directory is `.build/target`, and on a developer machine it is
usually a **symlink** to a fast local disk (`~/.cache/warp-suite/target` here)
because the suite's build is I/O-bound; see [`build-times.md`](build-times.md)
before moving it, wiping it or wondering why a package selector took minutes.

Each app checkout's own `target/` is a symlink to that same cache, so a
standalone `cargo build` in `~/Developments/warp-station` and a build through
`warp-suite/apps/warp-station` reuse one dependency tree instead of compiling
the GPUI graph twice. `warp-installer setup` creates and repairs those links and
writes each app's gitignored `.cargo/config.toml` with the local kit paths.
`--check` reports a wrong link as an error and shows missing links or changed
kit config as a plan, `--dry-run` prints the plan, and `--replace-target` moves
a real `target/` aside before linking the cache in its place.

Two rules follow from the shared cache:

- Every app's `[profile.dev] debug = "line-tables-only"` must match warp-suite's
  root `[profile.dev]`. Cargo keys a crate's fingerprint on the resolved
  profile, so a different setting makes every shared dependency compile a
  second time — the duplication the single target directory exists to avoid.
- `cargo clean` in an app removes the **symlink**, not the cache, and the next
  build then creates a real `target/` on the slow disk. Re-run `warp-installer
  setup` (or `ln -s ~/.cache/warp-suite/target target`) to put the link back.

> The split is complete: the apps live in their own repositories and `apps/`
> holds only links plus its README. `warp-installer setup` is the only writer of
> those links; it reports a real directory instead of replacing it.

## Layout

```
~/Developments/
├── warp-suite/                 # this repo: kits, engine, suite.toml
├── warp-station/
├── warp-agent/
├── warp-flow/
├── warp-notes/
├── warp-scribe/
└── warp-snapit/
```

The app directories must be siblings of `warp-suite` by default. `warp-installer
setup --source <dir>` uses another parent directory; `setup` clones missing app
repositories and repositories pinned by `[plugins.<name>] repo/tag` entries
from `suite.toml` there unless `--no-clone` is given.

## Requirements

- Rust: the channel pinned in `rust-toolchain.toml` (1.100). `rustup` reads it
  from the checkout.
- Python 3.11+ (`tomllib`) for the version and manifest helpers.
- `git`, and `gh` for the release workflows and for cloning repositories.
- The Linux packages the GPUI build needs: `build-essential`, `pkg-config`,
  `jq`, `libwayland-dev`, `libxkbcommon-dev`, `libxkbcommon-x11-dev`,
  `libxcb1-dev`, `libvulkan-dev` and `libfontconfig1-dev`. An app whose
  `app.toml` declares `linux_extra_build` also needs that hook's prerequisites
  at build time (Warp Scribe's fcitx5 addon needs CMake plus the fcitx5 5.1.x
  development packages; its CI and release workflows list them).
- A Windows build host additionally needs the MSVC C++ build tools (Visual
  Studio Build Tools with the "Desktop development with C++" workload) and
  CMake for the C++ app builds (Warp Scribe's bundled whisper.cpp). Install
  CMake with `winget install Kitware.CMake`; no LLVM/libclang is needed.
- Team machines that only consume the channel need Git and `warp-installer`,
  not Rust. Each suite release carries standalone
  `warp-installer-<version>-windows-x64.exe` / `warp-installer-<version>-linux-x64`
  assets (listed under `helper/` in `SHA256SUMS`); placing the relevant one on
  `PATH` is the bootstrap. Building `warp-installer` from a checkout or taking it
  from a combined bundle works too.

## First setup

```sh
# 1. clone the suite and the apps as siblings
gh repo clone enginkirmaci/warp-suite
gh repo clone enginkirmaci/warp-station
gh repo clone enginkirmaci/warp-agent
gh repo clone enginkirmaci/warp-flow
gh repo clone enginkirmaci/warp-notes
gh repo clone enginkirmaci/warp-scribe
gh repo clone enginkirmaci/warp-snapit

# 2. build and install the command, then let it clone missing apps, link them
#    and write the app-local target and kit links
cd warp-suite
cargo build --release -p warp-installer
install -Dm755 .build/target/release/warp-installer ~/.local/bin/warp-installer
warp-installer setup
# Windows: .build\target\release\warp-installer.exe setup

# 3. install the version hook in this repo and in each app repo
python3 scripts/meta/version.py install-hooks
for app in warp-station warp-agent warp-flow warp-notes warp-scribe warp-snapit; do
  (cd "../$app" && python3 scripts/version.py install-hooks)
done

# 4. verify the workspace sees the apps through the links
cargo metadata --no-deps --format-version 1 |
  python3 -c 'import json,sys; print("\n".join(sorted(p["name"] for p in json.load(sys.stdin)["packages"])))'
```

`setup` also creates `apps/<name>` and `plugins/<name>` links (the latter for
repository-pinned plugin entries), points each app's `target/` at the shared
cache, checks Git and the pinned Rust toolchain, and writes the app's
`.cargo/config.toml`; the older manual link commands are gone. The first-party
`plugin:pomodoro` package is app-sourced from the Station checkout's
`plugins/pomodoro` directory, so it needs no separate Pomodoro checkout;
`.gitignore` ignores `plugins/*` checkouts, just like `apps/*`. Step 4 must list
`warp-station`, `warp-station-core`, `warp-agent`,
`warp-flow`, `warp-notes`, `warp-scribe`, `warp-scribe-core`,
`warp-snapit` and the seven `warpui-kit-*` crates.

## Daily commands

```sh
cargo build -p warp-notes              # one app, against the local kits
cargo test -p warpui-kit-core          # one kit
cargo test -p warp-station -p warp-station-core
cargo fmt --all                        # the whole linked workspace
cargo clippy --locked --all-targets -p warp-agent -- -D warnings

warp-installer sync                                   # pull the suite, apps and pinned plugins
warp-installer sync --app warp-notes --check          # report, change nothing
warp-installer sync --plugin <name> --dry-run         # one pinned plugin checkout, plan only
warp-installer sync --dry-run
warp-installer build --app warp-notes                 # suite-local build + package
warp-installer build --plugin pomodoro                # one plugin package under dist/<platform>/plugins/<id>/
warp-installer build --changed                        # only apps and plugins whose fingerprint changed
warp-installer build --changed --dry-run              # report the same decision, build nothing
warp-installer build --standalone --root ../warp-notes  # app-repo release build
warp-installer install --local --app warp-notes        # install a built app into ~/.local
warp-installer install --local --build --app warp-notes  # build + install in one go (dirty allowed)
warp-installer install --local --build --plugin pomodoro # build + install a plugin to ~/.warp/station/plugins
warp-installer register --bundle .build/target/release   # local app-to-app launches
warp-installer kit build                               # kit snapshot in dist/kits/
warp-installer status
```

`warp-installer build` uses the suite checkout and writes
`dist/<platform>/<app>/<archive>` and
`dist/<platform>/plugins/<id>/<archive>`; the standalone form writes flat assets under
the app's own `dist/` and is what the reusable app release calls. Suite mode
stages every bin target, copies the top-level `share/` and the desktop entry
(keeping the `Exec=__WARP_SUITE_BIN__/...` placeholder for install time), runs
a declared `linux_extra_build` with the payload root, and on Windows copies
`windows_extra` and `packaging/windows/settings` into a portable ZIP. Windows
installation, shortcuts and uninstall go through `warp-installer` (combined
suite, team channel or `install --local`); there is no per-app setup exe. A
missing or failing declared hook or extra asset is an error, never silently
skipped. The app `app.toml` owns these knobs; see the packaging rules in
[`README.md`](../../README.md#packaging-rules). An app that patches a
crates.io dependency to a path in its checkout declares it as
`cargo_patch = { "<crate>" = "<path>" }`; suite-workspace builds receive it
as cargo `--config` patches, while standalone builds use the app's
`[patch.crates-io]`. A workspace ignores a member's own patch table, so build
such an app on Windows through `warp-installer build --app <name>` or
`warp-installer install --local --build --app <name>` rather than a bare
suite-root `cargo build -p <name>`.

`--changed` compares one fingerprint per app and per configured plugin package.
An app fingerprint is commit-based; a plugin fingerprint covers the package
contents and `plugin.json` metadata, the platform and the plugin packaging
version. For a git checkout a plugin package is its tracked files only, so
ignored/untracked files and `.git` metadata are never packaged and `plugin.json`
plus a declared executable must be tracked. The suite version line and
`Cargo.lock` are not app inputs, so an ordinary warp-suite commit rebuilds
nothing; a kit source or kit release version change rebuilds the apps whose
kit closure includes it. The full contract, and every other delivery command,
is in [`delivery.md`](delivery.md).

`sync` fast-forwards the warp-suite checkout itself and then the linked app
checkouts and repository-pinned plugin checkouts on `main`; `--app` and
`--plugin` narrow the run to the named entries. A `path`-sourced plugin is a
directory in the suite checkout and has no separate checkout to sync. `sync`
never merges, rebases,
resets or stashes: an uncommitted tree, a feature branch or diverged history is
reported and left alone. `--check` only fetches and reports; `--dry-run` prints
the git operations. `warp-installer channel publish` runs the same app and
pinned-plugin sync before it decides what to build, then publishes changed
apps and plugin packages to the configured team channel (`--app`/`--plugin`
narrow the scope); `warp-installer channel publish --local` instead publishes
the payloads already produced under `dist/<platform>/<app>/` and
`dist/<platform>/plugins/<id>/` without syncing or building, which is how a
machine without access to the app origins ships its local builds.
`warp-installer update` is the consumer side and updates channel plugin
packages too unless `--app` selects apps only. Those commands are documented in
[`README.md`](../../README.md#team-channel).

Apps resolve each other through `~/.warp/apps.json`; they do not search `PATH`
or their own folder. A plain `cargo build` does not register anything. After
building the apps you want into the shared target, run
`warp-installer register --bundle .build/target/release` (use `.build/target/debug`
for debug binaries) to publish them. The combined bundle's installer, the
channel updater and the portable bundle's `warp-installer` all write the same registry.

`warp-installer install --local` installs the payloads that `warp-installer
build` wrote under `dist/<platform>/<app>/`: binaries, desktop entries, icons
and `share/` go to `~/.local`, `LICENSE`/`NOTICE` go to `~/.local/share/doc/<app>/`,
and the apps are recorded in `~/.warp/channel-state.json` with channel `local`
and in `~/.warp/packages.json` as `local-build` sources. Use `--app NAME` for
one app, `--root DIR` from outside the suite, or
`--dry-run` to preview. Uninstall a combined bundle first
(`warp-installer uninstall --bundle`), and uninstall a channel-managed app
before installing its local build. Remove local apps with
`warp-installer uninstall --app <app>` or `--all`. Standalone
`build --standalone` output under an app's own `dist/` is not picked up.
Add `--build` to build the selected apps first; it allows uncommitted dev trees
by default and builds payloads without the release archive step. Plain
`warp-installer build` still writes the tar.gz/zip for channel and release use
and needs `--allow-dirty` for a dirty tree. `--build` cannot be combined with
`--dry-run`. An app whose payload digest is unchanged from the recorded install
is skipped instead of reported as updated.

## Team machine (channel consumer)

A clean team machine needs Git and `warp-installer` only. Download
`warp-installer-<version>-windows-x64.exe` from a suite release, rename it to
`warp-installer.exe`, and put it on `PATH`; then configure the channel and update:

```sh
warp-installer channel set team <repo-url> --platform windows-x64
warp-installer update --channel team --only-missing
warp-installer update --channel team
```

A new channel defaults to the host's platform; the explicit `--platform` keeps
the Windows-only team channel from being published or consumed from another
platform. `warp-installer status` lists the configured channels and installed apps.
No Rust toolchain is needed for these commands. `~/.local/bin` is where the
combined installer puts `warp-installer`; add it to `PATH` if your shell
profile does not already do that.

## Why the apps have no `[workspace]` table

Each app repository is a single package (station adds `warp-station-core` as a
path dependency). With no `[workspace]` table, Cargo treats the app root as an
implicit workspace when the app is built alone, and the app can also be a
member of warp-suite's workspace when it is reached through the link.

The app `Cargo.toml` pins the kits by tag:

```toml
warpui-kit-core = { git = "https://github.com/enginkirmaci/warp-suite", tag = "kits-v0.2.0", package = "warpui-kit-core" }
```

warp-suite's root `Cargo.toml` reverses that for the local build:

```toml
[patch."https://github.com/enginkirmaci/warp-suite"]
warpui-kit-core = { path = "kits/warpui-kit-core" }
```

So the same app manifest builds two ways: from the tag in the app's own CI,
and from the local kits when built through `apps/`. The two lockfiles are
expected to differ (git source vs path source); never copy one over the other.
Building a linked app also extends warp-suite's `Cargo.lock` with that app's
dependencies; do not commit that extension. The app repositories keep
`--locked` on their own lockfiles.

## Kit changes

1. Edit under `kits/` in warp-suite.
2. `cargo test -p warpui-kit-core` (or the kit you touched).
3. Build an app through `apps/`: it picks the change up immediately, no tag
   needed.
4. When the change is ready for the apps, cut a kit tag
   (`kits-v<version>`), or let `warp-installer kit build` write the release
   artifacts under `dist/kits/` for the version in `version.toml`.
5. Each app bumps its kit pin in its own PR and runs its CI.

## App changes

Work in the app checkout itself. `cargo build` there resolves the kits from the
pinned tag; to see a local kit change before it is tagged, build through
`warp-suite/apps/<name>` instead.

On a developer machine each app checkout carries a **gitignored**
`.cargo/config.toml` written by `warp-installer setup`. It overrides the warpui-kit
crates with Cargo's `paths` to point at this repo's `kits/`, so a standalone
app build uses the same kit sources as a build through `apps/<name>`. That
lets the two share compiled kit artifacts and makes kit breakpoints resolve to
`kits/` rather than to a `~/.cargo/git/checkouts` copy. `Cargo.toml` and
`Cargo.lock` keep the pinned tag, so CI's `--locked` build is unaffected — the
file is gitignored because CI has no sibling `warp-suite` checkout. Delete it
to build against the tag again.

## Adding an app

1. Create the app repository with its own `version.toml`, `app.toml`,
   packaging assets, `Cargo.toml` kit pin, and CI/release workflows calling the
   reusable workflows in this repository.
2. Add the app to `suite.toml` with its tag and repository.
3. Run `warp-installer setup`; it clones the new repository if needed and creates
   the link. `warp-installer setup --check` must not report a wrong link.
4. Add the app's binary stem to `registry::SUITE_APPS` in
   `warpui-kit-platform`, so the `warp-installer` engine scans and registers it.
5. `cargo build -p <app>` from warp-suite to prove the workspace sees it.

## Removing an app

Delete its `suite.toml` entry and its `apps/<name>` link. Do not delete the app
repository from the suite: it lives on its own.

## Repository access

The suite and app repositories are public; the kit pins in an app's
`Cargo.toml` are fetched with normal git access and CI needs no read token.
A private fork would need its own credential setup outside this guide.

## Troubleshooting

| Symptom | Cause |
|---|---|
| `apps/<name>` is a real directory | pre-link layout; move the directory out before running `warp-installer setup` |
| `cargo` does not list an app | the link is missing or dangling; run `warp-installer setup --check` and then `warp-installer setup` |
| `failed to select a version for warpui-kit-core` | the pinned tag does not exist, or the app was built outside the patch table |
| `the lock file needs to be updated` | the app lock and the suite lock are different by design; run `cargo update -p warpui-kit-core` in the app checkout, not here |
| an app build recompiles the whole GPUI graph | `<app>/target` is a real directory, not the cache link; run `warp-installer setup --replace-target` |
| an app build is slow and `target/` reappeared on the slow disk | `cargo clean` removed the link; re-run `warp-installer setup` |
| the same dependency compiles twice across app and suite builds | the app's `[profile.dev]` differs from warp-suite's root `[profile.dev]` |
| an app build ignores a local kit edit | the app's `.cargo/config.toml` is missing or points elsewhere; re-run `warp-installer setup` |
| an app build fails on `../warp-suite/kits/...` | the sibling checkout is missing or renamed; run `warp-installer setup --source <dir>` |
| `warp-installer channel publish` reports a checkout missing | run `warp-installer setup`; only setup clones missing repositories |
