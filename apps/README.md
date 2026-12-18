# apps/

Local-only links to the sibling app checkouts, created and repaired by
`warp-installer setup`:

```
apps/warp-station  -> ../../warp-station
apps/warp-agent    -> ../../warp-agent
apps/warp-flow     -> ../../warp-flow
apps/warp-notes    -> ../../warp-notes
apps/warp-snapit   -> ../../warp-snapit
apps/warp-pomodoro -> ../../warp-pomodoro
apps/warp-scribe   -> ../../warp-scribe
```

The links are gitignored (`apps/*` is in the root `.gitignore`); only this file
is tracked. With them in place the root workspace's `apps/*` member glob builds
every app against the local `kits/` (the `[patch]` table in `Cargo.toml` swaps
the git kit source for the local path).

`warp-installer setup` takes the app names from `suite.toml`, clones missing
sibling repositories when needed, links each checkout's `target/` at the shared
`.build/target`, and writes the app-local `.cargo/config.toml` that points the
warpui kits at this checkout. `warp-installer setup --check` reports what would
change; `--dry-run` prints the plan. A new app's link appears once it is in
`suite.toml` and the setup command is run again. The app's own repository
holds its code, `AGENTS.md`, `plans/` and packaging.
