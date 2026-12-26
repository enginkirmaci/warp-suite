//! The live editor's element: one text surface painted line by line, block
//! washes first, then the fills a run carries (an inline code pill, a highlight
//! wash), then the find and mouse selections, then glyphs and decorations, the
//! caret last. A selection sits between the fills and the text on purpose: an
//! opaque pill under a selection wash would otherwise punch a hole in it. There
//! are no child elements per block: a line's widgets are painted from its
//! view, so a caret entering a callout swaps it for source in the same frame.
//!
//! Layout and design language follow Obsidian's default theme: a centered
//! readable column, quiet faint syntax, accent bars and checkboxes; every
//! color comes from [`LiveColors`], so the app's accent owns the look.

use super::display::{Band, Decor};
use super::frame::{
    DEFAULT_MARGIN_X_EM, DEFAULT_MAX_COLUMN_EM, DEFAULT_TOP_MARGIN_EM, Frame, LaidBox, LaidLine,
    Rect, TableStrip,
};
use super::icons::{self, Icon};
use super::layout::{Piece, link_icon_width, remove_gap};
use super::state::{self, CodeBlock, KEY_CONTEXT, LiveEditorState, OpenUrlHandler, PasteHandler};
use super::theme::LiveColors;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, ContentMask, Corners, CursorStyle, Element, ElementId,
    Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement,
    LayoutId, MouseButton, Pixels, Point, RenderOnce, SharedString, Style, TextAlign, TextRun,
    TransformationMatrix, Window, div, fill, font, point, px, quad, relative, size,
};
use gpui_kit::base::input::{Copy, Cut, Paste, SelectAll};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use std::collections::HashSet;
use std::ops::Range;
use std::panic::Location;
use std::rc::Rc;
use warpui_kit_core::A11y as _;
use warpui_kit_core::controls::popup_menu_item;
use warpui_kit_core::palette;

/// Quote bars and rules, in logical px.
const BAR_WIDTH: f32 = 2.;
const RULE_HEIGHT: f32 = 2.;
const CARET_WIDTH: f32 = 1.5;
const CORNER_RADIUS: f32 = 4.;
/// A bullet's diameter, in em.
const BULLET_SIZE: f32 = 0.3;
/// A code block's language label, in em.
const LABEL_SIZE: f32 = 0.75;
const LABEL_INSET_RIGHT: f32 = 0.875;
const LABEL_INSET_TOP: f32 = 0.6;
const IMAGE_RADIUS: f32 = 4.;
/// A task box's border, in logical px.
const CHECKBOX_BORDER: f32 = 1.;
/// A checkmark inside its box, as a share of the box.
const CHECK_SCALE: f32 = 0.75;
/// A callout title icon, in em.
const ICON_SIZE: f32 = 1.;
/// A table strip's plus, in em.
const STRIP_ICON_SIZE: f32 = 0.75;
/// The widest gap between strikes of emboldened text, in logical px: below
/// the quarter-pixel glyph positions, so the strokes merge.
const STRIKE_STEP: f32 = 0.35;
/// A read-only overlay button's slot between the code well's top-right
/// corner and its language label, in em: the label shifts left of it.
const OVERLAY_SLOT_EM: f32 = 2.25;
/// A read-only overlay button's inset from the band corner, in logical px.
const OVERLAY_INSET: f32 = 8.;

/// The Obsidian-style live markdown editor; give it an
/// `Entity<`[`LiveEditorState`]`>`.
#[derive(IntoElement)]
pub struct LiveEditor {
    state: Entity<LiveEditorState>,
    aria_label: Option<SharedString>,
    text_size: Option<Pixels>,
    surface: Option<Hsla>,
    paste_handler: Option<PasteHandler>,
    open_url: Option<OpenUrlHandler>,
    read_only: Option<bool>,
    fit_content: Option<bool>,
    code_overlay: Option<CodeOverlay>,
    host_menu: Option<HostMenu>,
    menu_keys: MenuKeys,
    column: ColumnWidth,
    margin_x_em: Option<f32>,
    top_margin: TopMargin,
}

/// How a host measures the text column.
#[derive(Clone, Copy, Default)]
enum ColumnWidth {
    /// The engine's readable line length.
    #[default]
    Readable,
    /// Fill the width the host gives the element.
    Full,
}

/// How a host sets the space above the first line.
#[derive(Clone, Copy, Default)]
enum TopMargin {
    /// The engine's own space.
    #[default]
    Default,
    /// The host's value, in em.
    Em(f32),
}

/// A host element for a code block's top-right corner, read-only mode only:
/// the kit positions it over the block's painted band.
pub(crate) type CodeOverlay = Rc<dyn Fn(&CodeBlock) -> Option<AnyElement>>;

/// Extra rows a host appends to the read-only context menu, after the
/// editor's Copy as text / Copy as Markdown / Select all.
pub(crate) type HostMenu = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// The keycaps a read-only host wants printed beside the editor's Copy as text and
/// Select all rows.
///
/// The read-only surface takes no focus, so those keys belong to the host: it
/// answers Ctrl+C (or whatever it binds) for the selection itself, and only it
/// can say so. A host that binds no such key leaves the field `None` and the
/// row prints no keycap. The editable surface does not use this — its own
/// keybindings already resolve into its menu.
#[derive(Clone, Default)]
pub struct MenuKeys {
    pub copy: Option<SharedString>,
    pub select_all: Option<SharedString>,
}

