# Kit defect sweep

Status: **completed — historical record** (landed 2026-12-06). Every finding
below has a regression test; the fixes are in the six kit crates that had
findings (`warpui-kit-build`, the seventh, appears in the clippy command only)
and no app repository changed. **Open deferred items remain**: the three items
under "Deliberately not done" are still open (verified against the code on
2026-12-28); they are not closed by this sweep.

The brief was "find the features in the markdown kit and the others that do
not work, and fix them". The kits' own suites were green before this pass, so
every defect here is one the existing tests could not see: a claim in a doc
comment, README or test name that the code did not honour, or an arithmetic
edge the suite never built.

## What was broken

### warpui-kit-markdown

| # | Defect | Proof | Fix |
|---|---|---|---|
| 1 | **The toolbar's Bold/Italic/Strike/Code never toggled off for a short selection.** `wrap_selection` unwrapped only when `length >= marker_chars * 2`, so pressing Bold twice on one word produced `****x****` (and `**` for italic's `*x*`). The guard was meant for the empty-selection placeholder case, which `length > 0` already covers. | `apply::tests::a_one_character_selection_toggles_off` | Drop the length guard; keep a `doubled()` test so `*` does not read half of a neighbouring `**` as its own pair. |
| 2 | **Ctrl+H did not reveal the replace row while the find bar was open.** The bar's fields own the keyboard, and their `Input` context binds `ctrl-h` to gpui-base's `Replace`, which the field consumes before it can reach `LiveEditorState::replace`. With `ctrl-f` then `ctrl-h`, `find.replacing` stayed `false`. | `ctrl_h_reveals_the_replace_row_while_the_find_field_has_focus` | The bar answers `ctrl-h` (reveal replacement) and `ctrl-f` (back to the query) itself, with `stop_propagation`. |

Checked and sound: the span parser (a 30 000-case fuzz over syntax bytes and
multi-byte text finds no coverage gap, no out-of-boundary range, no reversed
span), the display/reveal mapping round trip, `find_matches` with a
length-changing case fold, and the ops suite.

### warpui-kit-diff

| # | Defect | Proof | Fix |
|---|---|---|---|
| 3 | **A search wash landed on the wrong bytes, or past the end of the row.** `mark_matches` lowercased the whole line and used offsets from the folded string. `İ` is two bytes and folds to three, so in `"İ needle"` the hit was `4..10` for a 9-byte row — `StyledText` asserts a char boundary and the paint path panics in debug. | `tests::a_search_hit_lands_on_the_real_bytes_when_a_fold_changes_length` | Fold one character at a time, mapping each hit back to the original byte range. |
| 4 | **The aligned view's gutter changed width as you scrolled.** Only the visible window decided the digit count, so rows 1–30 gave 3 digits and rows 970–1000 gave 4: the code column jumped ~8 px mid-scroll. `aligned_pane_head` reserved nothing for the gutter at all, so head labels sat over the line numbers. | `aligned::tests::the_gutter_width_does_not_depend_on_the_scroll_window` | Count the rows the caller left out (`padding`) and reserve the same width in the head, derived from the column's own line count so no API changed. |
| 5 | **`visible_window` could return `start > end`.** A stale scroll offset past a shrunken row list gave `(232, 10)`; the README's documented `&rows[start..end]` then panics. | `aligned::tests::a_stale_offset_never_inverts_the_window` | Clamp `start` to `end`. |
| 6 | **`render_code`'s gutter reserved a digit for a row that does not exist.** `first_number + lines.len()` is one past the last number: a 99-line block from line 1 reserved 3 digits for `1..99`. | arithmetic, compare `max_number()`'s convention | `first_number + lines.len() - 1`. |
| 7 | **`scroll_wrapped_to`'s doc promised "whether it moved"** while it answers "whether the row is in range" — an already-visible row returns `true` with the offset unchanged. | doc/source trace | Document the real contract. |

### warpui-kit-picker

