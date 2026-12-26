//! The live editor's pure editing commands: each takes the text and selection
//! and returns the text and selection after the command, so its behavior is
//! testable without a window. The expected results in the tests are what
//! Obsidian's live preview does for the same keystroke.

use super::format::Format;
use crate::live::{
    self, LiveBlockKind, LiveDocument, LiveLine, LiveLineKind, MarkdownLiveKind, Property,
    TableAlign,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// One tab stop; a Tab key indents with a real tab, like Obsidian's default.
const TAB_COLUMNS: usize = 4;

/// Bracket-like pairs closed automatically: (open, close).
const PAIRS: [(char, char); 8] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
    ('*', '*'),
    ('_', '_'),
];

/// Characters that wrap a selection without pairing at a bare caret.
const WRAP_ONLY: [char; 3] = ['~', '=', '$'];

/// Closing characters a new pair may be typed in front of.
const CLOSE_BEFORE: &str = ")]}:;>";

/// The narrowest a formatted table column gets, Obsidian's `---`.
const MIN_TABLE_COLUMN: usize = 3;

/// How a list property's items are indented when this editor writes them.
const ITEM_PREFIX: &str = "  - ";

/// A selection as byte offsets: `head` is the moving end, the caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub const fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
        }
    }

    pub const fn is_caret(self) -> bool {
        self.anchor == self.head
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    fn map(self, f: impl Fn(usize) -> usize) -> Self {
        Self {
            anchor: f(self.anchor),
            head: f(self.head),
        }
    }
}

/// What an editing command leaves behind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub text: String,
    pub selection: Selection,
    /// Offset of a closer the command typed itself, which the same character
    /// typed again steps over instead of doubling.
    pub closed: Option<usize>,
}

impl Change {
    fn new(text: String, selection: Selection) -> Self {
        Self {
            text,
            selection,
            closed: None,
        }
    }

    fn replace(text: &str, range: Range<usize>, with: &str, caret: usize) -> Self {
        Self::new(
            format!("{}{with}{}", &text[..range.start], &text[range.end..]),
            Selection::caret(caret),
        )
    }
}

fn splice(text: &str, range: Range<usize>, with: &str) -> String {
    format!("{}{with}{}", &text[..range.start], &text[range.end..])
}

/// The line prefix a new line under `line` repeats, plus what it means for
/// the item the caret is on.
struct Continuation {
    /// `> ` in front of everything.
    quote: String,
    indent: String,
    marker: String,
    /// Where the line's own text starts.
    content: usize,
}

fn list_continuation(text: &str, line: &LiveLine) -> Option<Continuation> {
    let LiveLineKind::List(item) = &line.kind else {
        return None;
    };
    let quote_end = line
        .quote
        .as_ref()
        .map_or(line.range.start, |q| q.range.end);
    let marker = text[item.marker.clone()].trim_end();
    let separator = &text[marker.len() + item.marker.start..item.marker.end];
    let next = match item.number {
        Some(number) => {
            let delimiter = &marker[marker.len() - 1..];
            format!("{}{delimiter}", number + 1)
        }
        None => marker.to_string(),
    };
    let task = if item.task.is_some() { "[ ] " } else { "" };
    Some(Continuation {
        quote: text[line.range.start..quote_end].to_string(),
        indent: text[quote_end..item.marker.start].to_string(),
        marker: format!("{next}{separator}{task}"),
        content: item.content_start().min(line.range.end),
    })
}

/// The Enter key. Lists and quotes continue, an empty item ends them,
/// everything else is a newline that keeps the line's indent.
pub fn enter(text: &str, selection: Selection) -> Change {
    let range = selection.range();
    let doc = live::parse_document(text);
    let line = &doc.lines[doc.line_at(range.start)];

    if let Some(list) = list_continuation(text, line)
        && range.start >= list.content
    {
        let empty = list.content >= line.range.end && selection.is_caret();
        if empty {
            let quote_end = line.range.start + list.quote.len();
            if list.indent.is_empty() {
                // an empty top-level item clears its marker
                return Change::replace(text, quote_end..line.range.end, "", quote_end);
            }
            // an empty nested item moves up a level
            let outdented = outdent_prefix(&list.indent);
            let marker_start = quote_end + list.indent.len();
            let caret = line.range.end - (list.indent.len() - outdented.len());
            let change = Change::replace(text, quote_end..marker_start, &outdented, caret);
            return renumber(change, doc.line_at(range.start));
        }
        let insert = format!("\n{}{}{}", list.quote, list.indent, list.marker);
        let caret = range.start + insert.len();
        let change = Change::replace(text, range, &insert, caret);
        return renumber(change, doc.line_at(selection.range().start) + 1);
    }

    if let Some(quote) = &line.quote
        && !matches!(line.kind, LiveLineKind::List(_))
    {
        if line.range.end == quote.range.end && selection.is_caret() {
            // an empty quote line ends the quote, leaving a blank line
            return Change::replace(text, line.range.clone(), "\n", line.range.start + 1);
        }
        if range.start >= quote.range.end {
            let insert = format!("\n{}", &text[quote.range.clone()]);
            let caret = range.start + insert.len();
            return Change::replace(text, range, &insert, caret);
        }
    }

    newline(text, range, line)
}

/// A plain newline keeping the indent, dropping spaces right after the caret.
fn newline(text: &str, range: Range<usize>, line: &LiveLine) -> Change {
    let indent = leading_whitespace(&text[line.range.clone()]);
    let keep = indent.len().min(range.start - line.range.start);
    // A selection can span past this line; only spaces on the caret's own
    // line are dropped, never bytes read backwards from a later line.
    let scan_from = range.end.min(line.range.end);
    let skip = text[scan_from..line.range.end]
        .bytes()
        .take_while(|&b| b == b' ')
        .count();
    let insert = format!("\n{}", &indent[..keep]);
    let caret = range.start + insert.len();
    Change::replace(text, range.start..range.end + skip, &insert, caret)
}

/// Shift+Enter: a new line that stays inside the list item or quote.
pub fn soft_break(text: &str, selection: Selection) -> Change {
    let range = selection.range();
    let doc = live::parse_document(text);
    let line = &doc.lines[doc.line_at(range.start)];
    if let Some(list) = list_continuation(text, line)
        && range.start >= list.content
    {
        let content_col = list.content - (line.range.start + list.quote.len() + list.indent.len());
        let insert = format!("\n{}{}{}", list.quote, list.indent, " ".repeat(content_col));
        let caret = range.start + insert.len();
        return Change::replace(text, range, &insert, caret);
    }
    if line.quote.is_some() {
        return enter(text, selection);
    }
    let insert = "\n";
    Change::replace(text, range.clone(), insert, range.start + 1)
}

fn leading_whitespace(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

fn columns(indent: &str) -> usize {
    indent.bytes().fold(0, |column, byte| match byte {
        b'\t' => (column / TAB_COLUMNS + 1) * TAB_COLUMNS,
        _ => column + 1,
    })
}

/// The indent one level shallower, tabs first like `indentString`.
fn outdent_prefix(indent: &str) -> String {
    let target = columns(indent).saturating_sub(TAB_COLUMNS);
    let tabs = "\t".repeat(target / TAB_COLUMNS);
    format!("{tabs}{}", " ".repeat(target % TAB_COLUMNS))
}

/// The lines a line-wise command covers; a selection ending at the very
/// start of a line leaves that line out.
fn selected_lines(doc: &LiveDocument, range: &Range<usize>) -> Range<usize> {
    let first = doc.line_at(range.start);
    let mut last = doc.line_at(range.end);
    if last > first && doc.lines[last].range.start == range.end {
        last -= 1;
    }
    first..last + 1
}

/// Applies `edits` (ascending, non-overlapping) and maps the selection, with
/// an insertion at the selection's own offset pushing it right.
fn apply_edits(text: &str, selection: Selection, edits: &[(Range<usize>, String)]) -> Change {
    let mut out = String::with_capacity(text.len() + edits.len());
    let mut cursor = 0;
    for (range, with) in edits {
        out.push_str(&text[cursor..range.start]);
        out.push_str(with);
        cursor = range.end;
    }
    out.push_str(&text[cursor..]);
    let map = |pos: usize| {
        let mut shifted = pos as isize;
        for (range, with) in edits {
            if range.end <= pos {
                shifted += with.len() as isize - range.len() as isize;
            } else if range.start < pos {
                shifted = (range.start + with.len()).min(pos) as isize;
            }
        }
        shifted as usize
    };
    Change::new(out, selection.map(map))
}

/// The Tab key indents every selected line, wherever the caret is on it.
pub fn indent(text: &str, selection: Selection) -> Change {
    let range = selection.range();
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &range);
    let edits: Vec<_> = doc.lines[lines.clone()]
        .iter()
        .map(|line| (line.range.start..line.range.start, "\t".to_string()))
        .collect();
    let mut change = apply_edits(text, selection, &edits);
    // the new level's numbering starts over under its parent
    if let Some(line) = doc.lines.get(lines.start)
        && let LiveLineKind::List(item) = &line.kind
        && item.number.is_some()
    {
        change = restart_numbering(change, lines.start);
        change = renumber(change, lines.start);
    }
    change
}

/// Shift+Tab: one level off every selected line.
pub fn outdent(text: &str, selection: Selection) -> Change {
    let range = selection.range();
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &range);
    let edits: Vec<_> = doc.lines[lines.clone()]
        .iter()
        .filter_map(|line| {
            let indent = leading_whitespace(&text[line.range.clone()]);
            (!indent.is_empty()).then(|| {
                (
                    line.range.start..line.range.start + indent.len(),
                    outdent_prefix(indent),
                )
            })
        })
        .collect();
    let change = apply_edits(text, selection, &edits);
    match doc.lines.get(lines.start).map(|line| &line.kind) {
        Some(LiveLineKind::List(item)) if item.number.is_some() => renumber(change, lines.start),
        _ => change,
    }
}

/// Sets line `line`'s ordered marker to 1 when nothing precedes it on its
/// level.
fn restart_numbering(change: Change, line: usize) -> Change {
    let doc = live::parse_document(&change.text);
    let Some(LiveLineKind::List(item)) = doc.lines.get(line).map(|l| &l.kind) else {
        return change;
    };
    let level = item.level;
    let has_sibling = doc.lines[..line]
        .iter()
        .rev()
        .find_map(|prev| match &prev.kind {
            LiveLineKind::List(prev) if prev.level == level => Some(true),
            LiveLineKind::List(prev) if prev.level < level => Some(false),
            LiveLineKind::List(_) | LiveLineKind::ListContinuation { .. } => None,
            _ => Some(false),
        });
    if has_sibling == Some(true) {
        return change;
    }
    let digits = item.marker.start
        ..item.marker.start
            + change.text[item.marker.clone()]
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count();
    apply_edits(&change.text, change.selection, &[(digits, "1".to_string())])
}