impl LiveEditor {
    pub fn new(state: &Entity<LiveEditorState>) -> Self {
        Self {
            state: state.clone(),
            aria_label: None,
            text_size: None,
            surface: None,
            paste_handler: None,
            open_url: None,
            read_only: None,
            fit_content: None,
            code_overlay: None,
            host_menu: None,
            menu_keys: MenuKeys::default(),
            column: ColumnWidth::default(),
            margin_x_em: None,
            top_margin: TopMargin::default(),
        }
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// The base font size; headings and everything else scale from it.
    pub fn text_size(mut self, size: Pixels) -> Self {
        self.text_size = Some(size);
        self
    }

    /// The color behind the editor, when it is not the theme's background.
    pub fn surface(mut self, color: impl Into<Hsla>) -> Self {
        self.surface = Some(color.into());
        self
    }

    /// Intercept paste payloads before the default text insertion: `true`
    /// consumes the paste, `false` falls through to the clipboard's text.
    pub fn on_paste(
        mut self,
        handler: impl Fn(&ClipboardItem, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.paste_handler = Some(Rc::new(handler));
        self
    }

    /// Take over what a click on a rendered web link does. Without it the
    /// editor hands `https://…` and every other `scheme://…` target to the
    /// platform opener, which shows the system browser — a read-only surface
    /// needs no host wiring for a link to work either way. Note targets still
    /// arrive as [`LiveEditorEvent::OpenNote`](super::LiveEditorEvent::OpenNote).
    pub fn on_open_url(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.open_url = Some(Rc::new(handler));
        self
    }

    /// Rendered-surface mode: no caret, no text input, no formatting, task
    /// boxes inert — but selection and copy, highlighted code, the full live
    /// rendering and links whose click follows them stay (a web page opens in
    /// the browser, a note target reaches the host). The surface takes no
    /// focus, so clicking it never steals the keyboard from a field; copy
    /// goes through the context menu (Copy as text and Copy as Markdown) and
    /// through [`read_only_selection_text`](super::read_only_selection_text)
    /// on the host's Ctrl+C fallback.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = Some(read_only);
        self
    }

    /// Size the element to its content instead of its container: the state's
    /// [`LiveEditorState::content_height`] follows the laid-out document and
    /// notifies on moves, so a scrolling host wraps the editor in it.
    pub fn fit_content(mut self, fit_content: bool) -> Self {
        self.fit_content = Some(fit_content);
        self
    }

    /// Use the host's full width instead of the engine's readable line
    /// length: for a document embedded in a card that already bounds it.
    pub fn unbounded_column(mut self) -> Self {
        self.column = ColumnWidth::Full;
        self
    }

    /// The space either side of the text column, in em. A host that already
    /// pads its own surface can drop the engine's side margins and let the
    /// text fill the card.
    pub fn margin_x_em(mut self, margin: f32) -> Self {
        self.margin_x_em = Some(margin);
        self
    }

    /// Replace the engine's space above the first line, in em. A card that
    /// pads its own surface uses this to drop the doubled top gap.
    pub fn top_margin_em(mut self, top: f32) -> Self {
        self.top_margin = TopMargin::Em(top);
        self
    }

    /// One element per code block, placed in its band's top-right corner —
    /// a copy button. Read-only mode only: the live editor has no corners a
    /// host would decorate. The block's language label shifts left of the
    /// slot; the returned element owns its (globally unique) element id.
    pub fn code_block_overlay(
        mut self,
        overlay: impl Fn(&CodeBlock) -> Option<AnyElement> + 'static,
    ) -> Self {
        self.code_overlay = Some(Rc::new(overlay));
        self
    }

    /// Append host rows to the read-only surface's context menu, after the
    /// editor's Copy as text / Copy as Markdown / Select all. The editor keeps the
    /// menu's focus,
    /// dismissal and click-outside behaviour; the host only adds rows.
    pub fn host_menu(
        mut self,
        menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.host_menu = Some(Rc::new(menu));
        self
    }

    /// Print the host's keys beside the read-only menu's Copy as text and Select all
    /// rows. See [`MenuKeys`].
    pub fn menu_keys(mut self, keys: MenuKeys) -> Self {
        self.menu_keys = keys;
        self
    }
}

impl RenderOnce for LiveEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            state,
            aria_label,
            text_size,
            surface,
            paste_handler,
            open_url,
            read_only,
            fit_content,
            code_overlay,
            host_menu,
            menu_keys,
            column,
            margin_x_em,
            top_margin,
        } = self;
        state.update(cx, |editor, cx| {
            editor.set_paste_handler(paste_handler);
            editor.set_open_url_handler(open_url);
            editor.set_surface(surface, cx);
            if let Some(text_size) = text_size {
                editor.set_text_size(text_size, cx);
            }
            if let Some(read_only) = read_only {
                editor.set_read_only(read_only, cx);
            }
            if let Some(fit_content) = fit_content {
                editor.set_fit_content(fit_content, cx);
            }
            editor.set_max_column_em(
                match column {
                    ColumnWidth::Readable => Some(DEFAULT_MAX_COLUMN_EM),
                    ColumnWidth::Full => None,
                },
                cx,
            );
            editor.set_margin_x_em(margin_x_em.unwrap_or(DEFAULT_MARGIN_X_EM), cx);
            editor.set_top_margin_em(
                match top_margin {
                    TopMargin::Default => DEFAULT_TOP_MARGIN_EM,
                    TopMargin::Em(top) => top,
                },
                cx,
            );
        });
        let editor = state.read(cx);
        let read_only = editor.read_only();
        let focus = editor.focus_handle().clone();
        let scroll = editor.scroll_handle();
        let hover_state = state.clone();

        if read_only {
            return Self::render_read_only(
                state,
                aria_label,
                code_overlay,
                host_menu,
                menu_keys,
                window,
                cx,
            );
        }

        let label = aria_label.unwrap_or_else(|| "Note".into());

        let menu_focus = focus.clone();
        let menu_state = state.clone();
        let markdown_state = state.clone();
        let find_bar = editor.find_bar().open.then(|| find_bar(&state, cx));
        let surface = div()
            .id(ElementId::View(state.entity_id()))
            .key_context(KEY_CONTEXT)
            .track_focus(&focus)
            .role(gpui::Role::MultilineTextInput)
            .aria_label(label)
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_action(window.listener_for(&state, LiveEditorState::move_left))
            .on_action(window.listener_for(&state, LiveEditorState::move_right))
            .on_action(window.listener_for(&state, LiveEditorState::move_up))
            .on_action(window.listener_for(&state, LiveEditorState::move_down))
            .on_action(window.listener_for(&state, LiveEditorState::select_left))
            .on_action(window.listener_for(&state, LiveEditorState::select_right))
            .on_action(window.listener_for(&state, LiveEditorState::select_up))
            .on_action(window.listener_for(&state, LiveEditorState::select_down))
            .on_action(window.listener_for(&state, LiveEditorState::move_page_up))
            .on_action(window.listener_for(&state, LiveEditorState::move_page_down))
            .on_action(window.listener_for(&state, LiveEditorState::move_home))
            .on_action(window.listener_for(&state, LiveEditorState::move_end))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_start_of_line))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_end_of_line))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_start_of_line))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_end_of_line))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_start))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_end))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_start))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_end))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_previous_word))
            .on_action(window.listener_for(&state, LiveEditorState::move_to_next_word))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_previous_word))
            .on_action(window.listener_for(&state, LiveEditorState::select_to_next_word))
            .on_action(window.listener_for(&state, LiveEditorState::select_all))
            .on_action(window.listener_for(&state, LiveEditorState::escape))
            .on_action(window.listener_for(&state, LiveEditorState::backspace))
            .on_action(window.listener_for(&state, LiveEditorState::delete))
            .on_action(window.listener_for(&state, LiveEditorState::delete_word_left))
            .on_action(window.listener_for(&state, LiveEditorState::delete_word_right))
            .on_action(window.listener_for(&state, LiveEditorState::delete_to_line_start))
            .on_action(window.listener_for(&state, LiveEditorState::delete_to_line_end))
            .on_action(window.listener_for(&state, LiveEditorState::enter))
            .on_action(window.listener_for(&state, LiveEditorState::indent_inline))
            .on_action(window.listener_for(&state, LiveEditorState::outdent_inline))
            .on_action(window.listener_for(&state, LiveEditorState::indent_lines))
            .on_action(window.listener_for(&state, LiveEditorState::outdent_lines))
            .on_action(window.listener_for(&state, LiveEditorState::toggle_bold))
            .on_action(window.listener_for(&state, LiveEditorState::toggle_italic))
            .on_action(window.listener_for(&state, LiveEditorState::insert_link))
            .on_action(window.listener_for(&state, LiveEditorState::toggle_task))
            .on_action(window.listener_for(&state, LiveEditorState::delete_line))
            .on_action(window.listener_for(&state, LiveEditorState::remove_property))
            .on_action(window.listener_for(&state, LiveEditorState::undo))
            .on_action(window.listener_for(&state, LiveEditorState::redo))
            .on_action(window.listener_for(&state, LiveEditorState::copy))
            .on_action(window.listener_for(&state, LiveEditorState::cut))
            .on_action(window.listener_for(&state, LiveEditorState::paste))
            .on_action(window.listener_for(&state, LiveEditorState::search))
            .on_action(window.listener_for(&state, LiveEditorState::replace))
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_down),
            )
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_up),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_up),
            )
            .on_mouse_down(
                MouseButton::Right,
                window.listener_for(&state, LiveEditorState::right_mouse_down),
            )
            .on_mouse_move(window.listener_for(&state, LiveEditorState::mouse_move))
            .on_scroll(window.listener_for(&state, LiveEditorState::scroll_wheel))
            .on_hover(move |hovered, _, cx| {
                if !hovered {
                    hover_state.update(cx, LiveEditorState::clear_hover);
                }
            })
            .child(LiveSurface {
                state: state.clone(),
            })
            .child(state::scrollbar(&scroll))
            .context_menu(move |menu, _, cx| {
                // The format rows are the editor's own bindings: their keycaps
                // resolve from the `LiveEditor` context while the surface is
                // drawn, so a menu row and the key can never disagree.
                let menu = menu
                    .action_context(menu_focus.clone())
                    .menu("Cut", Box::new(Cut))
                    .menu("Copy as text", Box::new(Copy))
                    .item(copy_as_markdown_item(markdown_state.clone()))
                    .menu("Paste", Box::new(Paste))
                    .separator()
                    .menu("Select all", Box::new(SelectAll))
                    .separator()
                    .menu("Bold", Box::new(state::ToggleBold))
                    .menu("Italic", Box::new(state::ToggleItalic))
                    .menu("Insert link", Box::new(state::InsertLink))
                    .menu("Toggle task", Box::new(state::ToggleTask))
                    .menu("Delete line", Box::new(state::DeleteLine));
                if menu_state.read(cx).menu_on_property() {
                    menu.separator()
                        .menu("Remove property", Box::new(state::RemoveProperty))
                } else {
                    menu
                }
            });
        // the bar sits beside the text, not inside it: its fields' Enter must
        // never bubble into the note
        div()
            .relative()
            .size_full()
            .child(surface)
            .children(find_bar)
            .into_any_element()
    }
}

