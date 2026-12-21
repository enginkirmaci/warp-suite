# warp-installer

The delivery engine for warp-suite: clone and sync app checkouts, build and
install payloads, publish and update team channels, and assemble releases.

Run `warp-installer --help` for the full command list. Run suite commands from
a warp-suite checkout, or pass `--root DIR` to point at one.

## Setup and sync

```sh
warp-installer setup  # Clone missing repositories and link app checkouts.
warp-installer setup --check  # Check app links and setup state without changing anything.
warp-installer setup --dry-run  # Show setup operations without applying them.
warp-installer sync  # Fast-forward the suite and linked app checkouts on main.
warp-installer sync --app warp-notes  # Fast-forward only Warp Notes.
warp-installer sync --app warp-notes --check  # Check Warp Notes for updates without modifying the checkout.
warp-installer sync --dry-run  # Show sync operations without updating checkouts.
```

`setup` clones missing app repositories, links them under `apps/`, and repairs
target and kit links. `sync` fast-forwards the warp-suite checkout itself and
then every linked app checkout on `main`; `--app` narrows the run to the named
apps. It never merges, rebases, resets or stashes, and leaves diverged or dirty
trees alone.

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

## Channel and update

```sh
warp-installer channel list  # Show configured channels, branches and allowed platforms.
warp-installer channel set team <repo> --branch main --default --platform windows-x64  # Save team as a channel that accepts Windows publishes.
warp-installer channel default team  # Set team as the default channel.
warp-installer channel publish team --app warp-scribe  # Publish changed Warp Scribe artifacts to team.
warp-installer channel publish team --dry-run  # Show what would be published to team without pushing.
warp-installer update --channel team  # Install team artifacts that differ from the installed state.
warp-installer update --channel team --dry-run  # Show what would be fetched and installed without changing anything.
```

`channel set` saves a named channel repository. New channels default to the
current host platform, and `--platform` lists the platforms allowed to publish
to that channel. `channel publish` syncs and publishes only changed apps, and
refuses to run on a platform the channel does not allow. `update` fetches and
installs artifacts whose digest differs from the installed state on a team
machine.
