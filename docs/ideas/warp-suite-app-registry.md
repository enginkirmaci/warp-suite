# Warp Suite App Registry

## Problem Statement
How might warp-suite apps find each other's executables without per-app path settings, across installed, portable, and dev layouts, while keeping one authoritative user-level registry that only installers and helpers write?

## Recommended Direction
Make `~/.warp/apps.json` the active suite's app directory. The file is versioned, snake_case, and maps a stable app id to an absolute executable path for the suite apps (station, agent, notes, pomodoro, flow, snapit, scribe). On Windows it lives under `%USERPROFILE%\.warp`. The schema and read/write API live in `warpui-kit-platform`; apps only link the reader. A small `warp-suite` helper owns every write: installers invoke it, dev scripts invoke it, and every portable bundle ships it. Because one binary writes the file, atomic writes, locking, and schema evolution have one owner.

Apps resolve by id, verify the executable exists, and launch it. They do not scan PATH, probe siblings, or fall back to a package-local manifest. If an entry they need is missing or broken, they may ask the bundled helper to `ensure` it; the helper, never the app, writes. A missing entry with no helper available disables the feature with a repair message. `warp-suite doctor` explains and repairs the registry; `warp-suite register` makes an explicit set active. Warp Station loses the four suite-app path fields — "warp-agent executable", "warp-notes executable", "warp-pomodoro executable", and "SnapIt executable" (Windows) — from both the Settings UI and the underlying `WarpAgentSettings.executable`, `WarpNotesSettings.executable`, `PomodoroSettings.executable`, and `SnapitSettings.executable` fields. Enable toggles, the Notes store path, and external-tool paths stay. Old hand-entered executable values are ignored, not migrated.

One active suite is the default. Installing writes the installed paths, an explicit dev registration writes target paths, and an explicit portable registration writes the portable paths. Switching is an explicit helper command, not a silent per-caller choice. Target and install paths are stable, so each setup registers once; rebuilds do not rewrite the registry.

Portable is the unresolved edge. With the registry absolute and apps read-only, a portable bundle cannot stay isolated and register itself without help. Recommended rule: when a needed entry is missing or invalid, the bundled app asks its helper to `ensure`; the helper fills only missing or invalid entries from its bundle and leaves valid entries alone. A clean machine is portable-registered with no visible step, while a healthy installed suite stays active. The explicit `register --portable` command replaces valid entries when the user wants portable to win. This rule is a proposal, not a user decision yet.

## Key Assumptions to Validate
- [ ] One active suite is enough. Test: install, extract portable, register dev; each explicit command switches predictably. If developers need two active at once, channels become necessary sooner.
- [ ] Apps may trigger the helper but must never write paths. Test: fresh `HOME` + portable bundle; the first needed launch creates the registry through the helper, with no JSON writes in app code.
- [ ] No fallback is acceptable. Test: move or delete the active suite; apps show a repair message instead of silently launching another copy from PATH or a sibling folder.
- [ ] Every installer can invoke the helper. Test: Linux bundle, Windows bundle, and per-app Windows installers on clean profiles.
- [ ] Dev target paths are stable enough. Test: register once, rebuild one app, launch another without re-registering.
- [ ] Dropping old custom paths is safe. Test: upgrade a profile with manually configured paths; suite apps resolve through the registry or fail clearly.

## MVP Scope
- `~/.warp/apps.json` schema plus shared read/write API and app-id→executable table in `warpui-kit-platform`.
- `warp-suite` helper with `register`, `ensure`, `doctor`, `list`; atomic writes; the only writer.
- Suite installers on Linux and Windows invoke the helper; per-app Windows installers invoke it where they exist.
- Portable bundle ships the helper; apps request `ensure` on demand.
- Dev build/deploy scripts invoke `register --dev` after linking; stable target paths mean once is enough.
- Warp Station resolves Agent, Notes, Pomodoro, and SnapIt through the registry; removes both the four executable Settings fields and their settings-struct fields; shows repair guidance when unavailable.
- Old settings values ignored; apps re-read the registry before launch so helper changes apply without restart.

## Not Doing (and Why)
- Channels/profiles (installed, portable, dev side by side) — more state than the MVP needs; explicit switching first.
- App self-registration or app-written files — violates the single-writer constraint and recreates concurrency and staleness bugs.
- Package-local manifest fallback — would make the central registry non-authoritative; revisit only if portable self-containment becomes a hard requirement.
- Runtime launcher or daemon for every launch — extra process and dependency for little gain; the helper is for setup and repair.
- External tool paths (VS Code, terminal, dsh, opencode, rg, gh) — remain per-app settings.
- GUI first-run wizard — installer plus invisible ensure cover the job without adding a step.
- Migrating old custom executable paths — explicitly rejected; registration is the new contract.
- Automatic uninstall cleanup — `doctor` detects stale entries; revisit if it becomes noisy.

## Open Questions
- Portable: fill-only `ensure` (recommended) or explicit takeover?
- Should uninstallers remove their entry immediately?
- Where does the helper live for installed apps, and may installed apps invoke it for diagnosis?
- Should apps auto-invoke `ensure` (recommended) or only show guidance?
