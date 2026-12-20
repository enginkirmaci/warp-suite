//! The formatting vocabulary shared by the editor's keys and a host's toolbar:
//! one [`Format`] enum naming every command, and the block-level
//! [`FormatState`] read back from the caret's line so buttons can show what is
//! active.

use crate::live::{LiveBlockKind, LiveDocument, LiveLine, LiveLineKind};
use std::ops::Range;

/// One formatting command. Inline formats wrap the selection; block formats
/// convert the lines they touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Bold,
    Italic,
    Strike,
    Code,
    Highlight,
    Link,
    H1,
    H2,
    H3,
    Bullet,
    Numbered,
    Task,
    Quote,
    CodeBlock,
    Hr,
}

/// Which kind of list a line is, task lists included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListKind {
    Bullet,
    Numbered,
    Task,
}

/// The block-level formatting at the caret (or the start of the selection).
///
/// A task list item reports [`ListKind::Task`] in `list` rather than its
/// underlying bullet/number; `quote` covers callout lines too (`>`); and
/// `code_block` is true on a fence line, a fenced body line, or indented code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatState {
    pub heading: Option<u8>,
    pub list: Option<ListKind>,
    pub quote: bool,
    pub code_block: bool,
}

impl FormatState {
    /// Whether `format` is the state the caret's line already carries.
    /// Inline formats and the horizontal rule report `false`: their source is
    /// the selection, not a line-wide mode.
    pub fn is_active(&self, format: Format) -> bool {
        match format {
            Format::H1 => self.heading == Some(1),
            Format::H2 => self.heading == Some(2),
            Format::H3 => self.heading == Some(3),
            Format::Bullet => self.list == Some(ListKind::Bullet),
            Format::Numbered => self.list == Some(ListKind::Numbered),
            Format::Task => self.list == Some(ListKind::Task),
            Format::Quote => self.quote,
            Format::CodeBlock => self.code_block,
            Format::Bold
            | Format::Italic
            | Format::Strike
            | Format::Code
            | Format::Highlight
            | Format::Link
            | Format::Hr => false,
        }
    }
}

fn list_kind(item: &crate::live::ListItem) -> ListKind {
    if item.task.is_some() {
        ListKind::Task
    } else if item.number.is_some() {
        ListKind::Numbered
    } else {
        ListKind::Bullet
    }
}

fn line_list_kind(doc: &LiveDocument, index: usize) -> Option<ListKind> {
    let line = &doc.lines[index];
    match &line.kind {
        LiveLineKind::List(item) => Some(list_kind(item)),
        LiveLineKind::ListContinuation { level } => {
            // a continuation line belongs to the item above it at its level
            for prev in doc.lines[..index].iter().rev() {
                match &prev.kind {
                    LiveLineKind::List(item) if item.level == *level => {
                        return Some(list_kind(item));
                    }
                    LiveLineKind::List(_) | LiveLineKind::ListContinuation { .. } => {}
                    _ => break,
                }
            }
            None
        }
        _ => None,
    }
}

fn line_heading(doc: &LiveDocument, index: usize) -> Option<u8> {
    match &doc.lines[index].kind {
        LiveLineKind::Heading { level, .. } => Some(*level),
        // the underline of a setext heading carries the heading's line above
        LiveLineKind::SetextUnderline => {
            index
                .checked_sub(1)
                .and_then(|prev| match &doc.lines[prev].kind {
                    LiveLineKind::Heading { level, .. } => Some(*level),
                    _ => None,
                })
        }
        _ => None,
    }
}

fn is_code_line(line: &LiveLine) -> bool {
    matches!(
        line.kind,
        LiveLineKind::Fence | LiveLineKind::Code | LiveLineKind::IndentedCode
    )
}

/// The block-level state of the line containing `range.start` (the caret's
/// line when the selection is collapsed).
pub(crate) fn format_state(doc: &LiveDocument, range: Range<usize>) -> FormatState {
    let index = doc.line_at(range.start);
    let Some(line) = doc.lines.get(index) else {
        return FormatState::default();
    };
    let code_block = is_code_line(line)
        || line
            .block
            .and_then(|block| doc.blocks.get(block))
            .is_some_and(|block| matches!(block.kind, LiveBlockKind::Code { .. }));
    FormatState {
        heading: line_heading(doc, index),
        list: line_list_kind(doc, index),
        quote: line.quote.is_some(),
        code_block,
    }
}