impl LiveEditor {
    /// The read-only surface: mouse selection, links and scroll, one overlay
    /// child per visible code block, and a zero-sized focus anchor that
    /// carries the context menu's actions. The text itself never takes
    /// focus, so a click on it never moves the keyboard off a host field.
    fn render_read_only(
        state: Entity<LiveEditorState>,
        label: Option<SharedString>,
        code_overlay: Option<CodeOverlay>,
        host_menu: Option<HostMenu>,
        menu_keys: MenuKeys,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let editor = state.read(cx);
        let focus = editor.focus_handle().clone();
        let scroll = editor.scroll_handle();
        let viewport = editor.viewport_height();

        // one host element per visible code block, in the band's top-right
        // corner. Positions come from the last frame's bands minus the
        // scroll; every scroll tick notifies, so each render re-places them.
        let mut overlays: Vec<AnyElement> = Vec::new();
        let mut overlay_blocks: HashSet<usize> = HashSet::new();
        if let Some(overlay) = &code_overlay {
            let scroll_top = editor.scroll_top();
            for block in editor.code_blocks() {
                let top = block.top - scroll_top;
                if top + block.height < 0. || top > viewport {
                    continue;
                }
                if let Some(child) = overlay(&block) {
                    overlay_blocks.insert(block.index);
                    overlays.push(
                        div()
                            .absolute()
                            .top(px(top + OVERLAY_INSET))
                            .right(px(OVERLAY_INSET))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                // the press belongs to the button: no text
                                // selection may start underneath it
                                cx.stop_propagation();
                            })
                            .child(child)
                            .into_any_element(),
                    );
                }
            }
        }
        state.update(cx, |editor, _| {
            editor.overlay_blocks = overlay_blocks;
        });

        let menu_focus = focus.clone();
        let copy_focus = focus.clone();
        let markdown_state = state.clone();
        let select_focus = focus.clone();
        let copy_key = menu_keys.copy.clone();
        let select_key = menu_keys.select_all.clone();
        let hover_state = state.clone();
        div()
            .id(ElementId::View(state.entity_id()))
            .role(gpui::Role::Document)
            .aria_label(label.unwrap_or_else(|| "Document".into()))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_down),
            )
            .on_mouse_up(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_up),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                window.listener_for(&state, LiveEditorState::mouse_up),
            )
            .on_mouse_move(window.listener_for(&state, LiveEditorState::mouse_move))
            .on_scroll(window.listener_for(&state, LiveEditorState::scroll_wheel))
            .on_hover(move |hovered, _, cx| {
                if !hovered {
                    hover_state.update(cx, LiveEditorState::clear_hover);
                }
            })
            .child(LiveSurface {
                state: state.clone(),
            })
            // a fit-content host owns the scrolling: no extent, no bar
            .when(scroll.can_scroll(), |d| d.child(state::scrollbar(&scroll)))
            .children(overlays)
            .child(
                // the actions anchor: focusable but zero-sized, so the
                // auto-focus on mousedown never sees a pointer inside it;
                // the context menu focuses it before dispatching, which is
                // all its two actions need
                div()
                    .id("live-editor-actions")
                    .track_focus(&focus)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(0.))
                    .on_action(window.listener_for(&state, LiveEditorState::copy))
                    .on_action(window.listener_for(&state, LiveEditorState::select_all)),
            )
            .context_menu(move |menu, window, cx| {
                let mut menu = menu.action_context(menu_focus.clone());
                // A host that answers the key itself gets a keycap; the row
                // dispatches to the same action the old rows did, after
                // moving focus to the editor's anchor so the handler runs.
                // Both rows use the shared item so the plain and Markdown
                // commands look and read the same in either editor mode.
                let copy_target = copy_focus.clone();
                menu = menu.item(popup_menu_item(
                    "Copy as text",
                    copy_key.clone(),
                    false,
                    move |_, window, cx| {
                        copy_target.focus(window, cx);
                        window.dispatch_action(Box::new(Copy), cx);
                    },
                ));
                menu = menu.item(copy_as_markdown_item(markdown_state.clone()));
                let select_target = select_focus.clone();
                menu = menu.item(popup_menu_item(
                    "Select all",
                    select_key.clone(),
                    false,
                    move |_, window, cx| {
                        select_target.focus(window, cx);
                        window.dispatch_action(Box::new(SelectAll), cx);
                    },
                ));
                match &host_menu {
                    Some(host) => host(menu, window, cx),
                    None => menu,
                }
            })
            .into_any_element()
    }
}

