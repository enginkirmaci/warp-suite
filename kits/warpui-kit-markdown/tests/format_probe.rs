//! Headless probe for the unified format API: the toolbar's `apply_format` /
//! `format_state` / insert methods on the real editor, and their parity with
//! the editor's own Ctrl+B/I/K/L commands.

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use gpui_kit::base::input::Undo;
use warpui_kit_markdown::{Format, FormatState, ListKind, LiveEditor, LiveEditorState};

const TABLE_TEXT: &str = "|   |   |\n| --- | --- |\n|   |   |\n|   |   |";

struct Probe {
    editor: Entity<LiveEditorState>,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(LiveEditor::new(&self.editor))
    }
}

struct Harness {
    cx: &'static mut VisualTestContext,
    editor: Entity<LiveEditorState>,
}

impl Harness {
    fn open(tcx: &mut TestAppContext, text: &str) -> Self {
        tcx.update(gpui_kit::init);
        let mut editor = None;
        let handle = tcx.open_window(size(px(900.), px(700.)), |window, cx| {
            let state = cx.new(|cx| LiveEditorState::new(window, cx));
            editor = Some(state.clone());
            state.update(cx, |state, cx| {
                state.set_value(text.to_string(), window, cx);
                state.focus(window, cx);
            });
            Probe { editor: state }
        });
        let cx = VisualTestContext::from_window(handle.into(), tcx).into_mut();
        let mut this = Self {
            cx,
            editor: editor.expect("the window was built"),
        };
        this.settle();
        this
    }

    fn open_read_only(tcx: &mut TestAppContext, text: &str) -> Self {
        tcx.update(gpui_kit::init);
        let mut editor = None;
        let handle = tcx.open_window(size(px(900.), px(700.)), |window, cx| {
            let state = cx.new(|cx| {
                let mut state = LiveEditorState::new(window, cx);
                state.set_read_only(true, cx);
                state
            });
            editor = Some(state.clone());
            state.update(cx, |state, cx| {
                state.set_value(text.to_string(), window, cx);
            });
            Probe { editor: state }
        });
        let cx = VisualTestContext::from_window(handle.into(), tcx).into_mut();
        let mut this = Self {
            cx,
            editor: editor.expect("the window was built"),
        };
        this.settle();
        this
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| drop(window.draw(cx)));
    }

    fn select(&mut self, range: std::ops::Range<usize>) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.set_selected_range(range, cx)));
        self.settle();
    }

    fn format(&mut self, format: Format) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.apply_format(format, cx)));
        self.settle();
    }

    fn insert_table(&mut self) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.insert_table(cx)));
        self.settle();
    }

    fn insert_callout(&mut self) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.insert_callout(cx)));
        self.settle();
    }

    fn insert_footnote(&mut self) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.insert_footnote(cx)));
        self.settle();
    }

    fn format_removing(&mut self, range: std::ops::Range<usize>, format: Format) {
        let editor = self.editor.clone();
        self.cx.update(|_, cx| {
            editor.update(cx, |state, cx| {
                state.apply_format_removing(range, format, cx)
            })
        });
        self.settle();
    }

    fn insert_table_removing(&mut self, range: std::ops::Range<usize>) {
        let editor = self.editor.clone();
        self.cx
            .update(|_, cx| editor.update(cx, |state, cx| state.insert_table_removing(range, cx)));
        self.settle();
    }

    fn insert_callout_removing(&mut self, range: std::ops::Range<usize>) {
        let editor = self.editor.clone();
        self.cx.update(|_, cx| {
            editor.update(cx, |state, cx| state.insert_callout_removing(range, cx))
        });
        self.settle();
    }

    fn insert_footnote_removing(&mut self, range: std::ops::Range<usize>) {
        let editor = self.editor.clone();
        self.cx.update(|_, cx| {
            editor.update(cx, |state, cx| state.insert_footnote_removing(range, cx))
        });
        self.settle();
    }

    fn act(&mut self, action: impl gpui::Action) {
        self.cx
            .update(|window, cx| window.dispatch_action(action.boxed_clone(), cx));
        self.settle();
    }

    fn typed(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.settle();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.settle();
    }

    fn value(&self) -> String {
        self.cx.read(|cx| self.editor.read(cx).value().to_string())
    }

    fn selected_range(&self) -> std::ops::Range<usize> {
        self.cx.read(|cx| self.editor.read(cx).selected_range())
    }

    fn revision(&self) -> u64 {
        self.cx.read(|cx| self.editor.read(cx).revision())
    }

    fn format_state(&self) -> FormatState {
        self.cx.read(|cx| self.editor.read(cx).format_state())
    }

    fn focused(&mut self) -> bool {
        let editor = self.editor.clone();
        self.cx
            .update(|window, cx| editor.read(cx).focus_handle().is_focused(window))
    }

    /// The text with `|` at the caret or around the selection.
    fn state(&self) -> String {
        let text = self.value();
        let range = self.selected_range();
        if range.is_empty() {
            format!("{}|{}", &text[..range.start], &text[range.end..])
        } else {
            format!(
                "{}|{}|{}",
                &text[..range.start],
                &text[range.clone()],
                &text[range.end..]
            )
        }
    }
}