/// Renumbers the ordered list around `line`: every level counts up from its
/// first item, the way Obsidian keeps a list sequential as items move.
fn renumber(change: Change, line: usize) -> Change {
    let doc = live::parse_document(&change.text);
    let item_line = |ix: usize| -> bool {
        doc.lines.get(ix).is_some_and(|l| {
            matches!(
                l.kind,
                LiveLineKind::List(_) | LiveLineKind::ListContinuation { .. }
            )
        })
    };
    if !item_line(line) {
        return change;
    }
    let mut first = line;
    while first > 0 && item_line(first - 1) {
        first -= 1;
    }
    let mut counters: Vec<Option<u32>> = Vec::new();
    let mut edits = Vec::new();
    let mut ix = first;
    while item_line(ix) {
        if let LiveLineKind::List(item) = &doc.lines[ix].kind {
            let level = usize::from(item.level);
            counters.truncate(level + 1);
            counters.resize(level + 1, None);
            let number = item.number.map(|own| match counters[level] {
                Some(previous) => previous + 1,
                None => own,
            });
            counters[level] = number;
            if let (Some(want), Some(own)) = (number, item.number)
                && want != own
            {
                let digits = change.text[item.marker.clone()]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                edits.push((
                    item.marker.start..item.marker.start + digits,
                    want.to_string(),
                ));
            }
        }
        ix += 1;
    }
    if edits.is_empty() {
        return change;
    }
    apply_edits(&change.text, change.selection, &edits)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// One typed character, when auto-pairing has something to say about it:
/// a selection gets wrapped, an opener gets its closer, a closer the editor
/// typed itself gets stepped over. `None` is a plain insertion.
pub fn type_char(text: &str, selection: Selection, ch: char, closed: &[usize]) -> Option<Change> {
    let range = selection.range();
    let pair = PAIRS.iter().find(|(open, _)| *open == ch).copied();

    if !selection.is_caret() {
        let close = pair
            .map(|(_, close)| close)
            .or_else(|| WRAP_ONLY.contains(&ch).then_some(ch))?;
        let inner = &text[range.clone()];
        let wrapped = format!("{ch}{inner}{close}");
        let shift = ch.len_utf8();
        return Some(Change {
            text: splice(text, range, &wrapped),
            selection: selection.map(|pos| pos + shift),
            closed: Some(selection.range().end + shift),
        });
    }

    let caret = selection.head;
    let next = text[caret..].chars().next();
    // step over a closer the editor typed itself
    if next == Some(ch) && closed.contains(&caret) {
        return Some(Change::new(
            text.to_string(),
            Selection::caret(caret + ch.len_utf8()),
        ));
    }

    // the third backtick of a line opens a fence: its closer comes along
    if ch == '`' {
        let line_start = text[..caret].rfind('\n').map_or(0, |ix| ix + 1);
        if &text[line_start..caret] == "``" && next.is_none_or(|n| n == '\n') {
            return Some(Change::replace(text, caret..caret, "`\n```", caret + 1));
        }
    }

    let (open, close) = pair?;
    if open == close {
        // quote-likes: never right after a word or in front of one, and a
        // second one in a row is closing something, not opening
        let prev = text[..caret].chars().next_back();
        if prev == Some(ch) || prev.is_some_and(is_word_char) || next.is_some_and(is_word_char) {
            return None;
        }
    } else if next.is_some_and(|n| !n.is_whitespace() && !CLOSE_BEFORE.contains(n)) {
        return None;
    }
    let shift = ch.len_utf8();
    Some(Change {
        text: splice(text, range, &format!("{open}{close}")),
        selection: Selection::caret(caret + shift),
        closed: Some(caret + shift),
    })
}

/// The smallest single edit turning `old` into `new`: the replaced range of
/// `old` and the inserted length. Offsets land on char boundaries of both.
pub fn diff(old: &str, new: &str) -> (Range<usize>, usize) {
    let mut prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
        prefix -= 1;
    }
    let mut suffix = old[prefix..]
        .bytes()
        .rev()
        .zip(new[prefix..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(old.len() - suffix) || !new.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }
    (prefix..old.len() - suffix, new.len() - suffix - prefix)
}

/// Moves tracked closers through one edit, dropping the ones it removed.
pub fn map_closed(closed: &mut Vec<usize>, edit: &Range<usize>, inserted: usize) {
    closed.retain_mut(|at| {
        if *at >= edit.end {
            *at = *at - edit.len() + inserted;
            true
        } else {
            *at < edit.start
        }
    });
}

/// Backspace between an empty pair deletes both sides.
pub fn delete_pair(text: &str, selection: Selection) -> Option<Change> {
    if !selection.is_caret() {
        return None;
    }
    let caret = selection.head;
    let before = text[..caret].chars().next_back()?;
    let after = text[caret..].chars().next()?;
    PAIRS
        .iter()
        .any(|&(open, close)| open == before && close == after)
        .then(|| {
            let start = caret - before.len_utf8();
            Change::replace(text, start..caret + after.len_utf8(), "", start)
        })
}

/// The word around `caret`, for commands that act on the word under a bare
/// caret.
fn word_at(text: &str, caret: usize) -> Range<usize> {
    let start = text[..caret]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(caret, |(ix, _)| ix);
    let end = text[caret..]
        .char_indices()
        .take_while(|(_, c)| is_word_char(*c))
        .last()
        .map_or(caret, |(ix, c)| caret + ix + c.len_utf8());
    start..end
}

/// Ctrl+B/Ctrl+I: wraps the selection (or the word under the caret) in
/// `marker`, or unwraps it when `marker` already surrounds it.
pub fn toggle_wrap(text: &str, selection: Selection, marker: &str) -> Change {
    let range = selection.range();

    // an exact selection between the markers, or a caret inside them
    let target = if selection.is_caret() {
        enclosing_wrap(text, selection.head, marker)
    } else {
        let wrapped = text[..range.start].ends_with(marker)
            && text[range.end..].starts_with(marker)
            && !doubled(text, range.start, marker);
        wrapped.then(|| range.clone())
    };
    if let Some(inner) = target {
        let start = inner.start - marker.len();
        let end = inner.end + marker.len();
        let unwrapped = format!("{}{}{}", &text[..start], &text[inner.clone()], &text[end..]);
        return Change::new(
            unwrapped,
            selection.map(|pos| pos.clamp(inner.start, inner.end) - marker.len()),
        );
    }

    let span = if selection.is_caret() {
        word_at(text, selection.head)
    } else {
        range
    };
    let wrapped = format!("{marker}{}{marker}", &text[span.clone()]);
    Change::new(
        splice(text, span, &wrapped),
        selection.map(|pos| pos + marker.len()),
    )
}

/// `*` must not read a `**` as its own marker when toggling italics.
fn doubled(text: &str, start: usize, marker: &str) -> bool {
    marker.len() == 1 && text[..start - marker.len()].ends_with(marker)
}

/// The content between the `marker` pair around `caret` on its line.
fn enclosing_wrap(text: &str, caret: usize, marker: &str) -> Option<Range<usize>> {
    let line_start = text[..caret].rfind('\n').map_or(0, |ix| ix + 1);
    let line_end = text[caret..].find('\n').map_or(text.len(), |ix| caret + ix);
    let before = &text[line_start..caret];
    let after = &text[caret..line_end];
    let open = before.rfind(marker)?;
    let close = after.find(marker)?;
    let inner = line_start + open + marker.len()..caret + close;
    // `**wo|rd**` is no `*…*`: the marker run must be exactly this long
    let run_before = before[..open].ends_with(marker.chars().next()?);
    let run_after = after[close + marker.len()..].starts_with(marker.chars().next()?);
    (!run_before && !run_after).then_some(inner)
}

/// Ctrl+K: `[selection]()` with the caret on the URL, or `[]()` with the
/// caret on the label.
pub fn insert_link(text: &str, selection: Selection) -> Change {
    let range = selection.range();
    if selection.is_caret() {
        return Change::replace(text, range.clone(), "[]()", range.start + 1);
    }
    let link = format!("[{}]()", &text[range.clone()]);
    let caret = range.start + link.len() - 1;
    Change::replace(text, range, &link, caret)
}

// ---- block formats ----------------------------------------------------------

/// One line's block prefixes, measured from the parsed line so a command can
/// strip every competing format at once while keeping its indentation and
/// text.
struct LineBlock<'a> {
    line: &'a LiveLine,
    blank: bool,
    /// The whitespace of a blank line, kept when a marker is inserted.
    blank_text: &'a str,
    /// Where the block markup starts, after any surrounding indentation.
    indent_end: usize,
    /// The first byte of the line's text, past quote, heading, list marker and
    /// task box.
    content_start: usize,
    heading: Option<(u8, Range<usize>)>,
    list: Option<&'a crate::live::ListItem>,
    quote: Option<Range<usize>>,
}

fn line_block<'a>(text: &'a str, line: &'a LiveLine) -> LineBlock<'a> {
    let body = &text[line.range.clone()];
    let blank = body.trim().is_empty();
    let heading = match &line.kind {
        LiveLineKind::Heading { level, marker } => Some((*level, marker.clone())),
        _ => None,
    };
    // a setext heading's marker is empty: its text is ordinary indented text,
    // with the underline on the next line
    let explicit_marker = heading
        .as_ref()
        .filter(|(_, marker)| !marker.is_empty())
        .map(|(_, marker)| marker.clone());
    let list = match &line.kind {
        LiveLineKind::List(item) => Some(item),
        _ => None,
    };
    let quote = line.quote.as_ref().map(|quote| quote.range.clone());
    let leading_ws = body.len() - body.trim_start_matches([' ', '\t']).len();
    let indent_end = if blank {
        line.range.end
    } else if let Some(quote) = &quote {
        quote.start
    } else if let Some(marker) = &explicit_marker {
        marker.start
    } else if let Some(item) = list {
        item.marker.start
    } else {
        line.range.start + leading_ws
    };
    let content_start = if blank {
        line.range.end
    } else if let Some(marker) = &explicit_marker {
        marker.end
    } else if let Some(item) = list {
        item.content_start().min(line.range.end)
    } else {
        let base = line
            .quote
            .as_ref()
            .map_or(line.range.start, |quote| quote.range.end);
        let rest = &text[base..line.range.end];
        base + (rest.len() - rest.trim_start_matches([' ', '\t']).len())
    };
    LineBlock {
        line,
        blank,
        blank_text: if blank { body } else { "" },
        indent_end,
        content_start,
        heading,
        list,
        quote,
    }
}

/// A text replacement; a block command builds its prefix edits and line
/// removals as one ordered list and moves the selection through them.
#[derive(Clone, Debug)]
struct LinePlan {
    replace: Range<usize>,
    with: String,
}

/// Maps `pos` through sorted, non-overlapping plans: before a replacement it
/// stays put, inside or at its end it lands after the inserted text (for a
/// removal, at the removal's start), and after it keeps its distance from the
/// content.
fn map_through_plans(plans: &[LinePlan], pos: usize) -> usize {
    let mut shift: isize = 0;
    for plan in plans {
        if pos < plan.replace.start {
            break;
        }
        if pos <= plan.replace.end {
            return (plan.replace.start as isize + plan.with.len() as isize + shift) as usize;
        }
        shift += plan.with.len() as isize - plan.replace.len() as isize;
    }
    (pos as isize + shift) as usize
}

/// Applies sorted, non-overlapping plans and moves the selection through them.
fn apply_plans(text: &str, selection: Selection, plans: &[LinePlan]) -> Change {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for plan in plans {
        out.push_str(&text[cursor..plan.replace.start]);
        out.push_str(&plan.with);
        cursor = plan.replace.end;
    }
    out.push_str(&text[cursor..]);
    Change::new(out, selection.map(|pos| map_through_plans(plans, pos)))
}

fn strip_plan(block: &LineBlock, marker: String) -> LinePlan {
    if block.blank {
        // Replace the whitespace itself so a caret anywhere on the line lands
        // past the marker instead of before it.
        LinePlan {
            replace: block.line.range.clone(),
            with: format!("{}{marker}", block.blank_text),
        }
    } else {
        LinePlan {
            replace: block.indent_end..block.content_start,
            with: marker,
        }
    }
}

fn remove_plan(range: Range<usize>) -> LinePlan {
    LinePlan {
        replace: range,
        with: String::new(),
    }
}

fn is_frontmatter_line(doc: &LiveDocument, index: usize) -> bool {
    let line = &doc.lines[index];
    matches!(line.kind, LiveLineKind::Frontmatter)
        || line
            .block
            .and_then(|block| doc.blocks.get(block))
            .is_some_and(|block| matches!(block.kind, LiveBlockKind::Frontmatter { .. }))
}

fn is_table_line(doc: &LiveDocument, index: usize) -> bool {
    let line = &doc.lines[index];
    line.block
        .and_then(|block| doc.blocks.get(block))
        .is_some_and(|block| matches!(block.kind, LiveBlockKind::Table { .. }))
}

/// Lines a block command must leave alone: code, the frontmatter panel and
/// table rows are literal structures, not paragraphs with prefixes.
fn is_unformattable_line(doc: &LiveDocument, index: usize) -> bool {
    let line = &doc.lines[index];
    matches!(
        line.kind,
        LiveLineKind::Fence | LiveLineKind::Code | LiveLineKind::IndentedCode
    ) || is_frontmatter_line(doc, index)
        || is_table_line(doc, index)
}

/// Code and frontmatter are literal: neither footnote labels nor a new
/// footnote reference belong in them. Table cells are ordinary content.
fn is_literal_line(doc: &LiveDocument, index: usize) -> bool {
    let line = &doc.lines[index];
    matches!(
        line.kind,
        LiveLineKind::Fence | LiveLineKind::Code | LiveLineKind::IndentedCode
    ) || is_frontmatter_line(doc, index)
}

fn is_list_line(kind: &LiveLineKind) -> bool {
    matches!(
        kind,
        LiveLineKind::List(_) | LiveLineKind::ListContinuation { .. }
    )
}

/// One logical line the block command acts on. A setext heading's text and
/// underline are one group, whichever of the two the selection touches.
struct BlockGroup<'a> {
    text: LineBlock<'a>,
    text_ix: usize,
    underline_ix: Option<usize>,
}

impl BlockGroup<'_> {
    /// The plan that removes a setext heading's underline line with its
    /// leading newline, keeping the text line.
    fn underline_plan(&self, doc: &LiveDocument) -> Option<LinePlan> {
        let underline_ix = self.underline_ix?;
        Some(LinePlan {
            replace: doc.lines[self.text_ix].range.end..doc.lines[underline_ix].range.end,
            with: String::new(),
        })
    }
}

fn setext_underline_after(doc: &LiveDocument, text_ix: usize) -> Option<usize> {
    match &doc.lines.get(text_ix)?.kind {
        LiveLineKind::Heading { marker, .. } if marker.is_empty() => {
            let next = text_ix + 1;
            doc.lines
                .get(next)
                .is_some_and(|line| matches!(line.kind, LiveLineKind::SetextUnderline))
                .then_some(next)
        }
        _ => None,
    }
}

/// Collects the touched lines into logical groups, expanding a setext
/// underline to its heading line and skipping structures block commands never
/// edit.
fn collect_groups<'a>(
    text: &'a str,
    doc: &'a LiveDocument,
    lines: Range<usize>,
) -> Vec<BlockGroup<'a>> {
    let mut groups: Vec<BlockGroup<'a>> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for ix in lines {
        let text_ix = match &doc.lines[ix].kind {
            LiveLineKind::SetextUnderline => {
                let Some(prev) = ix.checked_sub(1) else {
                    continue;
                };
                match &doc.lines[prev].kind {
                    LiveLineKind::Heading { marker, .. } if marker.is_empty() => prev,
                    _ => continue,
                }
            }
            _ => ix,
        };
        if seen.contains(&text_ix) || is_unformattable_line(doc, text_ix) {
            continue;
        }
        seen.push(text_ix);
        groups.push(BlockGroup {
            text: line_block(text, &doc.lines[text_ix]),
            text_ix,
            underline_ix: setext_underline_after(doc, text_ix),
        });
    }
    groups
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BlockTarget {
    Heading(u8),
    Bullet,
    Numbered,
    Quote,
}

impl BlockTarget {
    fn marker(self, number: usize) -> String {
        match self {
            BlockTarget::Heading(level) => format!("{} ", "#".repeat(level as usize)),
            BlockTarget::Bullet => "- ".to_string(),
            BlockTarget::Numbered => format!("{number}. "),
            BlockTarget::Quote => "> ".to_string(),
        }
    }

    fn active(self, block: &LineBlock<'_>) -> bool {
        match self {
            BlockTarget::Heading(level) => {
                block.heading.as_ref().is_some_and(|(own, _)| *own == level)
            }
            BlockTarget::Bullet => block
                .list
                .is_some_and(|item| item.task.is_none() && item.number.is_none()),
            BlockTarget::Numbered => block
                .list
                .is_some_and(|item| item.task.is_none() && item.number.is_some()),
            BlockTarget::Quote => block.quote.is_some(),
        }
    }

    fn removal(self, block: &LineBlock<'_>) -> Option<Range<usize>> {
        match self {
            BlockTarget::Heading(_) => block.heading.as_ref().map(|(_, marker)| marker.clone()),
            BlockTarget::Bullet | BlockTarget::Numbered => {
                block.list.map(|item| item.marker.clone())
            }
            BlockTarget::Quote => block.quote.clone(),
        }
    }
}

fn line_is_blank(text: &str, line: &LiveLine) -> bool {
    text[line.range.clone()].trim().is_empty()
}