/// The source-preserving row that sits directly under Copy in both menus.
fn copy_as_markdown_item(state: Entity<LiveEditorState>) -> PopupMenuItem {
    popup_menu_item("Copy as Markdown", None, false, move |_, _, cx| {
        state.update(cx, |editor, cx| editor.copy_as_markdown(cx));
    })
}

/// One glyph button of the find bar.
fn bar_button(
    id: &'static str,
    label: &'static str,
    name: &'static str,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .id(id)
        .a11y_button(name)
        .cursor_pointer()
        .rounded_md()
        .h(px(24.))
        .min_w(px(24.))
        .px_1()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(warpui_kit_core::fonts::font_micro()))
        .text_color(theme.muted_foreground)
        .hover(|style| style.bg(warpui_kit_core::palette::HOVER))
        .on_click(move |_, window, cx| on_click(window, cx))
        .child(label)
}

/// The find bar: floats over the top of the text, like Obsidian's.
fn find_bar(state: &Entity<LiveEditorState>, cx: &App) -> impl IntoElement {
    let editor = state.read(cx);
    let find = editor.find_bar();
    let count = if find.matches.is_empty() {
        "No results".to_string()
    } else {
        match find.current {
            Some(current) => format!("{} / {}", current + 1, find.matches.len()),
            None => format!("{} found", find.matches.len()),
        }
    };
    let on = |f: fn(&mut LiveEditorState, &mut Window, &mut gpui::Context<LiveEditorState>)| {
        let state = state.clone();
        move |window: &mut Window, cx: &mut App| {
            state.update(cx, |state, cx| f(state, window, cx));
        }
    };
    let query = Input::new(&find.query).small();
    let replacement = find
        .replacing
        .then(|| Input::new(&find.replacement).small());
    let replacing = find.replacing;
    let theme = cx.theme();
    let dismiss = state.clone();
    // The bar's own fields take the keyboard while it is open, and their
    // `Input` context binds `ctrl-h` to gpui-base's `Replace` — which the
    // filter field swallows before it can reach the document's replacement
    // for `LiveEditorState::replace`. So the bar answers the two find keys
    // itself: `ctrl-h` reveals the replacement row, `ctrl-f` returns the
    // caret to the query field. Neither key can reach the note's text from
    // here, so nothing else is stolen.
    let hotkey = state.clone();
    let query_focus = find.query.clone();
    div()
        .id("live-editor-find")
        .absolute()
        .top(px(8.))
        .right(px(16.))
        .w(px(380.))
        .flex()
        .flex_col()
        .gap_1()
        .p_1p5()
        .rounded_lg()
        .border_1()
        .border_color(palette::line_strong())
        .bg(theme.popover)
        .shadow_lg()
        .text_color(theme.popover_foreground)
        .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
            match event.keystroke.key.as_str() {
                "escape" => {
                    dismiss.update(cx, |state, cx| state.close_find(window, cx));
                    cx.stop_propagation();
                }
                "h" if event.keystroke.modifiers.control => {
                    hotkey.update(cx, |state, cx| state.toggle_replace(cx));
                    cx.stop_propagation();
                }
                "f" if event.keystroke.modifiers.control => {
                    query_focus.update(cx, |field, cx| field.focus(window, cx));
                    cx.stop_propagation();
                }
                _ => {}
            }
        })
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .child(div().flex_1().min_w_0().child(query))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(warpui_kit_core::fonts::font_micro()))
                        .text_color(theme.muted_foreground)
                        .child(count),
                )
                .child(bar_button(
                    "live-find-previous",
                    "↑",
                    "Previous match",
                    on(|state, window, cx| state.find_step(false, window, cx)),
                    cx,
                ))
                .child(bar_button(
                    "live-find-next",
                    "↓",
                    "Next match",
                    on(|state, window, cx| state.find_step(true, window, cx)),
                    cx,
                ))
                .child(bar_button(
                    "live-find-toggle-replace",
                    "⇄",
                    "Toggle replace",
                    on(|state, _, cx| state.toggle_replace(cx)),
                    cx,
                ))
                .child(bar_button(
                    "live-find-close",
                    "×",
                    "Close find",
                    on(|state, window, cx| state.close_find(window, cx)),
                    cx,
                )),
        )
        .when(replacing, |bar| {
            bar.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().children(replacement))
                    .child(bar_button(
                        "live-find-replace",
                        "Replace",
                        "Replace match",
                        on(|state, window, cx| state.replace_current(window, cx)),
                        cx,
                    ))
                    .child(bar_button(
                        "live-find-replace-all",
                        "All",
                        "Replace all matches",
                        on(|state, _, cx| state.replace_all_matches(cx)),
                        cx,
                    )),
            )
        })
}

