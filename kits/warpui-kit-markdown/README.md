# warpui-kit-markdown

Obsidian-style live markdown editing for [gpui-kit](https://crates.io/crates/gpui-kit) apps — the stack behind the notes editor.

Two ways in, sharing one parser:

- **`LiveEditor`**, a full editor that works like Obsidian's live preview: headings at their real size, source syntax hidden until the caret touches it, drawn bullets, checkboxes, quote bars, callouts, tables, code blocks, images, a Properties panel for frontmatter, with Obsidian's editing keys. Its layout metrics, reveal rules and key behavior were measured against Obsidian itself; its colors are the app's.
- **`live_highlighter_factory`**, a highlighter for a kit code editor when a fixed-grid editor is what you want: source markers fade off the caret's line.

## What's inside

| Module | Contents |
| --- | --- |
| `editor` | The live editor: `LiveEditorState` (document, selection, undo, commands, find/replace) and the `LiveEditor` element |
| `editor::format` | The formatting API: `Format`, `FormatState`, `ListKind` and the `LiveEditorState` commands (`apply_format`, `apply_format_removing`, `format_state`, `insert_*`, `insert_*_removing`) |
| `live` | Pure parser: `parse_document` for the line and block model, `parse` for a flat span list, `toggle_task_at` — a deliberately line-based CommonMark subset plus the Obsidian flavor (wikilinks, tags, highlights, callouts, footnotes, frontmatter); splits only at ASCII syntax bytes, so byte ranges never land inside a multi-byte character |
| `highlighter` | The `InputHighlighter` that maps spans onto editor text styles with caret-line marker fading; install via `live_highlighter_factory(caret)` |
| `plain` | The reader's plain text: `plain_text` / `plain_text_range` project the parser's model onto what is shown (syntax hidden, links and images as their labels, code verbatim, table cells tab-separated, frontmatter left to Copy as Markdown), which is what Copy puts on the clipboard |
| `apply` | The older pure string ops (`markdown_apply`), kept for compatibility; new hosts use the editor's `Format` path |

## The live editor

```rust
use warpui_kit_markdown::{LiveEditor, LiveEditorEvent, LiveEditorState};

// in the view's constructor
let editor = cx.new(|cx| LiveEditorState::new(window, cx).placeholder("# Title"));
cx.subscribe_in(&editor, window, |_, _, event: &LiveEditorEvent, window, cx| {
    if let LiveEditorEvent::OpenNote(target) = event {
        // resolve a [[wikilink]] or relative link in the host's store
        open_or_create_note(target, window, cx);
    }
})
.detach();

// opening a document
editor.update(cx, |state, cx| {
    state.set_base_dir(note_folder, cx); // relative images resolve here
    state.set_value(text, window, cx);
    state.set_note_names(note_names, cx); // optional: marks unresolved wikilinks
});

// in render: fills its parent
LiveEditor::new(&editor)
    .aria_label("Note body")
    .text_size(px(16.)) // every metric scales from this
    .surface(palette::CARD) // what you paint behind it, if not the theme's background
    .on_paste(|item, window, cx| handled_as_image(item, window, cx))
```

**Links.** A rendered link follows its target on click, in live and read-only
mode alike. `https://…` and every other `scheme://…` target open through the
platform's own opener — the system browser — so a read-only surface (a chat
answer, a README) needs no host wiring at all. `LiveEditor::on_open_url` takes
that hand-off over when a host wants the click first (its own browser, a log,
an in-app view). `[[wikilinks]]` and relative targets arrive as
`LiveEditorEvent::OpenNote`, since only the host knows where its notes live.

**Colors.** Nothing is hardcoded to Obsidian. Text, accent, link, selection and caret come from the kit theme, which `warpui_kit_core::apply_kit_theme` fills from the live palette's accent, so a palette swap recolors the editor on the next frame. The fixed roles are palette tokens: `TEXT_FAINT` syntax, `DIFF_BG` code wells, `CHIP` inline code, the semantic hues for callouts.

**Keys.** The editor's key context is `Input LiveEditor`, so movement, selection and clipboard keys are the kit's own bindings for each platform. The markdown ones (`secondary-b/i/k/l/d`, `secondary-shift-z`) bind themselves once per app in the `LiveEditor` context. Tab indents, Enter continues lists, typing `*`, `(`, `[` and friends auto-pairs or wraps the selection, Ctrl+F finds, Ctrl+H replaces. Both find keys work from the note and from the bar itself: its own fields bind Ctrl+H to the input's `Replace`, so the bar answers the chord before the field swallows it. The context menu carries those commands: Cut / Copy as text / Copy as Markdown / Paste / Select all, then Bold / Italic / Link / Task / Delete line, each row printing the key the editor binds. **Copy as text** is the default action and writes the rendered plain text through `plain`, and the row under it, **Copy as Markdown**, writes the source selection (or the caret's line when nothing is selected, like Copy as text). Ctrl+C and a read-only host's fallback copy plain too: a read-only surface takes no focus, so it names the copy keys it answers for through `LiveEditor::menu_keys`; a host that binds none prints none.

**Toolbar formatting.** A host's toolbar is a shell over the same commands the
keys use, so undo, selection, reveal and reparsing behave identically:

```rust
use warpui_kit_markdown::Format;

// click a format button: Ctrl+B and this call give the same edit
editor.update(cx, |state, cx| state.apply_format(Format::H1, cx));
// block formats start on an empty line and convert a non-empty one; pressing
// the same one again toggles it off (Task flips the box instead)
// inline formats wrap or unwrap the selection: Bold `**`, Italic `*`,
// Strike `~~`, Code `` ` ``, Highlight `==`
editor.update(cx, |state, cx| state.apply_format(Format::Highlight, cx));

// active button state, from the caret's line (or the selection's start line)
let state = editor.read(cx).format_state();
let on = state.is_active(Format::H1); // heading, list, task, quote, code block

// a slash-command token: remove the typed range and apply the format in one
// undo step (for `/h1` with the caret at 3, `0..3` becomes `# `)
editor.update(cx, |state, cx| {
    state.apply_format_removing(0..3, Format::H1, cx)
});

// the insert menu's blocks
editor.update(cx, |state, cx| state.insert_table(cx)); // 2 cols + 2 body rows + header
editor.update(cx, |state, cx| state.insert_callout(cx)); // > [!note], caret on `> `
// slash insert acceptance removes the token first, in the same one-step edit:
editor.update(cx, |state, cx| {
    state.insert_table_removing(0..6, cx); // `/table` at the caret's start
});
editor.update(cx, |state, cx| state.insert_callout_removing(0..8, cx));
editor.update(cx, |state, cx| state.insert_footnote_removing(0..9, cx));
// a footnote: `[^N]` replaces the selection (N is the smallest positive
// integer unused by any reference or definition in the body), the caret stays
// right after the reference, and `[^N]: ` is appended at the end on its own
// blank-line-separated line. One undo step; read-only editors ignore it, and
// code/frontmatter lines refuse it.
editor.update(cx, |state, cx| state.insert_footnote(cx));
```

Footnote labels are collected through the parser, so `[^1]` inside a fenced
code block or the frontmatter panel does not consume a number, while a `[^1]`
in a table cell does. `insert_footnote` is a no-op when the selection starts
on a fence, code or frontmatter line (a table cell is allowed), and
`insert_table_removing` / `insert_callout_removing` / `insert_footnote_removing`
remove a slash token, map the selection through that removal, run the matching
insert, and record one undo step that restores the token and the pre-command
selection. A slash host that wants the caret after the restored token places
the caret at the token's end before calling; the notes app's slash menu does.
The definition appended at the end is separated from the body by a blank line
(`\n\n` when the body has no trailing newline, one more `\n` when it ends in
one, and nothing when it already ends in two or more). The caret lands
immediately after the inserted `[^N]` in the body, never in the definition;
the reference replacement and the appended definition are one undoable edit.

**Footnote navigation.** Clicking a `[^N]` reference jumps to its matching
`FootnoteDefinition`, scrolling it into view and putting the caret at the
start of its content (`marker.end`). Clicking a definition's label (the
superscript label, also while the line is revealed as source) returns to the
reference the jump came from, or the first matching reference when no jump is
remembered; with several references sharing a label it returns to the one
clicked, leaving the caret immediately after that reference span. A reference
or label without a counterpart behaves as an ordinary text click. Both use the
press/release-in-place pattern (dragging cancels) and change only the
selection and scroll — no edit and no undo entry; read-only surfaces follow
the same jumps.

**Bold.** gpui's Linux text system only chooses among a family's static faces, so a family that is one variable font file (Adwaita Sans, for one) renders every weight as regular. `Fonts::new` detects that by resolving a bold face and comparing ids, and the painter then emboldens the text itself; a family with real faces is used as is.

**Code blocks** highlight through `warpui-kit-diff`; enable the `tree-sitter-<lang>` features for the languages you want, anything else stays plain.

**Properties.** Frontmatter is a panel, never YAML, as in Obsidian: a row per property with its type's icon, keys and values edited in place, pills for tags, a box for `true` and `false`, a cross on every list item, and **Add property** at the bottom. The caret opens past the panel; arrows walk its fields, Tab goes key, value, next key, and past the last row starts a new one. A row added or emptied here goes away when the caret leaves it blank, while blank rows a note came with stay. Right-click a row to remove it. YAML the panel cannot read stays visible as a plain row.

**Images** render wherever markdown puts them. Alone on a line one takes the full width it needs; inside a sentence it flows with the text and grows its row, the text staying on the row's bottom like Obsidian's. A file that cannot be loaded leaves its source. `![[Pasted image ….jpg]]` resolves beside the note, in its `assets` folder, or under the host's note store root when it calls `LiveEditorState::set_asset_root` — Obsidian's vault-root attachments.

**Tables** edit in place, and hovering one shows strips under and beside it that add a row or a column, writing the table back aligned the way Obsidian does.

**Known gaps.** No math or HTML rendering. While the caret is on an image its source shows beside the image, where Obsidian keeps the image only and edits blind. Dates show as their ISO text rather than Obsidian's date field, and a property's type follows from its key and value, with no menu to set one.

## The highlighter

```rust
use warpui_kit_markdown::{live_highlighter_factory, LIVE_LANGUAGE};
use std::{cell::RefCell, rc::Rc};

let caret: Rc<RefCell<Option<std::ops::Range<usize>>>> = Rc::new(RefCell::new(None));
state.set_highlighter_factory(live_highlighter_factory(caret), cx);
// the editor's language must be set to LIVE_LANGUAGE for the factory to engage
```

Task boxes render live; a click reaches `LiveEditorState::toggle_box`, which
toggles through `toggle_task_at(&text, byte)` and applies the result as one
undoable edit.

## License

MIT