#[gpui::test]
fn apply_format_starts_a_heading_on_an_empty_line_and_typing_continues(tcx: &mut TestAppContext) {
    let mut h = Harness::open(tcx, "alpha\n");
    h.select(6..6);
    h.format(Format::H1);
    assert_eq!(h.state(), "alpha\n# |");
    assert!(h.focused(), "a formatting command keeps the editor focused");
    assert!(h.format_state().is_active(Format::H1));
    assert_eq!(h.format_state().heading, Some(1));

    h.typed("Title");
    assert_eq!(h.value(), "alpha\n# Title");
    assert_eq!(h.selected_range(), 13..13);

    h.format(Format::H1);
    assert_eq!(h.state(), "alpha\nTitle|");
    assert!(!h.format_state().is_active(Format::H1));
}

#[gpui::test]
fn ctrl_l_and_the_toolbar_task_command_are_the_same_path(tcx: &mut TestAppContext) {
    let mut h = Harness::open(tcx, "alpha\n");
    h.select(6..6);
    h.keys("ctrl-l");
    let keyboard = (h.state(), h.selected_range());
    assert_eq!(keyboard.0, "alpha\n- [ ] |");
    assert_eq!(keyboard.1, 12..12);
    assert_eq!(h.format_state().list, Some(ListKind::Task));
    assert!(h.format_state().is_active(Format::Task));

    h.act(Undo);
    assert_eq!(h.state(), "alpha\n|");
    h.format(Format::Task);
    assert_eq!((h.state(), h.selected_range()), keyboard);

    // typing continues in the started task, and Ctrl+L flips its checkbox
    h.typed("buy milk");
    assert_eq!(h.value(), "alpha\n- [ ] buy milk");
    h.keys("ctrl-l");
    assert_eq!(h.value(), "alpha\n- [x] buy milk");
    assert_eq!(h.format_state().list, Some(ListKind::Task));
    h.act(Undo);
    h.format(Format::Task);
    assert_eq!(h.value(), "alpha\n- [x] buy milk");
}

#[gpui::test]
fn keyboard_shortcuts_and_toolbar_formats_agree(tcx: &mut TestAppContext) {
    let cases: [(&str, std::ops::Range<usize>, &str, Format, &str); 5] = [
        (
            "hello world",
            6..11,
            "ctrl-b",
            Format::Bold,
            "hello **world**",
        ),
        (
            "hello world",
            6..11,
            "ctrl-i",
            Format::Italic,
            "hello *world*",
        ),
        (
            "hello world",
            6..11,
            "ctrl-k",
            Format::Link,
            "hello [world]()",
        ),
        (
            "title line",
            2..2,
            "ctrl-l",
            Format::Task,
            "- [ ] title line",
        ),
        ("# title", 3..3, "ctrl-l", Format::Task, "- [ ] title"),
    ];
    let mut h = Harness::open(tcx, "");
    for (text, range, keys, format, want) in cases {
        h.act(Undo);
        // start each case from a clean document with the same range selected
        let editor = h.editor.clone();
        h.cx.update(|window, cx| {
            editor.update(cx, |state, cx| {
                state.set_value(text.to_string(), window, cx);
                state.set_selected_range(range.clone(), cx);
                state.focus(window, cx);
            });
        });
        h.settle();

        h.keys(keys);
        let by_key = (h.value(), h.selected_range());
        assert_eq!(by_key.0, want, "keyboard {keys} on {text:?}");

        h.act(Undo);
        assert_eq!(
            (h.value(), h.selected_range()),
            (text.to_string(), range.clone()),
            "undo restored the document before {keys}"
        );
        h.format(format);
        assert_eq!(
            (h.value(), h.selected_range()),
            by_key,
            "toolbar {format:?} matches keyboard {keys} on {text:?}"
        );
    }
}