/// The painted text surface.
struct LiveSurface {
    state: Entity<LiveEditorState>,
}

/// What paint needs from prepaint.
struct Prepared {
    frame: Rc<Frame>,
    hitbox: Hitbox,
    colors: LiveColors,
}

impl Element for LiveSurface {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let frame = self
            .state
            .update(cx, |state, cx| state.layout(bounds, window, cx));
        Prepared {
            frame,
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
            colors: LiveColors::from_theme(cx),
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.state.read(cx).focus_handle().clone();
        // read-only registers no platform input handler: the surface takes
        // no focus, and IME or typed insertions must not reach the document
        if !self.state.read(cx).read_only() {
            window.handle_input(&focus, state::input_handler(bounds, self.state.clone()), cx);
        }
        if let Some(pointer) = self.state.read(cx).pointer() {
            window.set_cursor_style(pointer, &prepared.hitbox);
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let painter = Painter {
                frame: prepared.frame.clone(),
                colors: prepared.colors,
                state: self.state.clone(),
                bounds,
            };
            painter.paint(window, cx);
        });
    }
}

struct Painter {
    frame: Rc<Frame>,
    colors: LiveColors,
    state: Entity<LiveEditorState>,
    bounds: Bounds<Pixels>,
}

impl Painter {
    fn paint(&self, window: &mut Window, cx: &mut App) {
        let editor = self.state.read(cx);
        let doc = editor.document();
        let em = editor.em();
        let selection = editor.selection();
        let marked = editor.marked_range();
        let find_matches = editor.find_bar().matches.clone();
        let caret_visible = editor.caret_visible(window);
        let placeholder = editor.placeholder_text();
        let empty = editor.value().is_empty();
        let scroll = editor.scroll_handle().top();
        let hover = editor.hover();
        // paint only what the window can show: see `visible_band`
        let visible = visible_band(self.bounds, window.content_mask().bounds, scroll);
        let first = self.frame.first_visible(visible.start);
        let lines: Vec<&LaidLine> = self.frame.lines[first..]
            .iter()
            .take_while(|line| line.top <= visible.end)
            .collect();
        let origin = point(
            self.bounds.origin.x + px(self.frame.column_x),
            self.bounds.origin.y - px(scroll),
        );

        for line in &lines {
            self.paint_band(line, origin, window);
        }
        // the fills a run carries — an inline code pill, a highlight wash —
        // go down before the selection: an opaque pill painted over a wash
        // would punch a hole in it, and a selection that skips every chip
        // reads as if the drag had missed them
        for line in &lines {
            for laid in &line.boxes {
                self.paint_box_fills(line, laid, origin, window, cx);
            }
        }
        if let (Some(first), Some(last)) = (lines.first(), lines.last()) {
            let shown = first.source.start..last.source.end;
            for found in &find_matches {
                if found.end < shown.start || found.start > shown.end {
                    continue;
                }
                for rect in self.frame.selection_rects(&doc, found, visible.clone()) {
                    let at = origin + point(px(rect.x), px(rect.y));
                    window.paint_quad(fill(
                        Bounds::new(at, size(px(rect.width), px(rect.height))),
                        self.colors.highlight,
                    ));
                }
            }
        }
        let selection_range = selection.range();
        for rect in self
            .frame
            .selection_rects(&doc, &selection_range, visible.clone())
        {
            let at = origin + point(px(rect.x), px(rect.y));
            window.paint_quad(fill(
                Bounds::new(at, size(px(rect.width), px(rect.height))),
                self.colors.selection,
            ));
        }
        for line in &lines {
            // the language label of a code block a host hung an overlay
            // button on shifts left of the button's slot
            let label_shift = if line.view.decor.iter().any(|d| matches!(d, Decor::Label(_)))
                && overlay_code_index(&doc, line.source.start)
                    .is_some_and(|ix| self.state.read(cx).overlay_blocks.contains(&ix))
            {
                em * OVERLAY_SLOT_EM
            } else {
                0.
            };
            self.paint_decor(line, origin, em, label_shift, window, cx);
            for laid in &line.boxes {
                self.paint_box_text(line, laid, origin, window, cx);
            }
        }
        if let Some((block, strip)) = hover.table {
            self.paint_table_strips(block, strip, origin, em, window, cx);
        }
        if let Some(range) = &marked {
            self.paint_marked(&doc, range, origin, window);
        }
        if empty && !placeholder.is_empty() {
            self.paint_placeholder(placeholder, origin, em, window, cx);
        }
        if caret_visible
            && selection.is_caret()
            && let Some(spot) = self.frame.caret(&doc, selection.head)
        {
            let at = origin + point(px(spot.x), px(spot.y));
            window.paint_quad(fill(
                Bounds::new(at, size(px(CARET_WIDTH), px(spot.height))),
                self.colors.caret,
            ));
        }
    }

