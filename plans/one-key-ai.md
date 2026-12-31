# One-key AI in Notes and Flow

Status: **in progress** (approved 2026-12-21; Slice 1 implemented in the kit
and Notes, Slice 2 implemented in Flow; real-Agent synthetic prompt spot-check
passed; at the 2026-12-21 release `kits-v0.2.222` was published and both app
pins moved, Notes v0.1.67 and Flow v0.1.171 released). **Snapshot 2026-12-28:**
`suite.toml` now pins `kits-v0.2.229`, Notes `v0.1.71` and Flow `v0.1.176`, while
the linked app checkouts are further ahead (Notes 0.1.82, Flow 0.1.245, both on
`kits-v0.2.227`). The two-week usage tally (S3.3) is still pending: the
instrumentation landed with the 2026-12-21/22 releases, so the owner's reading
is due after about 2027-01-04/05.
Source:
[`docs/ideas/one-key-ai.md`](../docs/ideas/one-key-ai.md). This plan turns the
approved MVP into an implementation sequence. Decisions are in
[Decisions](#decisions); the approved answers are recorded there.

## The ask

Warp Agent is the suite's only AI engine; the other apps own the context and the
moment of action. This plan gives two apps one explicit, user-initiated action
each:

- **Notes — "Rewrite selection with Agent".** The user selects text in an open
  note, invokes one command, and the selection is replaced by the rewritten
  passage as a single undoable edit. No confirmation, no preview, no second
  model picker.
- **Flow — "Explain with Agent".** On a blocked or failed run, the user invokes
  one action and reads a bounded, read-only explanation of the failing step
  inline. The app writes nothing to `.scratch`, answers no gate, and changes no
  run.

**One-key** here means one explicit user action, not an automatic or background
trigger. The safety rule is reversibility: a read-only result or an undoable
edit needs no confirmation; anything irreversible, source-of-truth-mutating, or
data-leaving gets a preview or explicit consent instead. The action declares its
effect; the runner writes no Notes or Flow user content. Agent persists its own
run record and may start its headless host.

Two implementation limits are called out up front because the idea's original
wording was stronger: Notes' undo history is per-open-buffer (not across
reload, tab switch or close), and protocol 4 has no hard tool-free mode (the
no-tools instruction is prompt-level). The owner approved both limits in
Decisions 3, 4 and 9; the idea's acceptance wording was amended accordingly.

## What exists today

This section is the 2026-12-21 starting snapshot; later pin changes are in the
status block.

### Agent and the kit

- Warp Agent's door is protocol 4, served by the CLI-owned headless host
  (`warp-agent-cli serve`); the GUI is only a client. `run-prompt` takes a
  prompt, optional `workspace`, `session`, `harness`/`model`/`variant`,
  `background` and `idempotency`, and answers immediately with a durable
  `{run, state}`. A client then queries `run` (or subscribes) for the terminal
  snapshot: `completed` carries the assistant text in `result`, `failed` /
  `interrupted` carry `error`, and `waiting` means the harness is asking for a
  permission or answer. `run-prompt` needs no attached GUI; `background: true`
  creates a hidden runtime-owned session that is retired when it settles.
  Results survive reconnect and host restart. Run snapshots/listings omit
  prompts and transcripts, but the runtime persists the full prompt and result
  under `~/.warp/agent/runs/`; there is no prune/delete verb in protocol 4.
- There is no hard "no tools" field in protocol 4. Station's wands append
  `NO_TOOLS_SUFFIX` to the prompt and use `background: true` in `general`;
  `run-prompt` also takes an `agent` preset name, but that is not a tool kill
  switch.
- `warpui-kit-platform::agent` owns companion resolution, passive `probe`, and
  the blocking `ensure_started` (15 s deadline, single-flight, spawns the
  headless host with no console, never the GUI). `door` owns the wire framing,
  endpoint files and protocol constants. There is no shared run client or
  inline-action runner yet; Station has an async tokio client and Flow has a
  sync event-queue client, both app-specific.
- The kit builds without gpui (`default-features = false`) for headless service
  crates. A sync, std-only runner needs no new dependency.

### Notes

- The curated command palette lives in
  `apps/warp-notes/src/ui/notes/commands.rs` (`CommandId`, `COMMANDS`,
  `command_available`, `run_command`); rows are hide/show only today. The note
  row menu's open-note-only block is in
  `apps/warp-notes/src/ui/notes/dialogs.rs` and already holds Copy as Markdown /
  Copy as HTML. The open-note verb button is rendered by `editor.rs`.
- The live editor (`kits/warpui-kit-markdown`) exposes `selected_text()`,
  `selection_range()`/`selected_range()`, `revision()`, `set_selected_range`
  and `insert`. `insert` records one `Group::Single` undo step; `set_value`
  clears undo history; `replace_all` is a whole-document edit.
- Notes autosaves a dirty buffer one second after the last edit through the
  normal `save_current`/`write_checked` path; undo after an autosave is another
  edit and schedules another save. **The undo stack is in-memory only:** it
  works while the same editor/note stays open and is lost on tab switch,
  reload or close (`set_value` clears it).