| # | Defect | Proof | Fix |
|---|---|---|---|
| 8 | **Escape never dismissed a rail or field popup,** though `dismiss`'s doc says it does. Only the composer catcher installed a handler; the focused filter field swallowed the key with its own `Input` binding. | `escape_dismisses_a_rail_popup` | Handle Escape on the rail popup and the field catcher, before the field consumes it. |
| 9 | **A close that is not a pick skipped the owner.** `set_open(false)` (and so `toggle_open`'s closing branch) flipped `open` without calling `on_dismiss`, so a host kept the ephemeral state it opened with the popup. | `a_programmatic_close_reaches_the_owners_dismiss` | Any close from open calls `on_dismiss`; added `close(cx)` for a host with no `Window`. |
| 10 | **A dismissed composer picker still drew its card and full-bleed catcher,** swallowing every press for a host that keeps the entity mounted. | source trace | Return an empty element when `!self.open`. |

The rails Escape test needed a host that mounts `overlay_popup()` the way the
README documents; the probe file had no rail mount before.

### warpui-kit-platform

| # | Defect | Proof | Fix |
|---|---|---|---|
| 11 | **`write_atomically` published private settings as world-readable.** The temp file is created with the process umask, so replacing a `0600` file republished it `0644`. | `io::tests::atomic_write_keeps_the_destination_mode` | Carry the destination's mode onto the temp file before the rename. |
| 12 | **No durability barrier.** `fs::write` then `rename` with no `sync_all`: after a power loss the name can point at blocks that were never written, while the module doc promised a crash "never leaves a truncated file behind". | `io::tests::atomic_write_syncs_before_it_publishes` | Flush the temp file before the rename and the parent directory after it. |
| 13 | **Two repositories could share one notes folder.** A name the sanitiser reduces to punctuation (`???` and `///` both become `---`) collapsed onto one folder. | `notes::tests::unsanitizable_repo_names_keep_their_own_folders` | Hash such a name; keep the sanitised name for everything that has an alphanumeric character, so no existing folder moves. |
| 14 | **A name-only search hit quoted a body line that did not contain the term.** The excerpt fell back to the note's first content line. | `notes::tests::a_name_only_hit_quotes_no_body_line` | An empty excerpt for a name match. |

### warpui-kit-worktree

| # | Defect | Proof | Fix |
|---|---|---|---|
| 15 | **The 30 s timeout did not bound a `git` call.** The child was killed at the deadline, but `stdout.join()`/`stderr.join()` then waited on a grandchild that inherited the pipes — a `post-checkout` hook leaving a daemon hangs `create` for as long as that daemon lives. | `a_hook_that_leaves_a_daemon_cannot_hang_create` — 45.09 s before, 0.3 s after | Read each pipe over a channel with a 250 ms grace instead of joining the thread. |

## What was checked and found sound

- **warpui-kit-core**: no defect survived verification. Every palette clears
  AA and orders its ramp; the font ladder round-trips through `font_scale()`;
  `list_nav` and `pane_nav` handle empty, single-row, stale-cursor and
  no-wrap; the nested-scroll rule matches its two real-view cases; the window
  controls' arithmetic is consistent. One **overstatement** remains, not a bug:
  `palette_follows_probe`'s token list omits `HOVER`, which `controls.rs`
  paints from the fixed Copper constant — so a menu-row hover is warm on the
  Gray palette. Left alone deliberately: the probe's guarantee needs widening,
  not the UI changing, and that is a separate decision about the palette API.
- **warpui-kit-diff**: hunk parsing and counter arithmetic, CRLF and
  missing-newline handling, split pairing and fillers, the pinned gutter,
  `sniff_lang` and `lang_from_path`, and the wrap-list invalidation all hold.
- **warpui-kit-worktree**: `branch_name`/`slug` against real
  `git check-ref-format --branch` over 34 hostile titles, the porcelain parse,
  the exclude entry, and remove/prune/attach.
- **warpui-kit-platform**: config versioning and `preserving_unknown`, the
  paths migrations, `door`, `desktop_notify`, and the sibling launcher.

## Deliberately not done

Three reports were real but are feature work, not broken behaviour, so they
are recorded here instead of being rush-built. **All three are still open as of
2026-12-28** (code evidence in each item):

1. **The picker has no keyboard cursor.** `docs/agents/design-system.md` gives
   a list cursor contract and `warpui-kit-core::list_nav` exists for it, but
   `FilteredPicker` never adopts it: `Up`/`Down`/`Enter` do nothing, and
   `uniform_list` is capped at `visible_rows`, so a 12-row list cannot be
   reached past row 5 by keyboard. This needs a cursor field, a
   `PickerData`/`PickerItem` selected flag, and scroll-into-view — a small
   feature, not a one-line fix. **Code evidence:** `kits/warpui-kit-picker/src/lib.rs`
   still has only Escape handlers (`:470-472`, `:1059`, `:1103-1106`, `:1185`);
   no `Up`/`Down`/`Enter` cursor and no `list_nav` use.
2. **`Store::update` is not a locked read-modify-write.** `update` loads
   outside the lock and saves inside it, so two writers on one
   `settings.json` lose one field. `SharedDoc::update` already locks
   correctly and is the pattern to follow. **Code evidence:**
   `kits/warpui-kit-platform/src/config.rs:175-180` calls `load()`, mutates and
   `save()` without one surrounding lock.
3. **`detect_installed` spawns `--version` per sibling on every call.** The
   docs tell apps to call it once on the background executor, but the
   function itself has no memoisation; a one-shot cache is the cheap fix.
   **Code evidence:** `kits/warpui-kit-core/src/about.rs:220-233` calls
   `sibling::version(binary)` per sibling on every `detect_installed` call; no
   cache field exists.

## Reproduce

```sh
cargo test -p warpui-kit-core -p warpui-kit-diff -p warpui-kit-markdown \
  -p warpui-kit-picker -p warpui-kit-platform -p warpui-kit-worktree
cargo fmt --all --check
cargo clippy --all-targets -p warpui-kit-core -p warpui-kit-diff \
  -p warpui-kit-markdown -p warpui-kit-picker -p warpui-kit-platform \
  -p warpui-kit-worktree -p warpui-kit-build -- -D warnings
```

Both markdown fixes were also exercised in a live `warp-notes` on a headless
Hyprland output: `hello` → Bold → `**hello**` → Bold → `hello`, and the same
for the single-character selection that used to strand `****x****`.
