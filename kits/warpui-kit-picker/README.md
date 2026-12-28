# warpui-kit-picker

The filtered select-style picker for [gpui-kit](https://crates.io/crates/gpui-kit) applications: a trigger over a filter input and a virtualized, a11y-labelled list — with the data kept entirely app-side.

## Usage

The shell re-reads a source closure on every render with the current filter string; the app observes whatever entities feed it:

```rust
use warpui_kit_picker::{
    FilteredPicker, OverlayAnchor, PickerBody, PickerData, PickerRow, PickerSpec,
    PickerTarget,
};
use std::sync::Arc;

let picker = cx.new(|cx| {
    let mut picker = FilteredPicker::new(
        spec,                          // PickerSpec: ids, chrome, visible rows, icons
        PickerTarget::Field(field.clone()), // or Callback for custom handling
        Box::new(|filter: &str, cx: &App| PickerData {
            body: PickerBody::Rows(rows_for(filter, cx)),
            selected: current_selection(cx),
            footer: None,              // app-built element under the list
            fonts: tokens_for(cx),
            accent: accent_for(cx),
            show_tooltips: true,
            refreshing: false,       // true spins the refresh button
        }),
        window,
        cx,
    );
    picker.observe_entity(&store, cx); // re-render when the data changes
    picker
});
```

Mount shapes: in-flow by default, or an overlay panel selected by
`PickerSpec { overlay: true, anchor }` with `OverlayAnchor`:

| Shape | Behavior |
| --- | --- |
| in-flow (default) | The popup is a child below the trigger (`mouse_down_out` dismissal, and Escape) |
| `OverlayAnchor::Rail` | The trigger renders; the host appends `overlay_popup()` as its **last child** so it paints over the rail without `deferred` (whose hitboxes misplace nested interactive elements). Escape and a click outside close it |
| `OverlayAnchor::Composer` | No trigger — the host mounts the entity only while its pill is open; a full-bleed catcher dismisses, picks and dismissal land through closures holding the owner weakly |
| `OverlayAnchor::Field` | A settings slot: the trigger stays in the form and the panel floats in the window layer below it, measuring the trigger so a long list covers the rows underneath instead of pushing them down; Escape and a click outside close it |

Every close is a dismissal: a pick, Escape, a click outside, the trigger pressed again, a host's `set_open(false)`/`close()`, and `set_disabled(true)` all reach `set_on_dismiss`, so a host clears the ephemeral state it opened with the popup in one place. A composer picker that is not open renders nothing, so a host may leave the entity mounted.

The new-branch-style flows are app-built: return `PickerBody::Replace(...)` to take over the panel body, or a `footer` element under the list. Trailing row actions (the armed delete) are rendered by the shell; the arm/confirm cycle stays in the app via `set_on_trailing`.

`set_on_secondary(f)` is the row's right-click hook: the shell hands the app the
row's value and the pointer position in window coordinates and leaves the popup
open, so the app's context menu hangs over the list it belongs to. The host
closes the popup itself when the menu goes away. A menu drawn as a child of the
row would sit inside the scrolling list and be clipped by the panel.

`set_disabled(true)` dims the trigger and refuses to open it, for a slot whose
value an adjacent control owns (warp-agent's Variant field while "always select
the highest variant" is on). The data stays live, so switching it back on needs
no rebuild.

## License

MIT
