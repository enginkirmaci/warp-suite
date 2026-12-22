//! The one window shape: every screen of every app is a rail, then a list beside
//! a detail pane, under a title bar. Detail appears nowhere else, so there is no
//! inspector and no bottom sheet to build, and what used to be a panel is a tab.
//!
//! These are plain elements, no state: an app chains its own content, ids and
//! listeners onto them. Widths and heights ride the text size, so a rail label
//! at Larger still fits.
//!
//! ```text
//! title_bar
//! rail | stage
//!      |   tab_strip (optional)
//!      |   panes
//!      |     list_pane | detail_pane
//! ```

use gpui::prelude::*;
use gpui::{
    AnyElement, Div, ElementId, FontWeight, IntoElement, SharedString, Stateful, canvas, div, px,
};
use std::rc::Rc;

use crate::a11y::A11y as _;
use crate::icon::icon;
use crate::{fonts, palette};

pub const TITLE_BAR_HEIGHT: f32 = 46.;
pub const RAIL_WIDTH: f32 = 76.;
pub const TAB_STRIP_HEIGHT: f32 = 40.;
/// The list's default width; a drag moves it between the two bounds.
pub const LIST_WIDTH: f32 = 432.;
pub const LIST_MIN_WIDTH: f32 = 320.;
pub const LIST_MAX_WIDTH: f32 = 560.;
/// The detail pane's padding.
pub const DETAIL_PADDING: f32 = 24.;
/// The widest running text reads at.
pub const READING_WIDTH: f32 = 760.;
/// The widest a grid of cards goes.
pub const GRID_WIDTH: f32 = 1180.;
/// The primary fill's control height, and every button's.
pub const CONTROL_HEIGHT: f32 = 34.;
pub const FIELD_HEIGHT: f32 = 36.;
pub const DETAIL_TAB_HEIGHT: f32 = 42.;

/// Below this window width a wide tab hides the list on its own.
pub const COMPACT_WINDOW_WIDTH: f32 = 1180.;

const STRIP_TAB_HEIGHT: f32 = 35.;
const STRIP_TAB_MIN_WIDTH: f32 = 120.;
/// The widest a strip tab goes before its title clips: a tab takes its own
/// title's width up to this cap, and the strip scrolls instead of squeezing.
const STRIP_TAB_MAX_WIDTH: f32 = 320.;
/// The selected row's and tab's edge.
const MARK: f32 = 2.;

/// A measure at the live text size.
pub fn scaled(v: f32) -> f32 {
    v * fonts::font_factor()
}

/// The list width a drag may leave: stays between the bounds whatever was saved.
pub fn clamp_list_width(width: f32) -> f32 {
    width.clamp(scaled(LIST_MIN_WIDTH), scaled(LIST_MAX_WIDTH))
}

/// The bar over everything: the app name, search and window controls.
///
/// The bar is inset **symmetrically**. That is what keeps a centred search
/// field centred: the two flexible columns either side of it split the free
/// space evenly, and equal padding is the only arrangement where that also
/// puts the field on the window's centre line.
///
/// The right edge still reads flush because [`window_cluster`] pulls itself
/// back out by the same inset. So the caption buttons meet the window edge
/// while the field, the brand and every other child stay on the bar's grid.
pub fn title_bar() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(scaled(TITLE_BAR_HEIGHT)))
        .px(px(scaled(TITLE_BAR_INSET)))
        .bg(palette::window_chrome())
        .border_b_1()
        .border_color(palette::hairline())
}

/// The bar's left column: the app's mark and name, then the family row.
///
/// Flexible, with no inset of its own — the bar carries that. Two `flex_1`
/// columns split the free space evenly, so a field between them lands on the
/// window's centre line; padding on one column alone would widen it past its
/// sibling and push the field half the difference off centre.
pub fn title_bar_left() -> Div {
    div().flex_1().min_w_0().flex().items_center().gap_2()
}

/// The bar's horizontal inset, applied on both sides by [`title_bar`] and
/// cancelled on the right by [`window_cluster`].
const TITLE_BAR_INSET: f32 = 14.;

/// The app's name in the family's two voices: `warp` in the text ink, then the
/// app's own word in the accent, as one lowercase token.
///
/// The word comes from [`AppId::key`] rather than a literal, so a title bar
/// cannot drift from the app id, the binary stem or the compositor class. The
/// gap is what keeps the two voices legible as two; it is the same 2px the
/// family's own lockup has always carried.
pub fn wordmark(id: crate::about::AppId) -> Div {
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_0p5()
        .text_size(px(fonts::font_brand()))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(div().text_color(palette::text()).child("warp"))
        .child(div().text_color(palette::accent_ink()).child(id.key()))
}

