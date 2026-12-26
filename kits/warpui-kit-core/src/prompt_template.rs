//! The shared prompt-template manager: one row per app-supplied template with
//! its customized badge, placeholder chips and Edit/Open/Reset actions, plus
//! the embedded editor with Save/Cancel and its loading label.
//!
//! The component owns presentation and interaction state only. It does no file
//! IO and resolves no app path: the app supplies its template set, the
//! `EditorState` it built (so its markdown highlighter stays its own) and an
//! action callback. Settled `(content, customized)` state arrives through
//! [`PromptTemplateManager::set_loaded`], and the manager seeds the editor on
//! its next render because `EditorState::set_value` needs a `Window`.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, Focusable as _, IntoElement, Render, SharedString, Window,
    div, px, relative,
};
use gpui_kit::component::input::{Editor, EditorState};
pub use warpui_kit_platform::prompt_template::PromptTemplate;
use warpui_kit_platform::prompt_template::template_by_id;

use crate::a11y::A11y as _;
use crate::{field, fonts, palette, shell};

/// One user action the manager reports to the app. `Read` is sent when the
/// editor opens, `Write` when Save is pressed, `Reset` only after the two-click
/// confirm, and `Open` when the app should hand the file to the system editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptTemplateAction {
    Read(&'static str),
    Write { id: &'static str, content: String },
    Reset(&'static str),
    Open(&'static str),
}

/// The action callback the manager calls for each user action.
type ActionHandler = Box<dyn Fn(PromptTemplateAction, &mut Window, &mut App) + 'static>;

/// The prompt-template manager view. Build it inside `cx.new(...)` with the
/// app's own template set and `Entity<EditorState>`; the app keeps that editor
/// so its language and highlighter stay attached.
pub struct PromptTemplateManager {
    templates: &'static [PromptTemplate],
    editor: Entity<EditorState>,
    on_action: ActionHandler,
    editing: Option<&'static str>,
    seeded: bool,
    pending_content: Option<String>,
    customized: HashMap<&'static str, bool>,
    reset_armed: Option<&'static str>,
}

impl PromptTemplateManager {
    /// Builds the manager for `templates`, seeding the app-created `editor`.
    /// Every user action is handed to `on_action`; the manager itself never
    /// touches the filesystem.
    pub fn new(
        templates: &'static [PromptTemplate],
        editor: Entity<EditorState>,
        on_action: impl Fn(PromptTemplateAction, &mut Window, &mut App) + 'static,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            templates,
            editor,
            on_action: Box::new(on_action),
            editing: None,
            seeded: false,
            pending_content: None,
            customized: HashMap::new(),
            reset_armed: None,
        }
    }

    /// The template whose editor is open, if any.
    pub fn editing(&self) -> Option<&'static str> {
        self.editing
    }

    /// Feeds a settled read/write/reset result: `customized` updates the row's
    /// badge, and when `id` is the open editor its `content` is seeded on the
    /// next render. A result for a closed editor only updates the badge.
    pub fn set_loaded(
        &mut self,
        id: &'static str,
        content: String,
        customized: bool,
        cx: &mut Context<Self>,
    ) {
        self.customized.insert(id, customized);
        if self.editing == Some(id) && !self.seeded {
            self.pending_content = Some(content);
        }
        cx.notify();
    }

    /// Updates one row's customized badge without loading editor content (for
    /// example when the app learns the on-disk state changed elsewhere).
    pub fn set_customized(&mut self, id: &'static str, customized: bool, cx: &mut Context<Self>) {
        self.customized.insert(id, customized);
        cx.notify();
    }

    fn template(&self, id: &'static str) -> Option<&'static PromptTemplate> {
        template_by_id(self.templates, id)
    }

    /// `EditorState::set_value` needs a `Window`, so the settled read waits
    /// for the render that has one.
    fn seed_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_none() || self.seeded {
            return;
        }
        let Some(content) = self.pending_content.take() else {
            return;
        };
        self.editor.update(cx, |state, cx| {
            state.set_value(content.as_str(), window, cx)
        });
        self.seeded = true;
    }

    fn rows(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut list = div().flex().flex_col().gap_2();
        let templates = self.templates;
        for template in templates {
            let id = template.id;
            let customized = self.customized.get(id).copied().unwrap_or(false);
            let armed = self.reset_armed == Some(id);
            let buttons = self.template_buttons(id, armed, cx);
            list = list.child(
                div()
                    .id(SharedString::from(format!("template-row-{id}")))
                    .debug_selector(move || format!("template-row-{id}"))
                    .aria_label(template.title)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(fonts::font_body()))
                                    .text_color(palette::text())
                                    .child(template.title),
                            )
                            .when(customized, |row| {
                                row.child(
                                    div()
                                        .id(SharedString::from(format!("template-customized-{id}")))
                                        .debug_selector(move || format!("template-customized-{id}"))
                                        .rounded_full()
                                        .bg(palette::tint(palette::accent()))
                                        .text_color(palette::accent_ink())
                                        .text_size(px(fonts::font_meta()))
                                        .px_1p5()
                                        .child("customized"),
                                )
                            })
                            .child(div().flex_1())
                            .child(buttons),
                    )
                    .child(placeholder_chips(template.placeholders)),
            );
        }
        list.into_any_element()
    }

    /// Edit swaps the manager into the embedded editor, Open hands the file to
    /// the app's system editor, and Reset is two-click armed (arming another
    /// row replaces the arm).
    fn template_buttons(
        &mut self,
        id: &'static str,
        armed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_row()
            .gap_1()
            .child(template_action_button(
                format!("template-edit-{id}"),
                "Edit",
                false,
                cx.listener(move |this, _, window, cx| {
                    this.editing = Some(id);
                    this.seeded = false;
                    this.pending_content = None;
                    this.reset_armed = None;
                    // blank the buffer so the previously edited template never
                    // flashes while the Read round-trip is in flight
                    this.editor
                        .update(cx, |state, cx| state.set_value("", window, cx));
                    (this.on_action)(PromptTemplateAction::Read(id), window, cx);
                    cx.notify();
                }),
            ))
            .child(template_action_button(
                format!("template-open-{id}"),
                "Open",
                false,
                cx.listener(move |this, _, window, cx| {
                    (this.on_action)(PromptTemplateAction::Open(id), window, cx);
                }),
            ))
            .child(template_action_button(
                format!("template-reset-{id}"),
                "Reset",
                armed,
                cx.listener(move |this, _, window, cx| {
                    if this.reset_armed == Some(id) {
                        this.reset_armed = None;
                        (this.on_action)(PromptTemplateAction::Reset(id), window, cx);
                        cx.notify();
                    } else {
                        this.reset_armed = Some(id);
                        cx.notify();
                    }
                }),
            ))
            .into_any_element()
    }

    /// The embedded editor for one template. The body arrives through
    /// `set_loaded` and render seeds the buffer, so the editor shows the
    /// loading label until the read settles.
    fn editor_view(
        &mut self,
        id: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(template) = self.template(id) else {
            return div().into_any_element();
        };
        let title = template.title;
        let seeded = self.seeded;
        let editor = self.editor_box(template, window, cx);
        div()
            .id(SharedString::from(format!("template-editor-{id}")))
            .debug_selector(move || format!("template-editor-{id}"))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(fonts::font_body()))
                            .text_color(palette::text())
                            .child(title),
                    )
                    .child(
                        div()
                            .debug_selector(move || {
                                if seeded {
                                    format!("template-ready-{id}")
                                } else {
                                    format!("template-loading-{id}")
                                }
                            })
                            .text_size(px(fonts::font_meta()))
                            .text_color(palette::text_muted())
                            .child(if seeded {
                                "re-read by every wand run"
                            } else {
                                "loading…"
                            }),
                    )
                    .child(div().flex_1())
                    .child(template_action_button(
                        format!("template-save-{id}"),
                        "Save",
                        false,
                        cx.listener(move |this, _, window, cx| {
                            let content = this.editor.read(cx).value().to_string();
                            this.editing = None;
                            this.seeded = false;
                            this.pending_content = None;
                            (this.on_action)(
                                PromptTemplateAction::Write { id, content },
                                window,
                                cx,
                            );
                            cx.notify();
                        }),
                    ))
                    .child(template_action_button(
                        format!("template-cancel-{id}"),
                        "Cancel",
                        false,
                        cx.listener(move |this, _, _window, cx| {
                            this.editing = None;
                            this.seeded = false;
                            this.pending_content = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(editor)
            .child(placeholder_chips(template.placeholders))
            .into_any_element()
    }

    fn editor_box(&self, template: &PromptTemplate, window: &Window, cx: &App) -> AnyElement {
        let focus = self.editor.read(cx).focus_handle(cx);
        field::boxed("template-editor-box", &focus, window, px(0.))
            .h(px(320.))
            .flex_col()
            .pt(px(shell::scaled(9.)))
            .pb(px(shell::scaled(9.)))
            .px(px(shell::scaled(6.)))
            .child(
                Editor::new(&self.editor)
                    .bordered(false)
                    .appearance(false)
                    .h_full()
                    .aria_label(format!("{} template body", template.title))
                    .font_family(SharedString::from(fonts::ui_font()))
                    .text_size(px(fonts::font_body()))
                    .line_height(relative(1.7)),
            )
            .into_any_element()
    }
}

impl Render for PromptTemplateManager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.seed_editor(window, cx);
        match self.editing {
            // an id that no longer names a supplied template falls back to the
            // manager instead of letting a render-path lookup take the window
            // down
            Some(id) if self.template(id).is_some() => self.editor_view(id, window, cx),
            _ => self.rows(cx),
        }
    }
}