/// Formatting a block over the touched lines: a selection whose lines all
/// already carry the target toggles it off; otherwise every touched line is
/// converted (competing prefixes stripped). Blanks inside a multi-line
/// selection stay blank; a selection of nothing but blank lines gets the
/// marker so an empty line can be started.
fn toggle_block(text: &str, selection: Selection, target: BlockTarget) -> Change {
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &selection.range());
    let groups = collect_groups(text, &doc, lines);
    if groups.is_empty() {
        return Change::new(text.to_string(), selection);
    }
    let mut targets: Vec<&BlockGroup<'_>> =
        groups.iter().filter(|group| !group.text.blank).collect();
    let all_blank = targets.is_empty();
    if all_blank {
        targets = groups.iter().collect();
    }
    let active = !all_blank && targets.iter().all(|group| target.active(&group.text));
    let mut plans = Vec::with_capacity(targets.len());
    if active {
        for group in &targets {
            if group.underline_ix.is_some() && matches!(target, BlockTarget::Heading(_)) {
                // a setext heading has no ATX marker: toggling its active level
                // off only removes the underline
                if let Some(plan) = group.underline_plan(&doc) {
                    plans.push(plan);
                }
                continue;
            }
            if let Some(range) = target.removal(&group.text) {
                plans.push(remove_plan(range));
            }
        }
    } else {
        let mut number = 0usize;
        for group in &targets {
            if target == BlockTarget::Numbered {
                number += 1;
            }
            if let Some(plan) = group.underline_plan(&doc) {
                plans.push(plan);
            }
            plans.push(strip_plan(&group.text, target.marker(number)));
        }
    }
    if target == BlockTarget::Numbered {
        if active {
            return remove_numbered(text, &doc, &targets, selection, plans);
        }
        return apply_numbered(text, &targets, selection, plans);
    }
    plans.sort_by_key(|plan| plan.replace.start);
    apply_plans(text, selection, &plans)
}

/// Renumbers the ordered items around the newly numbered lines: every
/// contiguous list block that gained an item keeps its own start and counts
/// up without duplicate or skipped numbers.
fn apply_numbered(
    text: &str,
    targets: &[&BlockGroup<'_>],
    selection: Selection,
    mut plans: Vec<LinePlan>,
) -> Change {
    let anchors: Vec<usize> = targets
        .iter()
        .map(|group| group.text.line.range.start)
        .collect();
    plans.sort_by_key(|plan| plan.replace.start);
    let change = apply_plans(text, selection, &plans);
    let new_doc = live::parse_document(&change.text);
    let mut starts: Vec<usize> = Vec::new();
    for anchor in anchors {
        let pos = map_through_plans(&plans, anchor);
        let ix = new_doc.line_at(pos);
        let Some(line) = new_doc.lines.get(ix) else {
            continue;
        };
        if !matches!(line.kind, LiveLineKind::List(_)) {
            continue;
        }
        let mut start = ix;
        while start > 0 && is_list_line(&new_doc.lines[start - 1].kind) {
            start -= 1;
        }
        starts.push(start);
    }
    starts.sort_unstable();
    starts.dedup();
    let mut change = change;
    for start in starts {
        change = renumber(change, start);
    }
    change
}

fn list_bases(doc: &LiveDocument, lines: Range<usize>) -> Vec<Option<u32>> {
    let mut bases: Vec<Option<u32>> = Vec::new();
    for ix in lines {
        let Some(line) = doc.lines.get(ix) else {
            break;
        };
        if let LiveLineKind::List(item) = &line.kind {
            let level = usize::from(item.level);
            if bases.len() <= level {
                bases.resize(level + 1, None);
            }
            if bases[level].is_none() {
                bases[level] = item.number;
            }
        }
    }
    bases
}

/// Renumbers a list region after some of its items were toggled off: removed
/// lines are skipped without breaking the count, and the first remaining item
/// at a level takes the region's original starting number.
fn renumber_region(change: Change, lines: Range<usize>, bases: &[Option<u32>]) -> Change {
    let doc = live::parse_document(&change.text);
    let mut counters: Vec<Option<u32>> = Vec::new();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for ix in lines {
        let Some(line) = doc.lines.get(ix) else {
            break;
        };
        match &line.kind {
            LiveLineKind::List(item) => {
                let level = usize::from(item.level);
                counters.truncate(level + 1);
                counters.resize(level + 1, None);
                match item.number {
                    Some(own) => {
                        let want = match counters[level] {
                            Some(prev) => prev + 1,
                            None => bases.get(level).copied().flatten().unwrap_or(own),
                        };
                        counters[level] = Some(want);
                        if want != own {
                            let digits = change.text[item.marker.clone()]
                                .bytes()
                                .take_while(u8::is_ascii_digit)
                                .count();
                            edits.push((
                                item.marker.start..item.marker.start + digits,
                                want.to_string(),
                            ));
                        }
                    }
                    None => counters[level] = None,
                }
            }
            LiveLineKind::ListContinuation { .. } => {}
            // a line toggled off: keep counting for the items that follow
            _ => {}
        }
    }
    if edits.is_empty() {
        return change;
    }
    apply_edits(&change.text, change.selection, &edits)
}

fn remove_numbered(
    text: &str,
    doc: &LiveDocument,
    targets: &[&BlockGroup<'_>],
    selection: Selection,
    mut plans: Vec<LinePlan>,
) -> Change {
    let mut regions: Vec<Range<usize>> = Vec::new();
    for group in targets {
        let ix = group.text_ix;
        let mut start = ix;
        while start > 0 && is_list_line(&doc.lines[start - 1].kind) {
            start -= 1;
        }
        let mut end = ix + 1;
        while end < doc.lines.len() && is_list_line(&doc.lines[end].kind) {
            end += 1;
        }
        regions.push(start..end);
    }
    regions.sort_by_key(|region| region.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for region in regions {
        if let Some(last) = merged.last_mut()
            && region.start <= last.end
        {
            last.end = last.end.max(region.end);
        } else {
            merged.push(region);
        }
    }
    let bases: Vec<Vec<Option<u32>>> = merged
        .iter()
        .map(|region| list_bases(doc, region.clone()))
        .collect();
    plans.sort_by_key(|plan| plan.replace.start);
    let mut change = apply_plans(text, selection, &plans);
    for (region, bases) in merged.into_iter().zip(bases) {
        change = renumber_region(change, region, &bases);
    }
    change
}

pub fn toggle_heading(text: &str, selection: Selection, level: u8) -> Change {
    toggle_block(text, selection, BlockTarget::Heading(level))
}

pub fn toggle_bullet(text: &str, selection: Selection) -> Change {
    toggle_block(text, selection, BlockTarget::Bullet)
}

pub fn toggle_numbered(text: &str, selection: Selection) -> Change {
    toggle_block(text, selection, BlockTarget::Numbered)
}

pub fn toggle_quote(text: &str, selection: Selection) -> Change {
    toggle_block(text, selection, BlockTarget::Quote)
}

/// Ctrl+L (and the toolbar's Task): every touched line that is a task flips
/// its checkbox; when they are not all tasks, the non-task lines become
/// unchecked tasks (competing prefixes stripped) and existing tasks keep
/// their state.
pub fn toggle_task_line(text: &str, selection: Selection) -> Change {
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &selection.range());
    let groups = collect_groups(text, &doc, lines);
    if groups.is_empty() {
        return Change::new(text.to_string(), selection);
    }
    let non_blank: Vec<&BlockGroup<'_>> = groups.iter().filter(|group| !group.text.blank).collect();
    let targets: Vec<&BlockGroup<'_>> = if non_blank.is_empty() {
        groups.iter().collect()
    } else {
        non_blank
    };
    let all_tasks = targets
        .iter()
        .all(|group| group.text.list.is_some_and(|item| item.task.is_some()));
    let mut plans = Vec::with_capacity(targets.len());
    if all_tasks {
        for group in targets {
            if let Some(item) = group.text.list
                && let Some(task) = &item.task
            {
                let mark = if task.is_checked() { "[ ]" } else { "[x]" };
                plans.push(remove_plan(task.range.clone()).with_mark(mark));
            }
        }
    } else {
        for group in targets {
            if group.text.list.is_some_and(|item| item.task.is_some()) {
                continue;
            }
            if let Some(plan) = group.underline_plan(&doc) {
                plans.push(plan);
            }
            plans.push(strip_plan(&group.text, "- [ ] ".to_string()));
        }
    }
    plans.sort_by_key(|plan| plan.replace.start);
    apply_plans(text, selection, &plans)
}

impl LinePlan {
    fn with_mark(mut self, mark: &str) -> Self {
        self.with = mark.to_string();
        self
    }
}

/// Toggles a fenced code block around the touched lines. Inside an existing
/// fence the fence lines come off (the body stays); otherwise the lines are
/// wrapped, the caret and selection staying on the content inside.
pub fn toggle_code_block(text: &str, selection: Selection) -> Change {
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &selection.range());
    // a frontmatter panel or a table is not code to wrap
    if (lines.start..lines.end).any(|ix| is_frontmatter_line(&doc, ix) || is_table_line(&doc, ix)) {
        return Change::new(text.to_string(), selection);
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for block in &doc.blocks {
        if !matches!(block.kind, LiveBlockKind::Code { .. }) {
            continue;
        }
        if lines.start < block.lines.end && block.lines.start < lines.end {
            ranges.extend(fence_removal_ranges(&doc, block));
        }
    }
    if !ranges.is_empty() {
        return remove_ranges(text, selection, ranges);
    }
    let open_at = doc.lines[lines.start].range.start;
    let close_at = doc.lines[lines.end - 1].range.end;
    let open = "```\n";
    let close = "\n```";
    let mut out = String::with_capacity(text.len() + open.len() + close.len());
    out.push_str(&text[..open_at]);
    out.push_str(open);
    out.push_str(&text[open_at..close_at]);
    out.push_str(close);
    out.push_str(&text[close_at..]);
    let (open_len, close_len) = (open.len(), close.len());
    let map = |pos: usize| {
        if pos < open_at {
            pos
        } else if pos <= close_at {
            pos + open_len
        } else {
            pos + open_len + close_len
        }
    };
    Change::new(out, selection.map(map))
}

fn fence_removal_ranges(doc: &LiveDocument, block: &crate::live::LiveBlock) -> Vec<Range<usize>> {
    let start = block.lines.start;
    let mut ranges: Vec<Range<usize>> = Vec::new();
    if let Some(open) = doc.lines.get(start)
        && matches!(open.kind, LiveLineKind::Fence)
    {
        let end = doc
            .lines
            .get(start + 1)
            .map_or(open.range.end, |next| next.range.start);
        ranges.push(open.range.start..end);
    }
    let end_ix = block.lines.end.saturating_sub(1);
    if end_ix > start
        && let Some(close) = doc.lines.get(end_ix)
        && matches!(close.kind, LiveLineKind::Fence)
    {
        ranges.push(doc.lines[end_ix - 1].range.end..close.range.end);
    }
    ranges
}

/// Removes `ranges` from the text, merging overlaps, with the selection
/// following.
fn remove_ranges(text: &str, selection: Selection, mut ranges: Vec<Range<usize>>) -> Change {
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if range.is_empty() {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && range.start <= last.end
        {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    if merged.is_empty() {
        return Change::new(text.to_string(), selection);
    }
    let plans: Vec<LinePlan> = merged
        .into_iter()
        .map(|range| LinePlan {
            replace: range,
            with: String::new(),
        })
        .collect();
    apply_plans(text, selection, &plans)
}

fn insertion_lead(before: &str) -> &'static str {
    if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    }
}

fn insertion_trail(after: &str) -> &'static str {
    if after.is_empty() || after.starts_with('\n') {
        ""
    } else {
        "\n"
    }
}

/// A table must not absorb the paragraph under it: leave one blank line
/// before any following content unless a blank line is already there.
fn table_trail(after: &str) -> &'static str {
    if after.is_empty() {
        return "";
    }
    let Some(rest) = after
        .strip_prefix("\r\n")
        .or_else(|| after.strip_prefix('\n'))
    else {
        return "\n\n";
    };
    let next_line = rest.split('\n').next().unwrap_or("");
    if next_line.trim().is_empty() {
        ""
    } else {
        "\n"
    }
}

/// A rule must not read as a setext underline of the line above it: put a
/// blank line before any preceding non-blank line.
fn rule_lead(before: &str) -> &'static str {
    if before.is_empty() {
        return "";
    }
    let Some(rest) = before
        .strip_suffix("\r\n")
        .or_else(|| before.strip_suffix('\n'))
    else {
        return "\n\n";
    };
    let prev_line = rest.rsplit('\n').next().unwrap_or("");
    if prev_line.trim().is_empty() {
        ""
    } else {
        "\n"
    }
}

/// An insertion block (table, callout) placed on its own lines at the
/// selection: a selection is replaced, and a newline is added before or after
/// only when surrounding text would otherwise share the line.
fn insert_block(
    text: &str,
    selection: Selection,
    block: &str,
    caret_in_block: usize,
    trailing: fn(&str) -> &'static str,
) -> Change {
    let range = selection.range();
    let before = &text[..range.start];
    let after = &text[range.end..];
    let lead = insertion_lead(before);
    let trail = trailing(after);
    let caret = range.start + lead.len() + caret_in_block;
    Change::new(
        format!("{before}{lead}{block}{trail}{after}"),
        Selection::caret(caret),
    )
}

const TABLE_BLOCK: &str = "|   |   |\n| --- | --- |\n|   |   |\n|   |   |";
const CALLOUT_BLOCK: &str = "> [!note]\n> ";

/// Inserts a 2-column, 2-body-row table with a header row; the caret lands in
/// the first header cell.
pub fn insert_table(text: &str, selection: Selection) -> Change {
    insert_block(text, selection, TABLE_BLOCK, 2, table_trail)
}

/// Inserts a `> [!note]` callout with the caret on its content line.
pub fn insert_callout(text: &str, selection: Selection) -> Change {
    insert_block(
        text,
        selection,
        CALLOUT_BLOCK,
        CALLOUT_BLOCK.len(),
        insertion_trail,
    )
}

/// Labels already used by footnote references or definitions, read through
/// the parser so code and frontmatter never count while table cells do.
fn used_footnote_numbers(doc: &LiveDocument, text: &str) -> Vec<u32> {
    fn push_number(label: &str, out: &mut Vec<u32>) {
        if let Ok(number) = label.parse::<u32>()
            && number > 0
        {
            out.push(number);
        }
    }

    let mut used = Vec::new();
    for (ix, line) in doc.lines.iter().enumerate() {
        if is_literal_line(doc, ix) {
            continue;
        }
        if let LiveLineKind::FootnoteDefinition { label, .. } = &line.kind {
            push_number(&text[label.clone()], &mut used);
        }
        for span in &line.spans {
            if span.kind != MarkdownLiveKind::FootnoteRef {
                continue;
            }
            let raw = &text[span.range.clone()];
            if let Some(rest) = raw.strip_prefix("[^")
                && let Some(close) = rest.find(']')
            {
                push_number(&rest[..close], &mut used);
            }
        }
    }
    used
}