/// One window button group: minimize, zoom and close, box to box.
///
/// There is deliberately no gap: each control is the same fixed width, so
/// abutting them makes the group read as one caption strip.
///
/// The cluster also cancels the bar's right inset with a negative margin, so
/// the close control's hover block reaches the window edge while the bar keeps
/// the symmetric padding a centred field needs. Without the cancel, "close is
/// flush right" and "the field is dead centre" cannot both hold — they differ
/// by exactly one inset.
pub fn window_cluster() -> Div {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .mr(px(-scaled(TITLE_BAR_INSET)))
}

/// A rule between the bar's groups: 1px wide, the bar's own short height.
///
/// Spacing comes from the bar's `gap_2`, so a caller does not add margins and
/// the three rules keep one rhythm.
pub fn bar_separator() -> Div {
    div()
        .flex_shrink_0()
        .w(px(1.))
        .h(px(scaled(20.)))
        .bg(palette::hairline())
}

/// The titlebar's linked apps: the sibling windows this app can open, right
/// after its own mark and name so the family reads as one group. Each link is
/// a 28px tile carrying the other app's own mark; the caller adds the ids,
/// listeners and tooltips.
///
/// The group carries no margin or edge of its own: the bar's rule before it is
/// [`bar_separator`], so every rule in the bar is one shape drawn by one
/// helper instead of a border plus a rule that drifted apart.
///
/// ```text
/// [mark] [name] │ [notes] [agent]        … search, activity, window controls
/// ```
pub fn app_links() -> Div {
    div().flex_shrink_0().flex().items_center().gap_0p5()
}