/// A small bordered row action; the armed state turns red with "Confirm".
fn template_action_button(
    id: String,
    label: &str,
    armed: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let text = if armed { "Confirm" } else { label };
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector)
        .a11y_button(text)
        .cursor_pointer()
        .rounded_md()
        .border_1()
        .border_color(if armed {
            palette::DANGER
        } else {
            palette::hairline()
        })
        .px_2()
        .py_0p5()
        .text_size(px(fonts::font_meta()))
        .text_color(if armed {
            palette::DANGER
        } else {
            palette::text_dim()
        })
        .hover(|s| s.bg(palette::raised()))
        .on_click(on_click)
        .child(text.to_string())
        .into_any_element()
}

/// The template's fill-in placeholders as tiny mono chips.
fn placeholder_chips(placeholders: &[&'static str]) -> impl IntoElement + use<> {
    let mut row = div().flex().flex_row().flex_wrap().gap_1();
    for placeholder in placeholders {
        row = row.child(
            div()
                .rounded_md()
                .bg(palette::raised())
                .px_1p5()
                .py_0p5()
                .text_size(px(fonts::font_mono_meta()))
                .text_color(palette::text_muted())
                .font_family(SharedString::from(fonts::code_font()))
                .child(placeholder.to_string()),
        );
    }
    row
}
