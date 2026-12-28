# warp-suite glossary

The domain vocabulary this repo runs on, seeded from `README.md` and
`AGENTS.md`. It is a starting point, not a finished lexicon: it sharpens as
decisions land, and a term earns a row only once the project actually uses it.

Agents write issue titles, refactor proposals and test names in these words. The
consumer rules are in [`docs/agents/domain.md`](docs/agents/domain.md).

| Term | What it means here |
| --- | --- |
| **suite** | This repository: the kit sources, the release pin table and the delivery engine. It is not a second source of truth for app code. The suite release line lives in `version.toml`, mirrored into `suite.toml [suite].version` by `scripts/meta/version.py` (kept equal; the release tag `v<version>` and `suite assemble` use it). |
| **delivery engine** | The Rust `warp-installer` binary (`tools/warp-installer`): setup, sync, changed-only builds and packaging of apps and plugin packages, channel publish/update, install/uninstall, package management (`packages list/on/off`) over channels, suite bundles, local builds and recorded local plugins, kit output and combined-suite assembly. |
| **app** | One product of the family — warp-station, warp-agent, warp-flow, warp-notes, warp-snapit, warp-scribe. Each lives in its own repository and is linked locally at `apps/<name>`. |
| **kit** | One of the seven shared `warpui-kit-*` crates under `kits/`, members of the root workspace: the app-facing building blocks for GPUI, markdown, diffs, pickers, platform paths and build facts. |
| **linked workspace** | The root cargo workspace while `apps/*` symlinks exist — kits plus whatever apps are linked. CI builds it kit-only. |
| **pin table** | `suite.toml`: the newest published kit tag, one tag per app, and the configured plugin package sources (`[plugins.<name>]`: `path`, `app` + `path` inside an app checkout, or `repo` + `tag`). `[suite].version` mirrors the suite line in `version.toml`, kept equal by `version.py`. A suite release names those tags and the plugin package versions. |
| **bootstrap** | `warpui_kit_core::bootstrap::init`, the one startup sequence every app runs before its first window (text size, palette, scale, motion). |
| **ramp** | The current palette, read through the kit helpers. The only source of colours and accents; app code holds no colour, font family or font size literal. |
| **door** | A token-authenticated loopback NDJSON interface an app publishes (`ipc.port` + `ipc.token` under `~/.warp/<app>/`) so its siblings can drive it. warp-agent's and warp-flow's doors are contracts. |
| **native plugin** | A trusted first-party plugin package installed from a channel or suite bundle whose manifest declares `library` + `abi_version`; the host loads its platform library into its own process from a private cache copy. |
| **harness** | A coding-agent runtime the app can run a chat on, named by a stable wire id (`opencode`, `opencode-v2`, `dsh`). The app reaches it through an adapter, never through its own protocol. |
| **adapter** | The app-side implementation for one harness protocol: process lifecycle, transport and translation into the app's event stream. |
| **connection** | How the app reaches a harness: it spawns and owns a process (*managed*), or attaches to a service someone else runs (*attached*). |
| **probe** | A headless UI integration test at `tests/<name>_probe.rs` that builds the real views through the `lib.rs` boundary. |
| **capture** | A screenshot of a hidden window, taken without pulling the owner's screen; the recipe is in `docs/agents/testing-and-captures.md`. |
| **store** | The notes store (default `~/notes`): one root, repo notes under `projects/<repo>`. User content, not app data. |
| **per-user layout** | The `~/.warp` tree: one folder per app, the shared `ui.json`, one `logs/`. Owned by `warpui_kit_platform::paths`. |
| **plan** | A working design file at `plans/<topic>.md` in the repository the work belongs to, deleted once the work lands. |
| **version facts** | Each repository's `version.toml` line plus the values stamped into the binary (About, `--version`, the Windows file version). In this repository the suite line is also mirrored into `suite.toml [suite].version`, and `version.py check` keeps the two equal. |
| **rail** | The fixed-width file column beside a diff pane — the Changes file list, a History commit's files, and a pull request's Files tab. A rail is a focusable list with its own cursor. |
| **file tree** | Changed files grouped by the folders their paths share, folding and counting per folder. Synthesized from the changed paths only: it is a view of the change, not a repository explorer, and never lists an untouched file. |
| **worktree** | A second working directory of a repository, checked out on its own branch, so work can happen without moving the repository's main checkout. A chat's worktree is that chat's directory. warp-agent, `warp-station-core` and `warp-flow-core` create them by the same rule. |
| **parent repo** | The repository a worktree was branched from: Station's repo row, and the folder a chat's worktree toggle branches off. Its branch is what the worktree starts from. |

## Not in this glossary

- Ticket and triage vocabulary (`needs-triage`, `ready-for-agent`, …) belongs to
  [`docs/agents/triage-labels.md`](docs/agents/triage-labels.md).
- warp-flow's engine vocabulary (request, issue, task, step, flow, run,
  gate, artifact, …) lives in that repository's
  [`GLOSSARY.md`](https://github.com/enginkirmaci/warp-flow/blob/main/GLOSSARY.md).
  The entity is a **flow**; `workflow` survives only as the legacy
  `workflow.toml` file name, the file's schema field and code identifiers.
- OS, GPUI, cargo and GitHub terms are used in their ordinary sense.