/// The debug selector a caller's element id stands for.
///
/// Kit shapes take the caller's id and must also expose it to
/// `debug_bounds`, or a headless probe can only find the shape by its
/// contents. Deriving the selector from the id means the app names a control
/// once and the probe reaches it by that same name.
pub(crate) fn selector_for(id: &ElementId) -> String {
    match id {
        ElementId::Name(name) => name.to_string(),
        ElementId::NamedInteger(name, n) => format!("{name}-{n}"),
        ElementId::Integer(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// One linked app in [`app_links`]: a 28px tile in the app's own mark.
///
/// The element id doubles as the debug selector, so a probe reaches the link
/// by the same name the app passed in (`notes-launch-station`) and
/// the callers do not have to restate it. The mark is the family's two-tone
/// one from [`crate::about`], so a link reads in the same graphite as the
/// titlebar's own tile.
pub fn app_link(
    id: impl Into<ElementId>,
    app: crate::about::AppId,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label = label.into();
    let id = id.into();
    let selector = selector_for(&id);
    div()
        .id(id)
        .debug_selector(move || selector)
        .a11y_button(label.clone())
        .aria_label(label)
        .occlude()
        .cursor_pointer()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .size(px(scaled(28.)))
        .rounded(px(6.))
        .hover(|d| d.bg(palette::raised()))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(crate::about::mark(app, 18.))
}

/// The family row every window's title bar carries: the windowed siblings in
/// suite order, each in its own mark, minus the app that is drawing it. SnapIt
/// is hosted (no window), so it is not a title-bar destination.
///
/// The default opens a sibling through the suite registry; an app with its own
/// launch path uses [`family_links_with`] instead.
pub fn family_links(current: crate::about::AppId, show_tooltips: bool) -> Div {
    family_links_with(
        current,
        show_tooltips,
        |_| true,
        |app, _, _, _| {
            let binary = crate::about::app(app).binary;
            if let Err(error) = warpui_kit_platform::sibling::open(binary) {
                tracing::warn!("could not launch {binary}: {error}");
            }
        },
    )
}

type FamilyVisible = dyn Fn(crate::about::AppId) -> bool;
type FamilyOpen = dyn Fn(crate::about::AppId, &gpui::ClickEvent, &mut gpui::Window, &mut gpui::App);

/// [`family_links`] with an availability filter and a caller-owned launch
/// action: Warp Station gates Agent and Notes behind its own settings, and it
/// opens both through its store rather than the generic sibling spawner.
pub fn family_links_with(
    current: crate::about::AppId,
    show_tooltips: bool,
    visible: impl Fn(crate::about::AppId) -> bool + 'static,
    on_open: impl Fn(crate::about::AppId, &gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)
    + 'static,
) -> Div {
    let visible: Rc<FamilyVisible> = Rc::new(visible);
    let on_open: Rc<FamilyOpen> = Rc::new(on_open);
    let mut row = app_links();
    for app in crate::about::SUITE {
        if app.hosted || app.id == current || !visible(app.id) {
            continue;
        }
        let label = format!("Open {}", app.name);
        let id = ElementId::Name(format!("{}-launch-{}", current.key(), app.key()).into());
        let callback = on_open.clone();
        let link = app_link(id, app.id, label.clone());
        let link = crate::tooltip::with_tooltip(link, show_tooltips, label);
        let app_id = app.id;
        row =
            row.child(link.on_click(move |event, window, cx| callback(app_id, event, window, cx)));
    }
    row
}

/// The titlebar zoom button's glyph: the window-state mark, one square while
/// windowed and overlapping squares (the back one's top and right edges
/// peeking out) while maximized. An svg can't say it — the restore state is
/// two squares where only half of the back one shows — so it is painted, at
/// the compact size the family's window controls have always carried. The
/// color comes in from the caller: warp-agent doubles the stroke as its
/// server-health gauge, the others pass the muted chrome ink.
pub fn zoom_glyph(maximized: bool, color: gpui::Rgba) -> AnyElement {
    let stroke = scaled(1.1);
    let s = scaled(9.5);
    // one Bounds per painted edge: [x, y, w, h] in the 14px icon box
    let mut edges: Vec<(f32, f32, f32, f32)> = Vec::new();
    if maximized {
        // back square offset up-right; only its top and right edges peek out
        edges.push((scaled(3.5), scaled(1.), s, stroke));
        edges.push((scaled(3.5) + s - stroke, scaled(1.), stroke, s));
        // front square offset down-left
        let (fx, fy) = (scaled(1.25), scaled(4.));
        edges.push((fx, fy, s, stroke));
        edges.push((fx, fy + s - stroke, s, stroke));
        edges.push((fx, fy, stroke, s));
        edges.push((fx + s - stroke, fy, stroke, s));
    } else {
        let (x, y) = (scaled(2.25), scaled(2.25));
        edges.push((x, y, s, stroke));
        edges.push((x, y + s - stroke, s, stroke));
        edges.push((x, y, stroke, s));
        edges.push((x + s - stroke, y, stroke, s));
    }
    let gauge = canvas(
        move |_, _, _| edges,
        move |bounds, edges, window, _| {
            for (ex, ey, ew, eh) in edges {
                window.paint_quad(gpui::quad(
                    gpui::Bounds {
                        origin: gpui::point(bounds.origin.x + px(ex), bounds.origin.y + px(ey)),
                        size: gpui::size(px(ew), px(eh)),
                    },
                    gpui::Corners::all(px(0.)),
                    color,
                    gpui::Edges::all(px(0.)),
                    gpui::transparent_black(),
                    gpui::BorderStyle::default(),
                ));
            }
        },
    );
    div().size(px(scaled(14.))).child(gauge).into_any_element()
}

/// The app's sections. A spacer child pins Settings to the bottom.
pub fn rail() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .w(px(scaled(RAIL_WIDTH)))
        .h_full()
        .p_2()
        .bg(palette::window_chrome())
        .border_r_1()
        .border_color(palette::hairline())
}

/// One section: an icon over its label, the selected one lifted and inked.
pub fn rail_item(
    id: impl Into<ElementId>,
    icon_path: &str,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    rail_item_inked(id, icon_path, label, selected, palette::accent_ink())
}

/// [`rail_item`] in an accent the user picked: an app whose accent differs
/// passes its own.
pub fn rail_item_inked(
    id: impl Into<ElementId>,
    icon_path: &str,
    label: impl Into<SharedString>,
    selected: bool,
    accent_ink: gpui::Rgba,
) -> Stateful<Div> {
    let label = label.into();
    let (ink, glyph) = if selected {
        (palette::text(), accent_ink)
    } else {
        (palette::text_muted(), palette::text_muted())
    };
    div()
        .id(id)
        .a11y_tab(label.clone(), selected)
        .cursor_pointer()
        .flex()
        .flex_col()
        .items_center()
        .gap_1()
        .w_full()
        .py_2()
        .rounded(px(8.))
        .text_size(px(fonts::font_micro()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .when(selected, |d| d.bg(palette::raised()))
        .when(!selected, |d| {
            d.hover(|s| s.bg(palette::panel()).text_color(palette::text()))
        })
        .child(icon(icon_path, px(scaled(22.)), glyph))
        .child(label)
}

/// Everything right of the rail.
pub fn stage() -> Div {
    div().flex().flex_col().flex_1().min_w_0().min_h_0()
}

/// The list and detail panes, side by side. The row never grows past the
/// window: an unwrapped line inside the detail contributes its full width as
/// the row's minimum, and without `min_w_0` here that minimum pushes the
/// detail's right edge off screen. The detail has its own `min_w_0` for the
/// content it holds, and [`stage`] has one for the column; the list is a fixed
/// width and must not shrink, so it carries none.
pub fn panes() -> Div {
    div().flex().flex_row().flex_1().min_w_0().min_h_0()
}

/// The strip of opened items over the panes. Its first tab is the list itself.
pub fn tab_strip() -> Div {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .items_end()
        .gap_0p5()
        .h(px(scaled(TAB_STRIP_HEIGHT)))
        .px_2()
        .bg(palette::window_chrome())
        .border_b_1()
        .border_color(palette::hairline())
}

/// One tab of the strip. It joins the surface under it: pass the list's
/// [`palette::surface()`] for the list tab and the detail's [`palette::panel()`] for
/// an item.
pub fn strip_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    surface: gpui::Rgba,
) -> Stateful<Div> {
    div()
        .id(id)
        .a11y_tab(label, selected)
        .relative()
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(scaled(STRIP_TAB_HEIGHT)))
        .min_w(px(scaled(STRIP_TAB_MIN_WIDTH)))
        .max_w(px(scaled(STRIP_TAB_MAX_WIDTH)))
        // the title owns the width; a crowded strip scrolls rather than
        // trimming every tab down to its label
        .flex_shrink_0()
        .px_3()
        .rounded_t(px(6.))
        .text_size(px(fonts::font_body()))
        .when(selected, |d| {
            d.bg(surface)
                .text_color(palette::text())
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .h(px(MARK))
                        .bg(palette::accent()),
                )
        })
        .when(!selected, |d| {
            d.text_color(palette::text_dim())
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.bg(palette::panel()).text_color(palette::text()))
        })
}

