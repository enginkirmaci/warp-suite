# Suite links and AI across the apps

Status: **proposal, not started** (2026-12-18) — **partially superseded
(2026-12-21, 2026-12-27)**. The Notes AI half is settled and implemented in
[`one-key-ai.md`](one-key-ai.md) as the explicit, selection-only "Rewrite
selection with Agent" action; the link slices and the remaining AI hand-off
slices are still proposals. Since 2026-12-27 Pomodoro is no longer a separate
app — it is the native `plugin:pomodoro` hosted by Warp Station, with no
titlebar, launch contract or door to link. Warp Agent's door is **protocol 4**
(`kits/warpui-kit-platform/src/door.rs`), so the `focus`/`open-chat` additions
below are written against protocol 4. This plan records what the suite has
today, recommends one link contract and one AI hand-off path, and slices the
work. Decisions that still need an owner answer are in
[Open decisions](#open-decisions); the recommended default is named for each.

## The ask

The apps already reference each other, but mostly as bare app launches:
Station opens a repo in Warp Agent or opens a note in Warp Notes, while Flow's
"Open in Station", Notes' titlebar Station tile and Agent's titlebar Station
tile throw away the repository, note or chat the user was looking at. Flow's
second launch never reaches the running window, and no app can raise another
app's running window as part of a context-carrying link.

At the same time AI lives almost only in Station's AI surfaces (commit/README/
pull-request wands, the daily summary, repo auto-tags). Warp Agent is the hub
and harness host, and Flow already drives harness sessions through Agent's
door. Notes now has one explicit one-key rewrite (see
[`one-key-ai.md`](one-key-ai.md)); Scribe, the Station-hosted Pomodoro plugin
and the link back from Agent to the other apps still have no AI path.

This plan does two things:

1. Make a cross-app reference **a typed link that carries the thing in view**
   and reliably reaches the destination, cold or already running.
2. Add **useful AI entry points in the other apps** by handing their context
   to Warp Agent — visible, prefilled, editable, and not sent until the user
   sends it — instead of duplicating the engine, model picker or chat UI.

Not in this plan: a new AI engine or model configuration in any app; an OS URI
scheme (`warp://`); automatic/background AI in Notes, Scribe or the Pomodoro
plugin; AI for SnapIt; any model call inside the Flow engine.

### End state, in user terms

- From Warp Station, open the current repository in Flow, and open a pull
  request, issue, commit or failed pipeline as an Agent chat with that context
  already filled in.
- From Warp Notes, ask Agent about the open note or selection; from Warp
  Scribe's History, ask Agent about one transcript. Agent opens a draft; the
  user edits and sends it when ready.
- From a blocked Flow run, ask Agent about the run with its phase, failing
  step, artifacts and session ids attached; open the task worktree or a
  recorded session in Agent.
- From Agent, jump to the current workspace's repository in Station, or to the
  selected run in Flow; Flow's repo/run menus and Agent's Flow sheet stop
  dropping the repository/run context.
- Every warm destination window actually comes to the front.

## What exists today

### Cross-app links

| Source → destination | Entry points today | Context carried |
| --- | --- | --- |
| Station → Agent | Repo launcher ("Open in warp-agent", Overview card, `Shift+A`); worktree "Chat here"; titlebar `agent-toggle`; About row | Repo launcher and worktree send the checkout folder (`open-workspace` / `new-chat`). The titlebar tile opens the built-in **Tasks** (`"general"`) workspace; About opens the app bare. |
| Station → Notes | Titlebar `notes-toggle`; repo launcher "Notes for this repo"; summary "Open in Notes"; global-search note hits; palette; About row | Titlebar/palette pass the resolved store + `--root`; a repo launcher pins `--repo`; a summary/search hit adds `--note`. **About → Notes uses bare `sibling::open`**, bypassing the store/scope contract. |
| Station → Pomodoro | Rail page (`plugin:pomodoro` native plugin screen, loaded in-process) | No separate app, binary, door or `--start`: Station loads the plugin library and renders its generic native screen; no link target remains. |
| Station → SnapIt | Tools page; Windows start/stop/autostart | `--parent <station pid>` only; managed child lifetime. |
| Agent → Station | Titlebar `launch-station`; About row | **Bare.** The selected workspace/repo is not passed. |
| Agent → Flow | Flow sheet (rail) via Flow's door; no launch action | Reads Flow's door; when Flow is not running it says "not running" and retries. There is no "open Flow" affordance. |
| Flow → Station | Titlebar; repo row hover "Open in Station"; repo detail header; run menu; About row | **Bare.** The repo row even computes `repo` then does `let _ = repo`; the detail header has the selected repo and the run menu has `run.dir`, both dropped. |
| Flow → Agent | Titlebar "Open Warp Agent"; About row | **Bare.** The selected repo/run is not passed. |
| Notes → Station | Titlebar `notes-launch-station`; About row | **Bare.** The active note's repository (if any) is not passed. |
| Pomodoro (plugin) → Station | None — it renders inside Station's own Pomodoro rail page | No separate window, titlebar, door or launch. |
| Scribe → any app | Titlebar family row (`family_links`; Station/Agent/Notes/Flow; SnapIt is hosted) and About row | Bare sibling launches; no typed target; SnapIt maps to Station's home. |
| SnapIt → any app | None (no UI) | Hosted by Station; Windows-only. |

