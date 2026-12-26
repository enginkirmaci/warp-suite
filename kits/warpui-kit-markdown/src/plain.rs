//! The text a reader sees in the live editor, without its markdown syntax.
//!
//! Copying a selection in a markdown surface used to put the source bytes on
//! the clipboard: bold markers next to rendered bold text, link labels beside
//! their hidden URLs, fence lines around code. [`plain_text_range`] projects
//! the same line model the editor paints from onto what is actually shown, so
//! Copy gives normal prose while the separate "Copy as Markdown" command keeps
//! the source. Frontmatter is the properties panel, not prose, so its YAML is
//! left to Copy as Markdown as well.

use std::ops::Range;

use crate::live::{
    InlineObjectKind, LiveBlockKind, LiveDocument, LiveLine, LiveLineKind, MarkdownLiveKind,
    MarkdownLiveSpan, parse_document,
};

/// The whole document as plain text.
pub fn plain_text(text: &str) -> String {
    plain_text_range(text, 0..text.len())
}

/// The plain text a reader sees for the source `range`.
///
/// The range is in source bytes, so a host can pass a selection or a copied
/// line directly. Text hidden as syntax (emphasis markers, link targets,
/// fences, table rules, list markers, ...) contributes nothing; a selection
/// that only covers syntax therefore copies an empty string. Newlines are
/// kept where the selection covers them, so selecting across paragraphs keeps
/// them apart.
pub fn plain_text_range(text: &str, range: Range<usize>) -> String {
    let selected = clamp_range(text, range);
    if selected.is_empty() {
        return String::new();
    }
    let doc = parse_document(text);
    let mut out = String::new();
    for index in 0..doc.lines.len() {
        if line_is_hidden(&doc, index) {
            continue;
        }
        let line = &doc.lines[index];
        emit_line(text, &doc, index, &selected, &mut out);
        let next_start = doc
            .lines
            .get(index + 1)
            .map_or(text.len(), |next| next.range.start);
        if overlaps(&(line.range.end..next_start), &selected) {
            out.push('\n');
        }
    }
    out
}