/// The list: what you can look at. `width` is the app's, kept per app and passed
/// through [`clamp_list_width`].
pub fn list_pane(width: f32) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .min_h_0()
        .bg(palette::surface())
        .border_r_1()
        .border_color(palette::hairline())
}

/// The detail: the selected item, the one place it ever opens.
pub fn detail_pane() -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .bg(palette::panel())
}

/// One tab of a detail pane's strip. Its count goes in as a child.
pub fn detail_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .a11y_tab(label.clone(), selected)
        .relative()
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(scaled(DETAIL_TAB_HEIGHT)))
        .px_3()
        .text_size(px(fonts::font_body()))
        .when(selected, |d| {
            d.text_color(palette::text())
                .font_weight(FontWeight::SEMIBOLD)
                .child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_3()
                        .right_3()
                        .h(px(MARK))
                        .child(crate::motion::grow_mark(
                            SharedString::from(format!("detail-tab-mark-{label}")),
                            palette::accent(),
                        )),
                )
        })
        .when(!selected, |d| {
            d.text_color(palette::text_dim())
                .font_weight(FontWeight::MEDIUM)
                .hover(|s| s.text_color(palette::text()))
        })
        .child(label)
}

/// A list row: the selected one lifted, with the accent down its left edge.
pub fn list_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .cursor_pointer()
        .w_full()
        .px_4()
        .py_2p5()
        .when(selected, |d| {
            d.bg(palette::raised()).child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .w(px(MARK + 1.))
                    .bg(palette::accent()),
            )
        })
        .when(!selected, |d| d.hover(|s| s.bg(palette::panel())))
}

/// The one field height, at the live text size. A kit `Input` sizes itself to
/// `h_6` (24 px) whatever `with_size` says, because `Sizable` only stores the
/// text size and `input_h` falls through to the small control; the family's
/// fields are 36, so every field goes through [`field_height`] to say so.
pub fn field_height() -> gpui::Pixels {
    px(scaled(FIELD_HEIGHT))
}

/// The one control height, at the live text size.
pub fn control_height() -> gpui::Pixels {
    px(scaled(CONTROL_HEIGHT))
}

/// The titlebar's constant width a window button occupies. The height is the
/// bar's own, so a button's hover block reaches the bar's edges.
const WINDOW_BUTTON_WIDTH: f32 = 36.;

/// One window control in the title bar: close, minimize, zoom, a list toggle.
///
/// Every app had grown its own copy of this shape, and they had drifted: the
/// height did not follow the text size in one app, the hover wash differed,
/// and the accessible name was sometimes a different word from the tooltip —
/// a live window read "Restore" while it was not maximized. One helper makes
/// all five windows draw the same control, at the same size, named once.
///
/// The bar underneath is a drag region. A control both occludes it from the
/// Windows hit test and stops the press from reaching the drag handler, so a
/// click stays a click.
pub fn window_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    show_tooltip: bool,
    glyph: AnyElement,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    window_control(
        id,
        label,
        palette::raised().into(),
        show_tooltip,
        glyph,
        on_click,
    )
}

/// [`window_button`] for the close control: the same shape on the danger wash.
pub fn window_close_button(
    id: impl Into<ElementId>,
    show_tooltip: bool,
    glyph: AnyElement,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    window_control(
        id,
        "Close",
        palette::tint(palette::DANGER),
        show_tooltip,
        glyph,
        on_click,
    )
}

/// The shape both public helpers share. `hover_bg` is the wash under the
/// pointer: the raised step normally, the danger tint for close.
pub fn window_control(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    hover_bg: gpui::Hsla,
    show_tooltip: bool,
    glyph: AnyElement,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let id = id.into();
    let selector = selector_for(&id);
    let tip = label.clone();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .a11y_button(label)
        .cursor_pointer()
        .occlude()
        .flex_shrink_0()
        .w(px(scaled(WINDOW_BUTTON_WIDTH)))
        .h(px(scaled(TITLE_BAR_HEIGHT)))
        .flex()
        .items_center()
        .justify_center()
        .hover(move |d| d.bg(hover_bg))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(on_click)
        .when(show_tooltip, |d| {
            d.tooltip(crate::tooltip::tooltip_text(tip))
        })
        .child(glyph)
}

