# One-Key AI in the Suite

## Problem Statement

How might we let each warp-suite app with real context run a useful AI action with one key — applying reversible results immediately and gating only irreversible or data-leaving ones — while Warp Agent remains the single AI engine and every app stays standalone?

## Recommended Direction

Warp Agent is the suite's only AI engine and chat UI; the other apps own the context and the moment of action. The first slice gives **Notes** and **Flow** one command each: Notes rewrites the selected text with AI; Flow explains why the current run's step failed. Both use Agent's existing protocol-4 background `run-prompt` (headless, no tools, bounded context, cancellable) through a shared inline-action runner in the kit — not a fourth hand-rolled Agent client and not a second model picker.

The safety rule is **reversibility, not a confirmation dialog**. A read-only action (Flow's explanation) shows its result inline. A writing action (Notes rewrite) applies immediately as one undoable edit, leaving the editor's normal undo in place. If an action is irreversible, mutates a source of truth, or moves data outside the app, it gets a preview or explicit consent instead. The action declares which kind it is; the UI does not decide case by case. Permission cards stay a separate concern: only actions that use tools need Agent's approval path.

The kit gets the smallest reusable contract: a typed `ContextRef` (note selection, Flow run; later repo, transcript), an `Action` descriptor (id, label, read-only vs. write, availability), and the shared Agent runner. That contract is also the seed for later cross-app links, AI-emitted links, and Agent-pulled suite context — but none of those are in this MVP. First prove that one-key AI inside two apps is used and trusted.

**Success in two weeks:** the owner uses at least one of the two actions on most working days, trusts the one-key write path after exercising undo/reload, and a team machine with Agent installed can run both actions with no extra setup. If the two actions are not used, the link matrix, `warp://`, and the Agent orchestrator should not be built on top of them.

## Settled Decisions

- **One-key means one explicit action.** Agent remains the only AI engine and chat UI; apps own context and apply policy.
- **First apps:** Notes ("Rewrite selection with Agent") and Flow ("Explain with Agent"). Notes' trigger is the command palette and the open-note row menu only — no new shortcut. Selection only, ≤ 8 KiB, no paragraph/whole-note fallback; oversize is disabled with a reason.
- **Undo promise:** per-open-buffer undo. Ctrl+Z restores after auto-save and the restored text persists across reload; the undo history itself does not survive reload, tab switch or close. This amends the original "undo survives reload/close" wording.
- **Agent runs persist:** the existing durable prompt/result record in `~/.warp/agent/runs/` is accepted for the MVP and disclosed in Notes/Flow docs; no modal consent.
- **No-tools is prompt-level in the MVP:** the no-tools suffix and `waiting` detection are best-effort; a protocol-level tool-free mode is a separate Agent change. The app performs no file/shell writes.
- **Flow policy exception:** approved for one explicit, read-only UI action; the engine, workflow client and door stay `run-prompt`-free.
- **Flow scope:** blocked (non-held, no open question, not waiting-for-door) and failed runs; bounded snapshot with evidence/repair/log tail/session metadata and issue-relative artifact paths; no transcript text by default. A `waiting` run is canceled and reported as a named error.
- **Prompts are app-local** using the shared contract and caps; no shared AI settings or second model picker. The runner auto-starts the headless host on the explicit action and never launches the GUI.

## Key Assumptions to Validate

- [ ] **The actions are frequent enough to earn their keys.** Test: run the two prompts manually through Agent's existing door/CLI on 5–10 real notes and blocked Flow runs before building the runner; measure whether the user reaches for them again over two weeks.
- [ ] **One-key apply with undo is safe for Notes.** Test: apply 20 rewrites across auto-save, undo/redo while the note stays open, then reload, close/reopen; confirm no lost text, no silent save of an unwanted edit, and that the restored text persists. Undo history is not expected to survive reload/close (settled).
- [ ] **Background runs are fast and reliable enough for inline use.** Test: time-to-result for a selection rewrite and a Flow explanation, including cold headless host start; cancellation when the note/run closes; a named error when Agent is missing, old, or has no enabled harness.
- [ ] **No-tools prompts produce usable output for both actions.** Test: compare prompt variants on real notes/runs; bound the data (selection/note path/repo scope; Flow phase, failing step, last log lines, artifact and session ids) and keep untrusted text labeled as data.
- [ ] **Agent stays the only engine.** Test: both actions run with Agent's headless host and no Agent window; no model or harness call exists in Notes/Flow code; no second model picker is added.
- [ ] **Standalone apps still degrade well.** Test: on a clean team machine, a missing or unregistered Agent shows a disabled action with a named reason; no PATH or sibling-folder fallback; nothing else breaks.
- [ ] **The privacy boundary is explicit.** Test: Notes content leaves the app only on the explicit one-key action and may reach the user's configured (possibly cloud) harness; no note text, prompt or answer appears in logs, toasts or crash reports. Flow context is read-only and the engine never calls a model.

## MVP Scope

- **Kit:** `ContextRef` for Notes selection and Flow run; `Action` descriptor, availability and reversibility; shared inline Agent runner over protocol 4 (background `run-prompt`, no tools, idempotency, timeout/cancel, structured errors, no prompt/transcript logging), using existing kit `agent` ensure/probe and `door` framing.
- **Notes:** one command, "Rewrite selection with Agent", in the command palette and the open-note row menu. One key starts it; the result replaces the selection as a single undoable edit; if the selection or buffer changed while the run was in flight, do not apply — show the result instead. Busy/cancel state; disabled with a reason when Agent is unavailable. Update Notes' AGENTS/README AI policy to permit only this explicit, non-automatic action.
- **Flow:** one action on a blocked/failed run's detail and run menu, "Explain this failed step". Builds a bounded read-only snapshot from Flow's existing run/host data (title, phase, `stop_reason`, failing step, last log lines, artifact paths, session ids); shows the explanation inline; never writes `.scratch`, answers a gate, starts a run, or calls a model from the engine.
- **Tests:** kit contract/runner against a mock door (context, no-tools, timeout, cancel, missing Agent); Notes prompt builder + apply-as-undo/reload probe; Flow snapshot builder + read-only/no-write probe; probes for action presence/disabled state. No live model or real Agent window; scratch HOME.
- **Acceptance:** on a real note, one key + selection rewrite ends in an undoable edit; Ctrl+Z restores the original while the note is open, and the restored text is saved and survives reload. On a blocked Flow run, one key shows an explanation naming the failing step/log lines; nothing in `.scratch` changes. Both work with the headless Agent host and no Agent window; missing Agent yields a named disabled state.

## Not Doing (and Why)

- **Scribe transcript cleanup** — transcripts are the most sensitive content and the privacy contract adds consent/redaction work; separate decision after Notes proves the route.
- **Pomodoro / SnapIt AI** — Pomodoro's history has only durations; SnapIt has no window or kit crates. AI there would be a vitamin.
- **Station's new AI actions / re-platforming its wands** — Station already has working one-key AI surfaces; leave them alone and reuse the runner later.
- **Full "Open With" link matrix / typed links** — plumbing the titlebar links already partially cover; deliver after the one-key wedge proves demand.
- **`warp://` deep links** — OS registration, security and packaging for a transport, not a user job; revisit only if external/browser entry matters.
- **Agent orchestrator pulling Notes/Scribe/Flow context** — needs read-only suite surfaces, harness tools and consent; high differentiation but a later bet.
- **AI-emitted links in Agent answers** — depends on grounded targets and the link contract; later.
- **Global suite palette** — a new always-on surface; not needed to test the core.
- **Automatic/background AI and auto-send** — every action is explicit and user-initiated.
- **Second model/harness picker or shared AI settings in Notes/Flow** — inherit Agent's defaults; no new per-app settings.
- **Tool-using inline actions** — the MVP prompts "do not use tools" and draws no permission cards; protocol 4 has no hard no-tools field, so this is best-effort. The app itself performs no file/shell writes; a protocol-level tool-free mode is a separate Agent decision.
- **Multiple actions per app** — one per app first; add only after usage data.
- **Streaming chat UI inside Notes/Flow** — inline result only; conversation hand-off remains Agent's job.

## Open Questions

- Is 150 s the right client-side cap, and what happens on timeout — named failure and retry, or silent discard?
- What minimum usage signal promotes the next layer (links, AI-emitted links, Agent-pulled context) — e.g., both actions used on X of Y working days over two weeks?
- Should a later Flow iteration include a short session-transcript tail when real explanations prove too thin?
