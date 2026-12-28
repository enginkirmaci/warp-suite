# plans

Working design plans and proposals for warp-suite: one markdown file per topic,
named `<topic>.md` in kebab-case. These files are not shipped documentation.

`plans/` here is suite-level — the kits, the workspace, release/install, and the
cross-app contracts. An app's plan lives in that app's repository,
`apps/<name>/plans/`.

- Open with a status line (proposal, in progress) and the decisions that still
  need settling.
- When the work lands, delete the plan and fold what still matters into
  `docs/agents/` or the app's `README.md`. When the plan is itself the history
  (evidence, decisions, dates) and other files still link to it, keep the file
  with `Status: completed (<date>) — historical record` at the top instead; do
  not leave a landed plan reading as open or keep stale claims about the
  current code in it.

Current state: `diff-view.md`, `ui-audit-vs-opendesign.md`,
`ui-consistency-sweep.md`, `warp-scribe.md` and `warp-scribe-windows.md` are
completed historical records. `one-key-ai.md` is in progress;
`kit-defect-sweep.md` is landed with three open deferred items (see its status
block); `cross-app-links-and-ai.md` remains a proposal.

See [`../AGENTS.md`](../AGENTS.md) for the suite-wide rule.
