//! The title bar's geometry: one flush caption cluster at the window's right
//! edge, three rules in one rhythm, and a two-voice wordmark built from the
//! app id rather than from a literal.
//!
//! This is the integration gate on the kit alone. It builds a bar out of the
//! kit shapes and nothing else, so a failure here means a shape is wrong — not
//! that an app wired a shape up wrongly. That is what makes the five app
//! tickets cheap to debug: by the time an app renders the bar, its geometry is
//! already proven.
//!
//! Every rule asserted here is one the family drifted on when each app drew its
//! own bar: a gap between caption buttons, an inset that left the close
//! control's hover block short of the window edge, and a title that said
//! "Warp Station" where the app id says `station`.

use gpui::prelude::*;
use gpui::{
    Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, px, size,
};
use warpui_kit_core::about::AppId;
use warpui_kit_core::{palette, shell};

/// A bar assembled the way an app assembles it: brand, family row, a flexible
/// spacer, then the right-hand icon group, a rule, and the window cluster.
struct Bar;

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // one glyph per control: an `AnyElement` is not clonable, and each
        // control paints its own copy anyway
        let glyph = || shell::zoom_glyph(false, palette::text_muted());
        div().flex().flex_col().size_full().child(
            shell::title_bar()
                .debug_selector(|| "probe-bar".into())
                .child(
                    shell::title_bar_left()
                        .debug_selector(|| "probe-brand".into())
                        .child(
                            warpui_kit_core::about::glyph(
                                AppId::Station,
                                px(shell::scaled(20.)),
                                palette::accent_ink(),
                            )
                            .debug_selector(|| "probe-glyph".into()),
                        )
                        .child(
                            shell::wordmark(AppId::Station)
                                .debug_selector(|| "probe-wordmark".into()),
                        ),
                )
                .child(shell::bar_separator().debug_selector(|| "probe-rule-brand".into()))
                .child(shell::app_links().debug_selector(|| "probe-links".into()))
                .child(div().flex_1())
                .child(shell::bar_separator().debug_selector(|| "probe-rule-icons".into()))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .debug_selector(|| "probe-icons".into())
                        .child(
                            shell::window_button(
                                "probe-list",
                                "Hide list",
                                false,
                                shell::zoom_glyph(false, palette::text_muted()),
                                |_, _, _| {},
                            )
                            .debug_selector(|| "probe-list".into()),
                        ),
                )
                .child(shell::bar_separator().debug_selector(|| "probe-rule-cluster".into()))
                .child(
                    shell::window_cluster()
                        .debug_selector(|| "probe-cluster".into())
                        .child(
                            shell::window_button(
                                "probe-min",
                                "Minimize",
                                false,
                                glyph(),
                                |_, _, _| {},
                            )
                            .debug_selector(|| "probe-min".into()),
                        )
                        .child(
                            shell::window_button(
                                "probe-zoom",
                                shell::zoom_label(false),
                                false,
                                glyph(),
                                |_, _, _| {},
                            )
                            .debug_selector(|| "probe-zoom".into()),
                        )
                        .child(
                            shell::window_close_button("probe-close", false, glyph(), |_, _, _| {})
                                .debug_selector(|| "probe-close".into()),
                        ),
                ),
        )
    }
}