/// The zoom/restore control's word in one place: a window that is maximized
/// offers "Restore". The accessible name, the tooltip and the glyph all read
/// this, so they cannot disagree — a live window was caught naming a
/// non-maximized window's zoom button "Restore".
pub fn zoom_label(maximized: bool) -> &'static str {
    if maximized { "Restore" } else { "Maximize" }
}

/// Whether the window is **actually** maximized, for the zoom control's word
/// and glyph.
///
/// `Window::is_maximized` is the platform's answer, and on X11 and Windows it
/// is the right one. On Wayland it is not: a compositor may report the
/// maximized state for a window it has tiled or floated, and Hyprland does
/// exactly that for a floating 760×720 surface, so the zoom control called
/// itself "Restore" on a window that stayed 760×720 (reproduced on the live
/// desktop in two apps). The state flag alone therefore cannot be the answer.
///
/// A window that is maximized fills a display's work area, so this takes the
/// flag **and** the geometry: the window must cover nearly all of some
/// display's visible bounds. Coverage is compared by area, so a compositor
/// that leaves a gap for a bar or a dock still reads as maximized, and a
/// floating card never does whatever the flag says.
pub fn is_window_maximized(window: &gpui::Window, cx: &gpui::App) -> bool {
    if !window.is_maximized() {
        return false;
    }
    // The platform says maximized; check the pixels agree before trusting it.
    let bounds = window.bounds();
    cx.displays().iter().any(|display| {
        let visible = display.visible_bounds();
        let overlap_w = (bounds.origin.x + bounds.size.width)
            .min(visible.origin.x + visible.size.width)
            - bounds.origin.x.max(visible.origin.x);
        let overlap_h = (bounds.origin.y + bounds.size.height)
            .min(visible.origin.y + visible.size.height)
            - bounds.origin.y.max(visible.origin.y);
        if overlap_w <= gpui::px(0.) || overlap_h <= gpui::px(0.) {
            return false;
        }
        let covered = f32::from(overlap_w) * f32::from(overlap_h);
        let available = f32::from(visible.size.width) * f32::from(visible.size.height);
        covered >= available * MAXIMIZED_COVERAGE
    })
}

/// How much of a display's work area a maximized window must cover. A
/// maximized window covers all of it (minus the compositor's own insets);
/// four fifths leaves room for a resized-by-the-user window that a compositor
/// still calls maximized, without accepting a card.
const MAXIMIZED_COVERAGE: f32 = 0.8;

/// Whether the zoom control should be drawn at all.
///
/// On Wayland a **floating** surface has no maximize state. Hyprland exposes
/// no `maximize` dispatcher (only `fullscreen`, which is a different state: it
/// covers the bar and reports `fullscreen`, not `maximized`), and
/// `xdg_toplevel.set_maximized` on a floating surface is accepted and then
/// ignored — measured on the live desktop: a floating 1500×960 window stayed
/// exactly there through the press. A control that cannot act must not sit
/// there pretending it can, so it is not drawn there.
///
/// The owner's call (2026-11-29) was to hide it rather than repurpose it as a
/// fullscreen toggle, because a floating card has no chrome to maximize into
/// and the visual change would be a different window, not a bigger one.
///
/// Everything else keeps its control: a tiled window (a compositor that
/// manages the layout), X11, and Windows all honour the request.
/// What to do about the zoom control in a title bar.
///
/// The control cannot act on a floating Wayland surface (measured: pressing
/// Maximize left a floating 760x720 card at exactly 760x720), so it is not
/// drawn there. Reading that state costs a `hyprctl` child (~3 ms here) and
/// depends on the compositor having listed the surface, which happens a beat
/// after the frame that draws it — so this answers with three cases rather
/// than a bool, and the caller retries on [`Self::Unknown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomControl {
    /// Draw it: the window is tiled, or this is not Wayland.
    Show,
    /// Hide it: the compositor proved the surface floats.
    Hide,
    /// Not known yet (the surface is not listed). Draw it for now and call
    /// [`window.refresh`](gpui::Window::refresh) after a short delay so the
    /// question is asked again — nothing else will redraw an idle window.
    Unknown,
}

impl ZoomControl {
    /// Whether the control should be drawn.
    pub fn visible(self) -> bool {
        !matches!(self, Self::Hide)
    }
}

/// Resolves [`ZoomControl`] from the state a tick stored, for a render path.
pub fn zoom_control(floating: Option<bool>) -> ZoomControl {
    match floating {
        Some(true) => ZoomControl::Hide,
        Some(false) => ZoomControl::Show,
        None => ZoomControl::Unknown,
    }
}