All About rows are generated from the kit's `AppId` table and call
`sibling::open(<binary>)` with no target. `AppId` (`kits/warpui-kit-core/src/about.rs`),
`SUITE`/binary stems there, and `registry::SUITE_APPS`
(`kits/warpui-kit-platform/src/registry.rs`) are three lists that can drift.

### Launch contracts and warm launches

| App | GUI argv | Second launch while running |
| --- | --- | --- |
| Station | `--version`; Linux `--copy-clipboard-password` | Door sends only `focus` and exits. No repo/tab/section args exist. |
| Agent | `--version`; any existing directory argument opens as a workspace; other args dropped | Door sends one `open-workspace` per folder. No window raise; no chat/session address. |
| Flow | `--version`; repeatable `--repo <path>` | Instance lock refuses the launch before parsing args. **No forwarding.** |
| Notes | `--version`; `--store`, `--repo`, `--root`, `--note` | No single instance by design; every launch opens a new window. |
| Pomodoro (plugin) | none — loaded in-process by Station | Not a process; no door or forwarding. |
| Scribe | `--version`; `--background` | Custom door: `ping` for `--background`, `open` for a normal launch; no payload. |
| SnapIt | strict `--parent`, `--dump-zones`, help/version | Named mutex; a second normal launch exits quietly. |

The Kit Platform door module (`kits/warpui-kit-platform/src/door.rs`) owns the
framing, token comparison, request/answer frames and endpoint files; each app
still hand-rolls its command vocabulary. `sibling::open` takes only a binary
string and drops any context.

### AI today

- **Station** runs every AI action through warp-agent's door, never spawning
  `opencode`: commit-message, README and PR-description wands; the daily
  summary written to `<notes store>/Summaries/YYYY-MM-DD.md`; and README-derived
  repo auto-tags. All of them call `run-prompt` with `workspace = "general"`
  and `background: true`. A background run creates a hidden tile, is retired
  when it settles, and never appears in Agent's sidebar or grid. Station's
  README's claim that wand runs "appear as real Warp Agent chats in the
  repository's workspace" is stale. Station has user-editable prompt templates
  under `~/.warp/station/assistant/`, its own harness/model/variant selection,
  an approval card for streaming permission/question events, a 150 s run cap,
  and one live wand slot plus an 8-item queue.
- **Agent** (door protocol 4, `~/.warp/agent/ipc.{port,token}`) owns the
  harnesses and the chat UI. `new-chat` already accepts `workspace`, `prefill`,
  `auto_send` (default **false**), `harness`, `model`, `variant` and returns
  `{"tile": key}`. This is the existing hand-off primitive: a prefilled draft
  that is not sent. It selects the workspace and creates or focuses a tile, but
  **does not raise the OS window**. It may reuse a trailing untouched empty
  draft. `run-prompt` with `background: true` is the existing one-shot path.
  A `run-prompt` has no server-side timeout; the caller owns the deadline and
  `cancel`. The harness namespace can create/send/read sessions, but its
  `sessions`/`session` methods see only open tiles; sessions created through
  `harness create` do not become chats, and the `create` reply cannot carry the
  session id because `id` is reserved by the door, so Flow learns it from a
  push. There is no door command to open or focus an existing session/chat.
- **Flow** reaches Agent only through `warp-flow-core::door`; the engine never
  calls a model (ADR-0008). Each per-task step creates a harness session in
  its worktree, subscribes, sends the prompt, and records
  `sessions/<step>[-task-NN].md` with `harness`, `session`, `status` and a
  64 KiB transcript tail. Flow's own door (protocol 1) exposes `runs`, `run`,
  `answer`, `pause`, `resume`, `abandon`, `subscribe`, `ping` — no open/focus
  verb. A run's serialized record carries its sessions, but neither the
  worktree path nor a session directory is stored in the session record. Flow
  has no AI default settings; workflow steps declare or choose a harness.
- **Notes** had no AI by decision until the explicit, selection-only rewrite
  in [`one-key-ai.md`](one-key-ai.md) was approved. That action is its only AI
  path; note history, print and the rest of AI actions stay deferred. It has a
  curated command palette and note row menus, the open note path/buffer and
  selection, and now uses the shared kit inline runner.