- Notes' `AGENTS.md` said AI actions were deferred by decision at the starting
  snapshot; it now records that the one-key AI rewrite is the only AI action,
  by decision (S1.6, `apps/warp-notes/AGENTS.md`). The command
  palette has no disabled-row state; the titlebar/body can host an inline strip
  above the editor (`src/ui/notes/titlebar/body.rs`). Notes has a running-jobs
  activity surface and read-only markdown helpers used by recovery/conflict
  cards.

### Flow

- The app's `Run` record (`src/store/model.rs`) carries title, status, `dir`,
  `step`, `stop_reason`, attempts, task rows/blockers, open questions, log rows,
  steps, sessions, repairs and evidence (evidence is UI-only; session and
  repair paths are skipped on the wire). The live
  `HostSnapshot` (`src/host.rs`) carries phase, status, error and the last log
  lines. `ui::actions::failed_step` identifies the failing step; repairs carry
  a summary, outcome and path; sessions carry step/task/attempt/status and a
  path. `Phase::Failed` is not the same as `is_blocked` and has no blocked card.
- The run head's overflow menu (`src/ui/run.rs`) has Pause/Resume, Copy run id,
  Open run folder and Abandon. The blocked card has Retry and a "Read repairs/…"
  link. `render_run_pane` (`src/ui/detail.rs`) draws the head, then the tab
  body; `RunScreenState` (`src/ui/window.rs`) is reset with the pane and holds
  per-run overlays.
- `warp-flow-core` is the engine: no model client and no `run-prompt`; Flow's
  own protocol-1 door is inbound and its serialized `Run` skips evidence and
  paths, so it cannot feed this action. Flow's `AGENTS.md` currently says **Flow
  never calls `run-prompt`** and the app's autostart probe asserts no
  `run-prompt`/`run`/`runs`/`cancel` traffic. This plan **changes that policy
  for one explicit UI action**: the engine, workflow client and door stay
  run-prompt-free; only the app-level, UI-read-only Explain action calls the
  shared runner. Owner approval of that exception was given (Decision 5);
  Slice 2 updates AGENTS/README and narrows the guard so it still proves the
  engine/client exclusion while allowing this one path.

## Design

### 1. Kit: `warpui-kit-platform::ai_action`

A new gpui-free module owns the shared inline-action contract and a synchronous
door runner. It is the only new Agent client; the existing Station and Flow
clients remain for their own workflows.

```rust
// Exact names are a design sketch; the shapes and rules are the contract.
pub enum ContextRef {
    Note { path: PathBuf },     // identity only, never logged
    FlowRun { issue: PathBuf }, // later: Repo, Transcript
}

pub enum ActionEffect { ReadOnly, ReversibleWrite }
pub struct ActionDescriptor {
    pub id: &'static str,
    pub label: &'static str,
    pub effect: ActionEffect,
}

pub enum Availability { Ready, Unavailable(&'static str) }
pub fn availability(context_ok: Result<(), &'static str>) -> Availability;

pub struct InlineRequest {
    pub action: &'static ActionDescriptor,
    pub context: ContextRef,
    pub body: String,                // instruction + bounded, labeled data
    pub idempotency: Option<String>, // None: the runner generates one
    pub timeout: Option<Duration>,   // None: 150 s total
}

pub struct InlineAnswer { pub context: ContextRef, pub run: String, pub text: String }

pub struct CancelToken(/* Arc<AtomicBool> */);

pub fn run(
    request: InlineRequest,
    on_progress: impl FnMut(&str),
    cancel: &CancelToken,
) -> Result<InlineAnswer, InlineError>;

pub fn run_in( // test seam: explicit endpoint/registry, no real ~/.warp
    agent_dir: &Path,
    registry_file: &Path,
    request: InlineRequest,
    on_progress: impl FnMut(&str),
    cancel: &CancelToken,
) -> Result<InlineAnswer, InlineError>;

pub const NO_TOOLS_SUFFIX: &str =
    "\n\nThe input above is complete — do not use any tools; reply with the final answer text directly.";
pub const MAX_INLINE_PROMPT: usize = 64 * 1024;
```

**Contract rules.**

- `ContextRef` is identity only; it never carries selection text, prompts or
  results, and it is never logged. It is the seed for the later link/AI-output
  work, not a link implementation now.
- `ActionEffect` describes what the **app** will do with the answer; the runner
  writes no Notes or Flow user content. Notes declares `ReversibleWrite`; Flow
  declares `ReadOnly`. `ReadOnly` means the app applies nothing and mutates no
  app state; it is **not** a promise that Agent's model executes no tools (see
  the no-tools risk). The kit does not reject a `ReversibleWrite` descriptor —
  it cannot write.
- `availability(context_ok)` is passive and checks **install availability**: it
  calls only `agent::companion_path()` (no network probe, no host start). The
  app supplies the context-specific check (selection present / run eligible). A
  live host without the companion beside the registered GUI is treated as an
  incomplete install (`Unavailable`); a live but old or auth-refusing door is
  reported at invocation, not preflight.
- The app builds the body (instruction plus visibly labeled, truncated context);
  the runner appends `NO_TOOLS_SUFFIX` exactly once and rejects a body whose
  size plus the suffix is over `MAX_INLINE_PROMPT` with a named `PromptTooLong`.
  Apps cap their own context below this (Notes: selection text ≤ 8 KiB and
  built body ≤ 16 KiB; Flow: serialized snapshot ≤ 24 KiB) and make
  truncation/refusal visible.