/// Whether this process is running under the Hyprland compositor.
///
/// This is the **session** question, not a per-window one, so it is resolved
/// once per process and never asks the compositor: `hyprctl` costs a child
/// process and the answer cannot change while the app runs. It is
/// deliberately not the [`probe_window_floating`] road — that one answers a
/// question that differs per surface and needs the `Unknown`/retry dance;
/// this one has no third answer.
///
/// Three sources, in order:
///
/// 1. `WARP_HYPRLAND`, the **test seam**. `1` and `0` state the answer
///    outright. Without it a probe's expectations would change with the
///    machine it runs on: a Station probe asserting the minimize control
///    would pass an agent's shell and fail the owner's terminal, for a reason
///    that has nothing to do with the code under test.
/// 2. `HYPRLAND_INSTANCE_SIGNATURE`, which a process started from the desktop
///    session inherits.
/// 3. A signature directory under `XDG_RUNTIME_DIR` (or `/run/user/<uid>`),
///    named `hypr/`. Measured on the owner's machine: the variable is **unset**
///    in an agent shell while Hyprland runs, so the variable alone would call a
///    live Hyprland session "not Hyprland" for anything started outside a
///    login shell — a service, a probe, an agent.
pub fn is_hyprland() -> bool {
    use std::sync::OnceLock;
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| {
        is_hyprland_with(
            |key| std::env::var_os(key).map(|v| v.to_string_lossy().into_owned()),
            |path| path.is_dir(),
        )
    })
}

/// [`is_hyprland`] with its environment and filesystem reachable, so a test
/// states both answers without touching the real session.
fn is_hyprland_with(
    var: impl Fn(&str) -> Option<String>,
    is_dir: impl Fn(&std::path::Path) -> bool,
) -> bool {
    match var("WARP_HYPRLAND").as_deref() {
        Some("1") => return true,
        Some("0") => return false,
        _ => {}
    }
    if var("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty()) {
        return true;
    }
    // The variable is missing outside a login shell; the runtime directory the
    // compositor creates is not. `XDG_RUNTIME_DIR` is how a Wayland session is
    // meant to name it, and `/run/user/<uid>` is where most sessions put it.
    let runtime = var("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let uid = var("UID")?;
            Some(format!("/run/user/{uid}"))
        });
    runtime.is_some_and(|dir| is_dir(&std::path::Path::new(&dir).join("hypr")))
}

/// Whether the title bar should draw a minimize control.
///
/// It is not drawn on Hyprland, where the compositor owns window state and a
/// minimize press has nothing to do: Hyprland has no minimize, so a button
/// that cannot act is not drawn — the same rule [`zoom_control`] follows for a
/// floating surface. Everywhere else the control stays.
pub fn minimize_control_visible() -> bool {
    !is_hyprland()
}

/// Resolves [`ZoomControl`] for a render path, scheduling one retry while the
/// answer is still unknown.
///
/// A title bar is drawn before the compositor lists the surface, and an idle
/// window is not redrawn, so the "not listed yet" answer would otherwise
/// stand for the window's whole life. When the answer is
/// [`ZoomControl::Unknown`] this asks for a frame shortly after, so the next
/// draw reads a real answer. It is at most a few extra frames at startup: once
/// the compositor has listed the window the answer is `Show` or `Hide` and
/// nothing more is scheduled.
///
/// Call it from the render path (it draws nothing itself); it is the
/// convenience form of [`zoom_control`] plus that one retry.
pub fn zoom_control_in_render(window: &mut gpui::Window, retry_pending: &mut bool) -> bool {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    /// How often the answer may be re-taken from the compositor. A title bar
    /// draws in bursts, so this is what keeps one `hyprctl` (~3 ms) per two
    /// seconds instead of one per frame — while still noticing a window the
    /// user floats or tiles later. Apps with a tick read the state themselves
    /// (warp-pomodoro does); this is for the ones that do not.
    const REPOLL: Duration = Duration::from_secs(2);

    /// The instant the answer was taken, and the answer itself.
    type Polled = (Instant, Option<bool>);
    static CACHE: OnceLock<Mutex<Option<Polled>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(None));

    let fresh = cache.lock().ok().and_then(|slot| {
        let (at, answer) = (*slot)?;
        (at.elapsed() < REPOLL).then_some(answer)
    });
    let floating = match fresh {
        Some(answer) => answer,
        None => {
            let answer = probe_window_floating();
            if let Ok(mut slot) = cache.lock() {
                // keep the last real answer when this poll could not read one:
                // a transient failure must not turn the control back on
                let previous = slot.and_then(|(_, answer)| answer);
                *slot = Some((Instant::now(), answer.or(previous)));
            }
            answer.or_else(|| cache.lock().ok().and_then(|s| s.and_then(|(_, a)| a)))
        }
    };

    let control = zoom_control(floating);
    if control == ZoomControl::Unknown && !*retry_pending {
        // nothing has been listed yet: ask for one more frame soon, so the
        // answer arrives even though an idle window draws nothing
        *retry_pending = true;
        window.refresh();
    }
    if control != ZoomControl::Unknown {
        *retry_pending = false;
    }
    control.visible()
}

