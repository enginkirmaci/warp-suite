# The family design

What a warpui-kit app looks like and where each part comes from. Everything
lives in `warpui-kit-core`, so the GPUI apps — Warp Station, warp-agent and
warp-notes — draw the same colors, the same type at the same
sizes, and scale the same way. (`apps/warp-snapit` is the exception: a Windows-only Win32
binary that does not link the kit.) This file is the design source of truth for
the suite; the constants themselves are
`kits/warpui-kit-core/src/{palette,fonts,scale,kit}.rs`.

**The rule:** app code holds no color literal, no font family and no font size.
An app's `theme.rs` re-exports core and adds layout constants. A new color or
size goes into core, where every app gets it, and never into one app.

**Current state:** every GPUI app runs the shared `bootstrap::init`, carries
the text-size and palette pickers, and has a per-app Reduce motion switch. A
palette click moves every surface and the accent family in all three (see
[The accent](#the-accent)).

| Part | Module | Read this when |
| --- | --- | --- |
| Palettes | `warpui_kit_core::palette` | anything gets a fill, border or text color |
| Type | `warpui_kit_core::fonts` | anything gets a font or a size |
| UI scale | `warpui_kit_core::scale` | the shared text size or desktop scaling |
| Startup | `warpui_kit_core::bootstrap` | wiring a new app's first frame |
| Motion | `warpui_kit_core::motion` | an entrance, spinner, or reduced motion |
| Settings | `warpui_kit_core::settings` | a settings page needs a row, switch or segment |
| Controls | `warpui_kit_core::{controls,field}` | a button, menu row, popover, field or keycap |
| Text menu | `warpui_kit_core::text_menu` | a selectable read-only surface needs a right-click Copy |
| Text surfaces | `warpui-kit-markdown`, `text_menu` | text should be a document or a label |
| Keyboard | the app's list pane (notes' tree is the reference) | arrows, focus or a list cursor |
| Kit mapping | `warpui_kit_core::kit` | a kit component renders the wrong tone |

## Palettes

Five ramps, in `palette::RAMPS`: **Copper** (the default), **Plum**, **Pine**,
**Blue** and **Gray**. A `Ramp` carries six surfaces, three lines, three inks
and the accent family; entity hues (`BRANCH`, `CHANGES`, `PR`, `ISSUE`,
`BEHIND`, `AHEAD`) are fixed across ramps because they mean one thing each.

Blue is the cool slate field; Gray is the neutral graphite field with a muted
steel accent, for screens that should carry almost no colour cast. Gray's
inks and primary label clear AA on every surface (text 11.9:1, text-2 8.5:1,
text-3 5.6:1, accent-ink 7.7:1, primary label 7.0:1), and
`palette::tests::every_palette_clears_aa_and_orders_its_ramp` measures every
ramp, so a new palette cannot ship unmeasured.

| Surface | Copper | Use |
| --- | --- | --- |
| well | `1C1A18` | fields, code and diff bodies |
| chrome | `201E1C` | title bar, rail |
| base | `252321` | window, list and detail |
| panel | `2B2926` | tiles, cards |
| raised | `34312E` | pills, hover, the selected row |
| overlay | `3A3733` | menus, dialogs, tooltips |

Lines are `line_soft` (quiet), `line` (default), `line_strong`. Text is
`text`, `text_dim`, `text_muted`, and hierarchy comes from weight and size, not
a longer grey ladder. Surface steps run four to eleven points apart, so a panel
needs a border and not just a tone.

**Read, don't store.** The palette is switchable at runtime, so drawing code
reads `palette::current_ramp()` (or the reader helpers: `surface()`,
`window_chrome()`, `panel()`, `raised()`, `popup()`, `well()`, `border_light()`,
`hairline()`, `line_strong()`, `text()`, `text_dim()`, `text_muted()`,
`text_faint()`, `accent()`, `accent_hover()`, `accent_ink()`, `accent_soft()`,
`on_accent()`, `input()`, `chip()`, `hover_bg()`, `selected()`), never a `const`
copied into the app. `pub use warpui_kit_core::palette::{…}` in `theme.rs` is
how an app keeps its own vocabulary.

`palette_control()` is the one picker, shown in every app's Appearance settings.
A click calls `set_palette(key, cx)`: it switches the live ramp, writes
`palette` to `~/.warp/ui.json`, and runs the host installed by
`follow_palette`, so the app re-maps the kit theme and repaints. The other
running apps read the file at their next start. `adopt_palette(legacy)` settles
the value at startup (the bootstrap calls it); `set_ramp` is the low-level
switch the probes use.

`normalize_ramp` falls back to Copper for an unknown or missing key. The
published `SURFACE`, `TEXT`, `ACCENT`, `GHOST_BG`, `SEG_BG`, … constants remain
as the Copper reference (and for fixed-accent paths), but they are not what the
live UI draws with: `palette_follows_probe` source-scans the kit's drawing code
so a fixed ramp constant cannot creep back into `controls`, `shell`, `scale`,
`kit` or the picker.

### The accent

`AccentColors` is still the struct the kit consumes, but the accent is not its
own setting anymore. `Ramp::accent_colors()` maps the live palette onto it, so a
palette switch moves surfaces and accent together.

warp-agent reads it that way: its Accent picker and the preset normalization
behind it are gone, and its store re-derives the accent with the fonts whenever
the palette re-maps the kit theme. warp-notes and warp-station read
`current_ramp().accent_colors()` in their retheme, so a palette switch carries
their primary controls too. Do not add a second accent picker on top of any
app.

The rules that are easy to get wrong:

- **`accent()` is a fill first.** It takes `.bg()`, `.border_color()` and
  `tint(accent())`, with `on_accent()` on it. Text, links, active pills and
  small glyphs take `accent_ink()`, or `AccentColors::text` on the app's accent
  family. The kit's `link` and `ring` already ride `accent.text`.
- **Text on a fill has its own token.** `on_accent()` is near-black on the
  accent fill. `ON_DANGER` is dark on `DANGER`: white on that soft red is too
  faint.
- **A panel needs an edge.** A surface one or two steps off its parent needs
  `.border_1()` with `hairline()`, or `border_light()` when something inside it
  has one already. warp-agent's main panel vanished into the chrome without it.
- **Two hovers.** `HOVER` is a translucent cool wash that works on any surface
  and is what the kit's `Theme.accent` token maps to, so the kit's "accent" is
  not the brand accent. `hover_bg()` (the live `raised()` step) is opaque, for
  list rows on the canvas; `HOVER_BG` is the Copper value of that step.
- **`tint(color)`** is the 18% wash behind chips and destructive hovers.
  `SCRIM` is the dim layer under dialogs and sheets.

Contrast is a test, not a habit: `palette::tests` holds every ink at AA (4.5:1)
up to the overlay step, filled actions, and each preset's `text`. A new ink goes
into that list. It is why `text_faint()` returns the same step as
`text_muted()` — the design settled on three text steps, and a fourth grey was
what made quiet text unreadable.

warp-agent's Concept 1 grid intentionally draws its stage on `panel()` and each
tile on `surface()`, the inverse of the table's detail/tile order: the tile is
the base card and its inner cards use `panel()`/`raised()`. Changing that pair
would collapse those cards into the tile.

## Type

The family is set in Inter, with JetBrains Mono for code, paths and hashes. The
faces ship in `warpui-kit-core/assets/fonts` (SIL OFL, `OFL-Inter.txt` and
`OFL-JetBrainsMono.txt` beside them). Core registers them in `bootstrap::init`
before `gpui_kit::init` and seeds the component theme with the resolved
families, so apps load nothing and keep no font files. `ui_font()` and
`code_font()` return what resolved, and `apply_kit_theme` gets the same fonts
back because `resolve_fonts` is idempotent. Seeding before `gpui_kit::init`
also keeps gpui-component's first theme pass from probing the platform-default
mono family and its missing sentinel, which logged warnings on machines
without DejaVu Sans Mono even though no suite app draws with it.

**gpui does not slant on Linux.** A family with no italic face draws `.italic()`
upright, silently, in the live editor too. The bundled set includes italics for
the weights that ship with one; using a new weight in italics means adding its
italic face to `assets/fonts`.

There is one scale with a floor of 12, and these are the only sizes:

| Step | px | Use |
| --- | --- | --- |
| `font_micro` | 12 | captions, avatars |
| `font_mono_meta` | 13 | mono metadata: paths, hashes, shortcuts |
| `font_row_meta`, `font_meta`, `font_sub`, `font_label` | 13 | a row's second line, hints, captions |
| `font_body`, `font_control` | 14 | rows, menus, buttons, field text |
| `font_name`, `font_brand` | 15 | a list row's name, the product name |
| `font_heading`, `font_note` | 16 | headings, a note's text |
| `font_list_title` | 20 | a list's title |
| `font_screen_title` | 22 | a page's title |

Running text in a panel — the README card and the daily summary — is the 15
step (`font_name`) at a 25 px line, not `font_body`; the note editor keeps
`font_note` 16.

Flow's dense surfaces use three documented line-height ratios: 1.3 for titles,
1.45 for compact prose and rows, and 1.6 for long-form prose. The suite default
is 1.6; a new Flow surface picks one of those three rather than a new ratio.

Icons: `icon_nano` 12, `icon_tiny` 14, `icon_small` 16, `icon_medium` 18,
`icon_large` 20, `icon_xl` 22. `icon_nano` and `icon_xl` exist only on the
`FontTokens` snapshot (there are no getters); the other four have both.

Two ways to read a step, both on one factor:

- `theme::font_body()`: a getter, for views that read at render time (Warp
  Station, warp-notes, `pub use warpui_kit_core::fonts::*` in `theme.rs`).
- `FontTokens`, from `active_tokens()`: a snapshot passed by value (warp-agent's
  `store.fonts`, `PickerData.fonts`).

Never do arithmetic on a step (`font_body() - 1.`): pick the step that exists.
The steps are role names, so code written for the old 8 to 11.5 ladder compiles
and simply draws larger; a hand-sized control around such text needs its height
checked.

**Fields go through `warpui_kit_core::field`.** The box is the field's
*surface*; it never owns focus. gpui-component's editor inside registers the
`TextInput` accessibility node (role, label, placeholder, value) and tracks the
state's focus handle, so a wrapper that tracks the same handle becomes a
second, role-less candidate and the one GPUI reports as focused: a screen
reader then announces the whole window instead of the field. `field::boxed`
reads `is_focused` only to paint `accent-ink` and keeps its press-to-focus for
the padding; the focus handle belongs to the widget. `field::text` and `mono` build
the complete box and seat the kit input at `field_size()` (the body step);
`area` and `mono_area` build the multi-line box on the XSmall control with body
or mono text. `field_size_at(px)` is for another step. A raw `Input` takes
`.with_size(field_size())`; a raw `Textarea` sets its own text size (see
`bare_area`). A custom `Size` sets the text at 7/8 of its value and keeps the
small control's height and padding. The warp-agent composer seats
`field::bare_area` (body text) inside its own frame.

**Leave the rem base alone.** `apply_kit_theme` keeps `t.font_size` at 16 × the
factor (and `mono_font_size` at 13 ×). Every `.px_2()` and `.gap_2()` in every
app is in rem, so lowering it to shrink kit text shrinks all the spacing too.
`TextView` inherits 1rem, which is why markdown reads at 16 — the notes editor
instead passes an explicit `.text_size(px(theme::font_note()))` to `LiveEditor`.

## Diffs

`warpui-kit-diff` draws every diff: the Changes pane, the history detail and
warp-agent's tool tiles. The rules:

- **One line is one row by default.** No wrapping; a long line keeps its
  shape and the body scrolls horizontally. Word wrap is an opt-in, described
  below.
- **One code column per side.** The patch's marker column is consumed, not
  rendered: context, additions and deletions all start their text on the same
  x. In split the same rule holds inside each column, and one shared gutter
  width puts both code columns on the same x.
- **One number per side, and it is a line in the file.** Unified shows the
  new-file number on context and additions and none on deletions — their
  old-file number points at a line the file no longer has. Split shows the
  old-file number in the left column and the new-file number in the right;
  the −/+ marker and the wash carry the kind.
- **Two washes, not one band.** The gutter carries the strong wash
  (`DIFF_*_GUTTER_BG`), the code the quiet one (`DIFF_*_BG`), and a 3px bar
  in `ADD`/`DEL` runs down the row's leading edge. Token colors are never
  recolored.
- **Emphasis is the changed word.** Paired deletions/additions get a word
  diff; the changed span takes `DIFF_*_EMPHASIS`. A span covering most of the
  line is dropped — the row wash already says it.
- **Metadata and hunk headers are not rows.** `diff --git`, `index`, `---`
  and `+++` are hidden; the path, status and counts belong to the view's
  header. The `@@ … @@` header is parsed but never drawn, so the `-U3`
  context is the only gap between hunks and a copied selection carries no
  `@@` text.
- **Split is two aligned columns.** Old file left, new file right; context
  appears on both, a deletion only left, an addition only right, and the side
  without a row gets a 45° slash-hatched filler across the whole column, so
  the gap reads as deliberately empty and the columns never drift. A 1px
  `hairline` divider separates them. The columns split the pane evenly and
  each owns its horizontal viewport and a bar in the pinned footer under the
  body, so a long line on one side never pushes the other side off screen.
  The scrolled pane gives both viewports one content width and mirrors their
  offsets: a step in either one moves both, so the sides pan together and the
  shorter side does not exhaust its scroll first. A state-only, truncated,
  multi-file or one-sided (new or deleted) file stays unified: with no row on
  one side, split would be one whole column of hatch.
- **The scrolled pane owns both axes.** `render_diff_with_scroll` is the
  vertical viewport; the app does not wrap it in another scroller. Both the
  vertical frame and each horizontal viewport are axis-restricted, so a
  horizontal wheel step moves the code column under the pointer and never
  the shared body. Every surface that shows a patch to scroll uses it — the
  Changes pane, the history detail, and warp-agent's tool and permission
  folds. The plain `render_diff_with` stays in flow for a block that has no
  viewport of its own, and is not a scrolling surface.
- **A diff inside a transcript is bounded.** warp-agent's folds carry the
  patch in the family's fold body (`max_h` 260) and give
  `render_diff_with_scroll` the height it does not size for, with a pinned
  horizontal bar under it. The transcript list is the outer scroller; a fold
  is a nested one and consumes its own wheel step until it reaches an edge.
- **Word wrap is a toggle.** On, each source row is an element: the code wraps
  inside its column, the number stays on the first visual line, and a split
  row takes the taller side's height so the next row starts together. Wrap
  mode selects and copies within one row; the unwrapped body keeps the one
  selection across the whole patch. In the scrolled pane the wrapped body is
  a virtualised list: only the rows near the viewport are elements, so a
  wheel tick does not rebuild thousands of rows.
- **States are rows with a word:** loading, binary, no textual change and
  truncation. They never pass through the row renderer.
- **Size:** `font_mono_meta` (13) with a 21 px line (the kit's
  `DIFF_LINE_HEIGHT`), matching DESIGN.md's `mono 13/21`. The block still
  follows the app's text size through the caller's `font_detail`.
- **The body is selectable.** Unwrapped unified has one selectable text
  covering every line; unwrapped split has one per column, so a drag stays on
  its side and copy gives that side's code. Wrapped rows are separate
  selectable texts. The gutter and washes are drawn beside and behind the
  text, so copy never carries line numbers or +/− markers. The app must mount
  `gpui_kit::base::TextSelectionLayer` or the drag never registers.
  A selection change refreshes the window rather than notifying the view; a
  wrapped body has one participant per row, and only the row that owns an
  endpoint refreshes.
- **Unwrapped is texts and canvases, not a row per div.** The gutter and the
  code are one text layout each (two of each in split); a canvas per column
  paints every row's wash. A large unwrapped diff re-renders without laying
  out thousands of row divs. Wrapped rows need a real row height, so the
  scrolled pane uses a list (one element per visible row); only the embedded
  `render_diff_with` still builds every wrapped row up front.

The washes live in `warpui-kit-core::palette`; a new diff color goes there,
never into an app.

### The aligned view and its toggles

`render_aligned` is the kit's other diff surface: caller-paired rows as two
aligned columns, for the merge editor's Current/Incoming panes. Every
screen-specific extra is a runtime opt-in on `AlignedOptions` — pick boxes
through `lead`, the ancestor column through `base`, token colors through
`syntax`, word emphasis off through `emphasis` — so a plain aligned view and
every other diff surface draw exactly as before; a cargo feature cannot vary
per screen inside one app build, a call-site option can. The merge screen's
own chrome that the family shares lives in the kit too (`aligned_pane_head`,
`aligned_pick_box`, `visible_window`, `AlignedSide::wash`). The base column
reuses the neutral `DIFF_HUNK_BG` for its changed rows — no new diff color —
and a base line with no paired row keeps its own row rather than hiding.

## UI scale

The factor is the text size times the desktop text scaling. The bootstrap runs
the whole sequence for an app (see [Startup](#startup)); this section is what the
pieces mean.

- **Text size** is one setting, `~/.warp/ui.json`: `small` (×0.875), `normal`,
  `large` (×1.12), `larger` (×1.25) — the exact strings are
  `fonts::FONT_SMALL`, `FONT_NORMAL`, `FONT_LARGE`, `FONT_LARGER`. Anything
  else normalizes to normal, including the older `compact`.
- **`text_size_control()`** is the one picker: a trough with Small / Normal /
  Large / Larger. A click applies at once, so it needs no buffer, field or Save
  path. Put it in Appearance (warp-notes keeps it under General in
  `ui/settings.rs`; Warp Station and warp-agent put it under Appearance). The
  palette picker sits beside it.
- **Other running apps do not follow live.** They read the file at their next
  start. That is the owner's decision: do not add a file watcher.
- **`adopt_text_size(legacy)`** seeds the file once from an app's old setting.
  A new app passes `None`. Never call `set_font_scale` from an app, and never
  add a per-app text size.
- **`follow_ui_scale`'s callback** re-runs the kit theme. An app holding a
  `FontTokens` snapshot re-reads `active_tokens()` there too (warp-agent's
  retheme in `main.rs` refreshes both `store.fonts` and `store.accent`).
- **The desktop factor** belongs to core: a `gsettings monitor` child killed
  from `on_app_quit`, polled from the main thread because this gpui rev does not
  wake foreground tasks from other threads. Only Linux with gsettings gets it,
  and elsewhere the desktop factor stays 1.0.

`~/.warp/ui.json` holds `schema_version`, `text_size` and `palette`. Both
settings are additive: a file that lacks one keeps the other, and a writer
must not drop the key it does not own. Writes go through the platform kit's
`SharedDoc` (sidecar lock, atomic rename), so two apps saving at once do not
lose each other's key. Reduced motion is **not** in this file; each app stores
its own switch.

## Startup

Every GPUI app runs one sequence before its first window, from
`warpui_kit_core::bootstrap::init(cx, legacy_text_size, reduce_motion, retheme)`:

1. Seed the component theme with the bundled families (`fonts::resolve_fonts`
   has already loaded them), so gpui-component's first theme pass does not
   probe the platform default. `gpui_kit::init(cx)` runs next; the bootstrap
   then restores the registry's real default light/dark theme configs and
   re-applies the light one.
2. `adopt_text_size(legacy_text_size)` and `adopt_palette(None)`, both reading
   the shared `~/.warp/ui.json`.
3. `follow_palette`: installs the hook that re-runs `retheme` and refreshes
   every window after a switch.
4. `retheme(cx)` once before anything draws; this is the app's
   `theme::apply_kit_theme`.
5. `follow_ui_scale`: reads the desktop factor (re-running `retheme` when it is
   not 1.0) and installs the gsettings monitor.
6. `motion::set_reduced(reduce_motion || motion::system_prefers_reduced())`.

`legacy_text_size` is the app's old `font_scale` setting (`Option<&str>`); it
seeds the shared file on the first run and is ignored after that. A new app
passes `None, false`. Bind app keybindings *after* this call, so they win ties
against the bindings `gpui_kit::init` installs. An app that keeps a
`FontTokens` snapshot or an `AccentColors` in its store re-derives them inside
`retheme` before re-mapping the kit; warp-agent does both in `main.rs`, the
other two just call `theme::apply_kit_theme`.

## Motion

Motion is short, and only ever opacity or a transform. It says that something
changed or that work is running; it never decorates. `motion.rs` owns the
durations: `FAST` 120 ms (hover and press), `BASE` 180 ms (entrances, switches,
toasts, dialogs), `SPIN` 800 ms, `PROGRESS` 1200 ms.

- `spinner(id, path, size, color)` turns a glyph; always pair it with a word.
- `enter(id, element)`, `pop(id, glyph)`, `progress_line(id, color)` and
  `grow_mark(id, color)` cover the family's entrances and running marks.
- `set_reduced(on)` turns all of it off, spinners included; the busy words stay,
  so nothing depends on movement. Call `cx.refresh_windows()` after a runtime
  change.
- The bootstrap seeds `reduced || system_prefers_reduced()` (gsettings
  `enable-animations` on Linux, `MinAnimate` on Windows). Each GPUI app has a
  Reduce motion switch in Appearance and stores it in its own settings.

### Where it shows

Motion is a state signal, so one state shows at three levels and the levels
must agree:

1. **The object.** The row that is working animates: a repo row spins and
   names its git job, a chat row spins, a running tool's title line carries the
   spinner and its word. A row that is only *near* running work does not.
2. **Its head.** The pane or tile says the same thing in its title row — the
   same spinner and word where the head has room (the chat head's `Running`), a
   list head's `Loading…`, the detail head's progress line. The head is what
   stays visible when the row is scrolled away or the tab is in the background.
3. **The window.** When the window has work running, the title bar carries one
   activity chip for it (spinner, count, word), and the OS window title
   carries the same summary as plain text (`2 running — Warp Agent`). Both
   change on the same state change and both drop the indicator when the window
   is idle.

- **Never motion alone.** Every spinner has a word beside it, an accessible
  name on the animated element, and a tooltip naming what runs. Reduced motion
  keeps the glyph and the word; it only stops the turn.
- **The OS title states, it does not move.** The in-app head may carry the same
  spinner as its row, but the OS window title is a string: it carries the word
  and count, never a frame animation.
- **The chip is the panel's trigger.** A press on the activity chip lists every
  live job in the order it started, with the repository, folder or pass it
  belongs to; the last job landing closes the panel. The panel reads the same
  list the chip counts (`Store::running_jobs`), so the two cannot disagree.
  A single-job window skips the panel: its chip states the pass (spinner,
  phase word, clock) and the window itself is that job's detail.
- **A title does not invent work.** It repeats a count the app already has
  (`Store::activity`, the tile's `running`) and shows nothing at zero. One
  live job names itself (`Generating alpha`); several count (`2 running`).
  A paused-but-not-idle state may keep the words in the OS title while the
  chip drops (paused is not work to spin over) — for example, `Paused 12:34`.

## Controls

The shapes the family repeats. Copy the numbers, since they come from the
mockup, and use the shared helper where one exists.

- **Radius:** controls 6, panels and menus 8, dialogs 10.
- **Card:** `panel()`, `.border_1()`, `hairline()`, `.rounded_lg()`.
- **Popover:** `controls::popover_card()` — `popup()`, `line_strong()` edge,
  8px radius, `.shadow_lg()`. A menu row is 32 high inside 4 padding, 14/500,
  with its icon at 16 and any keycap right-aligned. `controls::menu_row` takes
  that key as an `Option<SharedString>` and prints it, so a row never invents
  a shortcut the app does not answer to; `controls::popup_menu_item` is the
  same row for a `PopupMenu` item that runs through `on_click` (the kit's
  read-only menus, a host's own rows), where `gpui-component` only prints a
  key for action-bound items. warp-agent uses the helpers; Warp Station still
  draws its own menu chrome.
- **A menu that can only say "no" is not a menu.** A picker whose list is
  empty opens on an explanation of the empty state (a quiet title and a
  `font_meta` line naming what would put something in it), not on its own
  deselect row. The deselect row stays only while it has something to let go
  of, so a list with content reads as before and an empty one never offers a
  row that can do nothing. Warp Station's tag menu is the first user.
- **A menu groups by what it ranks.** When a picker carries the design's modes
  plus the app's own, the design's run comes first and the app's run follows a
  `hairline()` rule inside the 4 padding. The separator is the whole mechanism:
  no submenu, no second heading, no mode hidden.
- **Dialog:** the scrim card every app draws for a blocking surface —
  `popup()`, `line_strong()` edge, 10px radius, one shadow. The header is 44
  high with the title at `font_brand` 15/600 and a quiet close; the footer
  holds the one filled primary. Its actions take the **control height** (34,
  6 radius), not an older compact metric: a 26px button beside the 36px field
  and the 34px kit buttons made the same card carry three heights. Notes'
  prompt, quick open, shortcut sheet and Trash are this same card.
- **Primary action:** one to a surface. Fill with `.bg(accent())` and
  `.text_color(on_accent())`. The filled primary dims to 0.9 on hover in every
  app, including Warp Station's split and hand-built primaries. The **fill**
  marks it primary — every button label is `MEDIUM` at `font_control`, the same
  as the chip beside it. A semibold primary read as a taller control next to a
  medium chip (the About head's `Release notes` / `Copy version` pair), so the
  family keeps one button weight.
- **Ghost action:** `ghost_bg()` / `ghost_border()` (station) read the live
  ramp; `GHOST_BORDER_HOVER` is still a Copper constant on the dialogs'
  secondary hover edge.
- **Panel toggle:** the title bar's list/sidebar verb shows the pane's state in
  its **fill**, not in an arrow, and every app ships the same bytes:
  `panel-left-on` (the left column solid) while the pane is shown,
  `panel-left-off` (outline only) while it is hidden; a right-hand pane mirrors
  them (`panel-right-on` / `panel-right-off`). The 24-box glyph is the family
  rect (`3..21`, radius 2), a divider at `x = 9` (right: `15`), and the fill is
  a 5-wide column inside it, so state reads at 16 px. The chevrons the pair
  used to carry read as "push this way", an action, and the two looked alike in
  a still screenshot. The accessible name still flips (`Hide list` / `Show
  list`).
- **Head menu:** a menu drops from the button that opened it. The trigger's
  bounds are captured at prepaint and an `anchored` layer puts the card at its
  bottom-right, 6 below the edge — never a fixed offset from the pane or the
  row, which put the pull-request head's menu over its own buttons. It rides a
  pane-sized catcher (`.occlude()`, a mouse-down that closes it), so a press
  anywhere else takes it down; its items sit above the catcher and keep
  working, and the trigger closes the menu by hitting the catcher instead of
  toggling it straight back open. Warp Station's pull-request head menus
  (`ui::pull_request::menu_layer`) are this one.
- **Title bar:** one shape in all six windows, assembled from the kit's
  shapes rather than by hand. `[glyph] [wordmark] │ [siblings] … [icons] │
  [minimize] [zoom] [close]`, and the cluster ends at the window edge.
  1. **Lockup.** `about::glyph(id, icon_large(), accent_ink())` — the app's
     mark bare, with **no** `brand_ground()` tile — then
     `shell::wordmark(id)`: `warp` in `text()` and the app's word in
     `accent_ink()`, one lowercase token with no hyphen (`warpstation`,
     `warpflow`). The word comes from `AppId::key()`, never a
     literal, so a bar cannot name an app it is not. The About screen keeps
     its two-tone tiled marks; only the bar is bare. A repository-scoped Notes
     bar drops the wordmark but keeps the mark: the scope chip, the up verb and
     the family row together need that width at the 1180 window.
  2. **Family row.** `shell::family_links(current, show_tooltips)` draws every
     windowed sibling in suite order (`station`, `agent`, `notes`, `flow`,
     `scribe`), minus the app drawing the bar. SnapIt is hosted and
     has no window, so it is not a link. `family_links_with` adds an
     availability filter and a caller-owned launch action for an app that gates
     or routes a sibling itself (Warp Station does this for Agent and Notes).
  3. **Rules.** Three `shell::bar_separator()`s: after the wordmark, before the
     right-hand icons, and between the icons and the window cluster.
  4. **Flush cluster.** `shell::window_cluster()`, box to box with no gap, and
     cancelling the bar's right inset so the close control's hover block
     reaches the window edge. The bar keeps **symmetric** 14 padding: two
     `flex_1` columns split the free space evenly, so a field between them lands
     on the window's centre line, and equal padding is the only inset that
     preserves that. An asymmetric inset leaves the field off centre by half the
     difference, and padding on one column instead of the bar widens it past its
     sibling — both measured, both fail `search_probe`'s 2px assertion. The
     cluster's negative margin is what lets "close is flush right" and "the
     field is dead centre" hold at once; they differ by exactly one inset.
  5. **No shortcuts control.** The keyboard sheet opens on `?` and `Ctrl+/`;
     the bar does not carry a button for it. The panel toggle stays.

  Two facts that look like bugs and are not:

  - **The OS title keeps Title Case.** The bar reads `warpstation` while the
    taskbar and compositor title read `Warp Station` (`activity::activity_title`).
    The wordmark is a lockup; the OS title is a sentence read in a window list.
  - **A control that cannot act is not drawn.** `zoom` is absent on a floating
    Wayland surface (a floating surface has no maximize state — see
    `shell::zoom_control`), and `minimize` is absent on Hyprland, where the
    compositor owns window state and the press has nothing to do
    (`shell::minimize_control_visible`). Hyprland detection reads
    `HYPRLAND_INSTANCE_SIGNATURE`, falls back to a `hypr/` signature directory
    under the runtime dir — the variable is absent outside a login shell — and
    honours a `WARP_HYPRLAND=1|0` seam so a probe states its session instead of
    inheriting the machine's.
- **Flow strip:** the branch's `Create PR → Merge → Pipeline → Result` path,
  as the detail pane's **first band, above the repo name**, so every tab reads
  the same branch state; it used to sit inside Changes, below the tabs and the
  branch toolbar, where it pushed that tab's body down and left the other tabs
  without it. The band fills `well()` (the window's darkest step), takes 8
  padding (6 compact) over the head's `DETAIL_PADDING`, and closes with a
  `hairline()` rule. Four chips, 46 high (34 when compact), 12 padding, a 20
  badge circle (18), a 10 gap to the label column; the label is `font_control`
  14/500, the detail `font_meta` 13, both at `line_height(relative(1.25))`
  with a 3 gap — at the default 1.6 line height the two lines measured 45.5
  and overflowed the old 40 chip. Steps are 16-long 1px connectors with an
  8 gap.
- **Head icon verb:** `controls::icon_button()` — 34 square on `panel()`,
  `line_strong()` edge, `raised()` hover, glyph as the child. Warp Station's
  detail head (`head_icon`) and warp-notes' note head (`…`) are this one.
  The list heads' smaller quiet verbs are theirs, not this shape.
- **Compact icon verb:** 26 square, 6 radius, `icon_small` 16, quiet hover.
  Notes' list-head verbs and Station's diff header use this tier. Dense row
  and tab verbs are 22–24 with `icon_tiny` 14.
- **Segmented control:** a trough 34 to 36 high, padding 3, radius 8, on
  `well()` (the shared pickers add a `hairline()` or `line()` edge); segments 28
  to 30 high, radius 6, `font_row_meta`, active on `raised()` with `text()`, the
  rest `text_muted()`/`text_dim()` and `text()` on hover. `settings::segmented`
  and `text_size_control`/`palette_control` are the 34/28 ones; Warp Station's
  36/30 `segment_row`/`segment` in `ui/repos.rs` is the list's. warp-notes'
  list scope (`All` / `Pinned`) uses the shared 34/28 control rather than a
  copy of station's private pair; its counts ride in the segment labels.
- **Settings rows:** `settings::{row, row_with_desc, stack_row, switch_row,
  switch_row_with_desc, subhead, rows}` — a 60-high row, label and optional
  description left, control right, `border_light()` rule between rows, no card
  around them. Switches use the kit's 36×20 `Switch`. A section's first block
  runs under the section title and `subhead` marks each topic after it; the
  rows a switch masters stay on screen, indented under it, and dim while it is
  off — never removed.
- **Nested scrollers:** a scroller inside another (a fold in the chat
  transcript, a menu over a list) takes the wheel itself while it has content
  left and lets the step chain out only when it is hard against the edge in
  that direction. GPUI hands one wheel event to every scrollable hitbox under
  the pointer, so without this the outer one moves on the same tick.
  `scroll::consume_wheel` is that rule — call it from the nested element's
  `.on_scroll`, tracked by its own `ScrollHandle`; `fold_body(id, &handle)`
  already does. Do not share one handle between two folds: their offsets
  would move together.
- **Keycap:** `field::kbd()` — 20 high, 4px radius, `line_strong()` edge,
  `font_mono_meta`; station's draw call is the same shape.
- **Search field:** `search_bg()` is `well()`, `search_border()` is
  `hairline()`; the `SEARCH_*` constants are the Copper reference.
- **Accessibility:** every hand-rolled control goes through `A11y`
  (`.a11y_button`, `.a11y_toggle`, `.a11y_tab`), plus a `debug_selector` so a
  probe can find it.

Adoption of the shared helpers is partial: `field`, `settings`, `motion` and
`popover_card` are used by all three apps, and `controls::icon_button` by Warp
Station and warp-notes. `controls::button` is warp-agent's; `menu_row` takes no
debug selector, so warp-notes and Warp Station keep their menu rows local while
their probes click selectors, and the list heads still draw their own rows.
Use the core helper for new code rather than adding another copy.

## Text editing

- **Editable fields** are `field::{text, mono, area, mono_area, custom}` over
  `gpui_kit::component::input::{Input, Textarea}`. Do not build a raw input or
  a second text box: the field owns the surface, the kit widget owns editing.
- **Editing is the widget's.** Drag, double-click (word), triple-click (line),
  shift-click, the selection keys, and Ctrl/Cmd+A/C/X/V come from the widget.
  Right-click opens Cut / Copy / Paste / Select all: a native OS menu on
  Windows and macOS, and a drawn `PopupMenu` fallback on Linux through
  `gpui_base::Root` (which `gpui_kit::open_window` mounts). Keep
  `gpui_kit::init` in `bootstrap::init`; it installs the overlay the fallback
  needs.
- **Read-only selectable text** — the diff body, a PR comment, a transcript
  message — selects through the window's `TextSelectionLayer` instead. Give it
  the Copy menu: install `text_menu::install(cx)` once before the first frame,
  render the returned `TextMenuAnchor` at the root, and wrap the surface in
  `text_menu::attach(id, element, text_menu::focus(cx), copy_keys)`. The menu
  is drawn by GPUI, so it matches the family on every platform. `copy_keys` is
  the key the host answers for the selection ("Ctrl C"), shown at the row's
  right edge — or `None` when the host binds none, so the row prints nothing.
- **The markdown editor** (`warpui-kit-markdown`) owns its own menu (Cut /
  Copy as text / Copy as Markdown / Paste / Select all, then Bold / Italic /
  Link / Task / Delete line while editing; Copy as text / Copy as Markdown /
  Select all read-only). The editable rows are the editor's
  own actions, so their keycaps come from its keybindings; a read-only host
  passes the copy keys it answers for through `LiveEditor::menu_keys`, since
  that surface takes no focus. Do not wrap a `LiveEditor` in `text_menu`; it
  would open two menus.
- **Keyboard copy** of a read-only selection is the host's. Neither surface
  takes focus, so Ctrl/Cmd+C never dispatches to it: the window's key handler
  copies the window selection (`TextSelection::selected_text`) or the
  document's (`read_only_selection_text`), and leaves the key alone while an
  `Input` context owns it (Warp Station's `MainWindow` is the reference).
- **Masked, read-only and disabled** states are the widget's to enforce. A
  masked field must not put its value on the clipboard through either the
  keyboard shortcut or the menu; a bump of `gpui-kit` gets the probe in
  `kits/warpui-kit-core/tests/text_editing_probe.rs` first.

## Text surfaces

Two kinds of text. The line is what the surface *is*, not how long it is.

- **Content** is prose the user reads or writes: a chat message, reasoning,
  tool output, a question, a note, a README or summary, a PR or issue body, a
  license. It renders as markdown through `warpui-kit-markdown` — the
  read-only viewer (`read_only_document` / `render_read_only_*`) where the
  user never edits, the live editor where they do (warp-notes). A surface
  where one editor per item is the wrong cost — a volatile list of small
  comments, a streaming tool payload — may use `TextView` instead, and then
  keeps `text_menu`. Selection, links and highlighted code stay either way.
- **The named `TextView` exceptions.** warp-agent's transcript is the current
  set, and both are deliberate:
  - **Tool details** (plain payloads; a payload that parses as JSON goes to
    the diff kit's code renderer) is sanctioned by the wrong-cost rule above:
    up to three volatile, possibly streaming payloads per tool, where one
    editor each is the wrong cost.
  - **System note** is a status by role (Labels) that keeps the content path so
    its text, notably error text, stays selectable and copyable; a real-view
    probe covers that Copy menu. Do not give a note an editor by accident.
  - **Warp Station's PR and Azure pull bodies and comments** take the
    wrong-cost rule above: the thread is a volatile list of small remote
    comments, and one editor each is the wrong cost. They are the one place
    that path is fed text this app did not author, so every `TextView::markdown`
    there goes through `ui/markdown.rs::text_view_markdown`, which asks
    `warpui_kit_markdown::renders_as_markdown` first and falls back to plain
    prose — a parser panic inside gpui's layout would take the window down. A
    unit test in that file pins the input the parser cannot parse.

  The transcript's other content surfaces — assistant text, the user message,
  reasoning, and a question's text and resolution — use the read-only
  `LiveEditor`. The kit's `host_menu` hook appends an item's own actions after
  Copy as text / Copy as Markdown / Select all (the user message's Edit in
  input / Re-prompt / Fork), and
  `LiveEditorState::apply_streamed` feeds a streaming surface while keeping
  the reader's selection and scroll (reasoning). The per-surface decisions
  live beside `text_view` in warp-agent's `src/ui/markdown.rs`.
- **Labels** are fixed UI vocabulary: buttons, menu rows, tabs, list-row
  titles, field labels, section heads, tool names, statuses, counts. They are
  plain `div`/`SharedString` text, never markdown, never an editor, never a
  selection menu. Emphasis comes from `font_weight` and the palette, not from
  markup.

Rules that follow:

- **An exception names its constraint and has a probe.** A content surface
  that stays on `TextView` states the exact interaction an editor would lose,
  and a real-view probe covers that interaction today (warp-agent's
  `tests/text_surfaces_probe.rs` covers the tool-details guard, the system
  note's Copy menu, the user message's host menu and a streamed reasoning
  selection). "It was easier" is not a reason.
- **The context menu belongs to the surface.** A `LiveEditor` owns its menu
  (Cut/Copy as text/Copy as Markdown/Paste/Select all while editing, Copy as
  text/Copy as Markdown/Select all read-only); do not wrap it in `text_menu`.
  A host appends its own rows to a read-only editor's
  menu through `LiveEditor::host_menu`. A `TextView` or diff body takes
  `text_menu::attach(…, text_menu::focus(cx), copy_keys)`. A label takes the
  row's action menu (pin, rename, delete), not a Copy menu.
- **An item's own actions extend the text menu, they do not replace it.** A
  chat bubble may add Edit/Reprompt/Fork, but Copy as text, Copy as Markdown
  and Select all stay for a selection inside it, and Ctrl/Cmd+C copies the
  selection as text.
- **A one-line clamp is still content.** `max_lines(1)` is layout; a tool's
  output is content even when it is clamped. A tool's *title* is a label and
  stays plain text.
- **No parser may take the window down.** A text the markdown parser cannot
  handle falls back to plain prose (warp-agent's `text_view` guard), never to a
  panic and never to a label. In warp-agent the guard is mandatory for every
  surface that stays on `TextView`; it is not a reason to keep one there,
  because the kit viewer's line-based parser does not have that failure mode.

## Keyboard navigation

Keys belong to the surface that has focus. A window may hold several lists;
each has its own cursor, and only the focused one moves. There is no
window-wide list cursor and no window-level arrow handler.

- **A list is a focusable pane.** Give it its own `FocusHandle`,
  `.track_focus(&handle)` on the list element, and handle keys in that
  element's `.on_key_down`. A click on a row or on the pane focuses it. Do not
  put the handler on the window: it would take arrows from the editor, the
  composer and the search field.
- **One cursor per list.** `Up`/`Down` step it, `Home`/`End` go to the ends,
  `PageUp`/`PageDown` move by a page, `Enter` opens or activates, `Left`/`Right`
  collapse and expand in a tree. The cursor scrolls into view on every move.
  Notes' `handle_tree_key` / `move_tree_cursor` is the reference key map; a new
  list copies the map, not the tree's path logic.
- **Cursor and selection are different.** The cursor is the keyboard's
  position; the open/active row keeps its accent edge and may differ (notes
  previews on click, opens on `Enter`). The cursor carries the focus emphasis
  only while its pane is focused; an unfocused list may keep it as a quiet
  marker, so two lists never look armed at once.
- **Fields and editors win.** With a text field, the composer or the markdown
  editor focused, arrows move the caret/selection and never reach a list. That
  is why the list handler lives on the list.
- **Global keys stay global.** Quick open, search, palette and app shortcuts
  stay on the window context. A list claims `Enter`, `Space`, `Delete` and
  `F2` only while focused, plus `Shift+F10` for its row menu.
- **Pane moves cross lists, never wrap.** `warpui_kit_core::pane_nav` maps
  `Left`/`Right` and `Tab`/`Shift+Tab` to the list beside the focused one.
  The host clears the order at the top of its render and each view registers
  its list only while it draws it, so a pane that is off screen (a stacked
  detail, a clean tree with no file column) is not a stop and the rightmost
  list goes nowhere. A tree's folder rows keep `Left`/`Right` for
  collapse/expand; a list that is also a pane (Warp Station's Changes files)
  keeps the arrow pane move on its file rows, and a whole-surface tree
  (notes) opts into `Tab` alone.
- **Every app lists its keys.** The sheet is
  `warpui_kit_core::shortcuts::dialog` with the app's own groups; the app
  opens it (`?` and `Ctrl+/` are the family habit) and moves focus onto the
  card, so a list cannot move its cursor under it. Rows come from the same
  source the handlers use where the set is dynamic (Warp Station's launcher
  rows), not from a second hand-written map.
- **The cursor is accessible.** Rows carry `a11y_tree_item`/`aria_selected`
  and the list exposes a name, so a probe can move the cursor without a
  pointer.

## Resizable columns

Every list column carries a drag bar on its right edge: a 6 px strip over the
list's hairline, with the column-resize cursor and a hover rule. A drag moves
the column between its bounds and the drop writes the width; the diff beside
it takes the rest. A column that is stacked above its detail — the narrow
Files band, a one-column workbench — has no bar, because there is nothing to
drag against.

- **One shape.** The panes and the list width come from `warpui-kit-core`; the
  drag bar and the row that reads the pointer live in the host's
  `ui/resize.rs` (Warp Station's today). A new list uses that shape instead of
  hand-rolling a handle, cursor and bounds.
- **One width per column, clamped.** The column names its default and bounds
  once (Warp Station's `store::Pane`), and every reader goes through the same
  clamp, so a saved or hand-edited width can never starve the diff.
- **The width is user state.** The page list is the family's `list_width`;
  Warp Station's workbench columns share `settings.layout.pane_widths`. A drag
  stays in memory and the drop persists it, so a missed save never stalls a
  drag.
- **Pointer only.** The bar is a pointer affordance; the keyboard crosses
  lists with `pane_nav`, and a list's own keys stay on the list. Do not add a
  resize chord.

## File trees

A file list that shows changed files groups them under the folders their paths
share. The tree is synthesized from the changed paths only: it is a view of a
change, never a repository explorer, and an untouched file has no row.

- **One row per chain.** A run of folders that each hold one child folder
  becomes one row (`src/ui`), so a deep path does not cost a row per segment.
  Folders sort before files, both case-insensitive by name.
- **A folder row is a control, not a file.** It carries a chevron, the compact
  name and the changed-file count, and it is a `TreeItem` with its expanded
  state in the accessibility tree. It is a cursor stop, never the diff's
  selection: folding it, or pressing it, leaves the diff pane on its file.
- **Keys stay with the row kind.** `Left`/`Right` fold and unfold on a folder
  row (then step to the parent or the first child) and `Enter` toggles it; on
  a file row the arrows keep the pane move. `Up`/`Down`/`Home`/`End`/page keys
  walk every visible row, folders included.
- **Folds are session state**, cleared when the repository or the commit
  changes. Nothing about a fold is written to disk.
- **One switch.** `files.tree_view` (default on) chooses the tree, or the flat
  list with the directory beside the name, for every file list at once. Each
  Files head whose list follows the switch — Changes, the History commit rail,
  the stash sheet and the PR/Azure Files rails — carries the toggle; diff
  headers carry none.
- **The rails are read-only.** The History commit rail and the PR/Azure Files
  rails draw the same rows without verbs.

## The About screen

Every GPUI app carries **About above Settings** at the bottom of the rail, and
every one of them draws the same screen from `warpui_kit_core::about`:

- the suite table (`about::SUITE`) is the family order: Warp Station, Warp
  Agent, Warp Notes, Warp Flow, SnapIt and Warp Scribe. A new
  app appends its `AppId` variant, row, mark/glyph and licence there; the About
  list reads that order, and a titlebar's family row keeps the same relative
  order for the siblings it can launch;
- the list holds only the members the suite app registry (`~/.warp/apps.json`)
  names and that answer `--version`, each row with that binary's own version;
  the row for the app you are in carries a `This app` tag;
- the detail is a hero (mark, channel tag, tagline, Repository / Changelog /
  Report an issue), a **Build** card (version, commit, channel, released on the
  running app, runtime) and a **Legal** card carrying the selected member's own
  licence and copyright — `GPL-3.0` for the six GPL apps, `MIT` for Warp
  Scribe — plus `View license`; the colophon under the list repeats the
  selected app's copyright and licence, so no screen calls Warp Scribe
  GPL-3.0;
- the detail owns one filled primary: `Release notes` on the current app,
  `Open <app>` on a sibling, and `Open controls` (Station) or `Open Station`
  (a sibling) for SnapIt. SnapIt's row appears only when the registry names
  its binary, which off Windows means never, and it has no primary there;
- `Copy version` writes the selected member's line,
  `Warp Station 0.1.8 (d904edc) · dev` — one line, the format support asks for.

The scan that fills the list runs a process per sibling, so it never runs in
render: the app seeds the list with `about::current_member(..)` (no process
probe) so its own row and the primary draw on the first frame, starts
`about::detect_installed` once on the background executor, and assigns the
members when they land. Opening About again shows the list it already has; a
re-probe on every rail click would freeze the window behind a slow sibling.

The marks are monochrome `currentColor` SVGs in
`kits/warpui-kit-core/assets/marks/`, drawn as two stacked shapes because GPUI
tints a whole SVG with one colour. The kit paints them with the fixed Grafit
Ters 14 brand pair — chalk `MARK_LEAD` on the lead shape and Electric Blue
`#2878F0` (`MARK_SECOND`) on the second — on the family's own `BRAND_GROUND`
(`#141517`) tile. They are deliberately not the live accent: the mark is the
family's, so it reads the same in every app and under every palette. Build
facts come from each app's `build.rs` calling `kits/warpui-kit-build`, which
stamps the package version and the exported `WARP_SUITE_*` variables; a
sibling's facts come from its own `--version` line. A plain `cargo run`
reports `dev` rather than pretending to be a release.
`docs/agents/versioning.md` owns the rules. `View license` opens the app's own
licence text in a modal, embedded at build time and rendered through
`warpui_kit_markdown`'s read-only document viewer — GPL-3.0 for the six GPL
apps, MIT for Warp Scribe; the app passes its own title and text to
`about::license_dialog`, so the licence reads as prose, at the family's type,
selectable, and ships with the binary while the MIT kit carries none of it.
Warp Scribe's Studio Mic adds `marks/scribe.svg`, `marks/scribe-second.svg`
and the merged `glyphs/scribe.svg`; its row and `AppId::Scribe` (`scribe`,
binary `warp-scribe`, MIT) render like the other six.

The per-app facts live on each `SuiteApp` row (`license`, `copyright`), and
the About detail and colophon read the selected row. `about::LICENSE`
(`GPL-3.0`) and `about::COPYRIGHT` remain the GPL-3.0 defaults for existing
callers outside About (and for the Windows resource block), not the source of
the on-screen label.

SnapIt has no window of its own. It is a row on the other apps' screens, its
`-V` prints the same version line, and Station's Tools › SnapIt page repeats
the version the row promises.

## Where a change goes

- A new color or tone: `palette.rs` — add it to `Ramp` (with a value in all five
  presets) and a reader if it is part of the live surface system, or to the
  fixed semantic block if it means one thing. Update the contrast test.
- A new size: `fonts.rs`, and only if no existing step fits.
- A new shared shape: `warpui-kit-core` (see `kits/README.md`), not an app —
  `controls.rs` for a button/menu, `field.rs` for a field, `settings.rs` for a
  settings row, `about.rs` for anything the About screen shows, `motion.rs` for
  anything that moves.
- A new list or text surface: settle content vs label first
  (`## Text surfaces`), then give the list its own focus and key handler
  (`## Keyboard navigation`).
- Startup, text size or palette plumbing: `bootstrap.rs` / `scale.rs`.
- App-only layout constants: the app's `theme.rs`.