- **Scribe** is transcription (ElevenLabs cloud or local Whisper), not an
  Agent harness consumer. It has a History detail with Copy/Paste/Delete, a
  CLI and its own door (protocol 1, custom envelope), and no Agent path. Its
  privacy contract forbids transcript text and keys in logs or notifications.
- **Pomodoro** is the native `plugin:pomodoro` package loaded by Station: no
  own UI toolkit, binary, door, launch surface or history screen; its small
  state holds the timer settings and work counts. It has no AI.
- **SnapIt** has no window, no kit crates, no door and no screenshot capture;
  it paints layout zones and moves windows. It is out of scope for links and AI.
- **Shared Agent client:** there is no shared client. Station has an async
  tokio client in `warp-station-core/src/warp.rs`; Flow has a synchronous
  std-thread client in `warp-flow-core/src/door.rs`; the kit only carries the
  wire framing and protocol constants in `door.rs`.

## Principles

- **Agent is the AI engine and the AI chat UI.** Other apps own context and
  the moment of asking; they do not embed a second chat, model picker,
  approval UI or harness lifecycle.
- **A link is navigation, not AI.** It carries the user to a typed destination
  with the thing they were looking at. **A hand-off is AI:** it opens a
  prefilled Agent draft. **Inline AI** is an explicit background one-shot
  result; it applies immediately only when reversible (one undoable edit) and
  otherwise is shown for review. Never a silent edit or send.
- **Context when unambiguous, home otherwise.** A link carries the selected
  repo, note, run or section when the source has one; otherwise it opens the
  destination's normal home. Notes stays multi-instance: a Notes link opens a
  window and does not try to focus an existing one.
- **Apps remain standalone.** Missing or old siblings degrade to a named
  message or the app's existing state; never a panic, a hanging UI, or a
  fallback to `PATH`/sibling-folder guesses. The app registry remains the one
  locator.
- **Explicit user action only.** No automatic AI in Notes/Scribe/Pomodoro; no
  transcript in logs, notifications or toasts; no tool use in inline actions.
  Hand-offs do not send until the user presses Send in Agent.
- **Reuse existing surfaces.** Menus, command palettes, titlebars, History
  actions and the About list; no new global chord, no second board, no new
  per-app settings unless a decision below says otherwise.
- **One shape lives in the kits.** Link targets/flags, app identity and the
  Agent client belong in kit crates, not a fourth hand-rolled copy in an app.

## Recommended design

### 1. Suite links: typed data on the existing argv contracts

A new `warpui-kit-platform::link` module owns the link vocabulary, the argv
encoding for each app, and the launch call. Apps keep their documented CLI
flags and gain only the flags a target needs. The wire is ordinary argv, not a
custom URL or JSON envelope:

```rust
pub enum Link {
    Station(StationLink),   // repo or repo_name, tab?, section?
    Agent(AgentLink),       // workspace(folder) | chat(directory, session, harness?)
    Flow(FlowLink),         // repo?, issue?
    Notes(NotesLink),       // store, scope (root|repo), note?
}
```

`link::open(&link)` resolves the binary through the suite registry, spawns it
detached with the encoded arguments (no shell, `CREATE_NO_WINDOW` on Windows),
and returns a named error when the app is not registered. Existing direct
`--repo`/`--store`/`--note` launches stay valid; the kit is the one encoder so
callers and parsers cannot spell a flag differently.

| Destination | New/current flags | Semantics |
| --- | --- | --- |
| Station | `--repo <path>` or `--repo-name <name>`, `--tab <overview\|changes\|history\|worktrees\|pull-requests\|issues\|pipelines>`, `--section <repos\|summary\|pomodoro\|tools\|about\|settings>` | Select a tracked repo and tab, or a top-level section. `--repo` without `--tab` opens Overview. `--repo-name` is the name-only form Notes can supply (resolved to a unique tracked repo; otherwise Station home). Unknown repo path: see open decisions. |
| Agent | existing positional folder; new `--open-chat <session> --directory <path> [--harness <id>]` | Positional folder opens/selects the workspace. `--open-chat` opens an existing harness session as a visible chat; `--harness` disambiguates when known. |
| Flow | existing `--repo <path>`; new `--issue <path>` | Remember/select a repo; `--issue` selects that run and its Run screen. Unknown/gone run: Flow's normal named state, not a crash. |
| Notes | existing `--store <path> --repo <name> \| --root [--note <path>]` | Unchanged. |
| Scribe, SnapIt | none in this plan | Scribe already has the titlebar family links and its AI entry points are in-app; SnapIt is Windows-only and has no UI. |

**Warm launches.** The current per-app single-instance behavior becomes part of
the contract: a second launch parses its link, forwards it to the live
instance, and exits; the live instance applies it and brings its window to the
front. Cold starts apply the same link after the first scan/load.