    /// A code or callout wash, the full column wide.
    fn paint_band(&self, line: &LaidLine, origin: Point<Pixels>, window: &mut Window) {
        for decor in &line.view.decor {
            let Decor::Band { band, first, last } = decor else {
                continue;
            };
            let color = match band {
                Band::Code => self.colors.code_well,
                Band::Callout(tone) => self.colors.tone_wash(*tone),
            };
            let radius = |on: bool| if on { px(CORNER_RADIUS) } else { px(0.) };
            let corners = Corners {
                top_left: radius(*first),
                top_right: radius(*first),
                bottom_right: radius(*last),
                bottom_left: radius(*last),
            };
            let at = origin + point(px(0.), px(line.top));
            let extent = size(px(self.frame.column_width), px(line.height));
            window.paint_quad(quad(
                Bounds::new(at, extent),
                corners,
                color,
                px(0.),
                gpui::transparent_black(),
                gpui::BorderStyle::default(),
            ));
        }
    }

    fn paint_icon(
        &self,
        icon: Icon,
        bounds: Bounds<Pixels>,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Err(err) = window.paint_svg(
            bounds,
            SharedString::new_static(icon.key),
            Some(icon.svg.as_bytes()),
            TransformationMatrix::unit(),
            color,
            cx,
        ) {
            paint_failed(&err);
        }
    }

    fn paint_decor(
        &self,
        line: &LaidLine,
        origin: Point<Pixels>,
        em: f32,
        label_shift: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let top = line.top;
        let text_top = top + line.view.height.top.0;
        let row = line.view.height.line.0;
        for decor in &line.view.decor {
            match decor {
                Decor::Bullet { center } => {
                    let diameter = em * BULLET_SIZE;
                    let at = origin
                        + point(
                            px(center.0 - diameter / 2.),
                            px(text_top + (row - diameter) / 2.),
                        );
                    window.paint_quad(quad(
                        Bounds::new(at, size(px(diameter), px(diameter))),
                        px(diameter / 2.),
                        self.colors.faint,
                        px(0.),
                        gpui::transparent_black(),
                        gpui::BorderStyle::default(),
                    ));
                }
                Decor::Checkbox { x, checked, .. } => {
                    let side = em;
                    let at = origin + point(px(x.0), px(text_top + (row - side) / 2.));
                    let bounds = Bounds::new(at, size(px(side), px(side)));
                    let (background, border) = if *checked {
                        (self.colors.accent, self.colors.accent)
                    } else {
                        (gpui::transparent_black(), self.colors.faint)
                    };
                    window.paint_quad(quad(
                        bounds,
                        px(CORNER_RADIUS),
                        background,
                        px(CHECKBOX_BORDER),
                        border,
                        gpui::BorderStyle::default(),
                    ));
                    if *checked {
                        let inner = side * CHECK_SCALE;
                        let inset = (side - inner) / 2.;
                        let at = at + point(px(inset), px(inset));
                        self.paint_icon(
                            icons::CHECKMARK,
                            Bounds::new(at, size(px(inner), px(inner))),
                            self.colors.on_accent,
                            window,
                            cx,
                        );
                    }
                }
                Decor::QuoteBar { offset } => {
                    let Some(laid) = line.boxes.first() else {
                        continue;
                    };
                    let x = laid.shaped.rows.first().map_or(0., |r| r.x_at(*offset));
                    let at = origin + point(px(laid.x + x), px(top));
                    window.paint_quad(fill(
                        Bounds::new(at, size(px(BAR_WIDTH), px(line.height))),
                        self.colors.accent,
                    ));
                }
                Decor::Guide { x } => {
                    let at = origin + point(px(x.0), px(top));
                    window.paint_quad(fill(
                        Bounds::new(at, size(px(1.), px(line.height))),
                        self.colors.border,
                    ));
                }
                Decor::Rule => {
                    let at = origin + point(px(0.), px(top + (line.height - RULE_HEIGHT) / 2.));
                    window.paint_quad(fill(
                        Bounds::new(at, size(px(self.frame.column_width), px(RULE_HEIGHT))),
                        self.colors.border,
                    ));
                }
                Decor::Label(label) => {
                    let label_size = em * LABEL_SIZE;
                    let run = plain_run(label.len(), self.colors.muted, cx);
                    let shaped = window.text_system().shape_line(
                        SharedString::from(label.clone()),
                        px(label_size),
                        &[run],
                        None,
                    );
                    let at = origin
                        + point(
                            px(self.frame.column_width
                                - em * LABEL_INSET_RIGHT
                                - label_shift
                                - shaped.width().as_f32()),
                            px(top + em * LABEL_INSET_TOP),
                        );
                    if let Err(err) =
                        shaped.paint(at, px(label_size * 1.5), TextAlign::Left, None, window, cx)
                    {
                        paint_failed(&err);
                    }
                }
                Decor::Icon { glyph, tone, x } => {
                    let side = em * ICON_SIZE;
                    let at = origin + point(px(x.0), px(text_top + (row - side) / 2.));
                    self.paint_icon(
                        icons::glyph(*glyph),
                        Bounds::new(at, size(px(side), px(side))),
                        self.colors.tone(*tone),
                        window,
                        cx,
                    );
                }
                Decor::Band { .. } => {}
            }
        }
        for cell in &line.cells {
            let at = origin + point(px(cell.x), px(top + line.view.height.top.0));
            let body = line.height - line.view.height.top.0 - line.view.height.bottom.0;
            window.paint_quad(gpui::outline(
                // one px past the cell, so neighbors share their border
                Bounds::new(at, size(px(cell.width + 2.), px(body + 1.))),
                self.colors.border,
                gpui::BorderStyle::default(),
            ));
        }
        if let Some(image) = &line.image {
            let at = origin + point(px(image.x), px(top + image.y));
            let bounds = Bounds::new(at, size(px(image.width), px(image.height)));
            self.paint_image(&image.key, bounds, window, cx);
        }
    }

    fn paint_image(&self, key: &str, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let Some(data) = self.state.read(cx).image_data(key) else {
            return;
        };
        let corners = Corners::all(px(IMAGE_RADIUS));
        if let Err(err) = window.paint_image(bounds, bounds, corners, data, 0, false) {
            paint_failed(&err);
        }
    }

