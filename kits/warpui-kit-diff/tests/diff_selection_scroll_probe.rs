//! Selecting inside a scrolled diff: the drag lands on the row under the
//! pointer, not on the row that sat there before the pane moved.
//!
//! The body scrolls inside its own vertical frame, but a selection
//! participant registered no content offset, so every point it hit-tested was
//! read as if the body had never moved. Scrolling first and dragging second
//! therefore copied a row from far above the pointer.

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, Point, Render, TestAppContext, Window, div, point, px,
};
use warpui_kit_core::{AccentColors, active_tokens, apply_kit_theme, palette};
use warpui_kit_diff::{DiffMode, DiffOptions, DiffScrollHandles, render_diff_with_scroll};

struct ScrollHost {
    patch: String,
    scroll: DiffScrollHandles,
}

impl Render for ScrollHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(render_diff_with_scroll(
                        &self.patch,
                        None,
                        DiffOptions {
                            mode: DiffMode::Unified,
                            wrap: false,
                            search: None,
                        },
                        &self.scroll,
                        13.,
                        window,
                        cx,
                    )),
            )
    }
}

fn apply_theme(cx: &mut gpui::App) {
    apply_kit_theme(
        AccentColors::default_colors(),
        &active_tokens(),
        palette::surface(),
        cx,
    );
}

/// Rows are numbered so a copied line names itself.
fn numbered_patch(rows: usize) -> String {
    let mut patch = String::from("--- a/x.rs\n+++ b/x.rs\n");
    patch.push_str(&format!("@@ -1,{rows} +1,{rows} @@\n"));
    for index in 0..rows {
        patch.push_str(&format!("+row_{index:03}_marker\n"));
    }
    patch
}

fn with_host<R>(
    cx: &mut TestAppContext,
    patch: String,
    f: impl FnOnce(&mut gpui::VisualTestContext, gpui::Entity<ScrollHost>) -> R,
) -> R {
    let (root, vcx) = cx.add_window_view(|_, _| ScrollHost {
        patch,
        scroll: DiffScrollHandles::default(),
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| drop(window.draw(cx)));
    f(vcx, root)
}

fn wheel(vcx: &mut gpui::VisualTestContext, position: Point<gpui::Pixels>, dy: f32) {
    vcx.simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
        modifiers: Modifiers::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.update(|window, cx| drop(window.draw(cx)));
}

fn drag(vcx: &mut gpui::VisualTestContext, start: Point<gpui::Pixels>, end: Point<gpui::Pixels>) {
    vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    vcx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    vcx.update(|window, cx| drop(window.draw(cx)));
}

fn selected(vcx: &mut gpui::VisualTestContext) -> String {
    vcx.update(gpui_kit::base::TextSelection::selected_text)
}

#[gpui_kit::gpui::test]
fn a_drag_after_scrolling_copies_the_row_under_the_pointer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    with_host(cx, numbered_patch(400), |vcx, host| {
        let text = vcx
            .debug_bounds("diff-text")
            .expect("the code column is drawn");
        let line_height = text.size.height / 400.;
        assert_eq!(line_height, px(21.), "one row is one line");

        // Scroll the body well past the first row.
        let at = text.origin + point(px(40.), px(40.));
        wheel(vcx, at, -420.);
        let offset = vcx.update(|_, cx| host.read(cx).scroll.vertical.offset().y);
        assert!(offset < px(-300.), "the body scrolled: {offset:?}");
        let first_visible = (-offset / line_height) as usize;
        assert!(
            first_visible > 10,
            "the scroll moved the body well past row 10: {first_visible}"
        );

        // The code element's reported bounds are content bounds, so the
        // window point maps onto content: what sits under the pointer is the
        // row the scroll put there, not the row that was there before.
        let y = text.origin.y + line_height * 2.5;
        drag(
            vcx,
            point(text.origin.x + px(8.), y),
            point(text.origin.x + px(120.), y),
        );

        let copied = selected(vcx);
        let row_of = |text: &str| {
            text.split("row_")
                .nth(1)
                .and_then(|rest| rest.get(..3))
                .and_then(|digits| digits.parse::<usize>().ok())
        };
        let copied_row = row_of(&copied).expect("the copy names its row");

        // Without the scroll offset the point reads as content row 2; with it
        // the row under the pointer is the first visible row plus the two
        // rows the pointer sits below the viewport's top.
        assert!(
            copied_row >= first_visible,
            "a drag after scrolling copies from the scrolled position, not the top: \
             copied row {copied_row}, first visible {first_visible}"
        );
        assert!(
            copied_row <= first_visible + 3,
            "the copied row is the one under the pointer ({copied_row} vs first visible \
             {first_visible}): {copied:?}"
        );
    });
}
