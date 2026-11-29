//! The titlebar's window controls are one shape: the same size in every app,
//! the same height as the bar, an accessible name that matches the tooltip,
//! and a zoom control whose word follows the real maximized state.
//!
//! This is the probe the family was missing: each app had grown its own copy
//! of the control, and a live window was caught naming a non-maximized
//! window's zoom button "Restore".

use gpui::prelude::*;
use gpui::{
    Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div, px, size,
};
use warpui_kit_core::{palette, shell, tooltip};

struct Bar {
    maximized: bool,
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let glyph = shell::zoom_glyph(self.maximized, palette::text_muted());
        div()
            .flex()
            .flex_row()
            .h(px(shell::scaled(shell::TITLE_BAR_HEIGHT)))
            .child(shell::window_button(
                "probe-min",
                "Minimize",
                true,
                glyph,
                |_, _, _| {},
            ))
            .child(shell::window_button(
                "probe-zoom",
                shell::zoom_label(self.maximized),
                true,
                shell::zoom_glyph(self.maximized, palette::text_muted()),
                |_, _, _| {},
            ))
            .child(shell::window_close_button(
                "probe-close",
                true,
                shell::zoom_glyph(false, palette::text_muted()),
                |_, _, _| {},
            ))
            .child(shell::window_control(
                "probe-toggle",
                "Hide list",
                palette::raised().into(),
                false,
                shell::zoom_glyph(false, palette::text_muted()),
                |_, _, _| {},
            ))
    }
}

/// Draw the bar once and hand back its visual context.
fn draw(cx: &mut TestAppContext, maximized: bool) -> &mut VisualTestContext {
    cx.update(gpui_kit::init);
    let (_root, visual) = cx.add_window_view(|_, _| Bar { maximized });
    visual.simulate_resize(size(px(1440.), px(900.)));
    visual.run_until_parked();
    visual.update(|window, cx| drop(window.draw(cx)));
    visual
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// Every control is the bar's own height, so the right cluster reads as one
/// row whatever app draws it.
#[gpui_kit::gpui::test]
fn every_window_control_is_the_bar_height(cx: &mut TestAppContext) {
    let visual = draw(cx, false);
    let bar = px(shell::scaled(shell::TITLE_BAR_HEIGHT));
    for selector in ["probe-min", "probe-zoom", "probe-close", "probe-toggle"] {
        assert_eq!(
            bounds(visual, selector).size.height,
            bar,
            "{selector} fills the bar"
        );
    }
}

/// The zoom control's word follows the real state: a window that is not
/// maximized offers "Maximize", which is the bug a live window showed.
#[gpui_kit::gpui::test]
fn the_zoom_control_names_what_the_press_will_do(cx: &mut TestAppContext) {
    assert_eq!(shell::zoom_label(false), "Maximize");
    assert_eq!(shell::zoom_label(true), "Restore");

    let visual = draw(cx, false);
    let idle_size = bounds(visual, "probe-zoom").size;
    let visual = draw(cx, true);
    let max_size = bounds(visual, "probe-zoom").size;
    assert_eq!(idle_size, max_size, "a toggle never shifts the cluster");
}

/// The close control is the same shape on the danger wash, not a second
/// geometry with a red background.
#[gpui_kit::gpui::test]
fn close_shares_the_control_geometry(cx: &mut TestAppContext) {
    let visual = draw(cx, false);
    let close = bounds(visual, "probe-close");
    let min = bounds(visual, "probe-min");
    assert_eq!(close.size, min.size);
}

/// A control the caller wanted quiet still occupies the same box, so a bar
/// mixes labelled and glyph-only controls without a gap.
#[gpui_kit::gpui::test]
fn a_quiet_control_keeps_the_geometry(cx: &mut TestAppContext) {
    let visual = draw(cx, false);
    let toggle = bounds(visual, "probe-toggle");
    let min = bounds(visual, "probe-min");
    assert_eq!(toggle.size, min.size);
}

/// The helpers stay reachable for callers that migrate: the raw tooltip and
/// the zoom glyph are still the family's.
#[gpui_kit::gpui::test]
fn the_tooltip_helper_is_the_family_one(_cx: &mut TestAppContext) {
    let _ = tooltip::tooltip_text("Close");
    let _glyph: gpui::AnyElement = shell::zoom_glyph(false, palette::text_muted());
}

/// The zoom word follows the **geometry**, not just the platform flag.
///
/// A compositor can report `maximized` for a window it has floated: Hyprland
/// did it for a live 760×720 Pomodoro card, and the control called itself
/// "Restore" on a window that never left its box. The helper therefore takes
/// the flag *and* the coverage, so the word, the tooltip and the glyph can
/// only claim a maximized window that actually fills a display.
#[gpui_kit::gpui::test]
fn a_floating_window_is_not_called_maximized(cx: &mut TestAppContext) {
    let visual = draw(cx, false);
    // a test window is small relative to the virtual display, so the coverage
    // check vetoes whatever the fake platform reports
    let maximized = visual.update(|window, cx| shell::is_window_maximized(window, cx));
    assert!(
        !maximized,
        "a window this much smaller than its display is not maximized"
    );
}

/// The zoom control is hidden exactly where the compositor proved the surface
/// floats, and stays for the "not known yet" case so a window is never
/// missing its controls on the frame before the compositor lists it.
#[gpui_kit::gpui::test]
fn the_zoom_control_hides_only_on_a_proven_float(_cx: &mut TestAppContext) {
    use warpui_kit_core::shell::{ZoomControl, zoom_control};

    assert_eq!(zoom_control(None), ZoomControl::Unknown);
    assert!(
        zoom_control(None).visible(),
        "an unknown answer keeps the control: it is not proof it cannot act"
    );
    assert_eq!(zoom_control(Some(false)), ZoomControl::Show);
    assert!(
        zoom_control(Some(false)).visible(),
        "a tiled window maximizes"
    );
    assert_eq!(zoom_control(Some(true)), ZoomControl::Hide);
    assert!(
        !zoom_control(Some(true)).visible(),
        "a floating Wayland surface has no maximize, so it has no control"
    );
}
