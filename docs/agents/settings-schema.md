# Settings and cache schema

Status: the contract for the versioned snake_case settings layer. The code is
authoritative for defaults; this file records the names, ownership and
current-schema rules that must not drift.

## Store contract

- Every warp-suite-owned JSON file is one object with a top-level
  `"schema_version": 1`.
- `warpui_kit_platform::config::Store<T>` reads/writes a typed document:
  atomic replace, optional sidecar lock, version check. Only the current
  `schema_version` is read; a newer version is left untouched, and an older or
  unversioned one is unsupported. The app falls back to its defaults, logs
  internally and leaves the file untouched.
- `warpui_kit_platform::config::SharedDoc` owns the shared `~/.warp/ui.json`:
  read-modify-write, unknown keys preserved, sidecar lock, and the same
  current-version-only read.
- Settings and UI state tolerate unknown keys, so a file a newer build wrote
  still loads in an older one, and `Store::preserving_unknown` carries the
  keys the older build does not know through its next save: switching between
  two builds never drops a section. Caches write exactly what they hold and
  lose no user state. warp-snapit stays strict (see [SnapIt](#snapit)).
- `KeyMap<V>` is a transparent map whose keys are user data (session ids,
  folder paths, monitor names). Its keys are never rewritten.
- File names are lowercase and have no `.cache` suffix.
- Append-only `.jsonl` logs (currently warp-agent's `prompt_history.jsonl`) are
  line-oriented histories, not configuration documents: they carry no
  `schema_version` object, are read line by line and are bounded by their own
  owner.

## Files

| File | Owner | Shape |
|---|---|---|
| `~/.warp/station/settings.json` | warp-station | versioned settings |
| `~/.warp/station/cache/repos.json` | warp-station | regenerable status |
| `~/.warp/station/cache/models.json` | warp-station | regenerable model catalog |
| `~/.warp/station/cache/flow.json` | warp-station | regenerable per-branch flow record |
| `~/.warp/agent/settings.json` | warp-agent runtime host | versioned settings (single writer; GUI edits through the door) |
| `~/.warp/agent/ui.json` | warp-agent GUI | versioned window/session presentation state |
| `~/.warp/agent/prompt_history.jsonl` | warp-agent GUI | append-only composer prompt history (one JSON string per line; bounded) |
| `~/.warp/agent/cache/models.json` | warp-agent runtime host | regenerable model catalog |
| `~/.warp/agent/runtime.json` | warp-agent runtime host | versioned workspace/session index, ownership and managed children (no derived run index/idempotency) |
| `~/.warp/agent/runs/*.json` | warp-agent runtime host | durable runtime-owned run records; source of truth for runs and idempotency keys |
| `~/.warp/agent/ipc.port`, `ipc.token` | warp-agent runtime host | private (`0600`) loopback door endpoint |
| `~/.warp/notes/settings.json` | warp-notes | versioned window state |
| `~/.warp/station/plugin-data/pomodoro/settings.json` | plugin:pomodoro | versioned plugin settings |
| `~/.warp/station/plugin-data/pomodoro/history.json` | plugin:pomodoro | completed focus sessions |
| `~/.warp/station/plugin-data/pomodoro/state.json` | plugin:pomodoro | live session state (phase, remaining, cycle, running, local date) |
| `~/.warp/station/plugin-cache/pomodoro/` | warp-station | disposable private library load copies |
| `~/.warp/scribe/settings.json` | warp-scribe | versioned settings |
| `~/.warp/scribe/history.json` | warp-scribe | versioned transcript history with metadata |
| `~/.warp/scribe/onboarding.json` | warp-scribe | onboarding completion marker |
| `~/.warp/scribe/api-key` | warp-scribe | private API key (not JSON; mode `0600` on Linux, current-user DPAPI blob on Windows) |
| `~/.warp/ui.json` | warpui-kit-core | shared additive map |
| `~/.warp/apps.json` | warpui-kit-platform / warp-installer engine | app registry (v1) |
| `~/.warp/packages.json` | warpui-kit-platform package API (warp-installer and warp-station write through it) | installed package registry (strict v1) |
| `~/.warp/channels.json` | warp-installer | configured channel repositories (v1) |
| `~/.warp/channel-state.json` | warp-installer | channel/local app and channel plugin install state (v1) |
| `~/.warp/bundle-install.json` | warp-installer | combined-bundle install state and package membership (v1) |
| `~/.warp/snapit/settings.json` | warp-snapit | versioned settings |
| `~/.warp/snapit/excluded_applications.json` | warp-snapit | versioned exclusions |
| `~/.warp/snapit/layouts/*.json` | warp-snapit / warp-station | versioned layouts |

`~/.warp` is the per-user home on both platforms. On Windows it is
`%USERPROFILE%\.warp` (the kit paths and Warp Scribe resolve `USERPROFILE`
before `HOME`, so a POSIX-style `HOME` inherited from Git Bash does not move
the tree); the folder names, JSON schemas and current-only loading rules below
are the same. Private directories and files use an owner-only protected DACL on
Windows where Linux uses `0700`/`0600` mode bits. Warp Scribe's Windows slice
stores its API key as a current-user DPAPI blob with application entropy under
that same `scribe/` folder; the file is not plaintext and a foreign or corrupt
blob fails closed. Windows state lives under `%USERPROFILE%\.warp\scribe`, not
under `%APPDATA%` or `%LOCALAPPDATA%`; only the portable/installed program
files use `%LOCALAPPDATA%\Programs`.

## App registry

`~/.warp/apps.json` names the executable of every suite app in the active
installation. It is the one source of truth for cross-app launches; there is
no `PATH` or sibling-folder fallback.

```json
{
  "schema_version": 1,
  "apps": {
    "warp-agent": "/absolute/path/to/warp-agent",
    "warp-notes": "/absolute/path/to/warp-notes"
  }
}
```

- Keys are the suite binary stems (`warp-station`, `warp-agent`, `warp-flow`,
  `warp-notes`, `warp-snapit`, `warp-scribe`); values are absolute executable
  paths. Pomodoro is a native Station plugin now, not a suite app binary.
- The `warp-installer` engine is the only writer. The combined installer, channel
  updater, development `register` command and portable first-run path call
  `register`, `ensure` or `set`; apps read the file through
  `warpui_kit_platform::registry` and never write it.
- A missing file is the empty current registry. Only `schema_version` 1 is
  read. A missing, stale or non-executable entry resolves to `None`; the
  affected launch fails with a repair message instead of guessing.
- `ensure` fills only missing or invalid entries (portable-safe); `register`
  replaces the entries it finds, and `--replace` makes the found set the exact
  active set. `warp-installer doctor` reports stale entries without changing the
  file.

## Package registry

`~/.warp/packages.json` is the one canonical install state for packages the
Installer manages, apps and plugins alike (`schema_version` 1). The shared
contract lives in `warpui_kit_platform::packages`; both `warp-installer` and
Warp Station read and write it through that API, and no other code writes the
file. It is not a `Store<T>`: its version is fixed to 1, it is read strictly,
and its writes are complete validated documents replaced atomically under the
sidecar lock `packages.json.lock`. A missing file is the empty registry; a
corrupt, unversioned, older or newer document is an error for the Installer and
is never rewritten or guessed around.

```json
{
  "schema_version": 1,
  "packages": {
    "plugin:pomodoro": {
      "id": "plugin:pomodoro",
      "kind": "plugin",
      "name": "Pomodoro",
      "version": "2.0.0",
      "platform": "linux-x64",
      "source": { "kind": "suite", "bundle": "/home/me/warp-suite-0.2.231-linux" },
      "installed": true,
      "files": [
        "/home/me/.warp/station/plugins/pomodoro/lib/libpomodoro.so",
        "/home/me/.warp/station/plugins/pomodoro/plugin.json"
      ],
      "executable": null,
      "install_dir": "/home/me/.warp/station/plugins/pomodoro",
      "requires": []
    }
  },
  "local_sources": {
    "plugin:focus-timer": { "kind": "local-plugin", "folder": "/home/me/src/focus-timer" }
  }
}
```

- `packages` is keyed by canonical `kind:id` (`app:<slug>` or `plugin:<slug>`)
  and each record carries `id`, `kind`, `name`, `version`, `platform`, the
  `source`, `installed`, the absolute `files` it owns, the `executable` when it
  has one, `install_dir` for an installed plugin
  (`~/.warp/station/plugins/<id>/`) and the canonical `requires` list. The
  record has no activation/enabled field. Plugin user data under
  `~/.warp/station/plugin-data/<id>/` is not owned by a record and is never
  removed by the Installer.
- `source` is internally tagged with `kind`: `channel` (`channel` name), `suite`
  (`bundle` extracted directory), `local-build` (`payload_root`) or
  `local-plugin` (`folder`). `channel`, `suite` and `local-build` install either
  kind; `local-plugin` only plugins. `local-build` `payload_root` is a staged
  `dist/<platform>/<app>/` or `dist/<platform>/plugins/<id>/<payload>/`
  directory. `plugin:pomodoro` is the
  first-party id and never has a `local-plugin` source; a local plugin manifest
  also cannot claim the reserved `pomodoro` id, and any local plugin manifest
  declaring a native `library` is rejected from a `local-plugin` folder source
  (native plugins install from a channel, suite bundle or `local-build`
  payload).
- `local_sources` is keyed by canonical id and retains the reinstallable local
  source after an installed record is removed; it holds `local-build` and
  `local-plugin` entries only. A local record must have a matching
  `local_sources` entry, and a known source may exist while the package is off.
- Ownership: the Installer writes every app record and every plugin record it
  installs (`channel`, `suite`, or a reinstall from a recorded local source).
  Station writes only the `local-plugin` record created by its Add plugin flow,
  through the same API. Activation (`plugins.enabled` and Suite apps switches)
  lives in Station's settings and is never stored here; the Installer does not
  touch it.
- `warp-installer packages list` reads the registry without writing it or taking
  its lock. Mutating Installer commands use locked transactions; a failed
  operation writes nothing and restores the previous files and state. Unknown
  fields at `schema_version` 1 are carried through saves.
- Legacy channel-state installs are mirrored into the registry by the first
  mutating Installer command that touches package state, and that migration is
  idempotent. Existing records win; `packages list` reports legacy installs
  without writing. Channel and local app entries from
  `~/.warp/channel-state.json` become `channel` or `local-build` records, and
  existing Installer commands that install, update or uninstall keep the
  registry in step.

## Installer state files

These are the Installer's own state files; they are not the shared package
registry and do not hold activation.

### `~/.warp/channels.json`

`schema_version` 1, an optional `default` channel name and `channels` keyed by
name: `repo`, `branch` (default `main`) and `platforms` (the hosts allowed to
publish or update; an empty list in an older file means unrestricted). It is
local configuration and is never committed. `channel set` writes it, defaulting
a new channel's platforms to the current host; `channel list` reads it.

### `~/.warp/channel-state.json`

`schema_version` 1. `apps` is keyed by app key and holds `channel`, `platform`,
`version`, `commit`, `digest`, `format`, `mode` (`installed` for a channel
install, `local` for a local build), `executable` and `files`. The optional
`plugins` map, keyed by bare plugin id, holds the channel-plugin digest/file
metadata (`channel`, `platform`, `version`, `commit`, `digest`, `format`,
optional `executable`, `files`); it is omitted when empty and absent from files
written before plugin packages. The Installer is the only writer.

It is not the canonical package state: it is the channel cache that lets
`update` skip unchanged digests and the compatibility state existing Installer
commands still maintain, while `~/.warp/packages.json` is the package truth.
Every Installer install, update, `packages on`, `packages off` and `uninstall`
path keeps both in step; removing a channel plugin removes its `plugins` entry.
Listings and reads write neither file.

### `~/.warp/bundle-install.json`

`schema_version` 1, `platform`, `files` (every file the bundle wrote), `apps`
(bundle app key to installed executable), `packages` (canonical ids the bundle
registered, sorted) and `bundle` (the canonical extracted bundle directory that
supplied the package index; omitted for a legacy bundle). A state with no
`bundle` and no `packages` is a legacy index-less bundle; it keeps whole-bundle
behavior: one `install --bundle` / `uninstall --bundle`, no per-package record
or toggle.

An indexed bundle records `bundle` and `packages`. Install registers every
package in `~/.warp/packages.json`; `packages off` removes one package's owned
files, app registration and membership while the bundle source and the other
packages stay; `uninstall --bundle` removes the whole bundle. The bundle
directory is the `suite` source for `packages on`; if it is gone, `off` still
works and `on` fails with a source-unavailable message.

## Channel manifest and suite package index

These two documents travel with the channel repository and the combined suite
bundle. Both stay backward compatible: only new fields are added, and older
readers ignore the new `plugins` and `retired` sections.

Channel `manifest.json` on the configured branch: `schema_version` 1, `apps`
keyed by app name and optional `plugins` keyed by bare plugin id, each mapping a
platform (`linux-x64` or `windows-x64`) to an entry, and optional `retired`
keyed by canonical package id (`app:<id>` or `plugin:<id>`) mapping a platform
to a tombstone.

```json
{
  "schema_version": 1,
  "apps": {},
  "plugins": {
    "pomodoro": {
      "linux-x64": {
        "name": "Pomodoro",
        "version": "2.0.0",
        "requires": [],
        "format": "tar.gz",
        "archive": "pomodoro-2.0.0-linux.tar.gz",
        "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "size": 1234,
        "tag": "artifacts/plugins/pomodoro/linux-x64/0000000000000000000000000000000000000000000000000000000000000000",
        "retained_tags": ["artifacts/plugins/pomodoro/linux-x64/0000000000000000000000000000000000000000000000000000000000000000"]
      }
    }
  },
  "retired": {
    "app:warp-flow": {
      "linux-x64": {
        "version": "0.1.245",
        "commit": "abc1234",
        "format": "tar.gz",
        "archive": "warp-flow-0.1.245-linux.tar.gz",
        "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "size": 1234,
        "tag": "artifacts/warp-flow/linux-x64/0000000000000000000000000000000000000000000000000000000000000000",
        "display_name": "Warp Flow",
        "requires": []
      }
    }
  }
}
```

Entries also carry `fingerprint`, `commit`, optional `kit`, `source_available`,
`display_name`, `gui_bin`/`bins` for apps and optional `executable` for a
standalone process plugin (package-relative; omitted for an app-backed or
native library plugin, whose payload carries `plugin.json` and the library at
its manifest path). The channel entry schema is unchanged by native plugins. App
artifacts are tagged `artifacts/<app>/<platform>/<sha256hex>`; plugin artifacts
use a separate namespace, `artifacts/plugins/<plugin>/<platform>/<sha256hex>`,
so an app and a plugin never collide. Each package retains its newest three
artifact tags independently; tags are pushed before the manifest and older tags
are pruned after it. `plugins` is omitted when the channel has no plugin
packages and is absent from manifests published before plugins.

`retired` is omitted when the channel has no withdrawn packages. A retired id
is absent from `apps`/`plugins`; its value is the last active entry, moved
under the canonical package id (not the app/plugin key) and platform. Keeping
the whole entry preserves `tag`, `retained_tags`, `fingerprint` and `digest`, so
republishing can reuse an unchanged artifact and still prune old tags within
the newest-three window. An active package entry may not name a package
retired on the same platform, and the same id/platform may not be both active
and retired; the Installer rejects such a manifest. Older clients ignore
`retired`, so they stop seeing a withdrawn package as installable but keep a
copy they already installed. Current clients show it as an unavailable channel
source in `packages list` and refuse `packages on`; `update` removes an
installed copy only when that channel installed it (dependents first, using
the normal close prompt and keeping user data and Station activation
preferences). `--only-missing` leaves retired installs in place and reports
them, and `--dry-run` reports the plan without removing anything. Republishing
the package clears its tombstone.

A combined suite bundle carries `package-index.json` at its root:
`schema_version` 1 and `packages[]` entries with canonical `id`, `kind`, `name`,
`version`, `platform`, bundle-relative `files` (forward slashes), `requires` and
optional bundle-relative `executable` (which must also be listed in `files`).
Every bundle path is owned by at most one package; files no package uniquely
owns (the installer helpers, deploy scripts, colliding payload files) are
intentionally left out of every entry so no package can remove them. A bundle
without this file is a legacy bundle.

## Plugin manifest

`plugin.json` at a plugin package root is the shared plugin manifest contract
(`schema_version` 1): Station's plugin layer consumes it and the Installer
validates the same rules without linking Station's core crate.
Fields: `id` (lowercase slug, at most 40 characters), `name`, `version`,
optional `description`, optional `window` (boolean, default false), optional
`surface` (`"rail"` default or `"tools"`), optional `platforms` (non-empty
unique array of `linux`/`windows`; absent means both), `requires` and one
runtime source:

- `executable` keyed `linux`/`windows` for a process plugin;
- `library` keyed `linux`/`windows` plus `abi_version` for a native plugin;
- neither runtime file for an app-backed package.

- `id` values `pomodoro`, `formatters`, `clipboard-password`, `nuget-local`,
  `snapit` and `keep-awake` are reserved for the first-party packages.
- `surface` places an active plugin's page in the rail (default) or in the
  Tools section; any other string is rejected. `platforms` limits the package
  to the listed platforms: on another platform the manifest still parses, the
  package is visible as installed and activation is blocked with
  `plugin '<id>' is not available on <platform>`; the Installer skips
  building/publishing it there (an explicit `build --plugin`/publish selection
  fails with the same reason).
- `requires` is an array of canonical `app:`/`plugin:` ids; no self-reference and
  no duplicates. The Installer rejects dependency cycles at publish and install
  time.
- `executable` follows the V1 rules: relative paths inside the package, the
  current platform's entry required when the map is declared, and the declared
  file present in the package (and executable on Unix). Linux and Windows entries
  can coexist in one manifest.
- `library` and `executable` are mutually exclusive. `library` is an object
  keyed `linux`/`windows` with relative paths inside the package; the current
  platform's entry is required. `abi_version` is required with `library`, only
  `1` is accepted, and `window: true` is rejected for native plugins. In an
  installed package the current platform's library must be a regular file
  inside the package (resolved symlinks included); Unix execute bits are not
  required. Native `requires` may be empty, and the payload contains only
  `plugin.json` and the current platform's library.
- `executable` and `library` both absent requires a non-empty `requires`: the
  legacy **app-backed** form. Station registers no built-in adapters, so such a
  package is visible but cannot be enabled. The first-party `plugin:pomodoro`
  package (`plugins/pomodoro` inside the Station checkout) is a native plugin
  with `library`, `abi_version: 1` and an empty `requires` list. A process
  manifest may declare both an executable and `requires`.
- Unknown fields are ignored for forward compatibility; the schema version stays
  1.

## Naming

- Keys and string enum values are `snake_case`.
- One-word brands: `github`, `vscode`, `opencode`, `deepseek`, `snapit`,
  `azure_devops`, `mcp`, `nuget`.
- No abbreviations: `server_idle_stop_minutes`,
  `mcp_disabled_workspaces`, `text_size`, `show_tooltips`.
- `tab` values are the app's display labels (`"Changes"`, `"History"`), not
  enum ids.
- `RepoSortMode` stays numeric; harness ids stay the stable wire strings
  `"opencode"`, `"opencode-v2"` and `"dsh"` (display labels are separate).

## warp-station settings

Top level: `schema_version`, `repos`, `opencode`, `deepseek`, `warp_agent`,
`warp_notes`, `plugins`, `general`, `changes`, `files`, `workflow`,
`notifications`, `palette`, `layout`, plus optional legacy sections
`pomodoro`, `nuget_local`, `clipboard_password`, `snapit` and `keep_awake`.
The legacy sections are read only when an existing file already carries them,
are preserved (unknown fields included) on save, and are never added to a clean
file.

- `nuget_local` (legacy, optional): `enable_nuget` (true),
  `watch_folder` (null), `nuget_package_filter` (`*.nupkg`),
  `file_copy_delay_ms` (2000), `count_reset_interval_seconds` (60). On the
  native `nuget-local` plugin's first activation Station seeds the plugin's own
  `~/.warp/station/plugin-data/nuget-local/settings.json` from these fields and
  then resets the consumed data fields to their defaults; `enable_nuget` stays
  as the activation fallback.
- `repos`: `repo_scan_folders` (null), `repo_tags` ({}), `git_folder_pattern`
  (`*.git`), `solution_file_pattern` (`*.sln,*.slnx`), `platform_folder_name`
  (`platform`), `vscode_executable` (`code`), `vscode_profile` (""),
  `terminal_executable` (`wt`), `ide_executable` (""), `opencode_executable`
  (`opencode`), `deepseek_executable` (`dsh`), `enable_terminal` (true),
  `enable_vscode` (true), `enable_visual_studio` (true), `enable_github`
  (true), `github_executable` (`gh`), `enable_azure_devops` (true),
  `azure_devops_pat` (""), `azure_devops_url` (""), `excluded_folders` (null),
  `sort_mode` (0), `sort_ascending` (null), `group_repos_by_root` (null),
  `group_root_depth` (null; levels above each repo, 1 = the folder containing
  it), `auto_refresh_on_focus` (true), `auto_tag_with_ai` (false; gates only
  the README AI tags, at a repo's first add and the Status card's action,
  never the folder/root/language/platform tags),
  `auto_refresh_minutes` (null; 0 or absent = off), `merge_max_kb` (2048; the
  largest side or result the merge editor opens as a text merge, clamped to
  at least 64), `collapsed_groups` (null),
  `enable_code_search` (null), `code_search_executable` (null),
  `max_scan_depth` (3; levels below each scan root, clamped to 1-8, used by
  both the list scan and the Add-Repositories dialog), `branch_name_prefix`,
  `issue_sort` (null),
  `repo_tabs` (null), `list_width` (null), `repo_list_open` (null),
  `show_archived` (null),
  `selected_repo` (null), `open_tab` (null), `tab_views` (null),
  `home_view` (null).
- `repo_list_open` is the repository list sidebar's single saved choice:
  null/absent = open, true/false = shown/hidden. It applies across the
  Repositories tab and every repo tab at every window width; only the list
  toggle changes it. The retired `home_list` and `list_in_tab` keys are
  ignored on load.
- `repo_tags` is the one home of the tags, keyed by folder path: `favorites`,
  `archived`, manual tags, AI README tags and the folder, root, language and
  platform tags assigned when a repository is first added. Later scans keep
  them verbatim; the Settings **Tag all repositories** approval replaces every
  non-marker tag with the proposed set and keeps `favorites`/`archived`. The
  cache never writes tags.
- `tab_views` / `home_view` entries: `folder`, `tab`.
- `clipboard_password` (legacy, optional): `encrypted_password` (null),
  `enable_clipboard_password` (false). On the native `clipboard-password`
  plugin's first activation Station seeds
  `~/.warp/station/plugin-data/clipboard-password/settings.json`
  (`{"schema_version":1,"encoded_password":...}`) from `encrypted_password`
  and clears it here; `enable_clipboard_password` stays as the activation
  fallback.
- `snapit` (legacy, optional): `auto_start` (false). The native `snapit` plugin
  seeds its own `auto_start` from this on first activation and clears it here;
  SnapIt's auto-start is now the switch on the plugin page. The SnapIt
  executable path comes from `~/.warp/apps.json`, not from settings.
- `palette`: `recent` ([]; the ids of the commands the palette ran, newest
  first, capped at 10). Ids are the rows' own stable strings, never their
  labels, so renaming a command keeps its place.
- `keep_awake` (legacy, optional): `enabled` (false). The native
  `keep-awake` plugin seeds its own `enabled` from this on first activation and
  clears it here.
- `opencode`: `enable_opencode` (false), `default_model` ("").
- `deepseek`: `enable_deepseek` (false).
- `warp_agent`: `enable_warp_agent` (true), `harness` (`opencode`),
  `variant` (null). The warp-agent path comes from `~/.warp/apps.json`.
- `warp_notes`: `enable_warp_notes` (true). The warp-notes path comes from
  `~/.warp/apps.json`.
- `plugins`: `enabled` (map of bare plugin id to bool; explicit `true`/`false`
  always wins). When an id has no entry, the first-party tool plugins
  (`formatters`, `clipboard-password`, `nuget-local`, `snapit`, `keep-awake`)
  default to **enabled**; `pomodoro` follows its legacy rule below. For
  `clipboard-password` an existing legacy `clipboard_password` section supplies
  the fallback `enable_clipboard_password`; for `nuget-local` an existing
  `nuget_local` section supplies `enable_nuget`; without those sections they
  default to enabled. Activation is Station-owned and separate from Installer
  package installation in `~/.warp/packages.json`; Installer install/remove
  never writes this map. Explicit Settings toggles write this map and preserve
  legacy keys and unknown fields. Suite apps activation switches keep their
  existing settings and are shown only for installed app packages (currently
  only warp-notes; the old Clipboard Password row is gone and SnapIt's
  auto-start moved to its plugin page). The retired tool sections' data fields
  are cleared only after a first-activation seed of the plugin's own
  `settings.json` succeeds; if that file already exists, nothing is seeded or
  cleared.
- `pomodoro`: `enable_pomodoro` (true; legacy compatibility fallback). Pomodoro
  is activated through the installed first-party `plugin:pomodoro` package in
  Settings → Plugins when `plugins.enabled.pomodoro` is present; otherwise this
  legacy value (default true) applies. The rail page is the generic native
  plugin screen; the timer's durations, long-break cycle, auto-start,
  notification and sound settings live in
  `~/.warp/station/plugin-data/pomodoro/settings.json`, not in Station settings
  or `~/.warp/apps.json`.
- `general`: `start_minimized` (false), `start_at_boot` (false),
  `notes_store_path` (""), `show_tooltips` (true), `text_size` (null),
  `reduce_motion` (false).
- `changes`: `diff_view` (`unified` default, `split`) and `diff_wrap`
  (false). The last layout and word-wrap choices from the diff header; global,
  not per repository. An unknown layout string reads unified.
- `files`: `tree_view` (true). The one switch every file list reads — the
  Changes list, the History commit rail, the stash sheet and the PR and Azure
  Files rails.
  `true` groups changed files under the folders their paths share; `false` is
  the flat list with the directory beside the name, as it was before the tree.
  There is no per-surface override.
- `workflow`: `auto_advance` (false; the master for the two screen advances),
  `open_pull_request_after_push` (true; open the Create PR step after a successful
  push/publish), `open_pipelines_after_merge` (true; run the Pipelines watch
  after a merge), `watch_in_background` (true; keep following a watched run
  after leaving the Pipelines tab), `watch_all_runs_on_branch` (false; tally
  every run the merge starts and toast the gate result). The two step switches
  are gated by `auto_advance`; `watch_in_background` only continues a follow
  that is already armed. Nothing here creates, pushes or merges on its own.
- `notifications`: `enabled` (true), `only_when_unfocused` (true),
  `errors` (true), `action_confirmations` (true), `pipelines` (true).
- `layout`: `pane_widths` ({}), the workbench list columns the user dragged,
  keyed `work_list`, `files_rail`, `commits_list`, `commit_files`,
  `changes_files`, `history_list` and `commit_rail`, in layout pixels. A
  missing or out-of-range value reads the design's width; the drag clamps it
  against the column's bounds. The page list (Summaries, Settings, Tools,
  About, the merge editor) keeps its older home in `repos.list_width`.

## warp-station cache

`schema_version`, `repos[]`: `name`, `folder_path`, `solution_path`,
`git_branch_name`, `git_modified_count`, `git_to_push_count`,
`git_to_pull_count`, `git_has_remote`, `git_branch_published`,
`git_status_loaded`, `github_pr_count`, `github_issue_count`,
`git_last_commit_at`, `git_last_fetch_at`. No tags; deleting the file loses no
user state.

## warp-station flow cache

`schema_version`, `flows` keyed by `<folder>\u001f<branch>`: `folder`,
`branch`, `pushed_at`, `pull` (`source`, `number`, `title`, `state`
`open`/`merged`/`closed`, `head`, `target`, `url`, `merged_at`), `run`
(`source`, `id`, `name`, `label`, `state`, `branch`, `url`, `at`), `gate`
(`total`, `passed`, `failed`, `skipped`, `running`, `settled`, `at`) and
`updated_at`. Records older than 30 days are pruned. The file is disposable:
deleting it loses only the Changes strip's remembered step until the live
passes answer again.

## warp-agent settings

`schema_version`, `harnesses` (map keyed by harness id; each entry
`{"enabled": bool, "executable": string}`), `default_harness` (`opencode`),
`default_model`, `default_variant`, `default_variant_highest`,
`default_agent`, `auto_allow_always`,
`auto_allow_instant`, `auto_allow_default_min_seconds`,
`auto_allow_default_max_seconds`, `auto_allow_away_min_seconds`,
`auto_allow_away_max_seconds`, `server_idle_stop_minutes`,
`lunch_start_hour`, `lunch_end_hour`, `off_hours_start_hour`,
`workday_start_hour`, `text_size`, `show_tooltips`, `reduce_motion`,
`mcp_disabled`.

- The harness map is the live setting. `opencode` and `dsh` start enabled,
  `opencode-v2` starts disabled; executables default per registry descriptor.
- At least one usable backend (`opencode`/`dsh`) stays enabled; the default
  harness falls back to the first enabled one. A newer reader adds a missing
  registry entry instead of failing the whole file.
- No v2 URL or password is stored here: the adapter reads the CLI registration
  file at start and after a 401.
- The CLI-hosted runtime is the single writer of this file; the GUI's settings
  save points send `settings-set` over the protocol-4 door and apply the
  returned snapshot.

## warp-agent UI state

`schema_version`, `pins` (`KeyMap<bool>`), `favorites` (`KeyMap<bool>`),
`workspaces[]`, `active_workspace`, `model`, `variant`, `agent`, `folder`,
`sidebar_width`, `sidebar_visible`, `drafts`
(`KeyMap<String>`), `mcp_disabled_workspaces` (`Vec<String>`),
`harness_by_session` (`KeyMap<"opencode"|"opencode-v2"|"dsh">`).

The composer's ↑ prompt history is not in `ui.json`: it lives in
`~/.warp/agent/prompt_history.jsonl`, one JSON string per line, appended on
every send (never a `ui.json` rewrite). It is bounded to the newest 100
entries, 8192 characters per entry (longer prompts are skipped, not truncated)
and 131072 characters total. A legacy `ui.json` `prompt_history` array and the
dead `deleted_sessions` key are migrated/removed once on load of a
current-schema document. On load, drafts for sessions no longer referenced by
any workspace are dropped, and `harness_by_session` is pruned to sessions still
referenced by workspaces, composer choices, pins or the surviving drafts.
Pinned session ids are never dropped by these load prunes, and run-record
retention only touches orphaned terminal runs whose session has left the
runtime index, so a pinned/live session persists indefinitely until explicitly
deleted.

`workspaces[]`: `path`, `sessions`, `active_session`, `open_sessions`,
`collapsed`. Session ids and folder paths inside the maps are opaque.

`ui.json` and `prompt_history.jsonl` are the only warp-agent files the GUI
writes; runtime state, settings, model caches and runs come from the
CLI-owned runtime over the door.

A `workspaces[]` entry may be a worktree folder (`<repo>/.worktrees/<slug>`):
warp-agent keeps that row out of the sidebar and renders its chats under the
repository's, so a worktree changes no key here. Worktrees themselves are git
state, not app state: the kit crate lists them and nothing about them is
persisted.

## Model caches

`schema_version`, `models[]`: `key`, `harness`, `variants`, `context_limit`.
The harness is part of the identity (`(harness, key)`), because the catalogs
overlap on model names. A flat `["provider/model"]` list is not read. Disabled
harness entries stay on disk but out of the pickers.

## warp-notes settings

`schema_version`, `list_width`, `reduce_motion`, `list_visible`, `section`,
`settings_section`, `open_note`, `expanded`, `recent`, `pinned`, `store_path`,
`notes_scope`, `window_box`. The note paths are relative to the notes store
root; `recent` is newest-first, `pinned` is the quick-open/tree pin list, and
`store_path` is the standalone launch's chosen store (`--store` wins).
`window_box` is `null` or `{x, y, w, h}` in window pixels (the family
window-box shape): a side under 640×480 is dropped on load —
the same floor is the live window's `window_min_size` — a side above 16384 is
clamped, and a box no display still overlaps opens centred at 1500×960
instead. Every window samples its own rect on the store poll and writes it
only when it moved, so two windows sharing the file are last-writer-wins.

## Pomodoro plugin data

`~/.warp/station/plugin-data/pomodoro/` belongs to the first-party native
`plugin:pomodoro` package. Station creates the directory and passes it to the
plugin as `data_dir`; the plugin owns the file formats and the Installer never
removes the directory on update, `packages off` or uninstall.

- `settings.json`: `work_minutes` (25), `short_break_minutes` (5),
  `long_break_minutes` (15), `long_break_every` (4, 1..=12),
  `auto_start_breaks` (true), `auto_start_work` (false),
  `desktop_notifications` (true) and `sound_enabled` (true). Durations are
  whole minutes in 1..=1440. Custom sound path/volume, window mode,
  always-on-top, window bounds, reduce-motion, ring animation and History
  filters are gone.
- `history.json`: completed Focus sessions, capped at the last 500, used for
  Today and Last 7 days.
- `state.json`: live phase/remaining/cycle/running/local-date session state,
  written on state edges and clean `shutdown` (not on ordinary ticks).

`~/.warp/station/plugin-cache/pomodoro/` is Station's private copy of the
installed library used for loading; it is disposable and swept on shutdown and
startup. The retired `~/.warp/pomodoro/` files are not read, migrated, written
or deleted by the plugin or Station.

## warp-scribe settings

`~/.warp/scribe/settings.json` is versioned settings with `schema_version: 1`.
Top level: `model` (`scribe_v3_live`), `language` (`auto`, or a 2–3 letter
code), `commit` (`turn_prediction`, `vad` or `manual`),
`vad_silence_threshold_secs` (2.5, 0.192–3.0), `keyterms` (≤100 terms,
≤50 characters each, 1000 characters total), `secondary_languages` (≤10
codes), `filter_background_audio`, `multilang_mode`,
`keepalive_interval_ms` (0 or 500–10000), `reconnect_context`, `inject`
(`auto`/`live`/`deferred`), `live_preedit`, `hold_live`, `commit_timeout_ms`
(500, 100–5000), `clipboard` (`keep`/`restore`; restore is inert under the
Approved Option A clipboard-only route), `paste_settle_ms` (250, reserved),
`show_popup`, `tones`, `pause_media`, `max_session_secs` (600),
`history`, `history_retention_days` (30, 1–3650),
`history_retention_entries` (1000, 1–100000), `start_at_login`,
`close_to_tray`, `reduce_motion` and internal `window_box`. Boolean values
default true except `filter_background_audio`, `multilang_mode`,
`reduce_motion` and the inert clipboard values; all are documented with their
ranges in the app's `docs/configuration.md`. Unknown keys from a newer build
survive a save; a newer `schema_version` is left untouched.

`api-key` is a separate private key file (`0600` on Linux; on Windows an
owner-only ACL protects a current-user DPAPI blob), never part of
`settings.json`. The same schema applies on Windows under
`%USERPROFILE%\.warp\scribe`. `history.json` holds the versioned transcript
text and metadata; `recordings/` holds only transient failed-take WAVs and is
not user settings. Warp Scribe never reads or imports the old
`omarchy-scribe` config/key/history/language files (owner decision,
2026-12-16); old files are not read.

## Shared `ui.json`

`schema_version`, `text_size` (`small`/`normal`/`large`/`larger`), `palette`
(`copper`/`plum`/`pine`/`blue`/`gray`), plus any key another app owns. A writer
changes only its own key and preserves the rest. Only the current
`schema_version` is read; an unversioned or older file is not adopted.

## SnapIt

Native SnapIt files are snake_case and versioned like the rest of the suite:

- `settings.json`: `schema_version`, `enable_mouse`, `mouse_button`
  (`left`/`right`/`middle`/`x_button1`/`x_button2`), `hold_key`
  (`control`/`alt`/`shift`/`win`), `hold_key_behaviour`
  (`hold_to_enable`/`hold_to_disable`), `screens_layouts` (monitor → GUID),
  `deactivated_screens`, `theme`, …
- `excluded_applications.json`: `schema_version`, `applications[]` with
  `keyword`, `match_rule` (`contains`/`exact`/`wildcard`), `mouse`.
- `layouts/*.json`: `schema_version`, `guid`, `name`, `size`
  (`"x,y"`), `layout_lines` (`point`, `size`, `split_direction`
  `vertical`/`horizontal`), `layout_overlays`, `area_padding`.

`size` is the design canvas. Set it to the target monitor's work area so the
scale is 1.0 and thirds/halves land exactly; other monitors scale the two axes
independently, so a different aspect ratio stretches the layout. `layout_lines`
segments must meet at their endpoints. The zone finder splits only at segment
endpoints (its intersection test uses truncated integer division), so a
full-height vertical crossed by a full-width horizontal yields three
overlapping areas instead of four. Draw a 3x2 grid as four vertical segments
and three horizontal segments, each ending on a junction.

Layout selection: `screens_layouts` maps a monitor key (the display-interface
path first, then `\\.\DISPLAY1`) to a layout `guid`; an empty value or no
matching entry means the first layout by name, so adding a layout file does not
select it. Layouts are read once at startup, so a change needs a companion
restart.

Only the native snake_case `Settings.json`, `ExcludedApplicationSettings.json`
and layouts are read. Older .NET-shaped files and retired keys are not
imported, converted or stripped. Warp Station's layout preview reads the
native snake_case shape too.

warp-snapit's native documents are the one strict settings shape left
(`deny_unknown_fields`), so a mistyped key is reported instead of ignored; its
readers in Warp Station stay tolerant.

## Loading rules

- `SettingsService::at`, `AppSettings::load`, `UiState::load`, `UiPrefs::load`
  read only a document at the current `schema_version`. There is no importer:
  a pre-versioning, older, non-object or malformed document is not read, the
  app logs internally and falls back to defaults (or an empty cache), and the
  file is left untouched.
- The live store never normalizes or renames keys. A file with a newer
  `schema_version` is left alone and the app falls back to defaults.
- A preserving save carries the keys this build's type does not know, but only
  from a file at the store's own `schema_version` — one build's file, so the
  next older build to save keeps it whole.
- Caches are regenerable: an unsupported cache document reads as empty or
  missing and is rewritten on the next save.
- Warp Scribe is self-contained: it has no importer and never reads old
  `omarchy-scribe` data. Its settings/onboarding/history stay in
  `~/.warp/scribe` (on Windows `%USERPROFILE%\.warp\scribe`); the API key is a
  separate private file, not JSON: `0600` on Linux, a current-user DPAPI blob
  with an owner-only DACL on Windows.
- The package registry and the Installer state files are separate strict
  current-version readers, not `Store<T>` stores: a missing file is the empty
  document, while a corrupt or foreign-version file is an error and is never
  rewritten or guessed around. `packages.json` writes are locked transactions;
  `channel-state.json` and `bundle-install.json` are Installer-only state.