    fn bounds_of(rect: Rect, origin: Point<Pixels>) -> Bounds<Pixels> {
        Bounds::new(
            origin + point(px(rect.x), px(rect.y)),
            size(px(rect.width), px(rect.height)),
        )
    }

    /// `icon`, `side` square, in the middle of `bounds`.
    fn paint_centered_icon(
        &self,
        icon: Icon,
        bounds: Bounds<Pixels>,
        side: f32,
        color: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) {
        let inset = point(
            (bounds.size.width - px(side)) / 2.,
            (bounds.size.height - px(side)) / 2.,
        );
        let at = Bounds::new(bounds.origin + inset, size(px(side), px(side)));
        self.paint_icon(icon, at, color, window, cx);
    }

    /// A hovered table's add strips, the one under the pointer lit.
    fn paint_table_strips(
        &self,
        block: usize,
        hot: Option<TableStrip>,
        origin: Point<Pixels>,
        em: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(table) = self.frame.tables.iter().find(|table| table.block == block) else {
            return;
        };
        for strip in [TableStrip::Row, TableStrip::Column] {
            let bounds = Self::bounds_of(self.frame.table_strip(table, strip), origin);
            let lit = hot == Some(strip);
            let background = if lit {
                warpui_kit_core::palette::HOVER
            } else {
                gpui::transparent_black()
            };
            window.paint_quad(quad(
                bounds,
                px(CORNER_RADIUS),
                background,
                px(1.),
                self.colors.border,
                gpui::BorderStyle::default(),
            ));
            let ink = if lit {
                self.colors.muted
            } else {
                self.colors.faint
            };
            self.paint_centered_icon(icons::ADD, bounds, em * STRIP_ICON_SIZE, ink, window, cx);
        }
    }

    /// The fills under a box's glyphs: a pill, a run's own background. They go
    /// down before the selection, because the wash is translucent and both of
    /// these are opaque: a chip or a highlighted `==phrase==` painted over the
    /// wash would punch a hole in the drag wherever it crossed one. The glyphs
    /// and the images follow in [`Self::paint_box_text`].
    fn paint_box_fills(
        &self,
        line: &LaidLine,
        laid: &LaidBox,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shaped = &laid.shaped;
        let height = shaped.line_height;
        for row in &shaped.rows {
            let baseline = line.top + laid.y + shaped.baseline(row);
            for piece in &row.pieces {
                let x = laid.x + row.x + piece.x;
                if piece.image.is_some() {
                    continue;
                }
                let piece_padding =
                    (height - piece.line.ascent.as_f32() - piece.line.descent.as_f32()) / 2.;
                let piece_top = baseline - piece.raise - piece_padding - piece.line.ascent.as_f32();
                if piece.pill.is_some() {
                    self.paint_pill(piece, origin, x, baseline - piece.raise, window);
                }
                let at = origin + point(px(x), px(piece_top));
                if let Err(err) =
                    piece
                        .line
                        .paint_background(at, px(height), TextAlign::Left, None, window, cx)
                {
                    paint_failed(&err);
                }
            }
        }
    }

    /// The glyphs and the icons a box carries, over the selection: text is
    /// never washed out by the drag, which is what makes a selection legible.
    fn paint_box_text(
        &self,
        line: &LaidLine,
        laid: &LaidBox,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shaped = &laid.shaped;
        let height = shaped.line_height;
        for row in &shaped.rows {
            let baseline = line.top + laid.y + shaped.baseline(row);
            for piece in &row.pieces {
                let x = laid.x + row.x + piece.x;
                if let Some(image) = &piece.image {
                    // an opaque image keeps covering the wash rather than
                    // tinting: a drag across a picture should not veil it
                    let bottom = line.top + laid.y + row.top + row.height;
                    let at = origin + point(px(x), px(bottom - image.height));
                    let extent = size(px(piece.width), px(image.height));
                    self.paint_image(&image.key, Bounds::new(at, extent), window, cx);
                    continue;
                }
                let piece_padding =
                    (height - piece.line.ascent.as_f32() - piece.line.descent.as_f32()) / 2.;
                let piece_top = baseline - piece.raise - piece_padding - piece.line.ascent.as_f32();
                let at = origin + point(px(x), px(piece_top));
                // no real bold in this family: strike the glyphs a few times
                // across the added stem width
                let strikes = (piece.embolden / STRIKE_STEP).ceil() as usize;
                for strike in 0..=strikes {
                    let shift = if strikes == 0 {
                        0.
                    } else {
                        piece.embolden * (strike as f32 / strikes as f32 - 0.5)
                    };
                    let at = at + point(px(shift), px(0.));
                    if let Err(err) =
                        piece
                            .line
                            .paint(at, px(height), TextAlign::Left, None, window, cx)
                    {
                        paint_failed(&err);
                    }
                }
                if piece.remove {
                    let side = piece.size;
                    let ascent = piece.line.ascent.as_f32();
                    let middle = baseline - ascent + (ascent + piece.line.descent.as_f32()) / 2.;
                    let icon_at = origin
                        + point(
                            px(x + piece.width + remove_gap(side)),
                            px(middle - side / 2.),
                        );
                    self.paint_icon(
                        icons::CROSS,
                        Bounds::new(icon_at, size(px(side), px(side))),
                        self.colors.faint,
                        window,
                        cx,
                    );
                }
                if piece.link_icon {
                    let side = link_icon_width(piece.size) * 0.85;
                    let icon_at = origin
                        + point(
                            px(x + piece.width + (link_icon_width(piece.size) - side) / 2.),
                            px(baseline - piece.line.ascent.as_f32() * 0.8),
                        );
                    self.paint_icon(
                        icons::LINK_OUT,
                        Bounds::new(icon_at, size(px(side), px(side))),
                        self.colors.faint,
                        window,
                        cx,
                    );
                }
            }
        }
    }