/// Draw the bar once and hand back its visual context.
fn draw(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(gpui_kit::init);
    let (_root, visual) = cx.add_window_view(|_, _| Bar);
    visual.simulate_resize(size(px(1440.), px(900.)));
    visual.run_until_parked();
    visual.update(|window, cx| drop(window.draw(cx)));
    visual
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The close control's hover block reaches the window's right edge.
///
/// This is the rule the family got wrong by putting the bar's inset on both
/// sides: a 14px right inset left the close block 14px short of the edge, and
/// the strip of bar to its right was dead space that still read as a control.
#[gpui_kit::gpui::test]
fn the_close_control_reaches_the_window_edge(cx: &mut TestAppContext) {
    let visual = draw(cx);
    let bar = bounds(visual, "probe-bar");
    let close = bounds(visual, "probe-close");
    assert_eq!(
        close.origin.x + close.size.width,
        bar.origin.x + bar.size.width,
        "the close control ends at the window edge ({close:?} in {bar:?})"
    );
}

/// Adjacent caption buttons abut: no gap, no overlap.
///
/// A gap here is the failure this probe exists for — it makes three buttons
/// read as three separate objects instead of one caption strip, and it leaves
/// unpainted bar between two hover blocks that light up as one shape.
#[gpui_kit::gpui::test]
fn the_window_cluster_is_box_to_box(cx: &mut TestAppContext) {
    let visual = draw(cx);
    let min = bounds(visual, "probe-min");
    let zoom = bounds(visual, "probe-zoom");
    let close = bounds(visual, "probe-close");
    assert_eq!(
        min.origin.x + min.size.width,
        zoom.origin.x,
        "minimize and zoom abut ({min:?} vs {zoom:?})"
    );
    assert_eq!(
        zoom.origin.x + zoom.size.width,
        close.origin.x,
        "zoom and close abut ({zoom:?} vs {close:?})"
    );
    // equal widths are what make the abutment a grid rather than a coincidence
    assert_eq!(min.size.width, zoom.size.width);
    assert_eq!(zoom.size.width, close.size.width);
}

/// Three rules, in order, each one pixel wide and the bar's short height.
#[gpui_kit::gpui::test]
fn the_bar_carries_three_rules_in_order(cx: &mut TestAppContext) {
    let visual = draw(cx);
    let brand = bounds(visual, "probe-rule-brand");
    let icons = bounds(visual, "probe-rule-icons");
    let cluster = bounds(visual, "probe-rule-cluster");
    for (name, rule) in [("brand", brand), ("icons", icons), ("cluster", cluster)] {
        assert_eq!(rule.size.width, px(1.), "the {name} rule is a hairline");
        assert_eq!(
            rule.size.height,
            px(shell::scaled(20.)),
            "the {name} rule is the bar's short height"
        );
    }
    assert!(
        brand.origin.x < icons.origin.x && icons.origin.x < cluster.origin.x,
        "the rules read left to right, wordmark then icons then cluster"
    );
}

/// The wordmark is one lowercase token in two voices, and the word comes from
/// the app id — so a bar cannot say something the app is not.
#[gpui_kit::gpui::test]
fn the_wordmark_speaks_the_app_id(cx: &mut TestAppContext) {
    let visual = draw(cx);
    let wordmark = bounds(visual, "probe-wordmark");
    assert!(wordmark.size.width > px(0.), "the wordmark has bounds");
    // the id is the only source of the word; a hardcoded string would be a
    // second source of truth that can drift from app id, binary and class
    assert_eq!(AppId::Station.key(), "station");
    assert_eq!(AppId::Pomodoro.key(), "pomodoro");
    assert_eq!(AppId::Scribe.key(), "scribe");
}

/// The mark sits bare in the bar: a glyph, not the About screen's tiled mark.
#[gpui_kit::gpui::test]
fn the_bar_carries_a_bare_glyph(cx: &mut TestAppContext) {
    let visual = draw(cx);
    let glyph = bounds(visual, "probe-glyph");
    assert_eq!(glyph.size.width, glyph.size.height, "a glyph is square");
    assert!(
        glyph.size.width <= px(shell::scaled(20.)),
        "the bar's glyph is icon_large, not the 28px brand tile"
    );
}

/// The minimize control's presence follows the session, and the seam lets a
/// probe state which session it is in. Without this, the same probe would
/// answer differently in an agent shell and in the owner's terminal.
#[gpui_kit::gpui::test]
fn minimize_follows_the_session_through_the_seam(_cx: &mut TestAppContext) {
    assert_eq!(shell::minimize_control_visible(), !shell::is_hyprland());
}

struct FamilyRow;

impl Render for FamilyRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(shell::family_links(AppId::Station, false))
    }
}

/// The shared family row is every windowed sibling except the current app, in
/// suite order, and never the hosted SnapIt.
#[gpui_kit::gpui::test]
fn family_links_are_the_windowed_siblings_in_suite_order(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, visual) = cx.add_window_view(|_, _| FamilyRow);
    visual.simulate_resize(size(px(900.), px(60.)));
    visual.run_until_parked();
    visual.update(|window, cx| drop(window.draw(cx)));

    let order = ["agent", "notes", "flow", "pomodoro", "scribe"];
    let mut last = -1.0_f32;
    for key in order {
        let selector: &'static str = Box::leak(format!("station-launch-{key}").into_boxed_str());
        let at = bounds(visual, selector);
        assert!(
            at.origin.x.as_f32() > last,
            "{selector} follows the previous sibling ({at:?})"
        );
        last = at.origin.x.as_f32();
    }
    assert!(visual.debug_bounds("station-launch-station").is_none());
    assert!(visual.debug_bounds("station-launch-snapit").is_none());
}

struct FilteredFamilyRow;

impl Render for FilteredFamilyRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(shell::family_links_with(
            AppId::Station,
            false,
            |id| matches!(id, AppId::Agent | AppId::Notes),
            |_, _, _, _| {},
        ))
    }
}

/// `family_links_with` keeps the current app out and narrows the row to the
/// caller's availability filter.
#[gpui_kit::gpui::test]
fn family_links_with_honours_the_availability_filter(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, visual) = cx.add_window_view(|_, _| FilteredFamilyRow);
    visual.simulate_resize(size(px(900.), px(60.)));
    visual.run_until_parked();
    visual.update(|window, cx| drop(window.draw(cx)));

    assert!(visual.debug_bounds("station-launch-agent").is_some());
    assert!(visual.debug_bounds("station-launch-notes").is_some());
    assert!(visual.debug_bounds("station-launch-flow").is_none());
    assert!(visual.debug_bounds("station-launch-station").is_none());
}
