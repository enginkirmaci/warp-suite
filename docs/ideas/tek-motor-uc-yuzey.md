# One Engine, Three Surfaces

## Problem Statement

How might one build and delivery definition keep Windows and Linux consistent
across warp-suite; let the work computer build only changed apps and publish
them to a configurable internal Git channel; let team machines fetch only apps
that are new or updated for them; and keep independent app GitHub releases and
the combined suite release on the same rules?

## Settled Decisions

- The work computer is the team's reference producer.
- Applications stay in their own repositories and keep publishing independent
  GitHub releases.
- The combined suite release is still used outside the team, so it stays.
- The team channel carries Windows payloads only for now; builds on the current
  Linux machine stay personal and public.
- The channel builds from synced `main` and stamps the source commit. Change
  detection uses a build fingerprint and the artifact digest, not the version
  string alone.
- No LFS. Channel artifacts are stored behind their own Git tags, and the last
  three versions of each app are retained.
- The channel repository is a local, first-use setting; it is not committed to
  the suite repository.
- An installed app whose digest matches the manifest is not downloaded again; a
  newer digest updates it. `--only-missing` installs only missing apps.

## Recommended Direction

The warp-suite repository is the control plane and the existing Rust
`warp-suite` binary is the one delivery engine. Setup, sync, changed detection,
build, packaging, channel publishing, installation, uninstallation and update
live there. App repositories keep their source, version file, app manifest and
real assets (icons, settings seeds, genuine build hooks); their CI and release
workflows become thin calls to reusable workflows in warp-suite. Shared rules
exist once, and one schema spans the global pins in `suite.toml`, per-app facts
and the version files. Each fact has one owner.

The engine assembles one canonical payload per platform. A Windows payload
yields the portable ZIP and the Inno Setup installer from the same files; a
Linux payload yields the tarball. Inno Setup runs only on Windows and is a thin
setup shell generated from a shared template; the engine performs placement,
shortcuts and registry work, directly or through the bundled helper. The team
channel stores one payload archive per app and platform, not both a ZIP and an
installer; the helper installs from it or leaves it portable. There are three
delivery surfaces: independent app GitHub releases, the team channel, and the
combined suite release. The combined suite never rebuilds an app; it assembles
the payloads already published by the pinned app releases.

The team channel is a configurable internal Git repository and uses no LFS:

```text
main                                     manifest.json (small)
refs/tags/artifacts/<app>/<platform>/<digest>
                                         one orphan commit with one payload archive
```

Before a publish, the engine compares each app's fingerprint (source commit,
kit revision, toolchain, app manifest, packaging rules, platform) with the
manifest's last record. Only changed apps are built. The publisher pushes
artifact tags first and the manifest last (atomically when the server supports
it), so a client never sees a manifest entry whose artifact is missing. An
unchanged app keeps its existing tag. A checkout that is missing is not
rebuilt: its previous artifact stays in the manifest and is marked as
source-unavailable, while an app never published at all is reported missing.
Only `setup` clones missing repositories.

A client fetches the manifest without tags, compares each entry with its
installed state (app, version, commit, digest, path, mode) and fetches only the
needed artifact tag with depth 1. It verifies the SHA-256 before installing or
leaving the payload portable. No binary is fetched for an already installed
digest. Installations made outside the channel are left alone unless explicitly
adopted; `--only-missing` restricts a run to apps that are not installed. The
manifest is the only mutable ref; artifact tags are immutable, and the last
three per app are kept. Deleting older tags and reclaiming storage are the
publisher's retention job.

The channel repository is not a constant in the suite repository. The first
command that needs a channel (on the work computer or on a team machine) asks
for its repository URL and stores it in the per-user warp config; later
commands reuse it, and it can be changed. A flag or a locally configured named
channel supplies it without a prompt. Team machines need Git and the helper
only; they do not need Rust or Git LFS. `warp-suite setup` on a dev machine
clones missing app repositories, creates the links and validates the toolchain.

## Key Assumptions to Validate

- [ ] The channel host can fetch a single tag with depth 1 and accepts tag
      creation from the work computer. Test with two dummy artifacts and a fresh
      clone.
- [ ] Team machines can bootstrap the helper once and have Git available; the
      bootstrap path is still to be chosen.
- [ ] Last-three retention is enough for intended rollback, and deleting old
      tags plus server-side cleanup reclaims storage without breaking clients
      that only read the current manifest.
- [ ] The first-run channel prompt is acceptable on both the work computer and
      team machines, and no internal URL needs to be committed.
- [ ] Team distribution is Windows-only for now; the Linux path remains
      personal and public.
- [ ] The combined suite has a continuing consumer and can be assembled from
      pinned app releases without rebuilding.
- [ ] App-specific hooks (for example the fcitx5 addon) remain exceptions that
      the engine calls; they are not removed.

## MVP Scope

- Extend the `warp-suite` helper with setup, sync, changed detection, build,
  packaging, channel publish, update, install/uninstall and status; move kit
  build onto the same engine.
- One config schema and validation across the suite and app manifests.
- Canonical payloads; Linux tarball; Windows portable ZIP and Inno installer
  from the same payload; shared templates for installer and desktop metadata;
  helper-driven install and uninstall.
- Channel manifest plus artifact tags; source fingerprint; missing-source
  reuse; retention of three versions; first-run channel configuration;
  installed-state tracking; digest-based skipping; `--only-missing`; `--adopt`;
  dry run.
- Team channel publisher and client, with the first vertical slice running
  Windows end to end: work computer, channel, team machine.
- Reusable GitHub workflows for app CI and releases; combined suite assembled
  from pinned releases with the same engine; remove duplicated build, deploy,
  refresh, link, register, install and platform-script copies. Keep only the
  bootstrap shims and genuinely app-specific hooks.
- Acceptance: an unchanged second publish does zero builds and zero uploads; a
  missing checkout does not trigger a rebuild; an existing team machine fetches
  only changed artifacts; a same-digest app is not downloaded or reinstalled; a
  kit change rebuilds only affected apps; installation and portable use the
  same payload; the combined suite and independent app releases still work.

## Not Doing (and Why)

- **Git LFS** — deliberately replaced by per-artifact tags so team machines
  need only Git.
- **One append-only branch holding all payloads** — a fresh clone would pull
  every current payload and history; artifact tags isolate downloads.
- **One artifact repository per app** — the same isolation with needless
  repository and permission proliferation.
- **Monorepo** — the control plane does not require merging repositories and
  would break independent releases.
- **GitHub Actions or a self-hosted runner as the team reference producer** —
  the work computer is the chosen reference producer.
- **A team Linux channel** — not needed now; the current Linux machine remains
  personal.
- **Removing the combined suite release** — it is still consumed outside the
  team.
- **Plain `git pull` or manual clones as the team update interface** — they
  cannot make a per-app download decision before fetching.
- **A background auto-updater** — updates stay explicit and user-triggered.
- **A custom installer or dropping Inno Setup** — Inno stays as a thin shell.
- **Removing the first-install bootstrap or genuine app-specific build hooks** —
  neither is duplicated logic.
- **Rewriting app versioning and the pre-commit hook now** — a separate
  decision.
- **Cross-compiling one platform from another** — each platform is built on its
  own OS.

## Open Questions

- What is the one-time bootstrap for a clean team machine: a helper binary in a
  small zip, a channel repository, or something else?
- Are the three retained versions only for manual rollback, or should
  `warp-suite update` offer installing a retained older version?
- Does the internal Git host reclaim storage after old artifact tags are
  deleted, or does that need a scheduled server-side task?
- Will the team channel install every missing app on first use, or should the
  first run let a member select the apps they want?
