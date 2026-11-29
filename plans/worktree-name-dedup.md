# Worktree names: generated at send, never duplicated

Status: **closed** (2026-11-30). Naming moved into the send path, the
concurrent-create race is closed in the kit with a bounded retry, and the cap
policy is decided (`-99`, then a sentence — a readable name beats an unbounded
one for a state one repository with one slug reaches only at 99 simultaneous
chats). Both are recorded in `kits/warpui-kit-worktree/README.md`, which is
where the rules belong now; the probe is
`concurrent_same_name_creates_all_land_on_their_own_name` in
`kits/warpui-kit-worktree/tests/repository.rs`. Delete this file when the next
plan touches worktree naming.

## Where the name comes from

- One owner for the text: `warpui-kit-worktree::branch_name` (`agent/<slug>`).
  The app calls it once, from `worktree_prepare`, with the draft's first input
  line; the toggle only flips a boolean.
- One owner for uniqueness: `warpui-kit-worktree::unique_branch` — it checks
  both `refs/heads/<branch>` and `<repo>/.worktrees/<slug>`, and `create`
  returns the branch it actually checked out. The app stores that returned
  name, so the sidebar header, the restore path and the send all agree without
  re-deriving anything from the slug.
- The name is fixed by git at creation. A chat title that changes later never
  renames the branch; the branch header in the sidebar is the user-visible
  name from then on.

## What is covered today

- Same prompt, same repository, one after another: the second chat gets
  `agent/<slug>-2`, the third `-3`, and so on (`tests/repository.rs`).
- A leftover folder for a deleted branch counts as taken, so creation cannot
  fail on a path `unique_branch` thought was free.
- A failed create leaves the send in the composer with an error note; the user
  can send again, and the next attempt re-runs the same derivation.

## Gaps

1. **Concurrent creates.** Two drafts with the same prompt in one repository
   can both see `<slug>` free, then race `git worktree add`; one fails. That is
   not a duplicate, but it is a spurious creation failure. The app currently
   starts each `CreateWorktree` on an independent blocking task.
2. **Suffix order is not chat order.** The chat that loses the race or sends
   second gets `-2`, regardless of tile order — acceptable, but worth stating.
3. **The 99 cap** returns "no free worktree name" instead of trying a
   non-numeric suffix.
4. **Truncation collisions.** Titles longer than `MAX_SLUG` fold to the same
   48-byte prefix and therefore rely on suffixes more often.
5. **External actors.** A person running `git worktree add` with the same
   branch between the check and the create still collides.

## Proposed shape

Recommended: serialize per repository in the app and keep the kit as the only
name authority.

- App: one worktree-creation queue keyed by repository root on the net thread,
  so two creates for one repo never overlap. Different repositories still run
  in parallel. No new kit API and no change to the `-N` names.
- Kit: bounded retry inside `create` (for example three attempts) when git
  refuses because the branch or path appeared after `unique_branch`; each retry
  recomputes `unique_branch`. This covers external actors, not just our own
  queue.
- Past the cap, either fail with the current message (simplest, keeps names
  readable) or switch the suffix to a short hash of the chat's tile key
  (unbounded, still deterministic). Decide before touching `unique_branch`.

Rejected: random suffix on every create. It makes the common case unreadable
(`agent/fix-login-x7f2`) to solve a race that serialization fixes.

## Decisions — settled

- **Retry count: 10.** An exhausted retry reports the naming error, not the
  last git one: the git error names a branch the caller never chose, and by
  then ten names have been tried.
- **Cap: `-99`, then a sentence.** No hash suffix. A repository would need 99
  chats on one slug to see it, and the sentence says exactly what happened.
- **Branch header: the bare branch name.** One chat per worktree, so there is
  nothing to count.

Still not addressed, and fine: gap 2 (suffix order is not chat order) and gap 4
(long titles fold to one prefix and lean on suffixes) are both acceptable
behaviour, not defects.

## Acceptance

Closed: the kit probe `concurrent_same_name_creates_all_land_on_their_own_name`
runs four real threads in one repository, three rounds, and requires four
distinct names with the winner keeping the wanted one. Negative-tested against
the previous `create`, where it fails with git's ref-lock message. The app half
needs no change: `on_worktree_created` already stores the branch the kit
returned, so the sidebar, the restore path and the send agree without
re-deriving anything.

- Probe: two drafts in one repository, same prompt, both sends before either
  `WorktreeCreated` lands — both end with distinct branches and folders, and
  neither shows a creation error.
- Probe: sequential same-prompt sends get `<slug>` then `<slug>-2`, and the
  app's stored branch equals the kit's returned branch.
- Probe: the composer renders no name field; automatic naming happens on
  `send_from_tile`, not on the toggle.
- Kit test: a branch created behind `unique_branch`'s back still yields a free
  name after retry.
- Update the worktree bullets in `apps/warp-agent/AGENTS.md` and the
  `warpui-kit-worktree` crate docs once the retry lands.
