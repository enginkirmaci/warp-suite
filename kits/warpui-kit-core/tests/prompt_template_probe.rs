//! The shared prompt-template manager's interaction contract: rows and badges
//! render from the app-supplied state, Edit dispatches Read and shows loading,
//! `set_loaded` seeds the editor, Save dispatches the editor text, Cancel
//! closes, Reset arms then confirms, and Open dispatches.
//!
//! Headless: the manager does no file IO and knows no app path, so the probe
//! supplies its own template set and records the actions it receives.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Entity, IntoElement, Modifiers, Render, TestAppContext, VisualTestContext, Window, div,
};
use gpui_kit::component::input::EditorState;
use warpui_kit_core::prompt_template::{PromptTemplateAction, PromptTemplateManager};
use warpui_kit_platform::prompt_template::PromptTemplate;

const TEMPLATES: &[PromptTemplate] = &[
    PromptTemplate {
        id: "readme",
        title: "README",
        file_name: "readme.md",
        placeholders: &["{repo_name}", "{file_tree}"],
        default: "default readme",
    },
    PromptTemplate {
        id: "commit-message",
        title: "Commit message",
        file_name: "commit-message.md",
        placeholders: &["{diff}"],
        default: "default commit",
    },
];

struct Harness {
    manager: Entity<PromptTemplateManager>,
    editor: Entity<EditorState>,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .child(self.manager.clone())
    }
}

type Actions = Rc<RefCell<Vec<PromptTemplateAction>>>;

fn open(
    cx: &mut TestAppContext,
) -> (
    Entity<PromptTemplateManager>,
    Entity<EditorState>,
    Actions,
    &mut VisualTestContext,
) {
    cx.update(gpui_kit::init);
    let actions: Actions = Rc::new(RefCell::new(Vec::new()));
    let actions_for_view = actions.clone();
    let (view, wcx) = cx.add_window_view(move |window, cx| {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(false)
                .folding(false)
                .placeholder("loading…")
        });
        let log = actions_for_view.clone();
        let manager = cx.new(|cx| {
            PromptTemplateManager::new(
                TEMPLATES,
                editor.clone(),
                move |action, _window, _cx| log.borrow_mut().push(action),
                cx,
            )
        });
        Harness { manager, editor }
    });
    let manager = wcx.read_entity(&view, |harness, _| harness.manager.clone());
    let editor = wcx.read_entity(&view, |harness, _| harness.editor.clone());
    wcx.run_until_parked();
    wcx.update(|window, cx| drop(window.draw(cx)));
    (manager, editor, actions, wcx)
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} missing"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
}