| App | Forwarding and focus |
| --- | --- |
| Station | Parse link args before `ipc::try_forward`; add a private door `link` command. The store applies repo/tab/section after its repo list is loaded and raises the window (the existing `focus_requested` path). |
| Agent | Extend the second-launch forwarder to parse link args: folders still use `open-workspace`; add door `focus` (raise window) and `open-chat` (open/focus an existing session). `open-workspace` also leads to focus when reached through a user link. |
| Flow | Parse args before the instance lock; when a live door answers, send a new `open { repo?, issue? }` command (it selects the repo/run and raises the window) and exit; otherwise take the lock as today. Bump Flow's door protocol for the additive command and keep Agent's Flow client on the same revision. |
| Notes | Keep multi-instance: every link opens a new window with `--store` + explicit scope + optional `--note`. No forwarding. |
| Scribe | No link target; its existing `open` forwarding is untouched. |

**Where the links appear (first pass).**

- **Pomodoro:** the plugin screen is inside Station and needs no cross-app link;
  the retired separate app's titlebar tile/`--start` target is gone.
- **Flow → Station:** titlebar, repo row, repo detail and run menu pass the
  repo (and `--tab worktrees` where the user came from the worktrees view if
  that is the destination's natural tab; otherwise Overview).
- **Flow → Agent:** titlebar and repo/run actions open the selected repo as an
  Agent workspace; the Flow sheet in Agent gets an "Open in Flow" action.
- **Agent → Station:** titlebar and a workspace-row "Open in Station" pass the
  selected workspace folder (Tasks opens Station home); the Flow sheet gets
  "Open in Flow" for the selected repo or for a run where available.
- **Notes → Station:** titlebar passes the active note's repo name
  (`--repo-name`) when the note lives under `projects/<repo>/`; otherwise
  Station home. Notes has only the repo name, not the checkout path; Station
  resolves a unique tracked match and opens home for an ambiguous or unknown
  name.
- **Station → Notes:** About and the palette use the Notes link/launch path
  with the resolved store and `--root`, so About cannot open a different store
  than the titlebar. Repo launchers keep `--repo` and the summary/search hits
  keep `--note`.
- **Station → Flow:** add "Open in Flow" to the repo action menu/palette
  (`--repo`). A titlebar Flow tile is a follow-up discoverability decision, not
  assumed here.
- **Station → Agent:** keep the titlebar tile on Tasks and the repo launcher on
  the repo folder (the tile is the home for the AI workspace, not a repo tab).
- **Flow → Station / Agent** and **Station → Flow** go through the same
  `link::open`; no app hand-rolls a sibling spawn for these.

**App identity.** While adding the link module, collapse the three app tables:
one `warpui-kit-platform` table of key, binary stem and hosted/normal; the
registry and link encoder read it, and `warpui-kit-core::about::AppId` derives
from it (display metadata such as name, blurb and license remains in core).
Keep `AppId`'s public names so app call sites do not churn.

### 2. Agent hub: shared client, focus, and the hand-off primitive

**Agent door additions** (protocol 4 today; `focus` and `open-chat` are
**additive commands within protocol 4** — `PROTOCOL` stays 4, there is no
protocol 5 bump; all commands stay behind the existing token gate,
ADR-0007):

- `focus` — raise/activate the Agent window. Needed because a warm hand-off or
  a link otherwise updates an off-screen window.
- `open-chat` — open an existing harness session as a visible tile and focus it:
  `{directory, session, harness?}`. It should resolve the session's workspace,
  start/attach its harness if needed, and return a typed `not-found:` when the
  session/worktree is gone. This is the first door operation that can address
  an existing chat; today `harness sessions`/`session` only see open tiles.
- **Mixed-version behavior:** an older protocol-4 Agent without the additions
  answers `unknown:` for `focus`/`open-chat`; the caller treats that as "no
  raise" / "no chat jump" and continues with the protocol-4 request it already
  sent. Do not invent a second protocol version or bump `PROTOCOL`.
- Document, in the cross-app contracts, the existing `new-chat` fields
  (`prefill`, `auto_send:false`) as the AI hand-off primitive. Do not add a new
  "ask" verb: it already exists. Hand-offs call `new-chat` with
  `auto_send:false`, then `focus`.

**Shared Agent client.** Extract the generic part of Flow's synchronous std
door client into `warpui-kit-platform::agent` (no gpui, no tokio): endpoint
read, token handshake, request/answer routing, event queue, `new-chat`,
`run-prompt` with `on_log`/`harness-event` callbacks and cancellation, `focus`,
`open-chat`, and `connect_or_launch` via the registry. Flow keeps its
step-harness logic on top of the shared client; Notes and Scribe use the same
client. Station's async tokio client remains the one duplicate
for now because its streaming/cancel loop is richer; moving it onto the shared
protocol helpers is a follow-up, not a prerequisite for these slices. The rule
going forward: no new app writes its own Agent door client.

**Hand-off helper.** A small API on the shared client:

```text
handoff(workspace = folder | "general", prompt) -> Result<tile>
    connect_or_launch(agent)
    new-chat { workspace, prefill: prompt, auto_send: false }
    focus
```

- Omit `harness`/`model`/`variant` unless the caller has a reason; Agent's own
  settings and last-used model apply. Station keeps its explicit selection for
  its wands/summary. No app shows a second model picker in this plan.
- A **hand-off** opens a normal visible Agent chat in the right workspace. The
  prompt is editable, tools and Agent's permission cards work, and **nothing
  is sent until the user presses Send in Agent**.
- An **inline action** (later slice) uses `run-prompt` with `background:true`
  in `general`, appends the no-tools suffix to the prompt (the same rule as
  Station's wands), and shows the returned text for the user to accept/discard.
  If a backend still asks for permission, the inline action surfaces an error
  and cancels instead of drawing its own permission UI.
- **Workspace choice:** code-context hand-offs from Station and Flow open the
  repository folder as the workspace so Agent can read the branch, `.scratch`
  files and history. Personal-content hand-offs from Notes and Scribe use the
  built-in Tasks (`general`) workspace and carry the content inside the
  prompt, so the notes store and Scribe data are never added to Agent's
  sidebar or exposed as a workspace.
- **Prompt shape:** a short instruction naming the source app and the thing,
  then a delimited context block (workspace/repo path, subject path or URL,
  selected text or excerpt, bounded). Cap embedded text (for example 64 KiB per
  hand-off) with a marker naming the full path/excerpt; keep untrusted PR
  bodies, logs and transcripts inside the context block as data. For inline
  actions, append the no-tools suffix.
- **Availability:** the action is hidden or disabled with a one-line reason
  when warp-agent is not installed; when it is closed, launch it in the
  background (up to the existing 15 s connect deadline) and show a progress
  state rather than blocking the source UI. A missing harness/disabled harness
  comes back as Agent's error, shown as a named message in the source app.
- **No transcript, note or key in logs, toasts or notifications.** The shared
  client logs only state and error sentences, never the prompt/answer text.

### 3. Where AI goes in each app

| App | First AI action (hand-off) | Context and workspace | Later / deliberately not |
| --- | --- | --- | --- |
| **Notes** | "Ask Agent about this note" from the command palette and the note's row menu. | Note path, title, repo scope, and the selection if there is one, else the whole note (capped); embedded in the prompt; Tasks workspace. | Inline "Rewrite selection…" with a preview/diff and one undoable edit; earlier "AI actions" were deferred by decision and this plan reopens only the explicit hand-off. No background AI, no store-format change. |
| **Scribe** | "Ask Agent about this transcript" in History detail for the selected entry. | Transcript + basic entry metadata (duration, model, language) embedded in the prompt; Tasks workspace. One entry, explicit click, no automatic send; first-use consent/label decision below. | Inline "Clean up transcript" with preview and explicit copy/replace; never in the dictation hot path by default. No transcript in logs/notifications/history metadata; privacy docs must change. |
| **Station** | "Ask Agent about this pull request / issue / commit / failed pipeline" from existing row/menu/palette actions; "Continue in Agent" next to a wand draft if wanted. | Repo folder as workspace, plus PR/issue/commit/pipeline identifiers, title/body, branch/diff or log excerpt; bounded. Wands, summary and auto-tags stay as they are (hidden background runs in Tasks). | Keep the wand prompts/templates in Station; no visible wand chats by default. The hand-off is for questions/continuation that need a conversation and tools. |
| **Flow** | "Ask Agent about this run" (especially blocked/failed runs) from the run screen/menu. | Repo folder as workspace; run phase, blocked step/reason, open question, artifact paths, session ids, transcript excerpt; read-only snapshot. | "Open task worktree in Agent"; "Open recorded session in Agent" after the Agent `open-chat` + Flow session-directory pieces land. Never writes `.scratch`, answers gates, starts runs or changes the headerless engine. |
| **Agent** | Hub: receives hand-offs, owns focus and `open-chat`; add "Open in Station" on workspaces and "Open in Flow" in the Flow sheet. | — | Save-answer-to-Notes needs a Notes create/append contract; do not smuggle it into a link. |
| **Pomodoro** (Station plugin) | None. Optional later: "Review my week with Agent" from the plugin's counts (today / last 7 days); it has no history screen or task context. | Not enough context to be useful; low value relative to Notes/Scribe/Flow. | Do not invent context or move timer data to Station/Notes; there is no separate app/link to fix. |
| **SnapIt** | None. | — | No AI: no window, no kit, no capture. A natural-language layout builder would be a new product and is not planned. |

Notes, Scribe and Flow hand-offs stay **outside** the core engines and files:
Notes never edits/saves a note from the action; Scribe leaves the original
History entry untouched; Flow's scheduler remains the only writer of its issue
folder and the engine still never calls a model.

## Slices

If the owner wants the first useful cut, Slices 1–3 deliver the links plus AI
in Notes and Scribe; Slice 4 adds AI to the two code-context apps; Slice 5 is
follow-up.

Each slice ends with the touched apps' gates: `cargo fmt --all --check`,
`cargo clippy --all-targets -D warnings` for the touched kit/app crates and
`cargo test` for each touched package (Flow also `-p warp-flow-core`;
Station's service crate with its own manifest where changed). Probes use a
scratch `HOME`/`USERPROFILE` and never launch a real Agent window or model.

### Slice 1 — Context links, warm launches and fixes (no new AI UI)

Outcome: every existing cross-app reference has a typed target; links carry
the repo, run, note or section the user is looking at; warm launches reach and
raise the right window; the known broken links are fixed.

- Kit: `warpui-kit-platform::link` (types, argv encode/decode helpers,
  `link::open` via registry, tests); `sibling::open_with_args` or equivalent;
  app identity table consolidated as above.
- Station: parse `--repo`/`--tab`/`--section`; forward `link` to a live
  instance (private door command) and focus; apply the link after repos load;
  titlebar About → Notes through the Notes launch contract; repo "Open in
  Flow". Keep the titlebar Agent tile on Tasks and the repo launcher on the
  repo folder.
- Agent: parse/forward new args; add door `focus` (additive in protocol 4); titlebar and
  workspace links to Station; Flow sheet "Open in Flow" (home or selected
  repo, through Flow's new forwarding; per-run open follows Slice 4).
- Flow: add `--issue` parse/apply, new door `open { repo?, issue? }` (protocol
  bump) and arg parsing before the instance lock; forward a second launch to
  the live door; titlebar/repo/detail/run links to Station and Agent carry the
  repo; focus.
- Pomodoro: none — since 2026-12-27 it is a Station-hosted native plugin; the
  former titlebar tile and `--start` forwarding belong to the retired separate
  app.
- Notes: titlebar Station carries the active note's repo when known; About
  links use the shared link.
- Docs: cross-app contracts (links, argv, forwarding/focus, Notes
  multi-instance exception), app AGENTS launch contracts, fix Station's stale
  README wand claim, Glossary terms (suite link).

Tests: kit argv/target round-trip and app-identity-table consistency; pure
link-target builders for each titlebar/row menu; Station link parse/apply and
door forwarding; Agent `focus` + folder forwarding; Flow arg parsing before
lock and `open` command; Notes Station target; Station About→Notes using
store+root.

### Slice 2 — Agent hub foundations

Outcome: one shared Agent client and a durable hand-off primitive; a warm
hand-off raises Agent; `new-chat` prefill/auto-send is a documented, tested
cross-app contract; an existing Flow-created session can be opened in Agent
when its directory is known.

- Extract/reuse the sync Agent client in `warpui-kit-platform::agent`; Flow
  switches its step harness onto it; add `connect_or_launch`, `new_chat`,
  `run_prompt` (callbacks/cancel), `focus`, `open_chat`, typed errors.
- Agent: door `focus` (additive in protocol 4, landed in Slice 1) and
  `open-chat` (also additive in protocol 4; no protocol 5 bump); cross-app
  docs; tests for prefill/no-send, reusing an untouched draft, focus, open-chat
  not-found.
- Hand-off helper in the kit with prompt context-block formatting and caps;
  unit tests against a mock door (no real process).
- Flow: record the session's working directory (and the harness already in
  the record) in Flow's session file/`Run` (additive; scheduler remains sole
  writer); Flow door exposes the fields needed by `open-chat`. Only then does
  "Open session in Agent" become reliable for both opencode and dsh worktrees.
- Docs: Agent door protocol/fields; cross-app contract for hand-off
  (`new-chat prefill`, no auto-send, Tasks vs repo workspace, defaults
  inheritance); ADR for the Agent hand-off decision (see Contracts).
- No new AI action ships in this slice; it is the prerequisite for Slices 3–4.

### Slice 3 — AI in Notes and Scribe (first non-Station AI)

Outcome: Notes and Scribe can hand their content to a visible Agent draft;
nothing is sent without the user; the privacy and deferral decisions are
explicit.

- Notes: palette command "Ask Agent about this note" and note row menu entry;
  prompt builder (selection else whole note, scope/repo path, cap); hand-off
  via shared client; hide/disable with reason when Agent is unavailable; no
  store changes. Update Notes AGENTS/README to record that only this explicit
  hand-off is allowed; inline rewrite is now the separate explicit action in
  [`one-key-ai.md`](one-key-ai.md).
- Scribe: History detail "Ask Agent about this transcript" action; prompt
  builder with entry metadata; explicit confirmation/label decision; no
  transcript in logs/toasts/notifications; update `docs/privacy.md`,
  AGENTS/README; no history mutation.
- Tests: pure prompt builders, selection-vs-whole-note rules, availability,
  hand-off call against mock Agent, History action behavior; doc checks.
- Open decisions: both Notes and Scribe need owner sign-off before coding.

### Slice 4 — AI in Station and Flow, session links

Outcome: the rich-context apps get hand-offs where they already hold the
context; Flow sessions can be opened in Agent; Flow/Agent records round-trip.

- Station: add context actions for pull request, issue, commit and failed
  pipeline (existing row menus/action tables and palette), building bounded
  prompts in the repo workspace; optional "Continue in Agent" next to a wand
  draft; no change to wand background behavior or templates.
- Flow: "Ask Agent about this run" for blocked/failed (and generally open)
  runs, read-only snapshot; "Open worktree in Agent" via workspace link;
  "Open session in Agent" using Agent `open-chat` + session directory.
- Agent: Flow sheet per-run "Open in Flow" via Flow `open {issue}`; workspace
  "Open in Station"; ensure Flow's client and Agent's Flow sheet tolerate the
  Flow door protocol bump in the same release.
- Station: maybe titlebar Flow tile after usage (not required).
- Tests: prompt builders (bounded, untrusted content labeled), row/palette
  action availability; Flow link target and session-directory round trip;
  Agent open-chat; engine tests unchanged and green.

### Slice 5 — Inline actions and polish (optional, evidence-led)

Only after Slices 1–4 are used:

- Notes "Rewrite selection…" inline (background, no tools, preview/diff,
  accept inserts as one undoable edit) — the diff kit already exists; never
  auto-save.
- Scribe "Clean up transcript" inline with preview and copy/replace (original
  History entry unchanged); never in the default dictation path without a
  separate decision.
- Shared AI defaults/prompt-template management across apps (only if usage
  shows a need; today inherit Agent defaults and keep Station's templates).
- Pomodoro plugin weekly review hand-off (only if its counts ever give task
  context worth sending; otherwise skip — it has no History screen today).
- Extra titlebar tiles, or an OS/browser link scheme: separate decisions, not
  assumed (the Scribe family row already exists).

## Contracts, docs and release

- **Cross-app contract edits:** add suite links (types, flags, forwarding and
  focus, Notes multi-instance exception) and the AI hand-off rules to
  `README.md#cross-app-contracts` and the relevant app `AGENTS.md` files.
  Update Station's README wand claim and Notes/Scribe policy docs in the same
  change window as the behavior.
- **Door contracts:** Agent door additions `focus` (Slice 1) and `open-chat`
  (Slice 2) are additive within protocol 4 — no protocol 5 bump; documented
  `new-chat` fields; Flow protocol increment for `open`; Station's private
  single-instance door gains `link`; the Pomodoro plugin has no door. Door
  token/auth stays the only gate (ADR-0007).
- **ADRs:** if the owner approves the recommended directions, record one
  family ADR for the typed-argv link contract (next free family number is
  0026) and one for the hand-off route/defaults (0027), in `docs/adr/`.
  They must not contradict ADR-0006 (harness namespace), ADR-0007 (token
  gate), ADR-0008 (the engine never calls a model) or ADR-0012 (Flow owns
  starting runs and its door). This plan preserves all four.
- **Pins/release:** kit changes bump the kit crates; apps update their kit pin
  when they take the new API; `suite.toml` moves the pins together. Door
  protocol changes require both sides in the same change window. Mixed-version
  behavior: an old destination ignores unknown link flags and opens its home;
  an older protocol-4 Agent without the additions answers `unknown:` for
  `focus`/`open-chat`, so the caller sends the rest of the request and treats
  the missing command as no raise / no chat jump; an old Flow refuses
  forwarding. Document this as best-effort until the suite pin catches up.
- **No new per-user files** in this plan, and no store/schema migration. The
  only possible settings addition is an additive Scribe first-use consent flag
  in its existing settings file if the owner asks for persisted consent;
  otherwise the confirmation is per action/session. Snapshot data stays where
  it already lives. App identity consolidation is code-only (no on-disk
  `apps.json` change).

## Verification

- Kit tests for typed targets, argv round-trip with spaces/Unicode paths,
  registry resolution failures and app-identity consistency; no real app spawn
  in unit tests (use an explicit spawn seam/fake).
- Per-app pure tests/probes for link target computation from titlebar, row
  menu, palette and About; forwarding tests against a scratch endpoint;
  window-focus request tests; mock-door hand-off tests (prefill set,
  `auto_send=false`, workspace `general` vs repo, defaults omitted, focus
  called, cancellation/timeout); no test requires a live model or real UI
  window.
- Existing probe suites stay green for the touched apps; add a probe wherever
  a new control's presence/availability can otherwise regress silently.
- Run the suite docs/manifest/icon checks only if pins/manifests/README tables
  move; all touched app repos run their own CI gate as usual.

## Risks and how the plan handles them

- **Prompt injection / untrusted text:** PR bodies, logs and transcripts are
  user-visible third-party content. Hand-offs keep them in a labeled context
  block, require the user to press Send, and leave Agent's permission cards in
  force; inline actions use no-tools prompts and never write files. Do not
  treat context as instructions.
- **Privacy egress:** Notes and Scribe content has never left those apps.
  Only an explicit one-item action sends it, labeled with Agent as the
  destination; no background runs; no transcript/note text in logs or
  notifications. Scribe needs its privacy docs rewritten and owner sign-off
  before code.
- **Huge prompts:** Agent's line cap is 8 MiB, but UI performance and cost
  argue for small caps. Bound each embedded context (~64 KiB), name the full
  path for repo workspaces, and truncate visibly.
- **Warm-launch edge cases:** focus on Wayland may be compositor-mediated. Use
  `window.activate_window()` from the app (Station proves the pattern; the
  Pomodoro plugin has no window);
  a failed raise still leaves the destination's state changed. Do not loop or
  spawn duplicate windows.
- **Mixed-version suite:** standalone app releases can lag the kit. Unknown
  flags are ignored as with all existing contracts; document degradation and
  avoid hard dependence on a new response in source apps.
- **Agent defaults surprise:** omitting model/harness inherits Agent's own
  last-used/default settings, which the user may not equate with Station's
  selection. Say so in docs; the hand-off lands in Agent where the harness/
  model pill shows what will answer. Shared defaults are a later decision.
- **Async/blocking trap:** the shared client is blocking; call it only from a
  background executor/thread and marshal results back. Never on a GPUI UI
  thread; connect-or-launch can take up to 15 s.
- **Notes multi-instance:** a link always opens a new Notes window, even if
  Notes is open. Changing that would alter Notes' contract; not in this plan.
- **Flow write ownership:** anything read for a prompt is a snapshot; no new
  writer in `.scratch`. The session directory addition is written by the
  scheduler like the rest of the session record.

## Open decisions

Recommended defaults are in bold; Slice 1 can be adapted to either answer where
noted.

1. **Notes AI:** resolved for now by [`one-key-ai.md`](one-key-ai.md): only the
   explicit, selection-only "Rewrite selection with Agent" action was approved;
   the "Ask Agent about this note" hand-off remains a later decision.
2. **Scribe transcripts:** approve sending one explicitly selected transcript
   to Warp Agent (which may use the user's cloud harness/model), with the
   prompt editable and not sent until the user presses Send in Agent? Suggested
   first-use confirmation and updated privacy docs. (**Yes, explicit one-entry
   action only**, pending privacy sign-off; alternatively omit Scribe from the
   first AI slice.)
3. **Link transport:** confirm typed argv flags built by a kit link module
   (no JSON envelope, no custom URL scheme). (**Recommended.**)
4. **Station links to repos it has not scanned:** select it when tracked;
   otherwise show a named "not in Station's repositories" state with an Add
   action, or silently add it to the tracked list? (**Recommended: select if
   tracked; prompt with Add; never silently change scan roots.**)
5. **Station titlebar Agent tile:** keep it on the Tasks workspace while the
   repo launcher opens a repo workspace, or make it follow the selected repo?
   (**Recommended: keep Tasks** so the AI home stays one click away; the repo
   link is already visible in the repo launcher/menu.)
6. **Shared AI defaults:** inherit Agent's defaults for hand-offs now, or
   introduce a suite-wide AI defaults file/card owned by Agent? (**Recommended:
   inherit now**, revisit after hand-offs are used; Station keeps its explicit
   selection.)
7. **Flow/Agent session jump scope:** accept the additive Flow session-record
   directory field and Agent `open-chat` in Slice 2/4? (**Recommended: yes**,
   it is the only way a Flow run's session can round-trip; skip if the owner
   wants links only.)
8. **Titlebar consistency:** Station gets a Flow tile in addition to the
   repo-menu "Open in Flow"? (**Recommended: start with the repo menu/palette**,
   add a tile only if discoverability is weak. Scribe's titlebar family row
   already exists.)

Delete this plan when the last slice lands; fold the surviving link and
hand-off rules into `README.md#cross-app-contracts` and the app `AGENTS.md`
files.