/// Asks the compositor whether this window is floating, for [`zoom_control`].
///
/// **Call this from a timer or a state change, never from a render path**: it
/// spawns `hyprctl` (~3 ms measured here), and a title bar draws far more often
/// than the answer changes.
///
/// `None` means the window is not listed yet (the compositor learns about a
/// surface after the frame that draws it), the session is not Hyprland, or the
/// answer could not be read. The distinction matters: `Some(false)` is proof a
/// tiled window can be maximized, while `None` is merely ignorance — and a
/// caller that keeps the last `Some` value treats a `None` as "no news".
pub fn probe_window_floating() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        wayland_floating()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Whether a compositor client class is this process's own window.
///
/// Every suite app sets `app_id` to its binary stem (`warp-pomodoro`,
/// `warp-notes`, …), which the compositor reports as the client class. A
/// secondary marker lets an app whose class differs still match: the process
/// name, when it is the same stem.
#[cfg(target_os = "linux")]
fn class_matches_own_binary(class: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(stem) = exe.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    class == stem
}

/// Whether this window is a floating Wayland surface, asked of the compositor.
///
/// There is no portable query for it: GPUI exposes the maximized flag and the
/// bounds, not the floating state. Hyprland's own IPC is the family's existing
/// route for that (warp-pomodoro already talks to it for the mini card), and a
/// session without it — a stock Wayland compositor, X11 — simply answers
/// "not floating" and keeps the control.
#[cfg(target_os = "linux")]
fn wayland_floating() -> Option<bool> {
    std::env::var_os("WAYLAND_DISPLAY")?;
    use std::process::Command;

    let output = Command::new("hyprctl")
        .args(["-j", "clients"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let json = String::from_utf8(output.stdout).ok()?;
    let clients = serde_json::from_str::<serde_json::Value>(&json).ok()?;
    let pid = i64::from(std::process::id());
    // Match on the pid **or** the app id. The pid alone is not reliable: a
    // sandboxed launch reports a pid the compositor does not use, and the very
    // first frame runs before the surface is listed at all. The class is this
    // process's own (the apps set `app_id` from their binary name), and a
    // suite app runs one window, so a class match identifies this surface.
    let own_class = clients
        .as_array()
        .and_then(|list| {
            // the class is `<binary stem>` in every suite app; the pid match,
            // when it lands, is exact and wins
            list.iter()
                .find(|client| client.get("pid").and_then(serde_json::Value::as_i64) == Some(pid))
                .or_else(|| {
                    list.iter().find(|client| {
                        client
                            .get("class")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(class_matches_own_binary)
                    })
                })
        })
        .cloned();
    // Not listed yet: ignorance, not "not floating". The compositor learns
    // about a surface a beat after the frame that drew it, and conflating the
    // two was what hid nothing and drew a dead control.
    let client = own_class.as_ref()?;
    client.get("floating").and_then(serde_json::Value::as_bool)
}

/// The card a pane repeats: the design's `panel()` surface behind a hairline
/// edge and an 8 px radius.
///
/// The apps had grown four private copies of this, with two different fills
/// (`.bg(surface())` in three, the same shape on `card()` in a fourth) and two
/// different head heights (40 and 44). One helper, one fill, so a Station pull
/// request card and a Flow run card read as the same object.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(8.))
        .border_1()
        .border_color(palette::hairline())
        .bg(palette::panel())
}

/// [`card`]'s head: the section word at the `name` step behind a rule, at the
/// design's 44 px. The caller adds its trailing controls as children.
pub fn card_head(title: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .min_h(px(scaled(44.)))
        .px(px(scaled(16.)))
        .border_b_1()
        .border_color(palette::border_light())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(fonts::font_name()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::text())
                .child(title.into()),
        )
}

/// The family's blocking dialog: the scrim the caller gives an id and a close
/// handler, the 10px popup card, its 44px header and its 50px action footer.
/// Callers keep their own width, height, body and actions.
pub fn dialog_scrim() -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(palette::SCRIM)
        .flex()
        .items_center()
        .justify_center()
        .p_4()
}

/// The card inside [`dialog_scrim`]: `popup()`, `line_strong()`, 10px corners,
/// one shadow, and a clipped column so a body cannot paint past the corners.
pub fn dialog_card() -> Div {
    div()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(10.))
        .border_1()
        .border_color(palette::line_strong())
        .bg(palette::popup())
        .shadow_lg()
}

