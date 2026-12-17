# warp-suite

The kit and release repository for Engin's connected apps. The seven
`warpui-kit-*` crates live under `kits/`; every app lives in its own repository
and pins a kit tag. warp-suite builds and releases the kits, assembles the
combined suite release from pinned app releases, and keeps `apps/` as local
symlinks to the sibling checkouts so one workspace still builds everything
against the local kits.

Currently in the suite:

| App | Repository | What it is |
|---|---|---|
| warp-station | [warp-station](https://github.com/enginkirmaci/warp-station) | Repository workbench (Rust/GPUI) |
| warp-agent | [warp-agent](https://github.com/enginkirmaci/warp-agent) | Chat client over `opencode serve` and `dsh web` (Rust/GPUI) |
| warp-snapit | [warp-snapit](https://github.com/enginkirmaci/warp-snapit) | Rust port of the SnapIt zone snapper (Windows-only, portable zip) |
| warp-flow | [warp-flow](https://github.com/enginkirmaci/warp-flow) | Workflow engine — a request to merged code through harness sessions on warp-agent's door (Rust/GPUI) |
| warp-notes | [warp-notes](https://github.com/enginkirmaci/warp-notes) | Per-repo markdown notes with a live editor (Rust/GPUI) |
| warp-pomodoro | [warp-pomodoro](https://github.com/enginkirmaci/warp-pomodoro) | Pomodoro focus timer with a live Station rail page, a countdown ring and a mini always-on-top card (Rust/GPUI) |
| warp-scribe | [warp-scribe](https://github.com/enginkirmaci/warp-scribe) | Tray-first dictation at the cursor with a live overlay, History, Settings and (Linux) an fcitx5 addon (Rust/GPUI); the Windows slice is implemented in the repository, with no Windows release published yet |

The C#/.NET SnapIt repo ([enginkirmaci/SnapIt](https://github.com/enginkirmaci/SnapIt))
stays excluded — the Rust port above is the suite's zone snapper.
See [Adding an app](#adding-an-app).

## Screenshots

The apps running with sample data:

**Warp Station** — the repository workbench, with the repository rail and a
split Changes diff.

![Warp Station](docs/screenshots/warp-station.png)

**Warp Agent** — a DeepSeek Harness chat answering from the open repository.

![Warp Agent](docs/screenshots/warp-agent.png)

**Warp Flow** — a running `session-refresh` run, its step-by-task matrix, and
the runs board.

![Warp Flow](docs/screenshots/warp-flow.png)

**Warp Notes** — the live editor rendering a design note, with its properties
and a highlighted code block.

![Warp Notes](docs/screenshots/warp-notes.png)

**Warp Pomodoro** — the countdown ring in the middle of a work session.

![Warp Pomodoro](docs/screenshots/warp-pomodoro.png)

Warp SnapIt is Windows-only, so it has no capture here; its
[repository](https://github.com/enginkirmaci/warp-snapit) carries the portable
zip and the zone layouts.

## Deploy

A suite release is a pin table ([`suite.toml`](suite.toml)): the kit tag plus
one tag per app. Each app release is built and published in its own repository;
the suite job downloads the pinned releases and assembles one Linux tarball and
one Windows ZIP.

Tag this repo with the suite version and dispatch the assembler:

```sh
git tag -a "v0.1.0" -m "warp-suite 0.1.0"
git push origin "v0.1.0"
gh workflow run suite-release.yml --ref v0.1.0 -f version=0.1.0
```

The job downloads the app releases pinned in `suite.toml`, verifies their
`SHA256SUMS`, and publishes the combined Linux bundle and Windows ZIP. All app
repositories are public, so `GITHUB_TOKEN` is enough; the job never rebuilds an
app.

## The suite

Every warp app installs the same way, in one bundle:

- **Linux** — download `warp-suite-<version>-linux.tar.gz` from the
  [suite release](https://github.com/enginkirmaci/warp-suite/releases), extract
  it, and run `./install.sh`. Binaries go to `~/.local/bin`, desktop entries
  and icons to `~/.local/share`, and an app's bundled `share/<path>` payload to
  `~/.local/share/<path>` (with its licence, when the payload carries one).
  Everything is per-user, no root needed. Uninstall removes exactly the
  recorded files and leaves user data (for example any `~/.warp` state) alone.
  The installer also runs the bundled `warp-suite` helper to record the
  installed app paths in `~/.warp/apps.json`; apps read that registry and need
  no per-app executable settings.
- **Windows** — download `warp-suite-<version>-windows-x64.zip`, extract it,
  and run `install.cmd`. It installs under
  `%LOCALAPPDATA%\Programs\warp-suite` with a Start Menu folder. The same ZIP
  is portable: run the executables under `apps\` without installing. Both
  paths use the bundled `warp-suite.exe`: the installer registers the prefix,
  while the portable apps ask it to `ensure` missing entries on demand.

Each app also ships on its own, from its repository's releases: the Linux
tarball, the Windows portable zip and, where the app has one, the Inno Setup
installer. An app repository's `release` workflow packages that repository
alone — it stages the binary, the desktop entry and the hicolor icons into a
tarball on Linux, and writes the portable zip (and the installer) on Windows,
from the assets under its `packaging/`.

Cross-app launches use the suite app registry. The combined installer writes
it and the combined portable bundle ships the helper; a standalone app release
does not yet ship the helper or register itself, so sibling launches need the
suite install (or a helper-registered set).

| App | What it adds |
| --- | --- |
| [warp-station](https://github.com/enginkirmaci/warp-station) | the repository workbench: repos, changes, pull requests, pipelines |
| [warp-agent](https://github.com/enginkirmaci/warp-agent) | the chat client, and the harness every warp-flow step runs on |
| [warp-flow](https://github.com/enginkirmaci/warp-flow) | the workflow engine that drives a request to merged code |
| [warp-notes](https://github.com/enginkirmaci/warp-notes) | per-repo markdown notes |
| [warp-pomodoro](https://github.com/enginkirmaci/warp-pomodoro) | the focus timer |
| [warp-snapit](https://github.com/enginkirmaci/warp-snapit) | the Windows zone snapper (not in the Linux bundle) |
| [warp-scribe](https://github.com/enginkirmaci/warp-scribe) | the dictation app: hold/toggle voice input, live overlay, History/re-paste, Settings/onboarding, a console client and, on Linux, the fcitx5 addon. The Windows slice is implemented in the repository (GUI + console client, native Windows backends); it is not published yet, so the current pin has no Windows asset |

## Install on a Linux machine

```sh
git clone https://github.com/enginkirmaci/warp-suite && cd warp-suite
scripts/dev/link-apps.sh        # link the sibling app checkouts
./install.sh --local            # build the linked workspace, then install
```

Binaries go to `~/.local/bin`, desktop entries + hicolor icons to
`~/.local/share`. Everything is per-user; no root needed.

## Install on Windows

Download `warp-suite-<version>-windows-x64.zip` from the suite release,
extract it, and run `install.cmd`. It installs under
`%LOCALAPPDATA%\Programs\warp-suite`, adds a `warp-suite` Start Menu folder
with one shortcut per app, and records what it wrote for `uninstall.cmd`.

The same ZIP is portable: run the executables under `apps\` directly without
installing. It contains Warp Station, Warp Agent, Warp Flow, Warp Notes, Warp
Pomodoro and Warp SnapIt. Warp Scribe joins the Windows ZIP only when the
pinned app release ships `warp-scribe-<version>-windows-x64.zip`; the current
`v0.1.42` pin predates its Windows slice, so it is absent until a
Windows-capable release is published and pinned (T45, owner-gated). The
published suite release predates that slice too.

Windows builds are unsigned unless a release notes otherwise, so SmartScreen
may warn on first run. Warp Scribe's fcitx5 addon and Hyprland Right Alt
snippet are Linux-only; the Windows app uses native Windows backends, keeps
its own state under `%USERPROFILE%\.warp\scribe` and never reads
`omarchy-scribe` data.

## Build and deploy locally

```sh
scripts/dev/link-apps.sh                  # once per checkout
scripts/dev/refresh.sh                    # pull the apps' latest main, then build
scripts/dev/refresh.sh --app warp-notes   # one app, sync and build
scripts/dev/register-dev.sh               # build helper + register .build/target/debug
scripts/dev/register-dev.sh --release     # register .build/target/release
scripts/build/build.sh                    # Linux bundle + tarball
scripts/build/build.sh --app warp-notes   # one app, fast loop
scripts/deploy/deploy.sh --local          # build, then install into ~/.local
scripts/deploy/deploy.sh --uninstall      # remove exactly what it installed
```

The Linux build needs the GPUI development packages (Wayland, xkbcommon,
Vulkan and Fontconfig headers), `jq`, `python3` and `tar`/`gzip`. An app whose
`app.toml` declares `linux_extra_build` also needs that hook's prerequisites at
build time — CMake plus whatever headers the hook builds against. For Warp
Scribe's fcitx5 addon that is the fcitx5 5.1.x development package set (for
example `cmake g++ fcitx5-modules-dev libfcitx5core-dev libfcitx5utils-dev
libfcitx5config-dev` on Ubuntu 24.04). The hook receives the bundle root and
only stages files into the bundle; it never installs into system fcitx5
directories. A requested build never silently omits a declared hook: a missing
hook or dependency fails the build with the hook's diagnostic.

```powershell
scripts\dev\link-apps.ps1          # junctions on Windows
scripts\dev\refresh.ps1            # latest main, then a portable build (no installers)
scripts\dev\register-dev.ps1       # build helper + register .build\target\debug
scripts\build\build.ps1            # Windows: dist\windows\ zips + installers
scripts\build\build.ps1 -App warp-notes -NoPackage
scripts\build\build.ps1 -App warp-scribe -NoPackage   # stages GUI + CLI exes in dist\windows\warp-scribe
scripts\deploy\deploy.ps1 -Local   # build, then install a portable copy
scripts\deploy\deploy.ps1 -Release # install the published Windows ZIP
scripts\deploy\deploy.ps1 -Uninstall
```

`build.ps1` stages every bin target of a package and the `warp-suite` helper
at `dist\windows\warp-suite.exe`, so multi-bin apps keep their whole payload:
Warp Scribe stages `warp-scribe.exe` and
`warp-scribe-cli.exe` (and Warp Flow keeps `warp-flow-cli.exe` beside the GUI).
`bundle-install.ps1` creates Start Menu shortcuts only for the GUI executables;
Warp Scribe's shortcut targets `apps\warp-scribe\warp-scribe.exe`, while the
console client is installed beside it without a shortcut. The Linux fcitx5
addon hook never runs in the Windows build; `packaging\windows\settings` is
copied when an app ships one.

`refresh.sh` / `refresh.ps1` fetch each app's `origin`, fast-forward `main` and
then call the platform build with installers off (`build.ps1 -NoPackage` on
Windows; the Linux build has no installer step). A checkout with uncommitted
changes, on another branch or with diverged history is reported and left
alone. `--check` only fetches and reports, `--no-build` stops after the sync.

Both builds compile the `warp-suite` helper and stage it with the apps; the
combined installer runs `warp-suite register` so the installed apps land in
`~/.warp/apps.json`, and the portable Windows bundle carries the helper so the
apps can `ensure` missing entries at runtime. A plain developer build does not
run an installer: after building the apps you want, run
`scripts/dev/register-dev.sh` (or `register-dev.ps1`) once to publish the
shared target's binaries. That script only builds the helper and calls
`register`; apps never write the registry themselves.

Both builds default the version to `git describe --tags --always
--first-parent`; CI passes `--version` / `-Version` explicitly.

## Layout

| Path | Purpose |
|---|---|
| `AGENTS.md` | suite-wide agent instructions (pins, gates, contracts, traps) |
| `apps/<name>` | local symlinks to the sibling app checkouts (gitignored); `scripts/dev/link-apps.sh` creates them |
| `plans/` | suite-level plans and proposals (kits, release, cross-app contracts), one file per topic; app plans live in the app repository |
| `docs/agents/` | the agent playbook: design system, app recipe, testing, settings, versioning, setup |
| `docs/adr/` | the family's contract decisions (the door protocol, the worktree rule); app decisions live in the app's `docs/adr/` |
| `GLOSSARY.md` | the suite's domain vocabulary |
| `.flow/workflow.toml` | this repository's workflow template for warp-flow |
| `suite.toml` | the pin table: the kit tag and one tag per app |
| `scripts/meta/manifest.py` | suite.toml + app.toml reader shared by the scripts + CI |
| `.cargo/config.toml` | one cargo target dir for the whole suite: `.build/target` for every app, `kits` and `scripts/build/build.sh` |
| `kits/` | the seven `warpui-kit-*` crates, members of the kit workspace; their paths live in the root `[workspace.dependencies]` |
| `tools/warp-suite-cli/` | the `warp-suite` helper: the only writer of `~/.warp/apps.json` (`register`, `ensure`, `set`, `list`, `doctor`) |
| `scripts/dev/refresh.sh` | pulls each app's latest `main`, then builds without installers (`refresh.ps1` on Windows) |
| `scripts/dev/register-dev.sh` | builds the helper and registers the shared target's apps (`register-dev.ps1` on Windows) |
| `scripts/build/build.sh` | Linux build: `cargo build --release` each app plus the helper → `dist/linux/warp-suite-<v>-linux/` + tarball |
| `scripts/build/build.ps1` | Windows build: every bin target per app plus `warp-suite.exe` → `dist/windows/` portable zips + optional Inno Setup installers |
| `scripts/deploy/deploy.sh` | Linux install/uninstall: local bundle or published release |
| `scripts/deploy/deploy.ps1` | Windows install/uninstall: portable locally, the combined ZIP from a release |
| `scripts/deploy/bundle-install.sh` | runs inside an extracted Linux bundle; installs binaries, desktop entries, icons and `share/` payloads into `~/.local`, registers the installed apps and records what it wrote; `--uninstall` removes exactly those paths |
| `scripts/deploy/bundle-install.ps1` | runs inside an extracted Windows bundle; copies every app folder and `warp-suite.exe` to `%LOCALAPPDATA%\Programs\warp-suite`, registers them, creates one Start Menu shortcut per GUI app (Warp Scribe included, targeting `warp-scribe.exe`) and records the files; `bundle-uninstall.ps1` removes what was recorded |
| `install.sh` | shim over `scripts/deploy/deploy.sh` for the documented one-liner |
| `.github/workflows/suite-release.yml` | the combined release pipeline |

Each app repository owns its packaging assets and its own build/release
workflows. warp-suite owns the kit build, the suite assembly and the install
scripts.

## Agent instructions

Agents start at [`AGENTS.md`](AGENTS.md) for the suite-wide rules, then the
app repository's `AGENTS.md`; the deep guides are in `docs/agents/`,
including [`settings-schema.md`](docs/agents/settings-schema.md). Design plans
and proposals for the suite go in [`plans/`](plans/), one file per topic, and
are deleted once the work lands; an app's plans live in that app's `plans/`.

## Cross-app contracts

The apps talk to each other; these are the interfaces that must move
together. When one changes, update the other side in the **same** commit.

- **App registry** (`~/.warp/apps.json`): the active suite's app → absolute
  executable path, versioned snake_case (`schema_version` 1). The
  `warp-suite` helper is the only writer: the suite installers, dev setup
  scripts and the portable first-run path call `register`, `ensure` or `set`;
  apps read it through `warpui-kit-platform::registry`/`sibling` and never
  write it. A
  missing or stale entry resolves to nothing — there is no `PATH` or
  sibling-folder fallback. `ensure` fills only missing or invalid entries,
  `register` publishes the entries it finds (`--replace` makes them the exact
  active set), and `doctor` reports stale entries. Warp Station's four
  suite-app executable settings (agent, notes, pomodoro, SnapIt) are removed;
  their enable switches, the Notes store path and external-tool paths stay.
  Old hand-entered executable paths are ignored, not migrated.
- **warp-agent loopback door** (`~/.warp/agent/ipc.port` + `ipc.token`,
  token-authenticated NDJSON on `127.0.0.1`, protocol **3**): commands `ping`,
  `open-workspace`, `new-chat`, `run-prompt`, `cancel`, `models`, `status`
  (+ status pushes), plus the `harness`, `subscribe` and `unsubscribe`
  commands. `harness` carries `{method, params}` and dispatches the app-level
  harness operations with typed errors (`unknown:`, `disabled:`,
  `unavailable:`, `unsupported:`); `subscribe` takes a `subscription` id and
  optional `harness`/`session`/`run` filters, acks the id, and pushes
  `harness-event` frames; overflow and shutdown are explicit
  (`subscribe-overflow`, `subscribe-closed`). `status` and `harness metadata`
  list only enabled harnesses with `available`, `state`, `connection` and
  `capabilities`.
  `new-chat`/`run-prompt` take a folder, or `general` for warp-agent's
  built-in Tasks workspace, where the AI wands run: a wand prompt carries its
  own diff or file tree, so it must not add the repo to warp-agent's sidebar
  as a workspace.
  A worktree chat uses the same command: Warp Station sends `new-chat` with the
  checkout's folder (`<repo>/.worktrees/<branch>`), which warp-agent opens as a
  workspace and nests under the repository's row.
  `new-chat`/`run-prompt` accept `harness`/`model`/`variant`, and `models`
  answers with the harnesses and each model's variants. `models` also takes
  `refresh: true`: the door re-reads that harness's backend (starting it when
  needed) instead of answering from its in-memory catalog, which is what the
  settings refresh buttons ask for; without the flag the answer may be the
  catalog loaded earlier in the session. warp-agent owns the protocol; Warp
  Station is the client — a missing warp-agent binary turns Warp Station's AI
  features off, a closed one is launched on demand.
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
  `settings.json`/layouts. Older .NET-shaped files are not read or imported;
  `"x,y"` points and `"#AARRGGBB"` colours stay. Warp Station launches the
  Rust `warp-snapit.exe` named by the app registry; there is no SnapIt path
  setting. SnapIt is a portable-zip deliverable (no installer) and skipped in
  the Linux bundle (`linux_skip = true` in `warp-snapit/app.toml`).
- **Shared notes store** (default `~/notes`, `notes_store_path` overrides; one
  repo per folder under `projects/`):
  [warp-notes](https://github.com/enginkirmaci/warp-notes) always gets
  `--store` (Warp Station's resolved `notes_store_path`) and an explicit
  scope — the titlebar toggle and the global-search note hits ask for
  `--root` (the whole store), a repo's launcher pins its folder with
  `--repo` — plus `--note` when a hit names one. Standalone launches root at
  the shared store. Missing warp-notes binary = the notes surfaces fail with
  a toast, nothing else breaks.
- **Pomodoro timer** (`~/.warp/pomodoro`):
  [warp-pomodoro](https://github.com/enginkirmaci/warp-pomodoro) owns
  `settings.json`, `history.json` and the live `state.json` snapshot, and while
  it runs it publishes the family's token-authenticated door (`ipc.port` +
  `ipc.token`) with `ping`, `status`, `start`, `pause`, `reset`, `skip` and
  `focus`. Its `ping` answers `protocol: 1`, deliberately not the family door's
  `3`: the framing is shared and the two command vocabularies are not, so a
  client that reads one number for both must fail rather than mis-route a
  command. Warp Station's rail page is the only client: it polls `status` once
  a second while it is on screen, falls back to `state.json` when the app is
  closed, starts a session by launching `warp-pomodoro --start`, and never
  toasts over a closed app. A second launch forwards `focus` and exits. The
  durations, the long-break cycle, auto-start, notifications, the alert sound
  and the window mode (full dashboard or mini card) live in the app's own
  settings; Warp Station keeps only `pomodoro.enable_pomodoro`, and launches
  the binary named by the app registry.
- **Per-user layout** (`~/.warp`): every app's own data sits in its own
  folder — `station/`, `agent/`, `notes/`, `pomodoro/`, `scribe/` — beside the
  SnapIt settings in `snapit/`, the shared `ui.json`, the app registry
  (`apps.json`, written only by the `warp-suite` helper) at the root and one
  `logs/` for every app's rolling file. Warp Scribe keeps its versioned
  `settings.json`, private `api-key` (`0600`), `history.json` and transient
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
  defaults.
- **Shared text size and palette** (`~/.warp/ui.json`: `text_size` is `small`,
  `normal`, `large` or `larger` — the old `compact` spelling reads as normal —
  and `palette` is `copper`, `plum`, `pine`, `blue` or `gray`):
  `warpui-kit-core` owns the file and the one control that writes each key. A
  click applies in that app at once; the other apps read the value when they
  next start. The apps' old per-app `text_size`/`font_scale` settings only seed
  the file on its first run, so every app must be on the same
  `warpui-kit-core`. Both keys are additive: a file that lacks one keeps the
  other.

- **Version facts**: each repository owns its `version.toml`. The kit line
  moves PATCH on every warp-suite commit through its pre-commit hook; each app
  line does the same in its own repository. `kits/warpui-kit-build` stamps the
  app's version, commit, channel and released facts into each binary (About,
  `--version`, the Windows file version). One `Copy version` line
  (`Warp Station 0.1.8 (d904edc) · dev`) is the family contract;
  `docs/agents/versioning.md` is the rulebook.

## Adding an app

1. Create the app repository; it carries its own `version.toml`, `app.toml`,
   CI and release workflows, and pins the kit tag in `Cargo.toml`.
2. Add its tag to [`suite.toml`](suite.toml).
3. Run `scripts/dev/link-apps.sh`; `apps/<name>` appears next to the others.
4. Document its contracts in [Cross-app contracts](#cross-app-contracts).

The app's `app.toml` carries the build knobs (`package`, `linux_build`,
`linux_skip`, `linux_extra_build`, `gui_bin`, `windows_skip`, `icon_prefix`,
`scalable_svg`); both suite build scripts read it through the symlink and
existing apps may omit the optional keys. Linux stages **every** bin target of
the package, merges the app's top-level `share/` payload into the bundle's
`share/` tree, and runs `linux_extra_build` with the bundle root when declared.
`gui_bin` names the binary in the Linux desktop entry's `Exec=` line (default:
the package-named bin, else the first bin). Windows `build.ps1` also stages
**every** bin target of the package into `dist\windows\<app>\` (plus
`packaging\windows\settings` when present), so Warp Scribe ships both
`warp-scribe.exe` and `warp-scribe-cli.exe` and Warp Flow keeps its CLI.
`windows_skip = true` remains available for a Linux-only app and makes the
local Windows build report it as skipped without failing; it never skips a
Linux build, and no current app sets it (Warp Scribe removed it for its Windows
slice). `linux_skip = true` does the reverse for the Windows-only SnapIt.
Windows `build.ps1` compiles an installer only when
`packaging/windows/<app>.iss` exists and `-NoPackage` was not passed; apps
without one, and every app with `-NoPackage`, still get a portable zip.

## Notes

- The apps live in their own repositories. `warp-suite` is the kit source and
  the release pin table; it is not a second source of truth for app code.
- `suite.toml` pins one tag per app and the kit tag. A suite release names
  exactly those tags; `REVISIONS.txt` records them.
- The apt dependency list in `suite-release.yml` covers GPUI's Linux needs
  (wayland, xkbcommon, vulkan, fontconfig); expect to touch it when GPUI's
  requirements grow.
- **Kit crates:** the apps depend on `warpui-kit-core`/`-diff`/`-markdown`/`-picker`/`-platform`
  through path entries in the root `[workspace.dependencies]`. They live in
  this repo as members of the one suite workspace (root `Cargo.toml`), so a
  release builds from this repo alone. The suite commit is the kits'
  provenance — no sync step, no
  second copy. Everything resolves from the one committed root
  `Cargo.lock`, so CI resolves the same versions every
  run; `cargo test` after changing a kit builds the apps against it
  directly.

## CI caching

Both workflows use `Swatinem/rust-cache`, and both must name the target dir
explicitly (`workspaces: <workspace> -> <target>`):

- `.cargo/config.toml` sends every workspace to `.build/target`, so the
  action's default `<workspace>/target` does not exist. Without the
  explicit path the action caches only the registry and every run compiles
  from scratch.
- The whole suite is one workspace now, so each job names it once
  (`workspaces: . -> .build/target`) with its own `shared-key`
  (`release-linux`/`release-windows` in the release workflow, `kits`/`apps`
  in the gate). Earlier schemes that listed several workspaces hit a prune
  war — the action prunes a target dir down to the owning workspace's
  dependency closure, several workspaces meant several prune passes over
  the same tree and the last one won, deleting everything the others had
  built. One workspace retired the problem; the workflow comments keep the
  history.

The target dir is ~4.5 GB release / ~2.9 GB debug, so the caches are pruned
rather than uploaded whole (the repo cache limit is 10 GB).