/// Inserts `[^N]` at the selection, N being the smallest positive integer no
/// reference or definition in the document uses yet, and appends the matching
/// `[^N]: ` definition at the end of the document on its own blank-line
/// separated line. The caret stays right after the reference in the body.
pub fn insert_footnote(text: &str, selection: Selection) -> Change {
    let doc = live::parse_document(text);
    // pressing Footnote inside code or the frontmatter panel would put a
    // reference where the parser cannot see it: leave the document alone
    let start_line = doc.line_at(selection.range().start);
    if is_literal_line(&doc, start_line) {
        return Change::new(text.to_string(), selection);
    }
    let used = used_footnote_numbers(&doc, text);
    let mut number = 1u32;
    while used.contains(&number) {
        number += 1;
    }
    let reference = format!("[^{number}]");
    let definition = format!("[^{number}]: ");
    let range = selection.range();
    let body = format!("{}{reference}{}", &text[..range.start], &text[range.end..]);
    let caret = range.start + reference.len();
    let trailing = body.len() - body.trim_end_matches('\n').len();
    let separator = match trailing {
        0 => "\n\n",
        1 => "\n",
        _ => "",
    };
    Change::new(
        format!("{body}{separator}{definition}"),
        Selection::caret(caret),
    )
}

/// Inserts a horizontal rule at `caret`, with the caret after it.
fn insert_rule_at(text: &str, caret: usize) -> Change {
    let before = &text[..caret];
    let after = &text[caret..];
    let lead = rule_lead(before);
    let trail = insertion_trail(after);
    let at = caret + lead.len();
    Change::new(
        format!("{before}{lead}---{trail}{after}"),
        Selection::caret(at + 3),
    )
}

/// Inserts a horizontal rule at `at` without replacing the selection's text;
/// a selection ending at `at` stays before the inserted rule.
fn insert_rule_keep_selection(text: &str, selection: Selection, at: usize) -> Change {
    let before = &text[..at];
    let after = &text[at..];
    let inserted = format!("{}---{}", rule_lead(before), insertion_trail(after));
    let map = |pos: usize| {
        if pos <= at { pos } else { pos + inserted.len() }
    };
    Change::new(format!("{before}{inserted}{after}"), selection.map(map))
}

/// Toggles a horizontal rule: a rule line under the caret becomes blank, and
/// otherwise a rule is inserted on its own line without destroying selected
/// text. A setext underline is never split; frontmatter/code/table lines are
/// left alone.
pub fn toggle_hr(text: &str, selection: Selection) -> Change {
    let doc = live::parse_document(text);
    let lines = selected_lines(&doc, &selection.range());
    let formattable: Vec<usize> = lines
        .filter(|&ix| !is_unformattable_line(&doc, ix))
        .collect();
    if formattable.is_empty() {
        return Change::new(text.to_string(), selection);
    }
    if formattable.iter().any(|&ix| {
        matches!(doc.lines[ix].kind, LiveLineKind::SetextUnderline)
            || setext_underline_after(&doc, ix).is_some()
    }) {
        return Change::new(text.to_string(), selection);
    }
    let non_blank: Vec<usize> = formattable
        .iter()
        .copied()
        .filter(|&ix| !line_is_blank(text, &doc.lines[ix]))
        .collect();
    if !non_blank.is_empty()
        && non_blank
            .iter()
            .all(|&ix| matches!(doc.lines[ix].kind, LiveLineKind::Rule))
    {
        let plans: Vec<LinePlan> = non_blank
            .into_iter()
            .map(|ix| {
                let line = &doc.lines[ix];
                let body = &text[line.range.clone()];
                let ws = body.len() - body.trim_start_matches([' ', '\t']).len();
                LinePlan {
                    replace: line.range.start + ws..line.range.end,
                    with: String::new(),
                }
            })
            .collect();
        return apply_plans(text, selection, &plans);
    }
    if selection.is_caret() {
        return insert_rule_at(text, selection.head);
    }
    let last_ix = *formattable.iter().max().expect("formattable is non-empty");
    let at = doc.lines[last_ix].range.end;
    insert_rule_keep_selection(text, selection, at)
}

/// The one entry point for every formatting command: keys and a toolbar both
/// call this, so the result, selection and undo step are the same.
pub fn apply_format(text: &str, selection: Selection, format: Format) -> Change {
    match format {
        Format::Bold => toggle_wrap(text, selection, "**"),
        Format::Italic => toggle_wrap(text, selection, "*"),
        Format::Strike => toggle_wrap(text, selection, "~~"),
        Format::Code => toggle_wrap(text, selection, "`"),
        Format::Highlight => toggle_wrap(text, selection, "=="),
        Format::Link => insert_link(text, selection),
        Format::H1 => toggle_heading(text, selection, 1),
        Format::H2 => toggle_heading(text, selection, 2),
        Format::H3 => toggle_heading(text, selection, 3),
        Format::Bullet => toggle_bullet(text, selection),
        Format::Numbered => toggle_numbered(text, selection),
        Format::Task => toggle_task_line(text, selection),
        Format::Quote => toggle_quote(text, selection),
        Format::CodeBlock => toggle_code_block(text, selection),
        Format::Hr => toggle_hr(text, selection),
    }
}

/// Removes `range` from the text and maps `selection` through the removal:
/// endpoints before or at the range's start stay, endpoints inside or at its
/// end collapse to its start, and endpoints after it shift left.
fn remove_range(text: &str, selection: Selection, range: Range<usize>) -> (String, Selection) {
    let length = text.len();
    let (raw_start, raw_end) = if range.start <= range.end {
        (range.start, range.end)
    } else {
        (range.end, range.start)
    };
    let start = floor_char_boundary(text, raw_start.min(length));
    let end = floor_char_boundary(text, raw_end.max(start).min(length));
    let body = format!("{}{}", &text[..start], &text[end..]);
    let map = |pos: usize| {
        if pos <= start {
            pos
        } else if pos < end {
            start
        } else {
            pos - (end - start)
        }
    };
    let mapped = Selection {
        anchor: map(selection.anchor).min(body.len()),
        head: map(selection.head).min(body.len()),
    };
    (body, mapped)
}

/// Removes `range` from the text, maps `selection` through that removal, then
/// applies `format` to the result as one change: a host's slash command can
/// accept its token and apply the format in a single undo step.
pub fn apply_format_removing(
    text: &str,
    selection: Selection,
    range: Range<usize>,
    format: Format,
) -> Change {
    let (body, mapped) = remove_range(text, selection, range);
    apply_format(&body, mapped, format)
}

/// Removes a slash token and inserts a table in one change.
pub fn insert_table_removing(text: &str, selection: Selection, range: Range<usize>) -> Change {
    let (body, mapped) = remove_range(text, selection, range);
    insert_table(&body, mapped)
}

/// Removes a slash token and inserts a callout in one change.
pub fn insert_callout_removing(text: &str, selection: Selection, range: Range<usize>) -> Change {
    let (body, mapped) = remove_range(text, selection, range);
    insert_callout(&body, mapped)
}

/// Removes a slash token and inserts a footnote in one change.
pub fn insert_footnote_removing(text: &str, selection: Selection, range: Range<usize>) -> Change {
    let (body, mapped) = remove_range(text, selection, range);
    insert_footnote(&body, mapped)
}

/// Removes the caret's line, leaving the caret at the same offset.
pub fn delete_line(text: &str, selection: Selection) -> Change {
    let doc = live::parse_document(text);
    let index = doc.line_at(selection.head);
    let line = &doc.lines[index];
    let end = doc
        .lines
        .get(index + 1)
        .map_or(line.range.end, |next| next.range.start);
    let start = if index + 1 == doc.lines.len() && index > 0 {
        doc.lines[index - 1].range.end
    } else {
        line.range.start
    };
    let out = splice(text, start..end, "");
    let caret = floor_char_boundary(&out, selection.head.min(out.len()));
    Change::new(out, Selection::caret(caret))
}

/// The closest char boundary at or before `offset`.
fn floor_char_boundary(text: &str, mut offset: usize) -> usize {
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// The grapheme boundary before `offset`.
pub fn prev_grapheme(text: &str, offset: usize) -> usize {
    text[..offset]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(ix, _)| ix)
}

/// The grapheme boundary after `offset`.
pub fn next_grapheme(text: &str, offset: usize) -> usize {
    text[offset..]
        .graphemes(true)
        .next()
        .map_or(text.len(), |grapheme| offset + grapheme.len())
}

#[derive(PartialEq, Clone, Copy)]
enum CharClass {
    Space,
    Word,
    Other,
}

fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if is_word_char(c) {
        CharClass::Word
    } else {
        CharClass::Other
    }
}

/// Ctrl+Left: over any spaces, then one group of like characters.
pub fn word_left(text: &str, offset: usize) -> usize {
    let mut chars = text[..offset].char_indices().rev().peekable();
    let mut pos = offset;
    while let Some(&(ix, c)) = chars.peek() {
        if c == '\n' || !c.is_whitespace() {
            break;
        }
        pos = ix;
        chars.next();
    }
    let Some(&(ix, first)) = chars.peek() else {
        return pos;
    };
    if first == '\n' {
        return if pos == offset { ix } else { pos };
    }
    let class = char_class(first);
    for (ix, c) in chars {
        if char_class(c) != class {
            break;
        }
        pos = ix;
    }
    pos.min(ix)
}

/// Ctrl+Right: over any spaces, then one group of like characters.
pub fn word_right(text: &str, offset: usize) -> usize {
    let mut chars = text[offset..].char_indices().peekable();
    let mut pos = offset;
    while let Some(&(ix, c)) = chars.peek() {
        if c == '\n' || !c.is_whitespace() {
            break;
        }
        pos = offset + ix + c.len_utf8();
        chars.next();
    }
    let Some(&(ix, first)) = chars.peek() else {
        return pos;
    };
    if first == '\n' {
        return if pos == offset { offset + ix + 1 } else { pos };
    }
    let class = char_class(first);
    for (ix, c) in chars {
        if char_class(c) != class {
            break;
        }
        pos = offset + ix + c.len_utf8();
    }
    pos
}

/// Every case-insensitive occurrence of `query`, non-overlapping. Characters
/// fold one by one, so byte offsets stay true to `text` even where lowercasing
/// changes a character's length (Turkish `İ`).
pub fn find_matches(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut skip_until = 0;
    for (start, _) in text.char_indices() {
        if start < skip_until {
            continue;
        }
        let mut wanted = needle.iter();
        let mut next = wanted.next();
        let mut end = start;
        for (ix, c) in text[start..].char_indices() {
            if next.is_none() {
                break;
            }
            let mut folded = c.to_lowercase();
            let fits = folded.all(|lower| {
                let hit = next == Some(&lower);
                if hit {
                    next = wanted.next();
                }
                hit
            });
            if !fits {
                break;
            }
            end = start + ix + c.len_utf8();
        }
        if next.is_none() {
            matches.push(start..end);
            skip_until = end;
        }
    }
    matches
}

/// The word (or whitespace or symbol run) around `offset`, for double-click.
pub fn group_at(text: &str, offset: usize) -> Range<usize> {
    let line_start = text[..offset].rfind('\n').map_or(0, |ix| ix + 1);
    let line_end = text[offset..]
        .find('\n')
        .map_or(text.len(), |ix| offset + ix);
    let class = match text[offset..line_end].chars().next() {
        Some(c) => char_class(c),
        None => match text[line_start..offset].chars().next_back() {
            Some(c) => char_class(c),
            None => return offset..offset,
        },
    };
    let start = text[line_start..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| char_class(*c) == class)
        .last()
        .map_or(offset, |(ix, _)| line_start + ix);
    let end = text[offset..line_end]
        .char_indices()
        .take_while(|(_, c)| char_class(*c) == class)
        .last()
        .map_or(offset, |(ix, c)| offset + ix + c.len_utf8());
    start..end
}

/// A table read back into cells.
struct Grid<'a> {
    aligns: Vec<TableAlign>,
    /// Which columns spell their left alignment out, as `:---`.
    colons: Vec<bool>,
    /// Rows of trimmed cells, the header first.
    rows: Vec<Vec<&'a str>>,
}

impl<'a> Grid<'a> {
    fn read(text: &'a str, doc: &LiveDocument, block: usize) -> Option<Self> {
        let block = doc.blocks.get(block)?;
        let LiveBlockKind::Table {
            columns,
            rows,
            delimiter,
        } = &block.kind
        else {
            return None;
        };
        let delimiter = &text[doc.lines.get(*delimiter)?.range.clone()];
        let marks = delimiter.split('|').map(str::trim);
        Some(Self {
            aligns: columns.clone(),
            colons: marks
                .filter(|mark| !mark.is_empty())
                .map(|mark| mark.starts_with(':'))
                .collect(),
            rows: rows
                .iter()
                .map(|row| {
                    row.cells
                        .iter()
                        .map(|cell| text[cell.clone()].trim())
                        .collect()
                })
                .collect(),
        })
    }

    /// The table as Obsidian writes it, every column padded to its widest
    /// cell. Returns the text and where the caret sits in cell `target`
    /// (row, column), which must be a blank one.
    fn format(&self, target: (usize, usize)) -> (String, usize) {
        let widths: Vec<usize> = (0..self.aligns.len())
            .map(|column| {
                let cells = self.rows.iter().filter_map(|row| row.get(column));
                cells
                    .map(|cell| cell.chars().count())
                    .max()
                    .unwrap_or(0)
                    .max(MIN_TABLE_COLUMN)
            })
            .collect();
        let mut out = String::new();
        let mut caret = 0;
        let pad = |out: &mut String, count: usize| out.extend(std::iter::repeat_n(' ', count));
        for (row_ix, row) in self.rows.iter().enumerate() {
            if row_ix > 0 {
                out.push('\n');
            }
            out.push('|');
            for (column, width) in widths.iter().enumerate() {
                out.push(' ');
                if (row_ix, column) == target {
                    caret = out.len();
                }
                let cell = row.get(column).copied().unwrap_or("");
                let free = width - cell.chars().count();
                let left = match self.aligns[column] {
                    TableAlign::Left => 0,
                    TableAlign::Center => free / 2,
                    TableAlign::Right => free,
                };
                pad(&mut out, left);
                out.push_str(cell);
                pad(&mut out, free - left);
                out.push_str(" |");
            }
            if row_ix == 0 {
                out.push_str("\n|");
                for (column, width) in widths.iter().enumerate() {
                    let spelled = self.colons.get(column).copied().unwrap_or(false);
                    let (open, close) = match self.aligns[column] {
                        TableAlign::Left if spelled => (":", ""),
                        TableAlign::Left => ("", ""),
                        TableAlign::Center => (":", ":"),
                        TableAlign::Right => ("", ":"),
                    };
                    out.push(' ');
                    out.push_str(open);
                    let dashes = width - open.len() - close.len();
                    out.extend(std::iter::repeat_n('-', dashes));
                    out.push_str(close);
                    out.push_str(" |");
                }
            }
        }
        (out, caret)
    }
}

