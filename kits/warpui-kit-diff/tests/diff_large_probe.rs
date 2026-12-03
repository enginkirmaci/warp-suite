//! A large unwrapped diff must stay cheap to draw and to scroll.
//!
//! The unwrapped body is deliberately *not* a row-per-element renderer: each
//! column is one shaped text plus one wash canvas, and the scroll offset moves
//! a single layout instead of rebuilding thousands of divs. That is also what
//! makes the whole-patch drag selection possible (D6): a row-per-row body would
//! need one selection participant per row.
//!
//! `plans/diff-view.md` phase 2 listed "unwrapped virtualization with the
//! pinned number column" as the remaining large piece. The number column was
//! pinned separately (D2), and this probe records why virtualization is not
//! needed for the rows: a patch is read through the app's own truncation cap
//! (`FILE_PATCH_READ_CAP`, 64 KB), so a few thousand rows is the ceiling, and
//! one draw of that body costs single-digit milliseconds in release. The probe
//! pins the envelope so a later change that turns the body back into a row-per-
//! div tree fails here instead of in the owner's window.

use gpui::prelude::*;
use gpui::{Context, Modifiers, Point, Render, TestAppContext, Window, div, point, px};
use warpui_kit_core::{AccentColors, active_tokens, apply_kit_theme, palette};
use warpui_kit_diff::{DiffMode, DiffOptions, DiffScrollHandles, render_diff_with_scroll};

/// A patch whose rows are long enough to be realistic and whose count is the
/// worst case a 64 KB read cap can produce at that line length.
const ROWS: usize = 2000;

/// Generous next to the measured debug cost (~25 ms) but far below what a
/// row-per-div body costs at this size, so a fallback fails here.
const DRAW_BUDGET: std::time::Duration = std::time::Duration::from_millis(400);

struct LargeHost {
    patch: String,
    scroll: DiffScrollHandles,
}

impl Render for LargeHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(div().flex_1().min_h_0().child(render_diff_with_scroll(
                &self.patch,
                Some("x.rs"),
                DiffOptions {
                    mode: DiffMode::Unified,
                    wrap: false,
                    search: None,
                },
                &self.scroll,
                13.,
                window,
                cx,
            )))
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

fn patch(rows: usize) -> String {
    let mut patch = String::from("--- a/x.rs\n+++ b/x.rs\n");
    patch.push_str(&format!("@@ -1,{rows} +1,{rows} @@\n"));
    for index in 0..rows {
        patch.push_str(&format!(
            "+fn row_{index:04}() {{ let value = compute({index}); }}\n"
        ));
    }
    patch
}

fn with_host<R>(cx: &mut TestAppContext, f: impl FnOnce(&mut gpui::VisualTestContext) -> R) -> R {
    let (_root, vcx) = cx.add_window_view(|_, _| LargeHost {
        patch: patch(ROWS),
        scroll: DiffScrollHandles::default(),
    });
    vcx.run_until_parked();
    f(vcx)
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

#[gpui_kit::gpui::test]
fn a_two_thousand_row_patch_draws_and_scrolls_inside_the_budget(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    with_host(cx, |vcx| {
        let first = std::time::Instant::now();
        vcx.update(|window, cx| drop(window.draw(cx)));
        let first = first.elapsed();
        // The budget is a fallback net, not the point of the probe: the body
        // is one shaped text plus a wash canvas per column, so a 2k-row patch
        // measures single-digit milliseconds in release. A row-per-div tree
        // would blow straight through this.
        assert!(
            first < DRAW_BUDGET,
            "the first draw of a {ROWS}-row patch took {first:?}; the unwrapped body is one \
             shaped text and one wash canvas per column, not a row per element"
        );

        // A scroll must not rebuild the body: it moves the layout it already
        // has, so the step costs about one more draw, never a fresh parse.
        let text = vcx.debug_bounds("diff-text").expect("the code column");
        let at = text.origin + point(px(40.), px(40.));
        let scrolled = std::time::Instant::now();
        wheel(vcx, at, -600.);
        let scrolled = scrolled.elapsed();
        assert!(
            scrolled < DRAW_BUDGET,
            "one wheel step over a {ROWS}-row patch took {scrolled:?}"
        );
    });
}

#[gpui_kit::gpui::test]
fn the_unwrapped_body_keeps_one_selection_participant(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    with_host(cx, |vcx| {
        // Unified has exactly one code column; a row-per-element body would
        // have to register a participant per row to stay selectable, which is
        // what makes this a structural guard and not a cosmetic one.
        assert!(
            vcx.debug_bounds("diff-text").is_some(),
            "the unified body draws one code text"
        );
        assert!(
            vcx.debug_bounds("diff-wrap-code-0-u").is_none(),
            "the unwrapped body must not draw the wrapped row renderer"
        );
        assert!(
            vcx.debug_bounds("diff-split-frame").is_none(),
            "unified is not the split frame"
        );

        // A drag across lines still copies the code, so the single layout is
        // what selection reads.
        let text = vcx.debug_bounds("diff-text").expect("the code column");
        let line_height = text.size.height / ROWS as f32;
        let start = point(text.origin.x + px(8.), text.origin.y + line_height * 1.5);
        let end = point(text.origin.x + px(200.), text.origin.y + line_height * 3.5);
        vcx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(end, Some(gpui::MouseButton::Left), Modifiers::default());
        vcx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::default());
        vcx.update(|window, cx| {
            drop(window.draw(cx));
            let selected = gpui_kit::base::TextSelection::selected_text(window, cx);
            assert!(
                selected.contains("row_0001"),
                "the drag crosses lines: {selected:?}"
            );
        });
    });
}