#[gpui::test]
fn insert_table_and_callout_land_on_their_own_lines_with_the_caret_in_place(
    tcx: &mut TestAppContext,
) {
    let mut h = Harness::open(tcx, "");
    h.insert_table();
    assert_eq!(h.value(), TABLE_TEXT);
    assert_eq!(h.selected_range(), 2..2);
    assert!(h.focused());
    h.act(Undo);
    assert_eq!(h.value(), "");
    assert_eq!(h.selected_range(), 0..0);

    h.insert_callout();
    assert_eq!(h.value(), "> [!note]\n> ");
    assert_eq!(h.selected_range(), 12..12);
    assert!(h.focused());
    let state = h.format_state();
    assert!(state.quote);
    assert!(state.is_active(Format::Quote));
    assert_eq!(state.list, None);
    h.typed("hello");
    assert_eq!(h.value(), "> [!note]\n> hello");
}

#[gpui::test]
fn format_state_reads_the_caret_line_through_the_editor(tcx: &mut TestAppContext) {
    let text = "# Head\n\n- item\n\n1. one\n\n- [ ] task\n\n> quote\n\n> [!note]\n> body\n\n```\ncode\n```";
    let mut h = Harness::open(tcx, text);
    let at = |h: &mut Harness, needle: &str| {
        let ix = text.find(needle).expect("the needle is in the note");
        h.select(ix..ix);
        h.format_state()
    };

    let head = at(&mut h, "Head");
    assert_eq!(head.heading, Some(1));
    assert!(head.is_active(Format::H1));
    assert!(!head.is_active(Format::H2));

    let bullet = at(&mut h, "item");
    assert_eq!(bullet.list, Some(ListKind::Bullet));
    assert!(bullet.is_active(Format::Bullet));

    let numbered = at(&mut h, "one");
    assert_eq!(numbered.list, Some(ListKind::Numbered));
    assert!(numbered.is_active(Format::Numbered));

    let task = at(&mut h, "task");
    assert_eq!(task.list, Some(ListKind::Task));
    assert!(task.is_active(Format::Task));
    assert!(!task.is_active(Format::Bullet));

    let quote = at(&mut h, "quote");
    assert!(quote.quote);
    assert!(quote.is_active(Format::Quote));

    let callout = at(&mut h, "body");
    assert!(callout.quote, "a callout's content line is a quote");
    assert!(!callout.code_block);

    let code = at(&mut h, "code");
    assert!(code.code_block);
    assert!(code.is_active(Format::CodeBlock));

    // a selection reads the line it starts on
    h.select(0..text.len());
    let multi = h.format_state();
    assert_eq!(multi.heading, Some(1));
}

#[gpui::test]
fn a_whitespace_only_line_starts_the_marker_before_the_caret(tcx: &mut TestAppContext) {
    let mut h = Harness::open(tcx, "   ");
    h.select(0..0);
    h.format(Format::H1);
    assert_eq!(h.state(), "   # |");
    h.typed("Title");
    assert_eq!(h.value(), "   # Title");
    assert_eq!(h.format_state().heading, Some(1));
}

#[gpui::test]
fn read_only_formatting_and_inserts_change_nothing(tcx: &mut TestAppContext) {
    let mut h = Harness::open_read_only(tcx, "hello");
    h.select(2..2);
    let before = (h.value(), h.selected_range(), h.revision());

    h.format(Format::H1);
    h.format(Format::Bold);
    h.format(Format::Highlight);
    h.insert_table();
    h.insert_callout();
    h.insert_footnote();
    h.format_removing(0..1, Format::H1);
    h.insert_table_removing(0..1);
    h.insert_callout_removing(0..1);
    h.insert_footnote_removing(0..1);

    assert_eq!(
        (h.value(), h.selected_range(), h.revision()),
        before,
        "read-only formatting, inserts and slash acceptance are no-ops"
    );
}