/// The whole table with the formatted `grid` in its place, the caret at
/// `caret` inside it.
fn replace_table(
    text: &str,
    doc: &LiveDocument,
    block: usize,
    formatted: &str,
    caret: usize,
) -> Option<Change> {
    let range = doc.blocks.get(block)?.range.clone();
    Some(Change {
        selection: Selection::caret(range.start + caret),
        text: splice(text, range, formatted),
        closed: None,
    })
}

/// Adds a blank row under the table; the caret lands in its first cell.
pub fn table_add_row(text: &str, doc: &LiveDocument, block: usize) -> Option<Change> {
    let mut grid = Grid::read(text, doc, block)?;
    grid.rows.push(Vec::new());
    let (formatted, caret) = grid.format((grid.rows.len() - 1, 0));
    replace_table(text, doc, block, &formatted, caret)
}

/// Adds a blank column on the table's right; the caret lands in its header.
pub fn table_add_column(text: &str, doc: &LiveDocument, block: usize) -> Option<Change> {
    let mut grid = Grid::read(text, doc, block)?;
    grid.aligns.push(TableAlign::Left);
    let (formatted, caret) = grid.format((0, grid.aligns.len() - 1));
    replace_table(text, doc, block, &formatted, caret)
}

/// A new property's line before the closing fence at `fence`, with the caret
/// on its empty key.
pub fn add_property(text: &str, fence: usize) -> Change {
    Change {
        text: splice(text, fence..fence, ": \n"),
        selection: Selection::caret(fence),
        closed: None,
    }
}

/// An empty item in a list property, with the caret in it: after item `after`,
/// or last. `key: value` and `key: [a, b]` hold one item at best, so they turn
/// into `- item` lines first.
pub fn property_add_item(
    text: &str,
    doc: &LiveDocument,
    property: &Property,
    after: Option<usize>,
) -> Change {
    let listed = property
        .items
        .first()
        .is_some_and(|item| item.line != property.line);
    if listed {
        let anchor = after
            .and_then(|ix| property.items.get(ix))
            .or(property.items.last())
            .expect("a listed property has items");
        let line = &doc.lines[anchor.line];
        let indent = leading_whitespace(&text[line.range.clone()]);
        let inserted = format!("\n{indent}- ");
        let at = line.range.end;
        return Change {
            text: splice(text, at..at, &inserted),
            selection: Selection::caret(at + inserted.len()),
            closed: None,
        };
    }
    let line = &doc.lines[property.line];
    let after_colon = property.key.end + 1;
    let mut inserted = String::new();
    if property.items.is_empty() {
        let scalar = text[after_colon..line.range.end].trim();
        if !scalar.is_empty() {
            inserted = format!("\n{ITEM_PREFIX}{scalar}");
        }
    }
    for item in &property.items {
        inserted.push('\n');
        inserted.push_str(ITEM_PREFIX);
        inserted.push_str(&text[item.text.clone()]);
    }
    inserted.push('\n');
    inserted.push_str(ITEM_PREFIX);
    Change {
        text: splice(text, after_colon..line.range.end, &inserted),
        selection: Selection::caret(after_colon + inserted.len()),
        closed: None,
    }
}

/// `range` gone from `text`, with `selection` following.
fn cut_range(text: &str, range: Range<usize>, selection: Selection) -> Change {
    let shift = |at: usize| {
        if at >= range.end {
            at - range.len()
        } else {
            at.min(range.start)
        }
    };
    Change {
        selection: selection.map(shift),
        text: splice(text, range, ""),
        closed: None,
    }
}

/// Takes item `item` out of a list property; `None` clears a lone scalar.
pub fn property_remove_item(
    text: &str,
    doc: &LiveDocument,
    property: &Property,
    item: Option<usize>,
    selection: Selection,
) -> Change {
    let line = &doc.lines[property.line];
    let after_colon = property.key.end + 1;
    let Some(item) = item.and_then(|ix| property.items.get(ix).map(|found| (ix, found))) else {
        return cut_range(text, after_colon..line.range.end, selection);
    };
    let (ix, found) = item;
    if found.line != property.line {
        // the line and the break before it
        let range = doc.lines[found.line - 1].range.end..doc.lines[found.line].range.end;
        return cut_range(text, range, selection);
    }
    let kept: Vec<&str> = property
        .items
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != ix)
        .map(|(_, kept)| &text[kept.text.clone()])
        .collect();
    let rewritten = format!(" [{}]", kept.join(", "));
    let range = after_colon..line.range.end;
    let end = after_colon + rewritten.len();
    Change {
        selection: selection.map(|at| at.min(end)),
        text: splice(text, range, &rewritten),
        closed: None,
    }
}

/// Takes a whole property out, its item lines with it.
pub fn remove_property(
    text: &str,
    doc: &LiveDocument,
    property: &Property,
    selection: Selection,
) -> Change {
    let last = property
        .items
        .last()
        .map_or(property.line, |item| item.line);
    let end = doc
        .lines
        .get(last + 1)
        .map_or(doc.lines[last].range.end, |next| next.range.start);
    cut_range(text, doc.lines[property.line].range.start..end, selection)
}