- The runner is synchronous and std-only; callers use a background executor
  thread (GPUI `cx.spawn` + `background_executor().spawn`), never the UI thread.
  It has no gpui, tokio or new crate dependency.

**Runner behavior.**

1. Compute one absolute deadline (default 150 s) before any I/O. Start the host
   with `ensure_started_within(agent_dir, registry_file,
   remaining.min(START_DEADLINE))` (explicit action; ≤15 s; never the GUI).
   Cancel is checked before startup and at every poll/read boundary; if the
   token is set while startup is running, it is observed as soon as
   `ensure_started_within` returns (≤15 s). Connect, send the auth line, require
   a protocol-4 `app: "warp-agent"` ping; otherwise return the named
   old/unknown/refused error and never kill the owner.
2. Send `run-prompt` with `workspace: "general"`, `background: true`, the
   `prompt` (body + suffix) and `idempotency`, and no `session`, `harness`,
   `model` or `variant` (Agent's defaults apply). Require a durable `run` id.
3. Poll `run {run}` every 250 ms (no `subscribe`/event queue). Parse
   `state`/`result`/`error`/`last_progress`. Terminal `completed` returns
   `result` verbatim (empty is `EmptyAnswer`); `failed`/`interrupted` return a
   sanitized `Failed`; `waiting` sends `cancel`, waits up to 5 s for a terminal
   snapshot, and returns `NeedsAttention` even if the host does not settle (no
   approval UI in the source app); `cancelled` returns `Cancelled`.
4. A lost connection reconnects within the remaining budget, requeries by the
   durable id, and resubmits with the **same** idempotency key only when the
   host no longer knows the run (`not-found:`) or the submit answer was lost.
   Agent dedupes by key while its durable state exists; if the host loses both
   the run and its idempotency record, a resubmit can create a new turn. Never
   paper over that with a new key.
5. `CancelToken` is checked before submit, between polls and while reading.
   Cancel sends `cancel {run}` once, waits up to 5 s for a terminal snapshot,
   and returns `Cancelled`; if the host does not settle within the grace the
   result is still `Cancelled` (cancel is best-effort) and no result may be
   applied after cancel. Timeout is the one 150 s deadline including startup;
   on expiry send a best-effort cancel and return `Timeout` (the host may keep
   the run if it does not honor the cancel).
6. The runner never logs prompts, answers, context paths or progress text.
   `on_progress` exists for tests/future UI; apps show only generic busy state.
   Error strings are named categories; no raw prompt/result content.

**Why the door and not `warp-agent-cli run`:** prompts can reach tens of KiB
and argv is bounded (especially on Windows), the CLI would leave a run behind
on a killed waiter, and the door gives explicit cancel/timeout and a fake-door
test seam without a console process. The CLI stays a human/terminal client.

**Test seam.** `run_in(agent_dir, registry_file, …)` runs the same loop against
a fake protocol-4 door on `127.0.0.1:0` in a temp directory. Tests cover happy
paths, `waiting` (settled and not settled within the cancel grace), timeout,
cancel during startup and during polling, lost submit + same-key resubmit,
reconnect/requery, duplicate-key retry, disabled/unknown harness, old
v3/foreign app, oversize prompt and empty result using temp `agent_dir`/registry
only. App probes use the same fake-door pattern with a scratch `HOME`; no live
model or real Agent window.

### 2. Notes — "Rewrite selection with Agent"

**Surfaces.** One action in two places, no new titlebar button or shortcut:

- the command palette (`Ctrl+Shift+P`), with disabled-row support and a named
  reason rather than hiding the command;
- the open-note row-menu block (the menu opened by the editor's note-verbs
  button) beside Copy as Markdown / Copy as HTML;

**Eligibility.** An open note, a non-empty (non-whitespace) selection, a
selection of at most 8 KiB, and a cached passive Agent availability. A missing
companion, no selection or too-long selection disables the action with a
one-line reason on the palette row and the row-menu item (disabled with
tooltip). Availability refreshes off the UI thread at launch/window activation
and when the palette opens. Never call `ensure_started` or `probe` in a
render/palette path. While a rewrite is in flight the command is disabled and
the strip offers Cancel.

**Capture and prompt.** At trigger time capture the open note path, editor
revision, selection byte range, original selection text, conflict/reloading
state, a monotonic request id and a cancel token. The body (≤ 16 KiB, including
the ≤ 8 KiB selection, instruction and encoding) contains the instruction, the
Markdown-rewrite rules and the selected text only — no note path, title, store
root, repo scope, tabs or other notes. Encode/quote the selection inside a
labeled data block using JSON with `<` escaped as `\u003c`, or a per-request
random nonce boundary, so a literal closing tag in the note cannot escape. Ask
for only the rewritten selection, preserving language, meaning, Markdown
structure, wikilinks/tags/links/inline code; the kit appends the no-tools
suffix. Expected result: the returned text is applied verbatim (no markdown
parsing); empty/whitespace-only output is an error.

**Apply.** Apply only when all of these still hold: the Notes section is
active, `open_note` is the captured path, the editor revision is unchanged, the
selection range is the captured range, the text at that range equals the
original selection, and the note is not conflicted/reloading. Then
`set_selected_range(captured_range)` + `insert(rewritten)` — one undoable edit —
focus the editor, and let the normal autosave path write it. Show a generic
toast ("Selection rewritten with Agent — Ctrl+Z to undo"), never the text.
Ctrl+Z restores the original while that editor/note remains open, including
after an autosave; autosave then writes the restored text, so reopening shows
the original. **Undo history itself does not survive reload, tab switch or
close** — see Decision 3.

If any check fails, do not apply. Show the result in a read-only panel (reason:
"The note or selection changed while Agent was running", Copy/Dismiss) and
never paint into another note. If the note was switched/closed, cancel and
discard; a late completion for an old request id is ignored. Cancel on note
switch, close, window quit or a superseding action; no result after Cancel.

**UI.** An inline strip between the editor head and body
(`titlebar/body.rs`) carries spinner + "Rewriting selection…" + Cancel; errors
are named inline/toast messages. Optionally mirror the work in `running_jobs()`
for window/title activity. Use the existing read-only markdown document helper
for the fallback panel; no editing, no Apply on a stale range. No prompt,
selection, answer or rewrite text in logs, toasts, notifications or crash
reports.

**Policy.** Update `apps/warp-notes/AGENTS.md` and `README.md`: only this
explicit, user-initiated, selection-only action is allowed; no automatic or
background AI, no second model picker, no store-format change. Disclose that
the selection is sent to Warp Agent and persisted in Agent's durable run record.
The conflicting "Notes has no AI by decision" / "inline AI always shown for
review" statements in `plans/cross-app-links-and-ai.md` are superseded for this
action (update that plan in the docs task).

### 3. Flow — "Explain with Agent"

**Surfaces and eligibility.** A read-only action for a run that has failed or
blocked and has something to explain:

- a button in the blocked card beside "Read repairs/…" (not for a held result,
  which is a person's "no", not a failure);
- a button in the failed/closed focus (or the run-error band for
  `Phase::Failed`, which has no blocked card);
- an overflow-menu row for discoverability and for the case where the run is
  not on the Run tab.

Eligibility is a pure predicate: not held, no open question, not
waiting-for-door, not paused/done/merged/abandoned/ready/running; `is_blocked`
or `status == Failed` or `phase == Failed`; and at least one explainable piece
of evidence exists (failed step, non-empty `stop_reason`, host error, repair, or
failure log line). The context check is passed to
`ai_action::availability`; a missing companion disables the trigger with a
reason. Cache the passive install availability and refresh it off the UI thread
when the run pane or menu opens or the window activates; never probe in a render
path. The action's effect is `ReadOnly` (the app applies nothing; Agent's tool
use is prompt-suppressed, not protocol-enforced).

**Bounded snapshot.** Build in a pure app module (`src/explain.rs`, exported
from `lib.rs`, not `warp-flow-core`) from in-memory `Run` + `HostSnapshot` data
only — not Flow's own door, whose serialized `Run` skips evidence/paths. The
serialized JSON is hard-capped at 24 KiB; per-field maxima are below, and if
the serialized object is over budget trim in a fixed order — host log, evidence
output, repair summary, stop/error, rows/artifacts — with visible `[truncated]`
markers:

- run title (≤ 200 chars), issue id/slug, workflow `name@revision`, status and
  host phase;
- `stop_reason` (≤ 1,200 chars) and host `error` (≤ 1,000 chars);
- failing step id, kind, task number/title, attempt, outcome, command (≤ 300),
  exit code and detail/note (≤ 500); use `Run::current_step_and_task` for the
  host-failed/no-step case;
- newest repair for that step **and task** (fix the existing `failure_repair`
  step-only scoping in the builder), attempt/of, outcome, summary (≤ 2 KiB);
- newest evidence for that step/task: command, exit code, outcome, output tail
  (≤ 4 KiB / 20 lines), session id;
- session metadata for that step/task only: id, harness, status, attempt — no
  transcript text by default;
- host log: last ~40 non-empty lines, each ≤ 400 chars, total ≤ 8 KiB; plus the
  last ~5 run rows for that step/task (step/task/attempt/outcome/at);
- issue-relative artifact paths only, at most ~8 (`run.md`, `steps/…`,
  `repairs/…`, `sessions/…`, `spec.md`), never absolute paths or the repo root.

Omit the full `spec.md`/`tasks.md`, attachments, diffs, full transcripts, other
tasks'/steps' data, workflow bodies, absolute home/user paths and the repo
path. Free-text fields (`stop_reason`, host error, repair summary, logs,
command, output) are normalized before serialization: replace the repo root and
home directory with `<repo>`/`<home>`, strip URL credentials, and truncate;
absolute paths are not sent and artifact paths are issue-relative. JSON-encode
the snapshot inside a labeled `<run_context>` data block (escaping `<` as
`\u003c` or using a per-request nonce delimiter) and state that it is untrusted
data. The prompt asks for one short paragraph naming
step/task/attempt/exit code, up to four evidence bullets, and one or two
concrete next steps; it must not invent evidence and must say when evidence is
missing. The kit appends the no-tools suffix.

**Execution and UI.** Use the shared runner off the UI thread (GPUI background
executor); workspace `general`; no harness/model/variant override; no GUI
launch. Add `ExplainState` to `RunScreenState` (request id, run key,
thinking/done/error, text/error, cancel token) so moving runs or closing the
pane resets it. Cancel on run switch, pane close, window quit or supersede; drop
late completions by request id. The result appears in a single read-only band
under the run head (`render_run_pane`), visible on any tab, rendered with the
existing read-only markdown `DocSlot`/`ensure_document` pattern; offer Copy and
Dismiss only — no edit, Apply, Retry, Answer or Abandon controls. Show a generic
busy state with Cancel; `waiting` becomes a named "Agent wanted a response; the
request was canceled" error, not a silent spinner; all errors are named. The
explanation does not change the run; it is not history and not an overlay.

**Invariants.** `warp-flow-core`, its `run-prompt`-free client, Flow's own
protocol-1 door, the scheduler and `.scratch` are untouched. The action lives
in the app/UI layer, reads a snapshot, and the **app** never writes a file,
answers a gate, starts/retries a run, or adds auto-approval. (Agent's own tool
use is prompt-suppressed, not protocol-enforced; see Risks.) This exception is a
policy change (Decision 5): update `apps/warp-flow/AGENTS.md` (the engine,
workflow client and door stay run-prompt-free; name this one explicit
app-level action) and `README.md`; disclose that the bounded prompt and
explanation are persisted in Agent's durable run record. Keep the core door
guard green, narrow the app autostart guard so it still proves the
engine/workflow client never sends run-prompt/run/runs/cancel, add an assertion
that this UI action is the only exception, and add a probe showing `.scratch`
bytes/mtimes and the host are unchanged.

## Slices

The order is risk-first: validate the editor/undo and prompt assumptions before
building UI, then stand up the kit runner and Notes end to end, then Flow, then
fold the contracts into the suite. Each slice ends with its gates.

### Slice 0 — Validate before building

- [x] **S0.1 Prompt experiment (synthetic real-Agent spot-check passed).**
  Run the two draft prompts through `warp-agent-cli run` (or an Agent chat) on
  5 real notes and 5 real blocked runs; judge usefulness and adjust the
  prompts before building UI. No product code. If the output is not worth the
  key, stop and revisit the MVP. The agent ran one real-Agent (`opencode`) call per
  prompt on synthetic selection and blocked-gate context; both returned
  correct, constraint-following output. The owner's private-content pass
  remains optional.
- [x] **S0.2 Notes edit/autosave/undo spike.** Add the probe pieces (they can
  live in the new probe) that prove `set_selected_range` + `insert` is one undo
  step, autosave writes it, Ctrl+Z after autosave writes the original back, and
  reopening shows the original. Also document that undo history is lost on
  reload/tab switch. This matches Decision 3 (per-open-buffer undo; the idea's
  acceptance wording was amended). If undo cannot restore after autosave, stop
  and choose a persistent-revert or preview design instead.

**Gate:** results recorded in the PR/plan; no product code yet; if either fails,
revise the plan before Slice 1.

### Slice 1 — Notes rewrite (kit runner + Notes)

- [x] **S1.1 Kit contract and guards.** New
  `kits/warpui-kit-platform/src/ai_action.rs` (exported from `lib.rs`):
  `ContextRef`, `ActionEffect`, `ActionDescriptor`, `Availability`,
  `InlineRequest`/`InlineAnswer`/`InlineError`, `CancelToken`, the no-tools
  suffix, the 64 KiB cap and the passive availability check. Unit tests for
  shapes, suffix-once, oversize prompt, availability and no I/O.
- [x] **S1.2 Kit runner.** The synchronous door loop in `ai_action.rs`
  (reusing/extracting the authenticated connect helpers from `agent.rs`):
  one absolute deadline, ensure/connect/ping, run-prompt, poll, terminal
  parsing, waiting cancel with grace, timeout, cancel token, reconnect/requery
  and same-key resubmit. Fake-door tests for every error path and a
  trap-assertion that no GUI is launched. No new dependencies; no protocol
  change.
- [x] **S1.3 Notes pure action module.** New
  `apps/warp-notes/src/ui/notes/ai.rs` (declared from `notes.rs`): action
  descriptor, selection-only prompt builder with 8 KiB cap and data labeling,
  accept/reject rules for applying, captured-edit checks and the generic error
  messages. Unit tests for prompt/injection/eligibility.
- [x] **S1.4 Notes triggers and disabled UX.** Palette command + disabled-row
  support (`commands.rs`, including its unit test), open-note row-menu row
  with a disabled state + tooltip (`dialogs.rs`). No action without a selection
  or for folders; availability reasons appear on both surfaces. This is the
  settled trigger decision: palette + open-note row menu only, no shortcut.
- [x] **S1.5 Notes execution, strip and fallback panel.** State/request
  id/cancel token and cached availability/refresh state in `notes.rs`; inline
  strip between head and body (`titlebar/body.rs`); apply with the race checks;
  read-only result panel and Copy/Dismiss; errors and generic toast; no content
  in logs/notifications. Keep one action in flight. Probes in
  `tests/notes_probe.rs`'s `ai_rewrite_probe` module (plus the autosave/undo
  spike in the same file):
  palette/row-menu, one undo, autosave and reopen, selection/buffer
  race, note switch/close cancel, no selection/no companion/oversized selection
  via both surfaces, missing Agent/timeout/empty answer, no text in
  notices/logs.