    fn paint_pill(
        &self,
        piece: &Piece,
        origin: Point<Pixels>,
        x: f32,
        baseline: f32,
        window: &mut Window,
    ) {
        let Some(pill) = piece.pill else {
            return;
        };
        let (_, pad_y) = super::display::pill_padding(pill);
        let pad_y = pad_y * piece.size;
        let ascent = piece.line.ascent.as_f32();
        let descent = piece.line.descent.as_f32();
        let left = x - if piece.opens { piece.pad_left } else { 0. };
        let right = x + piece.width + if piece.closes { piece.pad_right } else { 0. };
        let top = baseline - ascent - pad_y;
        let height = ascent + descent + pad_y * 2.;
        let (color, radius) = match pill {
            super::display::Pill::Code => (self.colors.code_pill, px(CORNER_RADIUS)),
            super::display::Pill::Tag | super::display::Pill::Item => {
                (self.colors.tag_wash, px(height / 2.))
            }
        };
        let edge = |on: bool| if on { radius } else { px(0.) };
        let corners = Corners {
            top_left: edge(piece.opens),
            top_right: edge(piece.closes),
            bottom_right: edge(piece.closes),
            bottom_left: edge(piece.opens),
        };
        let at = origin + point(px(left), px(top));
        window.paint_quad(quad(
            Bounds::new(at, size(px(right - left), px(height))),
            corners,
            color,
            px(0.),
            gpui::transparent_black(),
            gpui::BorderStyle::default(),
        ));
    }

    /// IME composition reads as underlined text.
    fn paint_marked(
        &self,
        doc: &crate::live::LiveDocument,
        range: &Range<usize>,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let rects = self.frame.selection_rects(doc, range, 0.0..f32::MAX);
        for rect in rects {
            let at = origin + point(px(rect.x), px(rect.y + rect.height - 1.));
            window.paint_quad(fill(
                Bounds::new(at, size(px(rect.width), px(1.))),
                self.colors.text,
            ));
        }
    }

    fn paint_placeholder(
        &self,
        text: SharedString,
        origin: Point<Pixels>,
        em: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(line) = self.frame.lines.first() else {
            return;
        };
        let run = plain_run(text.len(), self.colors.faint, cx);
        let shaped = window.text_system().shape_line(text, px(em), &[run], None);
        let at = origin + point(px(0.), px(line.top));
        if let Err(err) = shaped.paint(at, px(line.height), TextAlign::Left, None, window, cx) {
            paint_failed(&err);
        }
    }
}

fn plain_run(len: usize, color: Hsla, cx: &App) -> TextRun {
    TextRun {
        len,
        font: font(cx.theme().font_family.clone()),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// The n-th code block containing `byte`, when it is one: a line's label
/// shifts only for blocks a host overlaid.
fn overlay_code_index(doc: &crate::live::LiveDocument, byte: usize) -> Option<usize> {
    let line = doc.line_at(byte);
    let block = doc.lines.get(line)?.block?;
    matches!(
        doc.blocks[block].kind,
        crate::live::LiveBlockKind::Code { .. }
    )
    .then(|| {
        doc.blocks[..block]
            .iter()
            .filter(|b| matches!(b.kind, crate::live::LiveBlockKind::Code { .. }))
            .count()
    })
}

/// The document band to paint for an element at `bounds`, scrolled `scroll`
/// pixels down, inside an ancestor clip `clip`.
///
/// An element sized to its viewport is fully shown, and the band is its own
/// height. A fit-content host — a chat message — sizes the element to the
/// whole document instead and clips it to the transcript's viewport, so the
/// ancestor clip is what says which lines the window can show; painting the
/// rest costs the whole conversation on every frame.
fn visible_band(bounds: Bounds<Pixels>, clip: Bounds<Pixels>, scroll: f32) -> Range<f32> {
    let top = (clip.top() - bounds.top())
        .clamp(px(0.), bounds.size.height)
        .as_f32();
    let bottom = (clip.bottom() - bounds.top())
        .clamp(px(0.), bounds.size.height)
        .as_f32();
    (scroll + top)..(scroll + bottom.max(top))
}

/// A paint call that failed cost one glyph or icon this frame; log and go on.
fn paint_failed(err: &anyhow::Error) {
    log::warn!("live editor paint: {err}");
}

#[cfg(test)]
mod band_tests {
    use super::*;
    use gpui::{point, size};

    fn band(element: (f32, f32, f32), clip: (f32, f32, f32), scroll: f32) -> (f32, f32) {
        let (x, y, h) = element;
        let (cx, cy, ch) = clip;
        let b = visible_band(
            Bounds::new(point(px(x), px(y)), size(px(400.), px(h))),
            Bounds::new(point(px(cx), px(cy)), size(px(400.), px(ch))),
            scroll,
        );
        (b.start, b.end)
    }

    /// A viewport-sized element is painted whole.
    #[test]
    fn a_clip_that_holds_the_element_keeps_it_whole() {
        assert_eq!(band((0., 0., 500.), (0., 0., 500.), 0.), (0., 500.));
    }

    /// A fit-content element clipped by its host paints only the visible part:
    /// 3000px of message, its top 1000px scrolled past the 700px transcript
    /// window (the message itself never scrolls — the host does).
    #[test]
    fn a_clip_cuts_the_tail_of_a_tall_element() {
        assert_eq!(
            band((0., -1000., 3000.), (0., 0., 700.), 0.),
            (1000., 1700.)
        );
    }

    /// A clip starting inside the element drops the lines above it.
    #[test]
    fn a_clip_cuts_the_head_too() {
        assert_eq!(band((50., 100., 800.), (0., 400., 200.), 0.), (300., 500.));
    }

    /// An element scrolled off the clip paints nothing, and the empty band
    /// never runs backwards.
    #[test]
    fn an_element_past_the_clip_paints_nothing() {
        // entirely above the clip
        let (start, end) = band((0., -800., 500.), (0., 0., 700.), 0.);
        assert_eq!(start, end);
        // entirely below it
        let (start, end) = band((0., 900., 500.), (0., 0., 700.), 0.);
        assert_eq!(start, end);
    }

    /// A clip larger than the element cannot paint past its own content.
    #[test]
    fn a_clip_bigger_than_the_element_stops_at_its_height() {
        assert_eq!(band((0., 100., 300.), (0., 0., 700.), 0.), (0., 300.));
    }
}