/// Flips a checkbox property's `true` or `false` at `range`.
pub fn toggle_property(text: &str, range: Range<usize>, selection: Selection) -> Change {
    let flipped = if text[range.clone()] == *"true" {
        "false"
    } else {
        "true"
    };
    let delta = flipped.len().cast_signed() - range.len().cast_signed();
    let shift = |at: usize| {
        if at >= range.end {
            at.saturating_add_signed(delta)
        } else {
            at
        }
    };
    Change {
        selection: selection.map(shift),
        text: splice(text, range.clone(), flipped),
        closed: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `a|b` is a caret, `|a|` a forward selection.
    fn parse_case(case: &str) -> (String, Selection) {
        let first = case.find('|').expect("a caret marker");
        let second = case[first + 1..].find('|').map(|ix| first + ix);
        let text = case.replace('|', "");
        let selection = Selection {
            anchor: first,
            head: second.unwrap_or(first),
        };
        (text, selection)
    }

    fn show(change: &Change) -> String {
        let range = change.selection.range();
        if range.is_empty() {
            format!(
                "{}|{}",
                &change.text[..range.start],
                &change.text[range.end..]
            )
        } else {
            format!(
                "{}|{}|{}",
                &change.text[..range.start],
                &change.text[range.clone()],
                &change.text[range.end..]
            )
        }
    }

    fn check(op: impl Fn(&str, Selection) -> Change, cases: &[(&str, &str)]) {
        for (input, want) in cases {
            let (text, selection) = parse_case(input);
            assert_eq!(&show(&op(&text, selection)), want, "input {input:?}");
        }
    }

    #[test]
    fn enter_matches_obsidian() {
        check(
            enter,
            &[
                ("- item|", "- item\n- |"),
                ("- item\n- |", "- item\n|"),
                ("\t- item|", "\t- item\n\t- |"),
                ("\t- |", "- |"),
                ("- it|em", "- it\n- |em"),
                ("- [ ] task|", "- [ ] task\n- [ ] |"),
                ("- [x] task|", "- [x] task\n- [ ] |"),
                ("- [ ] |", "|"),
                ("1. a|\n2. b\n3. c", "1. a\n2. |\n3. b\n4. c"),
                ("1. |", "|"),
                ("1) one|", "1) one\n2) |"),
                ("* star|", "* star\n* |"),
                ("+ plus|", "+ plus\n+ |"),
                ("> quote|", "> quote\n> |"),
                ("> |", "\n|"),
                ("> a\n> |\n> b", "> a\n\n|\n> b"),
                ("> > deep|", "> > deep\n> > |"),
                ("> - in quote|", "> - in quote\n> - |"),
                ("# Title|", "# Title\n|"),
                ("# Ti|tle", "# Ti\n|tle"),
                ("```\n  code|\n```", "```\n  code\n  |\n```"),
                ("  para|", "  para\n  |"),
                ("|- item", "\n|- item"),
                ("-| item", "-\n|item"),
            ],
        );
    }

    #[test]
    fn enter_replaces_a_multi_line_selection() {
        check(
            enter,
            &[
                ("|a\nb|", "\n|"),
                ("a|b\nc|d", "a\n|d"),
                ("  a|b\nc|d", "  a\n  |d"),
            ],
        );
    }

    #[test]
    fn soft_break_matches_obsidian() {
        check(
            soft_break,
            &[
                ("para|", "para\n|"),
                ("- item|", "- item\n  |"),
                ("1. a|", "1. a\n   |"),
                ("- [ ] a|", "- [ ] a\n      |"),
                ("> a|", "> a\n> |"),
                ("\t- a|", "\t- a\n\t  |"),
            ],
        );
    }

    #[test]
    fn tab_matches_obsidian() {
        check(
            indent,
            &[
                ("- item|", "\t- item|"),
                ("- a\n- item|", "- a\n\t- item|"),
                ("- a\n- it|em", "- a\n\t- it|em"),
                ("1. a\n2. b|", "1. a\n\t1. b|"),
                ("1. a\n2. b|\n3. c", "1. a\n\t1. b|\n2. c"),
                ("para|", "\tpara|"),
                ("pa|ra", "\tpa|ra"),
                ("|a\nb|", "\t|a\n\tb|"),
                ("- |a\n- b|", "\t- |a\n\t- b|"),
            ],
        );
    }

    #[test]
    fn shift_tab_matches_obsidian() {
        check(
            outdent,
            &[
                ("- a\n\t- item|", "- a\n- item|"),
                ("- it|em\n- next", "- it|em\n- next"),
                ("pa|ra", "pa|ra"),
                ("\tpa|ra", "pa|ra"),
                ("1. a\n\t1. b|\n2. c", "1. a\n2. b|\n3. c"),
            ],
        );
    }

    fn typed(input: &str, keys: &str) -> String {
        let (mut text, mut selection) = parse_case(input);
        let mut closed: Vec<usize> = Vec::new();
        for ch in keys.chars() {
            let change = type_char(&text, selection, ch, &closed).unwrap_or_else(|| {
                let range = selection.range();
                let caret = range.start + ch.len_utf8();
                Change::replace(&text, range, ch.encode_utf8(&mut [0; 4]), caret)
            });
            let (edit, inserted) = diff(&text, &change.text);
            map_closed(&mut closed, &edit, inserted);
            if let Some(at) = change.closed {
                closed.push(at);
            }
            text = change.text;
            selection = change.selection;
        }
        show(&Change::new(text, selection))
    }

    #[test]
    fn auto_pairs_match_obsidian() {
        for (input, keys, want) in [
            ("|", "(", "(|)"),
            ("|", "(a)", "(a)|"),
            ("|", "[", "[|]"),
            ("|", "[[", "[[|]]"),
            ("|", "{", "{|}"),
            ("|", "\"", "\"|\""),
            ("|", "'", "'|'"),
            ("|", "`", "`|`"),
            ("|", "*", "*|*"),
            ("|", "**", "**|"),
            ("|", "***", "***|"),
            ("|", "___", "___|"),
            ("|", "```", "```|\n```"),
            ("a *x*|", "*", "a *x**|"),
            ("\"a\"|", "\"", "\"a\"\"|"),
            ("''|", "'", "'''|"),
            ("|", "_", "_|_"),
            ("|", "~", "~|"),
            ("|", "=", "=|"),
            ("|", "$", "$|"),
            ("it|", "'", "it'|"),
            ("a |b", "*", "a *|b"),
            ("a|b", "*", "a*|b"),
            ("a |", "**", "a **|"),
            ("a |", "**x", "a **x|"),
            ("a |", "**x**", "a **x**|"),
            ("a |", "`x`", "a `x`|"),
            ("a |", "[[x]]", "a [[x]]|"),
            ("foo(|", ")", "foo()|"),
            ("- [ ]|", "x", "- [ ]x|"),
            // a closer nobody typed for us is doubled
            ("(|)", ")", "()|)"),
            ("```\n|\n```", "*", "```\n*|*\n```"),
            ("```\n|\n```", "(", "```\n(|)\n```"),
        ] {
            assert_eq!(typed(input, keys), want, "typing {keys:?} into {input:?}");
        }
    }

    #[test]
    fn selections_wrap_like_obsidian() {
        for (input, key, want) in [
            ("x|y|", "*", "x*|y|*"),
            ("|word|", "*", "*|word|*"),
            ("|word|", "_", "_|word|_"),
            ("|word|", "`", "`|word|`"),
            ("|word|", "~", "~|word|~"),
            ("|word|", "=", "=|word|="),
            ("|word|", "(", "(|word|)"),
            ("|word|", "[", "[|word|]"),
            ("|word|", "\"", "\"|word|\""),
            ("|word|", "$", "$|word|$"),
        ] {
            assert_eq!(typed(input, key), want, "typing {key:?} into {input:?}");
        }
    }

    #[test]
    fn backspace_deletes_an_empty_pair() {
        for (input, want) in [
            ("(|)", Some("|")),
            ("[|]", Some("|")),
            ("`|`", Some("|")),
            ("*|*", Some("|")),
            ("**|**", Some("*|*")),
            ("[[|]]", Some("[|]")),
            ("a|b", None),
            ("(|", None),
        ] {
            let (text, selection) = parse_case(input);
            let got = delete_pair(&text, selection).map(|c| show(&c));
            assert_eq!(got.as_deref(), want, "input {input:?}");
        }
    }

    #[test]
    fn format_toggles_match_obsidian() {
        let bold = |text: &str, sel| toggle_wrap(text, sel, "**");
        check(
            bold,
            &[
                ("|word|", "**|word|**"),
                ("|", "**|**"),
                ("**|word|**", "|word|"),
                ("a wo|rd b", "a **wo|rd** b"),
                ("**wo|rd**", "wo|rd"),
            ],
        );
        let italic = |text: &str, sel| toggle_wrap(text, sel, "*");
        check(
            italic,
            &[
                ("|word|", "*|word|*"),
                ("|", "*|*"),
                ("*wo|rd*", "wo|rd"),
                ("**wo|rd**", "***wo|rd***"),
            ],
        );
    }

    #[test]
    fn links_tasks_and_line_commands_match_obsidian() {
        check(insert_link, &[("|word|", "[word](|)"), ("|", "[|]()")]);
        check(
            toggle_task_line,
            &[
                ("- [ ] ta|sk", "- [x] ta|sk"),
                ("- [x] a|", "- [ ] a|"),
                ("pa|ra", "- [ ] pa|ra"),
                ("- a|", "- [ ] a|"),
            ],
        );
        // Obsidian keeps the caret's pixel column here; offsets stand in for it
        check(delete_line, &[("line|\nnext", "next|")]);
    }

    #[test]
    fn word_motion_matches_obsidian() {
        for (input, want) in [
            ("hello wor|ld", "hello |world"),
            ("foo-ba|r baz", "foo-|bar baz"),
        ] {
            let (text, selection) = parse_case(input);
            let change = Change::new(
                text.clone(),
                Selection::caret(word_left(&text, selection.head)),
            );
            assert_eq!(show(&change), want, "ctrl+left in {input:?}");
        }
        for (input, want) in [
            ("hello wor|ld foo", "hello world| foo"),
            ("**bo|ld** x", "**bold|** x"),
        ] {
            let (text, selection) = parse_case(input);
            let change = Change::new(
                text.clone(),
                Selection::caret(word_right(&text, selection.head)),
            );
            assert_eq!(show(&change), want, "ctrl+right in {input:?}");
        }
        // the word delete commands walk the same groups
        assert_eq!(word_left("hello wor", 9), 6);
        assert_eq!(word_right("hello world", 5), 11);
    }

    #[test]
    fn word_motion_stops_at_line_ends() {
        assert_eq!(word_right("a\nb", 1), 2);
        assert_eq!(word_left("a\nb", 2), 1);
        assert_eq!(word_left("a  \nb", 3), 0);
    }

    #[test]
    fn grapheme_steps_keep_clusters_whole() {
        let text = "ae\u{301}🎉";
        assert_eq!(next_grapheme(text, 0), 1);
        assert_eq!(next_grapheme(text, 1), 4);
        assert_eq!(next_grapheme(text, 4), 8);
        assert_eq!(prev_grapheme(text, 8), 4);
        assert_eq!(prev_grapheme(text, 4), 1);
        assert_eq!(prev_grapheme(text, 0), 0);
    }

    #[test]
    fn find_folds_case_and_keeps_true_offsets() {
        assert_eq!(find_matches("foo Foo FOO", "foo"), [0..3, 4..7, 8..11]);
        assert_eq!(find_matches("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(find_matches("x", ""), Vec::<Range<usize>>::new());
        assert_eq!(find_matches("x", "xy"), Vec::<Range<usize>>::new());
        // Turkish: dotted capital İ folds to two chars and is 2 bytes
        assert_eq!(
            find_matches("İstanbul", "i\u{307}stanbul").first(),
            Some(&(0..9))
        );
        assert_eq!(find_matches("Ğüneş ğüneş", "ĞÜNEŞ"), [0..8, 9..17]);
    }

    #[test]
    fn diff_finds_the_smallest_edit_on_char_boundaries() {
        assert_eq!(diff("abc", "abc"), (3..3, 0));
        assert_eq!(diff("abc", "axc"), (1..2, 1));
        assert_eq!(diff("abc", "abXYc"), (2..2, 2));
        assert_eq!(diff("abc", "c"), (0..2, 0));
        // é and è share their first byte
        assert_eq!(diff("é", "è"), (0..2, 2));
    }

    #[test]
    fn double_click_groups() {
        let text = "foo bar.baz  x";
        assert_eq!(group_at(text, 5), 4..7);
        assert_eq!(group_at(text, 7), 7..8);
        assert_eq!(group_at(text, 12), 11..13);
        assert_eq!(group_at("", 0), 0..0);
    }

    /// `blocks` of a note, by its only block of each kind.
    fn block_of(doc: &LiveDocument, want: impl Fn(&LiveBlockKind) -> bool) -> usize {
        doc.blocks.iter().position(|b| want(&b.kind)).unwrap()
    }

    fn table_case(op: impl Fn(&str, &LiveDocument, usize) -> Option<Change>, text: &str) -> String {
        let doc = crate::live::parse_document(text);
        let block = block_of(&doc, |kind| matches!(kind, LiveBlockKind::Table { .. }));
        show(&op(text, &doc, block).unwrap())
    }

    #[test]
    fn adding_a_row_formats_the_table_like_obsidian() {
        assert_eq!(
            table_case(table_add_row, "|a|b|\n|-|-|\n|1|2|\n\nz\n"),
            "| a   | b   |\n| --- | --- |\n| 1   | 2   |\n| |    |     |\n\nz\n"
        );
    }

    #[test]
    fn adding_a_column_keeps_alignments_and_their_padding() {
        let text = "x\n\n| aa | bbbbbb | c |\n| :-- | --: | :-: |\n| 1 | 2 | 3 |\n| longer | y | zzzzz |\n\nz\n";
        // Obsidian's result, byte for byte
        assert_eq!(
            table_case(table_add_column, text),
            "x\n\n| aa     | bbbbbb |   c   | |    |\n| :----- | -----: | :---: | --- |\n| 1      |      2 |   3   |     |\n| longer |      y | zzzzz |     |\n\nz\n"
        );
    }

    #[test]
    fn a_new_cell_holds_the_caret_where_the_parser_puts_it() {
        let text = "| a | b |\n| - | - |\n| 1 | 2 |";
        let doc = crate::live::parse_document(text);
        let block = block_of(&doc, |kind| matches!(kind, LiveBlockKind::Table { .. }));
        let change = table_add_row(text, &doc, block).unwrap();
        let after = crate::live::parse_document(&change.text);
        let LiveBlockKind::Table { rows, .. } = &after.blocks[block].kind else {
            panic!("still a table");
        };
        assert_eq!(rows.last().unwrap().cells[0].start, change.selection.head);
    }

    #[test]
    fn a_short_row_grows_to_the_table() {
        assert_eq!(
            table_case(table_add_column, "| a | b |\n| - | - |\n| 1 |"),
            "| a   | b   | |    |\n| --- | --- | --- |\n| 1   |     |     |"
        );
    }

    fn property_case(text: &str, line: usize) -> (LiveDocument, Property) {
        let doc = crate::live::parse_document(text);
        let block = block_of(&doc, |kind| {
            matches!(kind, LiveBlockKind::Frontmatter { .. })
        });
        let LiveBlockKind::Frontmatter { properties } = &doc.blocks[block].kind else {
            panic!("a frontmatter block");
        };
        let found = properties.iter().find(|p| p.line == line).unwrap().clone();
        (doc, found)
    }

    #[test]
    fn a_new_property_goes_last_with_the_caret_on_its_key() {
        let text = "---\na: 1\n---\n";
        assert_eq!(show(&add_property(text, 9)), "---\na: 1\n|: \n---\n");
    }

    #[test]
    fn list_items_join_the_lines_they_follow() {
        let text = "---\ntags:\n    - a\n    - b\n---\n";
        let (doc, property) = property_case(text, 1);
        assert_eq!(
            show(&property_add_item(text, &doc, &property, None)),
            "---\ntags:\n    - a\n    - b\n    - |\n---\n"
        );
        assert_eq!(
            show(&property_add_item(text, &doc, &property, Some(0))),
            "---\ntags:\n    - a\n    - |\n    - b\n---\n"
        );
    }

    #[test]
    fn other_list_shapes_become_lines_for_a_second_item() {
        for (text, want) in [
            ("---\ntags:\n---\n", "---\ntags:\n  - |\n---\n"),
            ("---\ntags: \n---\n", "---\ntags:\n  - |\n---\n"),
            ("---\ntags: one\n---\n", "---\ntags:\n  - one\n  - |\n---\n"),
            (
                "---\ntags: [a, b]\n---\n",
                "---\ntags:\n  - a\n  - b\n  - |\n---\n",
            ),
        ] {
            let (doc, property) = property_case(text, 1);
            assert_eq!(show(&property_add_item(text, &doc, &property, None)), want);
        }
    }

    #[test]
    fn items_leave_with_their_line() {
        let text = "---\ntags:\n  - a\n  - b\n---\nbody";
        let (doc, property) = property_case(text, 1);
        let caret = Selection::caret(text.len());
        let change = property_remove_item(text, &doc, &property, Some(0), caret);
        assert_eq!(show(&change), "---\ntags:\n  - b\n---\nbody|");
    }

    #[test]
    fn inline_items_stay_inline_when_one_leaves() {
        let text = "---\ntags: [a, b, c]\n---\n";
        let (doc, property) = property_case(text, 1);
        let change = property_remove_item(text, &doc, &property, Some(1), Selection::caret(0));
        assert_eq!(show(&change), "|---\ntags: [a, c]\n---\n");
    }

    #[test]
    fn a_lone_scalar_tag_clears_its_value() {
        let text = "---\ntags: one\n---\n";
        let (doc, property) = property_case(text, 1);
        let change = property_remove_item(text, &doc, &property, None, Selection::caret(0));
        assert_eq!(show(&change), "|---\ntags:\n---\n");
    }

    #[test]
    fn a_property_leaves_with_its_items() {
        let text = "---\na: 1\ntags:\n  - x\nb: 2\n---\n";
        let (doc, property) = property_case(text, 2);
        let change = remove_property(text, &doc, &property, Selection::caret(text.len()));
        assert_eq!(show(&change), "---\na: 1\nb: 2\n---\n|");
    }

    #[test]
    fn checkboxes_flip_and_the_selection_follows() {
        let text = "---\na: true\nb: 1\n---\n";
        let change = toggle_property(text, 7..11, Selection::caret(text.len()));
        assert_eq!(show(&change), "---\na: false\nb: 1\n---\n|");
        let text = "---\na: false\n---\n";
        let change = toggle_property(text, 7..12, Selection::caret(4));
        assert_eq!(show(&change), "---\n|a: true\n---\n");
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    use crate::editor::format::{Format, ListKind, format_state};

    /// `a|b` is a caret, `|a|` a forward selection.
    fn parse_case(case: &str) -> (String, Selection) {
        let first = case.find('|').expect("a caret marker");
        let second = case[first + 1..].find('|').map(|ix| first + ix);
        let text = case.replace('|', "");
        let selection = Selection {
            anchor: first,
            head: second.unwrap_or(first),
        };
        (text, selection)
    }

    fn show(change: &Change) -> String {
        let range = change.selection.range();
        if range.is_empty() {
            format!(
                "{}|{}",
                &change.text[..range.start],
                &change.text[range.end..]
            )
        } else {
            format!(
                "{}|{}|{}",
                &change.text[..range.start],
                &change.text[range.clone()],
                &change.text[range.end..]
            )
        }
    }

    fn run(input: &str, format: Format) -> String {
        let (text, selection) = parse_case(input);
        let change = apply_format(&text, selection, format);
        show(&change)
    }

    #[test]
    fn an_empty_line_starts_every_block_format_with_the_caret_after_the_marker() {
        for (format, want) in [
            (Format::H1, "# |"),
            (Format::H2, "## |"),
            (Format::H3, "### |"),
            (Format::Bullet, "- |"),
            (Format::Numbered, "1. |"),
            (Format::Task, "- [ ] |"),
            (Format::Quote, "> |"),
            (Format::CodeBlock, "```\n|\n```"),
            (Format::Hr, "---|"),
        ] {
            let (text, selection) = parse_case("|");
            let change = apply_format(&text, selection, format);
            assert_eq!(show(&change), want, "{format:?} on an empty line");
            assert!(
                change.selection.is_caret(),
                "{format:?} leaves no selection"
            );
        }
    }

    #[test]
    fn pressing_a_block_format_twice_returns_the_empty_line() {
        for format in [
            Format::H1,
            Format::H2,
            Format::H3,
            Format::Bullet,
            Format::Numbered,
            Format::Quote,
            Format::CodeBlock,
            Format::Hr,
        ] {
            let on = apply_format("", Selection::caret(0), format);
            let off = apply_format(&on.text, on.selection, format);
            assert_eq!(off.text, "", "{format:?} toggles off");
            assert_eq!(off.selection, Selection::caret(0), "{format:?} caret");
        }
    }

    #[test]
    fn a_non_empty_line_converts_and_strips_competing_prefixes() {
        for (input, format, want) in [
            ("|foo", Format::H1, "# |foo"),
            ("|foo", Format::H2, "## |foo"),
            ("## |title", Format::H1, "# |title"),
            ("# |foo", Format::Bullet, "- |foo"),
            ("## |title", Format::Task, "- [ ] |title"),
            ("- |item", Format::H1, "# |item"),
            ("- |item", Format::Numbered, "1. |item"),
            ("1. |item", Format::Bullet, "- |item"),
            ("- [ ] |task", Format::Bullet, "- |task"),
            ("- [ ] |task", Format::Quote, "> |task"),
            ("> |quote", Format::H1, "# |quote"),
            ("> |quote", Format::Bullet, "- |quote"),
            ("# |title", Format::Quote, "> |title"),
            ("- |item", Format::Task, "- [ ] |item"),
        ] {
            assert_eq!(run(input, format), want, "{input:?} as {format:?}");
        }
    }

    #[test]
    fn toggling_off_removes_only_the_target_marker() {
        for (input, format, want) in [
            ("# |title", Format::H1, "|title"),
            ("## |title", Format::H2, "|title"),
            ("- |item", Format::Bullet, "|item"),
            ("1. |item", Format::Numbered, "|item"),
            ("> |quote", Format::Quote, "|quote"),
            // another block format keeps its own prefix
            ("> # |title", Format::H1, "> |title"),
            ("> - |item", Format::Bullet, "> |item"),
            ("> # |title", Format::Quote, "# |title"),
            ("  ## |title", Format::H2, "  |title"),
        ] {
            let (text, selection) = parse_case(input);
            let change = apply_format(&text, selection, format);
            assert_eq!(show(&change), want, "toggling {format:?} off {input:?}");
        }
    }

    #[test]
    fn multi_line_selections_format_every_touched_line() {
        assert_eq!(
            run("|one\ntwo\nthree|", Format::H2),
            "## |one\n## two\n## three|"
        );
        assert_eq!(run("|one\ntwo|", Format::Bullet), "- |one\n- two|");
        assert_eq!(run("|one\ntwo|", Format::Quote), "> |one\n> two|");
        assert_eq!(run("|one\ntwo|", Format::Task), "- [ ] |one\n- [ ] two|");
        assert_eq!(run("|one\ntwo|", Format::CodeBlock), "```\n|one\ntwo|\n```");
    }

    #[test]
    fn numbered_selections_count_only_the_non_blank_lines() {
        assert_eq!(
            run("|alpha\n\nbeta|", Format::Numbered),
            "1. |alpha\n\n2. beta|"
        );
        assert_eq!(run("|one\ntwo|", Format::Numbered), "1. |one\n2. two|");
    }

    #[test]
    fn a_multi_line_selection_toggles_off_together() {
        let on = apply_format(
            "one\ntwo\nthree",
            Selection {
                anchor: 0,
                head: 13,
            },
            Format::H2,
        );
        assert_eq!(
            on.text, "## one\n## two\n## three",
            "heading applied to every line"
        );
        let off = apply_format(&on.text, on.selection, Format::H2);
        assert_eq!(off.text, "one\ntwo\nthree");
        assert_eq!(
            show(&off),
            "|one\ntwo\nthree|",
            "the selection still covers the content"
        );
    }

    #[test]
    fn a_code_block_selection_toggles_the_fences_off() {
        let wrapped = apply_format(
            "one\ntwo",
            Selection { anchor: 0, head: 7 },
            Format::CodeBlock,
        );
        assert_eq!(show(&wrapped), "```\n|one\ntwo|\n```");
        let unwrapped = apply_format(&wrapped.text, wrapped.selection, Format::CodeBlock);
        assert_eq!(show(&unwrapped), "|one\ntwo|");
    }

    #[test]
    fn task_flow_starts_an_empty_line_and_flips_the_checkbox() {
        let started = apply_format("", Selection::caret(0), Format::Task);
        assert_eq!(show(&started), "- [ ] |");
        // continue typing on the started task, then Enter starts the next item
        let typed = format!("{}task", started.text);
        let entered = enter(&typed, Selection::caret(typed.len()));
        assert_eq!(show(&entered), "- [ ] task\n- [ ] |");

        let flipped = apply_format("- [ ] task", Selection::caret(10), Format::Task);
        assert_eq!(show(&flipped), "- [x] task|");
        let back = apply_format("- [x] task", Selection::caret(10), Format::Task);
        assert_eq!(show(&back), "- [ ] task|");
    }

    #[test]
    fn a_mixed_task_selection_keeps_existing_tasks_and_converts_the_rest() {
        let input = "- [x] |done\npara|";
        let (text, selection) = parse_case(input);
        let change = apply_format(&text, selection, Format::Task);
        assert_eq!(show(&change), "- [x] |done\n- [ ] para|");
        let (text, selection) = parse_case("|- [ ] a\n- [ ] b|");
        let change = apply_format(&text, selection, Format::Task);
        assert_eq!(show(&change), "|- [x] a\n- [x] b|");
    }

    const TABLE_TEXT: &str = "|   |   |\n| --- | --- |\n|   |   |\n|   |   |";

    #[test]
    fn inserting_a_table_puts_the_caret_in_the_first_header_cell() {
        let change = insert_table("", Selection::caret(0));
        assert_eq!(change.text, TABLE_TEXT);
        assert_eq!(change.selection, Selection::caret(2));
        assert!(change.selection.is_caret());

        let doc = live::parse_document(&change.text);
        let block = doc
            .blocks
            .iter()
            .find_map(|block| match &block.kind {
                LiveBlockKind::Table { columns, rows, .. } => Some((columns, rows)),
                _ => None,
            })
            .expect("a table block");
        assert_eq!(block.0.len(), 2, "two columns");
        assert_eq!(block.1.len(), 3, "header + two body rows");
        assert_eq!(
            block.1[0].cells[0].start, 2,
            "the caret sits where the parser puts the first blank header cell"
        );
        assert_eq!(block.1[2].cells.len(), 2, "body rows have two cells");
    }

    #[test]
    fn inserting_a_table_places_it_on_its_own_lines() {
        let table_at_end = insert_table("hello", Selection::caret(5));
        assert_eq!(table_at_end.text, format!("hello\n{TABLE_TEXT}"));
        assert_eq!(table_at_end.selection, Selection::caret(5 + 1 + 2));

        let after_newline = insert_table("hello\n", Selection::caret(6));
        assert_eq!(after_newline.text, format!("hello\n{TABLE_TEXT}"));
        assert_eq!(after_newline.selection, Selection::caret(6 + 2));

        let before_a_line = insert_table("a\nb", Selection::caret(2));
        assert_eq!(before_a_line.text, format!("a\n{TABLE_TEXT}\n\nb"));
        assert_eq!(before_a_line.selection, Selection::caret(2 + 2));

        // a selection is replaced by the inserted block
        let replaced = insert_table("x\ny\nz", Selection { anchor: 2, head: 3 });
        assert_eq!(replaced.text, format!("x\n{TABLE_TEXT}\n\nz"));
        assert_eq!(replaced.selection, Selection::caret(2 + 2));
    }

    #[test]
    fn inserting_a_callout_puts_the_caret_on_the_content_line() {
        let change = insert_callout("", Selection::caret(0));
        assert_eq!(change.text, "> [!note]\n> ");
        assert_eq!(change.selection, Selection::caret(12));
        assert!(change.selection.is_caret());

        let doc = live::parse_document(&change.text);
        let LiveBlockKind::Callout { callout, .. } = &doc.blocks[0].kind else {
            panic!("a callout block");
        };
        assert_eq!(callout, "note");
        let state = format_state(&doc, 12..12);
        assert!(state.quote, "the content line is quoted");
        assert!(state.is_active(Format::Quote));
        assert!(!state.is_active(Format::CodeBlock));

        let after_text = insert_callout("hello", Selection::caret(5));
        assert_eq!(after_text.text, "hello\n> [!note]\n> ");
        assert_eq!(after_text.selection, Selection::caret(5 + 1 + 12));
    }

    #[test]
    fn format_state_reports_the_caret_lines_block() {
        for (text, caret, heading, list, quote, code_block) in [
            ("# title", 3, Some(1), None, false, false),
            ("## title", 4, Some(2), None, false, false),
            ("### title", 5, Some(3), None, false, false),
            ("- item", 3, None, Some(ListKind::Bullet), false, false),
            ("1. item", 4, None, Some(ListKind::Numbered), false, false),
            ("- [ ] item", 7, None, Some(ListKind::Task), false, false),
            ("- [x] item", 7, None, Some(ListKind::Task), false, false),
            ("> quote", 4, None, None, true, false),
            ("plain", 2, None, None, false, false),
        ] {
            let doc = live::parse_document(text);
            let state = format_state(&doc, caret..caret);
            assert_eq!(
                (state.heading, state.list, state.quote, state.code_block),
                (heading, list, quote, code_block),
                "{text:?}"
            );
        }

        // a selection reads the line it starts on
        let doc = live::parse_document("## one\ntwo");
        let state = format_state(&doc, 0..8);
        assert_eq!(state.heading, Some(2));
        assert!(state.is_active(Format::H2));
        assert!(!state.is_active(Format::H1));

        // a callout is a quote, not a code block
        let doc = live::parse_document("> [!note]\n> body");
        let state = format_state(&doc, 13..13);
        assert!(state.quote);
        assert!(state.is_active(Format::Quote));

        // fenced and indented code both light the code-block state
        let doc = live::parse_document("```rust\nfn main() {}\n```");
        for caret in [0, 4, 20] {
            let state = format_state(&doc, caret..caret);
            assert!(state.code_block, "fence or body at {caret}");
            assert!(state.is_active(Format::CodeBlock));
            assert!(!state.is_active(Format::Quote));
        }
        let doc = live::parse_document("para\n\n    indented");
        let state = format_state(&doc, 10..10);
        assert!(state.code_block);

        let active = format_state(&live::parse_document("- [ ] a"), 2..2);
        assert!(active.is_active(Format::Task));
        assert!(!active.is_active(Format::Bullet));
        assert!(!active.is_active(Format::Numbered));
        assert!(!active.is_active(Format::Bold));
        assert!(!active.is_active(Format::Hr));
    }

    #[test]
    fn hr_is_separated_from_preceding_text_and_never_a_setext_underline() {
        for (input, want, rule_line) in [
            ("|", "---|", 0usize),
            ("hello|", "hello\n\n---|", 2),
            ("a\n|b", "a\n\n---|\nb", 2),
            ("a\n|", "a\n\n---|", 2),
            ("a\n\n|b", "a\n\n---|\nb", 2),
        ] {
            let (text, selection) = parse_case(input);
            let change = apply_format(&text, selection, Format::Hr);
            assert_eq!(show(&change), want, "{input:?}");
            let doc = live::parse_document(&change.text);
            assert!(
                matches!(doc.lines[rule_line].kind, LiveLineKind::Rule),
                "{input:?} produced {:?}",
                doc.lines[rule_line].kind
            );
        }
    }

    #[test]
    fn hr_does_not_split_a_setext_underline() {
        for (text, caret) in [
            ("a\n---\nb", 4),
            ("a\n===\nb", 4),
            ("a\n---", 5),
            // the heading's text line is half of the same setext pair
            ("a\n---\nb", 0),
            ("a\n---\nb", 1),
            ("a\n===\nb", 0),
            ("Title\n---", 2),
            ("Title\n---", 5),
        ] {
            let change = apply_format(text, Selection::caret(caret), Format::Hr);
            assert_eq!(change.text, text, "text preserved at caret {caret}");
            assert_eq!(
                change.selection,
                Selection::caret(caret),
                "selection preserved"
            );
        }
        let doc = live::parse_document("a\n---\nb");
        assert!(matches!(
            doc.lines[0].kind,
            LiveLineKind::Heading { level: 2, .. }
        ));
        assert!(matches!(doc.lines[1].kind, LiveLineKind::SetextUnderline));
    }

    #[test]
    fn hr_preserves_selected_text_and_only_removes_rule_lines() {
        let (text, selection) = parse_case("|---\ntext|");
        let change = apply_format(&text, selection, Format::Hr);
        assert_eq!(change.text, "---\ntext\n\n---");
        assert_eq!(show(&change), "|---\ntext|\n\n---");
        assert!(change.text.contains("text"), "selected text survives");
        assert_eq!(change.selection.range(), 0..8);

        // a collapsed caret on a rule does turn it off
        let off = apply_format("a\n\n---", Selection::caret(6), Format::Hr);
        assert_eq!(off.text, "a\n\n");
        assert_eq!(off.selection, Selection::caret(3));

        // a selection of only rule lines removes them
        let removed = apply_format("---", Selection { anchor: 0, head: 3 }, Format::Hr);
        assert_eq!(removed.text, "");
    }

    #[test]
    fn setext_headings_convert_and_toggle_from_text_and_underline() {
        // the active level toggles off: the underline goes, the text stays
        assert_eq!(run("Ti|tle\n---", Format::H2), "Ti|tle");
        assert_eq!(run("Ti|tle\n===", Format::H1), "Ti|tle");
        // a caret on the underline works the same
        assert_eq!(run("Title\n--|-\nbody", Format::H2), "Title|\nbody");
        assert_eq!(run("Title\n=|==\nbody", Format::H1), "Title|\nbody");
        // another level converts to ATX and removes the underline
        assert_eq!(run("Ti|tle\n---", Format::H1), "# Ti|tle");
        assert_eq!(run("Ti|tle\n===", Format::H2), "## Ti|tle");
        assert_eq!(run("Ti|tle\n---", Format::H3), "### Ti|tle");
        assert_eq!(run("Title\n=|==\nbody", Format::H2), "## Title|\nbody");
        // other block formats remove the underline and convert the text line
        assert_eq!(run("Ti|tle\n---", Format::Bullet), "- Ti|tle");
        assert_eq!(run("Ti|tle\n---", Format::Numbered), "1. Ti|tle");
        assert_eq!(run("Ti|tle\n---", Format::Task), "- [ ] Ti|tle");
        assert_eq!(run("Ti|tle\n---", Format::Quote), "> Ti|tle");
        // a selection covering both lines toggles the heading off
        assert_eq!(run("|Title\n---|", Format::H2), "|Title|");

        // converted, the result is ordinary ATX with no stray underline
        let (text, selection) = parse_case("Ti|tle\n---");
        let change = apply_format(&text, selection, Format::H1);
        let doc = live::parse_document(&change.text);
        assert_eq!(doc.lines.len(), 1);
        assert!(matches!(
            doc.lines[0].kind,
            LiveLineKind::Heading { level: 1, .. }
        ));
    }

    #[test]
    fn an_inserted_table_does_not_absorb_following_content() {
        let cases: [(&str, Range<usize>, String, usize); 8] = [
            ("", 0..0, TABLE_TEXT.to_string(), 2),
            ("hello", 0..0, format!("{TABLE_TEXT}\n\nhello"), 2),
            ("hello", 5..5, format!("hello\n{TABLE_TEXT}"), 5 + 1 + 2),
            ("ab", 1..1, format!("a\n{TABLE_TEXT}\n\nb"), 1 + 1 + 2),
            ("a\nb", 2..2, format!("a\n{TABLE_TEXT}\n\nb"), 2 + 2),
            ("a\nb", 3..3, format!("a\nb\n{TABLE_TEXT}"), 3 + 1 + 2),
            ("a\n\nb", 3..3, format!("a\n\n{TABLE_TEXT}\n\nb"), 3 + 2),
            // already blank-line-separated: no extra blank line
            ("a\n\nb", 0..1, format!("{TABLE_TEXT}\n\nb"), 2),
        ];
        for (text, range, want, caret) in cases {
            let change = insert_table(
                text,
                Selection {
                    anchor: range.start,
                    head: range.end,
                },
            );
            assert_eq!(change.text, want, "table in {text:?}");
            assert_eq!(change.selection, Selection::caret(caret), "{text:?}");
            let doc = live::parse_document(&change.text);
            let tables: Vec<&crate::live::LiveBlock> = doc
                .blocks
                .iter()
                .filter(|block| matches!(block.kind, LiveBlockKind::Table { .. }))
                .collect();
            assert_eq!(tables.len(), 1, "one table in {text:?}");
            let LiveBlockKind::Table { columns, rows, .. } = &tables[0].kind else {
                unreachable!("filtered to tables");
            };
            assert_eq!(columns.len(), 2, "{text:?}");
            assert_eq!(rows.len(), 3, "header + 2 body rows in {text:?}");
            assert!(
                rows.iter().all(|row| row.cells.len() == 2),
                "two cells per row in {text:?}"
            );
            // whatever follows the table is a paragraph, not another row
            let after = tables[0].lines.end;
            if let Some(next) = doc.lines.get(after..).and_then(|lines| {
                lines
                    .iter()
                    .find(|line| !matches!(line.kind, LiveLineKind::Blank))
            }) {
                assert!(
                    matches!(next.kind, LiveLineKind::Paragraph),
                    "following line {next:?} in {text:?}"
                );
            }
        }
    }

    #[test]
    fn numbered_lists_renumber_their_neighbours() {
        // adding an item between existing ordered items keeps them sequential
        assert_eq!(run("1. a\n|b\n2. c", Format::Numbered), "1. a\n2. |b\n3. c");
        assert_eq!(run("1. a\n|b\nc|", Format::Numbered), "1. a\n2. |b\n3. c|");
        // removing the middle, first or last item renumbers the neighbours
        assert_eq!(run("1. a\n2. |b\n3. c", Format::Numbered), "1. a\n|b\n2. c");
        assert_eq!(run("1. |a\n2. b\n3. c", Format::Numbered), "|a\n1. b\n2. c");
        assert_eq!(run("1. a\n2. b\n3. |c", Format::Numbered), "1. a\n2. b\n|c");
    }

    #[test]
    fn a_whitespace_only_line_puts_the_caret_after_the_marker() {
        for (format, want) in [
            (Format::H1, "   # |"),
            (Format::H2, "   ## |"),
            (Format::Bullet, "   - |"),
            (Format::Numbered, "   1. |"),
            (Format::Task, "   - [ ] |"),
            (Format::Quote, "   > |"),
        ] {
            let (text, selection) = parse_case("|   ");
            let change = apply_format(&text, selection, format);
            assert_eq!(show(&change), want, "{format:?}");
            assert!(
                change.selection.is_caret(),
                "{format:?} leaves no selection"
            );
        }
    }

    #[test]
    fn a_code_block_selection_overlapping_a_fence_removes_the_fences() {
        let (text, selection) = parse_case("|```\ncode\n```\nafte|r");
        let change = apply_format(&text, selection, Format::CodeBlock);
        assert_eq!(change.text, "code\nafter");
        assert_eq!(show(&change), "|code\nafte|r");
        assert!(!change.text.contains("```"));
    }

    #[test]
    fn frontmatter_and_table_lines_are_not_formatted() {
        let frontmatter = "---\ntitle: x\n---\nbody";
        let caret = 7;
        for format in [
            Format::H1,
            Format::H2,
            Format::H3,
            Format::Bullet,
            Format::Numbered,
            Format::Task,
            Format::Quote,
            Format::CodeBlock,
            Format::Hr,
        ] {
            let change = apply_format(frontmatter, Selection::caret(caret), format);
            assert_eq!(
                change.text, frontmatter,
                "{format:?} left frontmatter alone"
            );
            assert_eq!(
                change.selection,
                Selection::caret(caret),
                "{format:?} caret"
            );
        }

        // a table row is a paragraph line in a Table block: leave it alone
        let table = "| a | b |\n| - | - |\n| c | d |\n\nafter";
        for caret in [table.find('a').unwrap(), table.find('c').unwrap()] {
            for format in [
                Format::H1,
                Format::H2,
                Format::H3,
                Format::Bullet,
                Format::Numbered,
                Format::Task,
                Format::Quote,
                Format::CodeBlock,
                Format::Hr,
            ] {
                let change = apply_format(table, Selection::caret(caret), format);
                assert_eq!(change.text, table, "{format:?} left the table alone");
                assert_eq!(
                    change.selection,
                    Selection::caret(caret),
                    "{format:?} caret in table"
                );
            }
        }
        // a paragraph after the table still formats, and the table survives
        let after = table.find("after").unwrap();
        let change = apply_format(table, Selection::caret(after), Format::H1);
        assert!(
            change.text.contains("# after"),
            "body after a table formats"
        );
        let doc = live::parse_document(&change.text);
        assert!(
            doc.blocks
                .iter()
                .any(|block| matches!(block.kind, LiveBlockKind::Table { .. }))
        );
    }
}

#[cfg(test)]
mod next_format_tests {
    use super::*;
    use crate::editor::format::{Format, format_state};

    fn parse_case(case: &str) -> (String, Selection) {
        let first = case.find('|').expect("a caret marker");
        let second = case[first + 1..].find('|').map(|ix| first + ix);
        let text = case.replace('|', "");
        let selection = Selection {
            anchor: first,
            head: second.unwrap_or(first),
        };
        (text, selection)
    }

    fn show(change: &Change) -> String {
        let range = change.selection.range();
        if range.is_empty() {
            format!(
                "{}|{}",
                &change.text[..range.start],
                &change.text[range.end..]
            )
        } else {
            format!(
                "{}|{}|{}",
                &change.text[..range.start],
                &change.text[range.clone()],
                &change.text[range.end..]
            )
        }
    }

    fn run(input: &str, format: Format) -> String {
        let (text, selection) = parse_case(input);
        show(&apply_format(&text, selection, format))
    }

    #[test]
    fn highlight_wraps_and_toggles_like_the_other_inline_formats() {
        assert_eq!(run("hello |world|", Format::Highlight), "hello ==|world|==");
        assert_eq!(run("==wo|rd==", Format::Highlight), "wo|rd");
        assert_eq!(run("|", Format::Highlight), "==|==");
        assert_eq!(run("==|word|==", Format::Highlight), "|word|");

        let change = apply_format("", Selection::caret(0), Format::Highlight);
        assert_eq!(change.text, "====");
        assert_eq!(change.selection, Selection::caret(2));
        assert!(change.selection.is_caret());

        // the parser reads the wrapped result as a highlight
        let text = "==word==";
        let spans = live::parse(text);
        let body = spans
            .iter()
            .find(|span| &text[span.range.clone()] == "word")
            .expect("the highlighted word does not split");
        assert!(body.emphasis.highlight);
        assert!(matches!(
            body.kind,
            MarkdownLiveKind::Emphasis {
                highlight: true,
                ..
            }
        ));

        // inline formats are not line state
        let state = format_state(&live::parse_document(text), 2..2);
        assert!(!state.is_active(Format::Highlight));
    }

    #[test]
    fn a_footnote_uses_the_smallest_free_number_and_appends_its_definition() {
        let empty = insert_footnote("", Selection::caret(0));
        assert_eq!(empty.text, "[^1]\n\n[^1]: ");
        assert_eq!(empty.selection, Selection::caret(4));
        assert!(empty.selection.is_caret());

        // existing references `[^1]` and `[^3]` leave 2 free
        let existing = insert_footnote("[^1] and [^3]", Selection::caret(0));
        assert_eq!(existing.text, "[^2][^1] and [^3]\n\n[^2]: ");
        assert_eq!(existing.selection, Selection::caret(4));

        // definition labels count too
        let definitions = "body\n\n[^1]: one\n[^3]: three";
        let change = insert_footnote(definitions, Selection::caret(4));
        assert_eq!(change.text, "body[^2]\n\n[^1]: one\n[^3]: three\n\n[^2]: ");
        assert_eq!(change.selection, Selection::caret(8));
    }

    #[test]
    fn selecting_text_replaces_it_with_the_footnote_reference() {
        let change = insert_footnote(
            "hello world",
            Selection {
                anchor: 6,
                head: 11,
            },
        );
        assert_eq!(change.text, "hello [^1]\n\n[^1]: ");
        assert_eq!(change.selection, Selection::caret(10));
        assert_eq!(
            &change.text[6..10],
            "[^1]",
            "the caret sits immediately after the reference"
        );
    }

    #[test]
    fn footnote_spacing_before_the_definition_follows_the_body() {
        for (text, caret, want) in [
            ("hello", 5, "hello[^1]\n\n[^1]: "),
            ("hello\n", 5, "hello[^1]\n\n[^1]: "),
            ("hello\n\n", 5, "hello[^1]\n\n[^1]: "),
            ("hello\n\n\n", 5, "hello[^1]\n\n\n[^1]: "),
            // a caret at the very end after the newline still inserts the
            // reference in the body before the definition
            ("hello\n", 6, "hello\n[^1]\n\n[^1]: "),
        ] {
            let change = insert_footnote(text, Selection::caret(caret));
            assert_eq!(change.text, want, "text {text:?} caret {caret}");
            assert_eq!(
                change.selection,
                Selection::caret(caret + 4),
                "caret sits after the reference for {text:?} caret {caret}"
            );
        }
    }

    #[test]
    fn footnote_labels_in_code_and_frontmatter_do_not_count_but_table_cells_do() {
        for text in ["```\n[^1]\n```\nbody", "---\nref: [^1]\n---\nbody"] {
            let caret = text.len();
            let change = insert_footnote(text, Selection::caret(caret));
            assert!(
                change.text.ends_with("[^1]\n\n[^1]: "),
                "labels outside the body are ignored for {text:?}: {:?}",
                change.text
            );
            assert_eq!(change.selection, Selection::caret(caret + 4));
        }

        // a table cell is ordinary content now: its `[^1]` occupies 1
        let table = "| a | b |\n| - | - |\n| [^1] | x |\n\nbody";
        let caret = table.len();
        let change = insert_footnote(table, Selection::caret(caret));
        assert!(
            change.text.ends_with("body[^2]\n\n[^2]: "),
            "a table-cell label counts: {:?}",
            change.text
        );
        assert_eq!(change.selection, Selection::caret(caret + 4));
    }

    #[test]
    fn footnote_insert_is_refused_inside_code_and_frontmatter() {
        for (text, caret) in [
            ("```\ncode", 8),
            ("```\ncode\n```", 8),
            ("---\ntitle: x\n---\nbody", 7),
        ] {
            let change = insert_footnote(text, Selection::caret(caret));
            assert_eq!(change.text, text, "literal line left alone for {text:?}");
            assert_eq!(
                change.selection,
                Selection::caret(caret),
                "selection left alone for {text:?}"
            );
        }

        // normal text and table cells still insert
        let normal = insert_footnote("hello", Selection::caret(5));
        assert_eq!(normal.text, "hello[^1]\n\n[^1]: ");
        let table = "| a | b |\n| - | - |\n| c | d |";
        let caret = table.find('c').unwrap();
        let change = insert_footnote(table, Selection::caret(caret));
        let body = format!("{}[^1]{}", &table[..caret], &table[caret..]);
        assert_eq!(change.text, format!("{body}\n\n[^1]: "));
        assert_eq!(change.selection, Selection::caret(caret + 4));

        // a table cell counts existing labels too, including in itself
        let counted = "| [^1] | b |\n| - | - |\n| c | d |";
        let caret = counted.find('c').unwrap();
        let change = insert_footnote(counted, Selection::caret(caret));
        assert!(change.text.ends_with("\n\n[^2]: "), "{:?}", change.text);
        assert_eq!(change.selection, Selection::caret(caret + 4));
    }

    #[test]
    fn slash_token_acceptance_applies_the_format_in_one_change() {
        let heading = apply_format_removing("/h1", Selection::caret(3), 0..3, Format::H1);
        assert_eq!(show(&heading), "# |");
        assert_eq!(heading.selection, Selection::caret(2));

        let highlight =
            apply_format_removing("/highlight", Selection::caret(10), 0..10, Format::Highlight);
        assert_eq!(show(&highlight), "==|==");
        assert_eq!(highlight.selection, Selection::caret(2));
        assert_eq!(highlight.text, "====");

        let bullet = apply_format_removing("/bullet", Selection::caret(7), 0..7, Format::Bullet);
        assert_eq!(show(&bullet), "- |");
    }

    #[test]
    fn removing_a_token_maps_a_caret_after_the_range() {
        let change = apply_format_removing("abc/h1", Selection::caret(6), 3..6, Format::H1);
        assert_eq!(change.text, "# abc");
        assert_eq!(change.selection, Selection::caret(5));

        // a selection after the removed token is shifted, not collapsed
        let text = "x/h1yz";
        let change = apply_format_removing(
            text,
            Selection { anchor: 4, head: 6 },
            1..4,
            Format::Highlight,
        );
        assert_eq!(change.text, "x==yz==");
        assert_eq!(change.selection, Selection { anchor: 3, head: 5 });
    }

    const TABLE_TEXT: &str = "|   |   |\n| --- | --- |\n|   |   |\n|   |   |";

    #[test]
    fn insert_removing_ops_accept_slash_tokens() {
        let table = insert_table_removing("/table", Selection::caret(6), 0..6);
        assert_eq!(table.text, TABLE_TEXT);
        assert_eq!(table.selection, Selection::caret(2));

        let callout = insert_callout_removing("/callout", Selection::caret(8), 0..8);
        assert_eq!(callout.text, "> [!note]\n> ");
        assert_eq!(callout.selection, Selection::caret(12));

        let footnote = insert_footnote_removing("/footnote", Selection::caret(9), 0..9);
        assert_eq!(footnote.text, "[^1]\n\n[^1]: ");
        assert_eq!(footnote.selection, Selection::caret(4));
    }

    #[test]
    fn insert_removing_maps_selection_and_clamps_char_boundaries() {
        // a caret after the removed token shifts left with the text and the
        // block lands at the mapped caret
        let text = "abc/h1 def";
        let callout = insert_callout_removing(text, Selection::caret(10), 3..6);
        assert_eq!(callout.text, "abc def\n> [!note]\n> ");
        assert_eq!(callout.selection, Selection::caret(20));

        // a range ending inside a multibyte char clamps down to its boundary
        let text = "/tableé";
        let table = insert_table_removing(text, Selection::caret(6), 0..7);
        assert_eq!(table.text, format!("{TABLE_TEXT}\n\né"));
        assert_eq!(table.selection, Selection::caret(2));
    }
}