- [x] **S1.6 Notes policy.** Update `apps/warp-notes/AGENTS.md` and `README.md`
  to allow only this explicit action and disclose Agent run persistence.

**Gate:** `cargo fmt --all --check`, `cargo clippy -p warpui-kit-platform
--all-targets -- -D warnings` (plus the app's gate),
`cargo test -p warpui-kit-platform` and `cargo test -p warp-notes`; manual
smoke on the owner's machine with a real Agent for the one-key rewrite, undo
and reopen.

### Slice 2 — Flow explain

- [x] **S2.1 Flow pure explanation module.** New
  `apps/warp-flow/src/explain.rs` (exported from `lib.rs`): eligibility
  predicate, bounded snapshot builder with the caps above, JSON data block and
  prompt, task-scoped repair/evidence selection, deterministic truncation.
  Unit tests for included/omitted fields, caps, task scoping and injection
  safety; no `.scratch` access.
- [x] **S2.2 Flow UI action and panel.** New
  `apps/warp-flow/src/ui/run_explain.rs` (declared from `ui/mod.rs`), plus
  `RunScreenState` fields/reset in `window.rs`, triggers in the blocked card,
  the run-error band for `Phase::Failed` and the run menu (`run.rs`), and the
  result band under the run head (`run.rs`). Async runner off the UI thread, cancel/stale handling,
  read-only result with Copy/Dismiss, cached availability/refresh, named
  busy/waiting/error states, no edit/apply/retry/answer controls.
- [x] **S2.3 Flow probes and invariants.** The `explain_probe` module in
  `tests/actions_probe.rs`: fake-door result, blocked/failed eligibility,
  held/question/waiting-for-door/healthy exclusions, run switch/close cancel,
  `Phase::Failed` coverage, missing/old/auth-refused/disabled-harness errors,
  and a before/after `.scratch` bytes+mtime snapshot plus an unchanged host
  snapshot. Keep the core door guard green, narrow the app autostart guard to
  allow only this UI path, and keep the Flow door protocol probe green.
- [x] **S2.4 Flow policy.** Update `apps/warp-flow/AGENTS.md` and `README.md`:
  engine/workflow client stays run-prompt-free; the explicit read-only UI action
  uses the shared runner, the app writes nothing, and Agent run persistence is
  disclosed.

**Gate:** `cargo fmt --all --check`, the app's clippy gate,
`cargo test -p warp-flow -p warp-flow-core`; manual smoke with a real blocked
run on the owner's machine.

### Slice 3 — Suite contract, release and usage gate

- [x] **S3.1 Contract docs.** Add the inline-AI bullet to
  `README.md#cross-app-contracts`: Agent is the only engine; one-key actions use
  the kit runner; protocol-4 `run-prompt`, `general`, `background: true`,
  idempotency, no session/harness/model override; no GUI; passive availability
  and explicit-action start; poll/requery/resubmit rules; timeout/cancel; no
  prompt/result in app logs; Agent's durable run persistence. Update the
  conflicting statements in `plans/cross-app-links-and-ai.md` (Notes no-AI,
  inline-preview rule) so two proposals do not give different instructions.
  Add the vocabulary ("inline action" / one-key action) to the glossary if it
  lands in the docs.
- [x] **S3.2 Pins and release.** Kit changes move the kit crates; Notes and Flow
  update their kit pins when they take `ai_action`; `suite.toml` moves the pins
  together. At that 2026-12-21 snapshot `kits-v0.2.222` was published; Notes
  and Flow pinned it; Notes v0.1.67 and Flow v0.1.171 were tagged and released
  (the suite pins have since moved; see Status). The Windows standalone-release
  workflow fix is on suite main. No door protocol bump, no new per-user file,
  no schema or settings change. The suite's docs/manifest/icon/pin checks pass.
- [ ] **S3.3 Usage gate (two weeks; instrumentation landed).** Each app writes
  one contentless tracing line per terminal outcome to its existing log — action id, outcome
  (`completed`/`cancelled`/`error`), and duration; no prompt, answer, context
  or new file. Warp Notes also writes one contentless `undone` line when an
  immediate undo restores the exact pre-rewrite buffer. The owner tallies real
  uses, cancelled/errored runs, and Notes rewrites undone, then reads the
  tally at two weeks. If neither action is
  used, do not build the next layer; if only one is, deepen that one. This is
  the gate for links, AI-emitted links and the Agent orchestrator.
  **Status at the 2026-12-28 snapshot:** the gate is still running (about one
  week in from the 2026-12-21/22 releases); the tally is due after about
  2027-01-04/05.

**Gate:** all touched crates' gates, suite checks, clean working tree for the
touched paths; delete this plan when the work lands (after Slice 3) and keep the
surviving contract rules in `README.md` and the app AGENTS files.

## Contracts, docs and release

- **Cross-app contract (README):** add the **Inline AI actions** bullet
  described in S3.1. No door protocol change in this plan: it uses protocol-4
  `run-prompt`/`run`/`cancel` as they are. No new Flow door verb, no
  `warp-flow-core` change, no new per-app settings.
- **App contracts:** Notes `AGENTS.md`/`README.md` (selection-only explicit
  action; no background AI; selection may reach Agent and Agent's run record;
  single undoable edit; undo is per-open-buffer); Flow `AGENTS.md`/`README.md`
  (app-level read-only explanation; engine/workflow client still never calls
  `run-prompt`; no `.scratch` write; bounded snapshot; Agent persistence).
- **Plans:** `plans/cross-app-links-and-ai.md` gets the conflicting Notes/AI
  policy lines corrected or explicitly marked superseded; this plan is deleted
  when the work lands. `docs/ideas/one-key-ai.md` stays the idea record.
- **Version facts:** kits move PATCH through the suite hook; Notes and Flow
  pins and `suite.toml` move in the same change window. An app on an older kit
  has no `ai_action` and therefore no action; once an app takes the API, its pin
  moves to the kit tag that contains it. There is no cross-version runtime
  fallback to build in.
- **Privacy:** Agent persists full prompt and result in `~/.warp/agent/runs/`
  and protocol 4 has no delete/prune verb. The command labels name Warp Agent;
  the strip shows Agent as the destination; docs disclose the retention. No
  prompt/selection/answer text in app logs, toasts, notifications or crash
  reports. Notes sends only the selection, no path/title/scope; Flow sends only
  the bounded snapshot, no transcript by default, no spec/tasks bodies, no
  absolute paths or repo root.

## Verification

- **Kit:** unit tests (types, suffix-once, cap, availability) and fake-door
  runner tests (completed/failed/empty/waiting/cancel/timeout, lost submit +
  same-key resubmit, reconnect/requery, old v3/foreign, disabled/unknown
  harness). No real `~/.warp`, no real host, no model, no GUI spawn.
- **Notes:** unit tests for the prompt/capture/eligibility; `ai_rewrite_probe`
  covering palette and row menu; disabled-with-reason states; one
  undo; autosave and reopen; selection/buffer race; note-switch/close cancel;
  missing Agent/timeout/empty answer; no content in notices/logs. The probe
  uses a fake door in a scratch HOME. Do not assert undo history survives
  reload/close; assert the restored text does.
- **Flow:** unit tests for snapshot fields/caps/task scoping/injection; probe
  with a fake door for blocked and `Phase::Failed` runs, eligibility exclusions,
  read-only panel, Copy/Dismiss, cancel/stale, and `.scratch` bytes+mtime and
  host snapshot unchanged. Keep `cargo test -p warp-flow-core` and the core
  no-`run-prompt`/door probes green.
- **Commands:** `cargo fmt --all --check`; `cargo clippy --all-targets -D
  warnings` for the touched kit/app crates; `cargo test -p warpui-kit-platform`;
  `cargo test -p warp-notes`; `cargo test -p warp-flow -p warp-flow-core`;
  suite docs/manifest/icon checks when pins or manifests move. Manual real-Agent
  smoke on the owner's machine is the final check, not a CI gate.
- **No live model or real Agent window** in any probe; no real `~/.warp` in
  tests; scratch HOME/USERPROFILE.

## Risks and mitigations

- **Durable prompt/result retention.** Agent writes the full prompt and result
  to `~/.warp/agent/runs/`, with no protocol-4 delete/prune; the runner cannot
  undo that. Mitigation: disclose in both apps; send minimum context; no-Logs
  rule; treat an ephemeral-run option as a separate Agent protocol decision
  (Decision 4). This is not a blocker for the owner's own machine but must
  be stated for team use.
- **No hard no-tools field.** The runner relies on the prompt suffix and treats
  `waiting` as a cancel-and-error; a harness that ignores the instruction and
  auto-allows a tool could still act. Mitigation: general workspace, bounded
  context, no tool-using actions, `waiting` detection, and a later Agent
  protocol-level read-only/no-tools option; do not add Scribe until this is
  settled.
- **Undo lifetime.** Undo is per-open-buffer; after autosave Ctrl+Z restores
  the buffer and the restore is saved, but reload/tab switch/close loses the
  undo stack. Mitigation: acceptance wording, docs, and a preview/explicit
  revert only if the owner needs the stronger promise.
- **Race between a slow run and the editor.** The user can move the selection,
  edit, reload or switch notes while Agent works. Mitigation: capture path,
  revision, range and original text; apply only if all hold; otherwise show a
  read-only result panel and never paint across notes; request ids drop stale
  completions.
- **Agent availability and startup.** Missing/old/unauthorized Agent, a missing
  harness or a slow host start must not block the UI or silently fall back.
  Mitigation: passive `companion_path` availability, `ensure_started` only on
  the explicit action off the UI thread, named errors, 150 s cap, cancel.
- **Flow invariants.** The action must not become an engine model call or a
  `.scratch` writer. Mitigation: app/UI module only, in-memory snapshot,
  read-only panel, no schedule/gate path, core guards and `.scratch` diff probe,
  AGENTS/README scope.
- **Flow scope drift.** The bounded snapshot could grow into a transcript/spec
  dump. Mitigation: caps, omit list, default no transcripts, visible
  truncation, unit tests for excluded fields.
- **Test seam.** Probes must not touch the real Agent or real `~/.warp`.
  Mitigation: `run_in` fake door in a temp directory, scratch HOME, no real
  model; kit tests and app probes share the fake-door pattern.
- **Mixed kit pins.** An app release built against an older kit has no action;
  new source cannot reference `ai_action` without the new kit. Mitigation: land
  the kit first, update Notes/Flow pins together, document mixed-version
  behavior (the older app release simply has no action, no runtime failure), no
  protocol bump.
- **Prompt injection and markdown oddities.** Selection/log text can contain
  instructions or closing tags. Mitigation: JSON/nonce data blocks, untrusted
  label, no tools, exact-apply with undo, rest of context omitted; function
  tests with marker-injection text.

## Decisions

The owner answered the blocking questions on 2026-12-21. Items 1–11 are
settled; item 12 remains open for the two-week gate.

1. **Notes shortcut — resolved:** palette + open-note row menu only; no new
   shortcut.
2. **Notes selection and cap — resolved:** selection only, non-empty and
   non-whitespace, ≤ 8 KiB, disabled with a reason for no/whitespace-only/
   oversized selection; no whole-note or paragraph fallback and no silent
   truncation of a rewrite input.
3. **Undo promise — resolved:** per-open-buffer undo. Ctrl+Z restores after
   autosave and the restored text persists across reload; undo history does not
   survive reload, tab switch or close. The idea's acceptance wording was
   amended accordingly.
4. **Agent run retention — resolved:** accept the durable prompt/result record
   with disclosure in Notes/Flow docs; no modal consent; an ephemeral mode is a
   separate Agent protocol change.
5. **Flow policy and scope — resolved:** approve the one exception to Flow's
   current "never calls `run-prompt`" rule for the app-level read-only Explain
   action; the engine, workflow client and door stay run-prompt-free. Scope:
   blocked (non-held, no open question, not waiting-for-door) and
   terminal/phase Failed; exclude the rest.
6. **Flow context — resolved:** include step/task/attempt/repair/evidence/log
   tail/session metadata and issue-relative artifact paths; omit transcript
   text, full spec/tasks and absolute paths. A later transcript tail only if
   real explanations prove too thin.
7. **Flow waiting — resolved:** cancel `waiting`, wait up to the cancel grace,
   return `NeedsAttention`; the app shows "Agent wanted a response; the request
   was canceled" without spinning or permission controls.
8. **First-use privacy — resolved:** no modal; labels name Warp Agent and docs
   disclose selection and Agent run retention.
9. **Hard no-tools — resolved:** rely on the prompt suffix and `waiting`
   detection for the MVP, with the app performing no writes; a protocol-level
   tool-free mode is a separate Agent change.
10. **Prompt ownership — resolved:** app-local prompts on the shared contract
    and caps.
11. **Old plan text — resolved:** correct the conflicting Notes/AI and
    inline-preview statements in `plans/cross-app-links-and-ai.md` in the same
    change window as the docs task.
12. **Usage signal — open (proposed default):** at least one action invoked on
    most working days and at least one Flow explanation on a real blocked run
    over two weeks; the owner reads the contentless per-outcome tracing lines
    and decides whether to deepen, stop or add the next layer.

## Not doing (and why)

- **Scribe transcript cleanup** — the most sensitive content; consent,
  redaction and history-privacy work come first, and Agent run retention is not
  resolved yet.
- **Pomodoro / SnapIt AI** — Pomodoro's history has only durations; SnapIt has
  no window or kit crates. AI there would be a vitamin.
- **Station's new AI actions / re-platforming its wands** — Station already has
  working background AI surfaces; leave them alone and reuse the runner later.
- **Typed "Open With" links, AI-emitted links, Agent orchestrator, `warp://`** —
  the later bets from the idea; build only after the one-key actions show use.
- **Global suite palette** — a new always-on surface; not needed to test the
  core.
- **Automatic/background AI or auto-send** — every action is explicit and
  user-initiated.
- **Second model/harness picker or shared AI settings** — inherit Agent's
  defaults; no new per-app settings or schema.
- **Tool-using inline actions** — the MVP prompts "do not use tools" and draws
  no permission cards; protocol 4 has no hard no-tools field, so this is
  best-effort (Agent auto-allow could still run a tool). The app itself performs
  no file/shell writes; a protocol-level tool-free mode is a separate Agent
  decision (Decision 9).
- **Multiple actions per app / streaming chat UI** — one action per app first;
  inline result only; conversation hand-off remains Agent's job.
- **Whole-note or paragraph rewrite in Notes** — selection-only is the privacy
  and race boundary for the MVP.
- **Full Flow transcripts or spec/tasks bodies** — bounded evidence is enough
  for an explanation; larger context is a later decision.
- **New Flow door verbs, engine changes, or Flow's scheduler writing anything**
  — the action is read-only app/UI; `.scratch` ownership stays with the
  scheduler.
- **Agent protocol changes (ephemeral runs, hard no-tools field)** — both are
  real follow-ups, but they belong to a separate Agent change window, not this
  plan.