#[gpui::test]
fn slash_insert_acceptance_is_one_undo_step_for_each_insert(tcx: &mut TestAppContext) {
    let mut h = Harness::open(tcx, "/table");
    h.select(6..6);
    h.insert_table_removing(0..6);
    assert_eq!(h.value(), "|   |   |\n| --- | --- |\n|   |   |\n|   |   |");
    assert_eq!(h.selected_range(), 2..2);
    h.act(Undo);
    assert_eq!(h.value(), "/table");
    assert_eq!(
        h.selected_range(),
        6..6,
        "undo restores a collapsed token caret"
    );

    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value("/callout".to_string(), window, cx);
            state.set_selected_range(8..8, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    h.insert_callout_removing(0..8);
    assert_eq!(h.value(), "> [!note]\n> ");
    assert_eq!(h.selected_range(), 12..12);
    h.act(Undo);
    assert_eq!(h.value(), "/callout");
    assert_eq!(h.selected_range(), 8..8);

    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value("/footnote".to_string(), window, cx);
            state.set_selected_range(9..9, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    h.insert_footnote_removing(0..9);
    assert_eq!(h.value(), "[^1]\n\n[^1]: ");
    assert_eq!(h.selected_range(), 4..4);
    h.act(Undo);
    assert_eq!(h.value(), "/footnote");
    assert_eq!(h.selected_range(), 9..9);
}

#[gpui::test]
fn insert_removing_clamps_ranges_and_maps_a_caret_after_the_token(tcx: &mut TestAppContext) {
    // a selection after the removed token shifts left with the text
    let mut h = Harness::open(tcx, "pre /table");
    h.select(10..10);
    h.insert_table_removing(4..10);
    assert_eq!(
        h.value(),
        "pre \n|   |   |\n| --- | --- |\n|   |   |\n|   |   |"
    );
    assert_eq!(h.selected_range(), 7..7);

    // a range whose start sits inside a multibyte char clamps down to a char
    // boundary; the removed token may run past the end
    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value("é/table".to_string(), window, cx);
            state.set_selected_range(8..8, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    h.insert_table_removing(1..99);
    assert_eq!(h.value(), "|   |   |\n| --- | --- |\n|   |   |\n|   |   |");
    assert_eq!(h.selected_range(), 2..2);
}

#[gpui::test]
fn footnote_insert_inside_an_unclosed_fence_or_frontmatter_changes_nothing(
    tcx: &mut TestAppContext,
) {
    let mut h = Harness::open(tcx, "```\ncode");
    h.select(8..8);
    let before = (h.value(), h.selected_range(), h.revision());
    h.insert_footnote();
    assert_eq!(
        (h.value(), h.selected_range(), h.revision()),
        before,
        "Ekle -> Footnote inside an unclosed fence is a no-op"
    );

    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value("---\ntitle: x\n---\nbody".to_string(), window, cx);
            state.set_selected_range(7..7, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    let before = (h.value(), h.selected_range(), h.revision());
    h.insert_footnote();
    assert_eq!(
        (h.value(), h.selected_range(), h.revision()),
        before,
        "Footnote inside frontmatter is a no-op"
    );
}

#[gpui::test]
fn slash_token_acceptance_and_footnote_insert_are_one_undo_step(tcx: &mut TestAppContext) {
    let mut h = Harness::open(tcx, "/h1");
    h.select(3..3);
    h.format_removing(0..3, Format::H1);
    assert_eq!(h.state(), "# |");

    h.act(Undo);
    assert_eq!(h.state(), "/h1|");
    assert_eq!(h.selected_range(), 3..3);

    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value("/highlight".to_string(), window, cx);
            state.set_selected_range(10..10, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    h.format_removing(0..10, Format::Highlight);
    assert_eq!(h.state(), "==|==");
    h.act(Undo);
    assert_eq!(h.state(), "/highlight|");
    assert_eq!(h.selected_range(), 10..10);

    let editor = h.editor.clone();
    h.cx.update(|window, cx| {
        editor.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
            state.focus(window, cx);
        });
    });
    h.settle();
    h.insert_footnote();
    assert_eq!(h.value(), "[^1]\n\n[^1]: ");
    assert_eq!(h.selected_range(), 4..4);
    h.act(Undo);
    assert_eq!(h.value(), "");
    assert_eq!(h.selected_range(), 0..0);
}