#[gpui_kit::gpui::test]
fn rows_render_and_badges_follow_state(cx: &mut TestAppContext) {
    let (manager, _editor, _actions, wcx) = open(cx);

    assert!(wcx.debug_bounds("template-row-readme").is_some());
    assert!(wcx.debug_bounds("template-row-commit-message").is_some());
    assert!(wcx.debug_bounds("template-customized-readme").is_none());
    assert!(
        wcx.debug_bounds("template-customized-commit-message")
            .is_none()
    );

    // set_customized moves one row's badge without opening an editor
    manager.update(wcx, |manager, cx| {
        manager.set_customized("readme", true, cx)
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| drop(window.draw(cx)));
    assert!(wcx.debug_bounds("template-customized-readme").is_some());
    assert!(
        wcx.debug_bounds("template-customized-commit-message")
            .is_none()
    );

    // set_loaded updates a row's badge even when no editor is open
    manager.update(wcx, |manager, cx| {
        manager.set_loaded("commit-message", "custom body".to_string(), true, cx)
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        wcx.debug_bounds("template-customized-commit-message")
            .is_some()
    );

    // a settled non-customized body clears the badge
    manager.update(wcx, |manager, cx| {
        manager.set_loaded("readme", "default readme".to_string(), false, cx)
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| drop(window.draw(cx)));
    assert!(wcx.debug_bounds("template-customized-readme").is_none());
    assert!(
        wcx.debug_bounds("template-customized-commit-message")
            .is_some()
    );
}

#[gpui_kit::gpui::test]
fn edit_reads_seeds_saves_and_cancels(cx: &mut TestAppContext) {
    let (manager, editor, actions, wcx) = open(cx);

    click(wcx, "template-edit-readme");
    assert_eq!(
        actions.borrow().clone(),
        vec![PromptTemplateAction::Read("readme")]
    );
    assert_eq!(
        wcx.read_entity(&manager, |manager, _| manager.editing()),
        Some("readme")
    );
    assert!(wcx.debug_bounds("template-editor-readme").is_some());
    assert!(wcx.debug_bounds("template-row-readme").is_none());
    assert!(wcx.debug_bounds("template-loading-readme").is_some());
    assert!(wcx.debug_bounds("template-ready-readme").is_none());
    assert_eq!(
        wcx.read_entity(&editor, |state, _| state.value().to_string()),
        "",
        "the editor is blank while the read is in flight"
    );

    // the settled read seeds the editor on the next render
    manager.update(wcx, |manager, cx| {
        manager.set_loaded("readme", "custom {repo_name}".to_string(), true, cx)
    });
    wcx.run_until_parked();
    wcx.update(|window, cx| drop(window.draw(cx)));
    assert_eq!(
        wcx.read_entity(&editor, |state, _| state.value().to_string()),
        "custom {repo_name}"
    );
    assert!(wcx.debug_bounds("template-loading-readme").is_none());
    assert!(wcx.debug_bounds("template-ready-readme").is_some());

    // Save dispatches the editor's text and closes the editor
    click(wcx, "template-save-readme");
    assert_eq!(
        actions.borrow().last(),
        Some(&PromptTemplateAction::Write {
            id: "readme",
            content: "custom {repo_name}".to_string(),
        })
    );
    assert_eq!(
        wcx.read_entity(&manager, |manager, _| manager.editing()),
        None
    );
    assert!(wcx.debug_bounds("template-editor-readme").is_none());
    assert!(wcx.debug_bounds("template-row-readme").is_some());
    assert!(wcx.debug_bounds("template-customized-readme").is_some());

    // Edit again asks for the body; Cancel closes without an action
    let before = actions.borrow().len();
    click(wcx, "template-edit-readme");
    assert_eq!(actions.borrow().len(), before + 1);
    assert!(matches!(
        actions.borrow().last(),
        Some(PromptTemplateAction::Read("readme"))
    ));
    assert!(wcx.debug_bounds("template-loading-readme").is_some());
    click(wcx, "template-cancel-readme");
    assert_eq!(actions.borrow().len(), before + 1, "cancel sends nothing");
    assert_eq!(
        wcx.read_entity(&manager, |manager, _| manager.editing()),
        None
    );
    assert!(wcx.debug_bounds("template-editor-readme").is_none());
    assert!(wcx.debug_bounds("template-row-readme").is_some());
}

#[gpui_kit::gpui::test]
fn reset_arms_then_confirms_and_open_dispatches(cx: &mut TestAppContext) {
    let (_manager, _editor, actions, wcx) = open(cx);

    click(wcx, "template-open-readme");
    assert_eq!(
        actions.borrow().clone(),
        vec![PromptTemplateAction::Open("readme")]
    );
    assert!(wcx.debug_bounds("template-row-readme").is_some());
    assert!(wcx.debug_bounds("template-editor-readme").is_none());

    // the first Reset click only arms; arming another row replaces the arm
    click(wcx, "template-reset-readme");
    assert_eq!(actions.borrow().len(), 1, "arming sends nothing");
    click(wcx, "template-reset-commit-message");
    assert_eq!(
        actions.borrow().len(),
        1,
        "arming another row sends nothing"
    );
    click(wcx, "template-reset-readme");
    assert_eq!(
        actions.borrow().len(),
        1,
        "the second row's arm was replaced, not confirmed"
    );
    // readme is armed now; the next click confirms
    click(wcx, "template-reset-readme");
    assert_eq!(
        actions.borrow().last(),
        Some(&PromptTemplateAction::Reset("readme"))
    );
    assert_eq!(actions.borrow().len(), 2);
    // the confirm disarms the row: one more click only arms it again
    click(wcx, "template-reset-readme");
    assert_eq!(actions.borrow().len(), 2, "the confirm disarmed the row");
}