fn clamp_range(text: &str, range: Range<usize>) -> Range<usize> {
    let len = text.len();
    let mut start = range.start.min(len);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = range.end.min(len).max(start);
    while end < len && !text.is_char_boundary(end) {
        end += 1;
    }
    start..end
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// Lines that render as structure rather than text: frontmatter, code fences,
/// table delimiter rows, horizontal rules and setext underlines.
fn line_is_hidden(doc: &LiveDocument, index: usize) -> bool {
    let line = &doc.lines[index];
    // A note that opens with frontmatter renders its properties panel and
    // then starts the body. Drop the blank separator that followed the closing
    // fence too, or copying the whole document would start with an empty line.
    if line.kind == LiveLineKind::Blank
        && let Some(block) = doc
            .blocks
            .iter()
            .find(|block| matches!(block.kind, LiveBlockKind::Frontmatter { .. }))
        && index >= block.lines.end
        && doc.lines[block.lines.end..index]
            .iter()
            .all(|line| line.kind == LiveLineKind::Blank)
    {
        return true;
    }
    if let Some(block) = line.block.map(|block| &doc.blocks[block]) {
        match &block.kind {
            LiveBlockKind::Frontmatter { .. } => return true,
            LiveBlockKind::Table { delimiter, .. } if index == *delimiter => return true,
            LiveBlockKind::Code { .. } if line.kind == LiveLineKind::Fence => return true,
            _ => {}
        }
    }
    matches!(
        line.kind,
        LiveLineKind::Fence
            | LiveLineKind::SetextUnderline
            | LiveLineKind::Rule
            | LiveLineKind::Frontmatter
    )
}

fn emit_line(
    text: &str,
    doc: &LiveDocument,
    index: usize,
    selected: &Range<usize>,
    out: &mut String,
) {
    let line = &doc.lines[index];
    let block = line.block.map(|block| &doc.blocks[block]);
    if let Some(block) = block {
        match &block.kind {
            LiveBlockKind::Table { rows, .. } => {
                if let Some(row) = rows.iter().find(|row| row.line == index) {
                    emit_table_row(text, line, row, selected, out);
                }
                return;
            }
            LiveBlockKind::Callout {
                callout,
                marker,
                title,
            } if index == block.lines.start => {
                match title {
                    Some(title) => emit_inline(text, line, title.clone(), selected, out),
                    None => push_synthetic(out, &capitalize(callout), marker.clone(), selected),
                }
                return;
            }
            LiveBlockKind::Code { .. } => {
                // fences are hidden lines; the code between them is verbatim
                if line.kind != LiveLineKind::Fence {
                    push_text(out, text, line.range.clone(), selected);
                }
                return;
            }
            _ => {}
        }
    }

    let after_quote = line
        .quote
        .as_ref()
        .map_or(line.range.start, |quote| quote.range.end);
    match &line.kind {
        LiveLineKind::Heading { marker, .. } => emit_inline(
            text,
            line,
            marker.end.max(after_quote)..line.range.end,
            selected,
            out,
        ),
        LiveLineKind::List(item) => emit_inline(
            text,
            line,
            item.content_start().max(after_quote)..line.range.end,
            selected,
            out,
        ),
        LiveLineKind::ListContinuation { .. } => {
            let ws = leading_whitespace(&text[line.range.clone()]);
            emit_inline(
                text,
                line,
                (line.range.start + ws).max(after_quote)..line.range.end,
                selected,
                out,
            );
        }
        LiveLineKind::FootnoteDefinition { marker, .. } => emit_inline(
            text,
            line,
            marker.end.max(after_quote)..line.range.end,
            selected,
            out,
        ),
        LiveLineKind::IndentedCode => {
            let ws = leading_whitespace(&text[line.range.clone()]);
            push_text(
                out,
                text,
                (line.range.start + ws).max(after_quote)..line.range.end,
                selected,
            );
        }
        LiveLineKind::Fence | LiveLineKind::Code => {
            push_text(out, text, line.range.clone(), selected);
        }
        // frontmatter is a properties panel, not body text; hidden above and
        // never reached, but the match stays exhaustive for future line kinds
        LiveLineKind::Frontmatter => {}
        LiveLineKind::Blank
        | LiveLineKind::Paragraph
        | LiveLineKind::SetextUnderline
        | LiveLineKind::Rule => {
            emit_inline(text, line, after_quote..line.range.end, selected, out);
        }
    }
}

fn leading_whitespace(body: &str) -> usize {
    body.len() - body.trim_start_matches([' ', '\t']).len()
}

fn push_text(out: &mut String, text: &str, source: Range<usize>, selected: &Range<usize>) {
    let start = source.start.max(selected.start).min(source.end);
    let end = source.end.min(selected.end).max(start);
    if start < end {
        out.push_str(&text[start..end]);
    }
}

/// A piece of rendered text with no source slice of its own (a callout's
/// default title, a table cell separator). It belongs to the row when the
/// selection touches the source it stands for.
fn push_synthetic(out: &mut String, literal: &str, anchor: Range<usize>, selected: &Range<usize>) {
    if overlaps(&anchor, selected) {
        out.push_str(literal);
    }
}

fn emit_table_row(
    text: &str,
    line: &LiveLine,
    row: &crate::live::TableRow,
    selected: &Range<usize>,
    out: &mut String,
) {
    for (index, cell) in row.cells.iter().enumerate() {
        if index > 0 {
            let gap = row.cells[index - 1].end..cell.start;
            if overlaps(&gap, selected) {
                out.push('\t');
            }
        }
        emit_inline(text, line, cell.clone(), selected, out);
    }
}

/// Walk the inline spans of one source range, keeping what renders and
/// dropping hidden syntax. `allowed` excludes line prefixes already consumed
/// by the caller (heading hashes, list markers, quote markers).
fn emit_inline(
    text: &str,
    line: &LiveLine,
    allowed: Range<usize>,
    selected: &Range<usize>,
    out: &mut String,
) {
    let allowed = allowed.start.max(line.range.start)..allowed.end.min(line.range.end);
    if !overlaps(&allowed, selected) {
        return;
    }
    for span in &line.spans {
        let start = span.range.start.max(allowed.start).max(selected.start);
        let end = span.range.end.min(allowed.end).min(selected.end);
        if start >= end {
            continue;
        }
        match span.kind {
            MarkdownLiveKind::Marker
            | MarkdownLiveKind::HeadingMarker
            | MarkdownLiveKind::ListMarker
            | MarkdownLiveKind::TaskOpen
            | MarkdownLiveKind::TaskDone
            | MarkdownLiveKind::QuoteMarker
            | MarkdownLiveKind::HorizontalRule
            | MarkdownLiveKind::CodeFence => {}
            MarkdownLiveKind::Comment => {
                // The delimiters are syntax; the note content stays.
                if span.range.len() >= 4
                    && text[span.range.clone()].starts_with("%%")
                    && text[span.range.clone()].ends_with("%%")
                {
                    push_text(
                        out,
                        text,
                        span.range.start + 2..span.range.end - 2,
                        selected,
                    );
                }
            }
            MarkdownLiveKind::LinkUrl => {
                if link_url_is_visible(text, line, span) {
                    out.push_str(&text[start..end]);
                }
            }
            MarkdownLiveKind::Embed => {
                if let Some(object) = line.objects.iter().find(|object| {
                    object.range.start <= span.range.start && span.range.end <= object.range.end
                }) && let InlineObjectKind::Image { src, .. } = &object.kind
                {
                    push_synthetic(out, src, span.range.clone(), selected);
                }
            }
            _ => out.push_str(&text[start..end]),
        }
    }
}

/// A link's URL renders only when it is the link itself: a bare URL or an
/// autolink. In `[label](url)` and `![alt](src)` it is hidden source.
fn link_url_is_visible(text: &str, line: &LiveLine, span: &MarkdownLiveSpan) -> bool {
    let Some(object) = line.objects.iter().find(|object| {
        object.range.start <= span.range.start && span.range.end <= object.range.end
    }) else {
        return true;
    };
    match &object.kind {
        InlineObjectKind::Link { .. } | InlineObjectKind::Image { .. } => {
            let source = &text[object.range.clone()];
            !(source.starts_with('[') || source.starts_with("!["))
        }
        InlineObjectKind::WikiLink { .. } => true,
    }
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{plain_text, plain_text_range};

    #[test]
    fn headings_and_inline_syntax_become_their_rendered_text() {
        assert_eq!(
            plain_text("# Title\n\n**bold** and *italic* with ~~gone~~ and `code`"),
            "Title\n\nbold and italic with gone and code"
        );
    }

    #[test]
    fn links_keep_their_label_and_autolinks_keep_their_url() {
        assert_eq!(
            plain_text(
                "see [docs](https://example.com/a) and https://example.com and <https://e.co>"
            ),
            "see docs and https://example.com and https://e.co"
        );
    }

    #[test]
    fn images_keep_their_alt_text() {
        assert_eq!(
            plain_text("before ![a diagram](diagram.png) after"),
            "before a diagram after"
        );
    }

    #[test]
    fn lists_and_tasks_drop_their_markers_and_boxes() {
        assert_eq!(
            plain_text("- one\n- two\n1. first\n- [ ] open\n- [x] done"),
            "one\ntwo\nfirst\nopen\ndone"
        );
    }

    #[test]
    fn quotes_and_callouts_strip_their_markers() {
        assert_eq!(plain_text("> quoted **line**"), "quoted line");
        assert_eq!(
            plain_text("> [!warning] Careful\n> body text"),
            "Careful\nbody text"
        );
        assert_eq!(plain_text("> [!note]\n> body"), "Note\nbody");
    }

    #[test]
    fn fences_hide_their_lines_but_code_stays_verbatim() {
        assert_eq!(
            plain_text("before\n\n```rust\nlet **x** = 1;\n```\n\nafter"),
            "before\n\nlet **x** = 1;\n\nafter"
        );
    }

    #[test]
    fn tables_render_cells_without_pipes_or_delimiter_rows() {
        assert_eq!(
            plain_text("| Name | Value |\n| --- | :---: |\n| **a** | `b` |"),
            "Name\tValue\na\tb"
        );
    }

    #[test]
    fn wikilinks_keep_the_shown_alias_and_tags_their_hash() {
        assert_eq!(
            plain_text("[[target|alias]] and [[other]] with #tag"),
            "alias and other with #tag"
        );
    }

    #[test]
    fn frontmatter_is_not_copied_as_yaml() {
        assert_eq!(
            plain_text("---\ntitle: Note\ntags: [a, b]\n---\n\n# Heading\n\nBody"),
            "Heading\n\nBody"
        );
    }

    #[test]
    fn comments_lose_their_delimiters_but_keep_their_text() {
        assert_eq!(plain_text("before %%a note%% after"), "before a note after");
    }

    #[test]
    fn rules_and_indented_code_markers_do_not_reach_the_clipboard() {
        assert_eq!(
            plain_text("before\n\n---\n\n    let x = 1;\n\nafter"),
            "before\n\n\nlet x = 1;\n\nafter"
        );
    }

    #[test]
    fn selection_range_clips_the_projection_by_source_offset() {
        let text = "x **bold** y";
        assert_eq!(plain_text_range(text, 0..3), "x ");
        assert_eq!(plain_text_range(text, 2..10), "bold");
        assert_eq!(plain_text_range(text, 11..12), "y");
        assert_eq!(plain_text_range(text, 2..4), "");
    }

    #[test]
    fn selection_keeps_newlines_it_covers() {
        let text = "one\ntwo";
        assert_eq!(plain_text_range(text, 1..4), "ne\n");
        assert_eq!(plain_text_range(text, 0..7), "one\ntwo");
    }

    #[test]
    fn multibyte_text_never_splits_on_selection() {
        let text = "**İstanbul**";
        assert_eq!(plain_text(text), "İstanbul");
        assert_eq!(plain_text_range(text, 2..4), "İ");
        assert_eq!(plain_text_range(text, 0..3), "İ");
    }
}
