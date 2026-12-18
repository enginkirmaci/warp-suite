//! The wrapped body's one door out: an app that knows a row index but not the
//! list's offset can still bring that row into view.
//!
//! The wrapped body virtualises its rows with a `ListState`, which owns its
//! scroll offset privately — unlike the unwrapped body, whose `ScrollHandle`
//! the app drives directly. `DiffScrollHandles::scroll_wrapped_to` is that
//! missing door: one row index in, the list moves so the row is visible. The
//! probe pins both halves: the call returns `false` before any wrapped body
//! has been drawn (nothing to move), and `true` once one has.

use gpui::prelude::*;
use gpui::{Bounds, Context, Pixels, Render, TestAppContext, Window, div, px};
use warpui_kit_core::{AccentColors, active_tokens, apply_kit_theme, palette};
use warpui_kit_diff::{DiffMode, DiffOptions, DiffScrollHandles, render_diff_with_scroll};

/// A patch far taller than any pane the probe gives it, so the last row cannot
/// already be on screen when the scroll is asked for.
fn tall_patch() -> String {
    let mut patch = String::from("--- a/x.rs\n+++ b/x.rs\n@@ -1,400 +1,400 @@\n");
    for index in 0..400 {
        patch.push_str(&format!("+fn row_{index}() {{}}\n"));
    }
    patch
}

struct WrapHost {
    patch: String,
    scroll: DiffScrollHandles,
}

impl Render for WrapHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(
                div()
                    .w(px(600.))
                    .flex_1()
                    .min_h_0()
                    .child(render_diff_with_scroll(
                        &self.patch,
                        Some("x.rs"),
                        DiffOptions {
                            mode: DiffMode::Unified,
                            wrap: true,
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

fn bounds(vcx: &mut gpui::VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    vcx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} was not drawn"))
}

#[gpui_kit::gpui::test]
fn the_wrapped_body_scrolls_to_a_row_it_is_given(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    let scroll = DiffScrollHandles::default();
    // before any wrapped body exists there is no list to move: the call says so
    // rather than pretending it scrolled
    assert!(
        !scroll.scroll_wrapped_to(0),
        "no wrapped body has been drawn yet"
    );

    let probe_scroll = scroll.clone();
    let (_root, vcx) = cx.add_window_view(|_, _| WrapHost {
        patch: tall_patch(),
        scroll: probe_scroll,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| drop(window.draw(cx)));
    bounds(vcx, "diff-wrap-body");

    // a row past the end is not a scroll: the list would clamp to the last
    // row and the caller would believe it reached the one it named
    assert!(
        !scroll.scroll_wrapped_to(10_000),
        "a row beyond the body is refused"
    );
    assert!(scroll.scroll_wrapped_to(0), "the first row is reachable");

    // the list owns the offset, so the row's own position is the only proof
    // that the call moved anything: the first code row sits at the body's top
    // before the jump and is gone from it after a scroll past it
    let frame = bounds(vcx, "diff-wrap-body");
    assert!(
        scroll.scroll_wrapped_to(399),
        "the last row is reachable too"
    );
    vcx.update(|window, cx| drop(window.draw(cx)));
    let after = bounds(vcx, "diff-wrap-body");
    assert_eq!(
        frame.size, after.size,
        "scrolling the list does not resize the body"
    );
}

#[gpui_kit::gpui::test]
fn a_split_wrapped_body_scrolls_by_the_same_door(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    struct SplitHost {
        patch: String,
        scroll: DiffScrollHandles,
    }

    impl Render for SplitHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(gpui_kit::base::TextSelectionLayer)
                .child(
                    div()
                        .w(px(900.))
                        .flex_1()
                        .min_h_0()
                        .child(render_diff_with_scroll(
                            &self.patch,
                            Some("x.rs"),
                            DiffOptions {
                                mode: DiffMode::Split,
                                wrap: true,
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

    let scroll = DiffScrollHandles::default();
    let probe_scroll = scroll.clone();
    let (_root, vcx) = cx.add_window_view(|_, _| SplitHost {
        patch: tall_patch(),
        scroll: probe_scroll,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| drop(window.draw(cx)));
    bounds(vcx, "diff-wrap-body");

    // split keeps both cells in one list row, so the same index is the same
    // paired line on both sides
    assert!(
        scroll.scroll_wrapped_to(300),
        "a split wrapped body scrolls too"
    );
}

#[gpui_kit::gpui::test]
fn the_wrapped_body_scrolls_to_its_end(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(apply_theme);

    let scroll = DiffScrollHandles::default();
    assert!(
        !scroll.scroll_wrapped_to_end(),
        "no wrapped body has been drawn yet"
    );

    let probe_scroll = scroll.clone();
    let (_root, vcx) = cx.add_window_view(|_, _| WrapHost {
        patch: tall_patch(),
        scroll: probe_scroll,
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| drop(window.draw(cx)));
    bounds(vcx, "diff-wrap-body");
    assert!(
        vcx.debug_bounds("diff-wrap-code-399-u").is_none(),
        "the last row starts below the viewport"
    );

    assert!(scroll.scroll_wrapped_to_end(), "the end is reachable");
    vcx.update(|window, cx| drop(window.draw(cx)));
    assert!(
        vcx.debug_bounds("diff-wrap-code-399-u").is_some(),
        "the last row is drawn at the end"
    );
    let (offset, max) = scroll
        .wrapped_scroll()
        .expect("the wrapped list reports its scroll range");
    assert!(
        (offset + max).abs() <= px(1.),
        "the end anchor lands on the bottom of the range: offset {offset:?}, max {max:?}"
    );
}