/// A dialog's 44px ruled header: the title at `font_brand` 15/600 and the
/// caller's trailing controls (usually the quiet close).
pub fn dialog_header(title: impl Into<SharedString>, trailing: impl IntoElement) -> Div {
    dialog_header_element(
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(fonts::font_brand()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(palette::text())
            .child(title.into()),
        trailing,
    )
}

/// [`dialog_header`] with a caller-built title element, for a header that
/// carries an id, a status line or a count beside the title.
pub fn dialog_header_element(title: impl IntoElement, trailing: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap_2()
        .h(px(scaled(44.)))
        .px(px(scaled(16.)))
        .border_b_1()
        .border_color(palette::hairline())
        .child(title)
        .child(trailing)
}

/// A dialog's 50px ruled footer with its actions right-aligned.
pub fn dialog_footer(actions: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .justify_end()
        .gap_2()
        .h(px(scaled(50.)))
        .px(px(scaled(16.)))
        .border_t_1()
        .border_color(palette::hairline())
        .child(actions)
}

/// A full-pane empty state: the family's 16/600 title over a 13px quiet line,
/// centered with the detail pane's 24px padding. In-list placeholders stay
/// quieter and do not use this.
pub fn empty_state(title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1p5()
        .p_6()
        .text_align(gpui::TextAlign::Center)
        .child(
            div()
                .text_size(px(fonts::font_heading()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::text())
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(fonts::font_meta()))
                .text_color(palette::text_dim())
                .child(detail.into()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bounds ride the text size, and the factor is process-wide: the
    /// scale tests move it, so this takes its turn and reads the factor once,
    /// instead of assuming 1.0 or reading it twice across a change.
    #[test]
    fn a_saved_list_width_stays_between_the_bounds() {
        let _turn = crate::fonts::factor_lock::serial();
        let factor = fonts::font_factor();
        let at = |v: f32| v * factor;
        assert_eq!(clamp_list_width(10.), at(LIST_MIN_WIDTH));
        assert_eq!(clamp_list_width(5000.), at(LIST_MAX_WIDTH));
        assert_eq!(clamp_list_width(LIST_WIDTH), at(LIST_WIDTH));
    }

    /// The seam answers in both directions, whatever the machine is doing.
    ///
    /// This is the assertion `06`'s probes depend on: without it, a probe
    /// asserting "the minimize control is drawn" would pass on a developer's
    /// X11 box and fail in the owner's Hyprland session for a reason that has
    /// nothing to do with the code under test.
    #[test]
    fn the_test_seam_states_the_answer_it_is_given() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let nothing = |_p: &std::path::Path| false;

        assert!(
            is_hyprland_with(vars(&[("WARP_HYPRLAND", "1")]), nothing),
            "the seam turns Hyprland on"
        );
        assert!(
            !is_hyprland_with(vars(&[("WARP_HYPRLAND", "0")]), nothing),
            "the seam turns Hyprland off"
        );
        // the seam outranks the real session's variables
        assert!(
            !is_hyprland_with(
                vars(&[
                    ("WARP_HYPRLAND", "0"),
                    ("HYPRLAND_INSTANCE_SIGNATURE", "abc_123_456"),
                ]),
                |_| true,
            ),
            "an explicit off is not overridden by the session"
        );
    }

    /// The session variable is enough on its own, and an empty one is not a
    /// signature: an exported-but-blank variable must not claim Hyprland.
    #[test]
    fn the_signature_variable_proves_hyprland() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        assert!(is_hyprland_with(
            vars(&[("HYPRLAND_INSTANCE_SIGNATURE", "abc_1796045678_579030353")]),
            |_| false,
        ));
        assert!(
            !is_hyprland_with(vars(&[("HYPRLAND_INSTANCE_SIGNATURE", "")]), |_| false),
            "an empty signature is no signature"
        );
    }

    /// The runtime-directory fallback: this is the one that runs in an agent
    /// shell, where the variable is measurably absent while Hyprland is live.
    #[test]
    fn the_runtime_directory_answers_when_the_variable_does_not() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            move |key: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| (*v).to_owned())
            }
        };
        let hypr = |p: &std::path::Path| p == std::path::Path::new("/run/user/1000/hypr");
        assert!(
            is_hyprland_with(vars(&[("XDG_RUNTIME_DIR", "/run/user/1000")]), hypr),
            "a runtime directory with a hypr/ is a Hyprland session"
        );
        assert!(
            !is_hyprland_with(vars(&[("XDG_RUNTIME_DIR", "/run/user/1000")]), |_| false),
            "a runtime directory without one is not"
        );
        // and it still defers to an explicit off
        assert!(!is_hyprland_with(
            vars(&[
                ("WARP_HYPRLAND", "0"),
                ("XDG_RUNTIME_DIR", "/run/user/1000"),
            ]),
            hypr,
        ));
    }

    /// The minimize control is exactly the inverse, so the two cannot drift.
    #[test]
    fn minimize_follows_the_session() {
        assert_eq!(minimize_control_visible(), !is_hyprland());
    }

    /// Resolving twice is stable: the answer is cached for the process, and a
    /// bar redraws far more often than a session changes.
    #[test]
    fn the_session_answer_is_stable_across_calls() {
        let first = is_hyprland();
        for _ in 0..8 {
            assert_eq!(is_hyprland(), first);
        }
    }
}
