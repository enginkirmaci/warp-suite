//! Shared startup must name the bundled families before gpui-component's first
//! theme pass, so its platform-font probe stays dormant even on a machine
//! without DejaVu Sans Mono, while the default component theme configs survive.

use gpui::TestAppContext;
use gpui_kit::component::{Theme, ThemeMode};
use warpui_kit_core::bootstrap;
use warpui_kit_core::fonts;

#[gpui_kit::gpui::test]
fn bootstrap_seeds_bundled_fonts_and_keeps_default_theme_configs(cx: &mut TestAppContext) {
    cx.update(|cx| bootstrap::init(cx, None, false, |_| {}));
    cx.update(|cx| {
        let theme = Theme::global(cx);
        assert_eq!(theme.font_family.as_ref(), fonts::ui_font());
        assert_eq!(theme.mono_font_family.as_ref(), fonts::code_font());
        assert_eq!(theme.light_theme.name.as_ref(), "Default Light");
        assert_eq!(theme.dark_theme.name.as_ref(), "Default Dark");
        assert_eq!(theme.mode, ThemeMode::Light);
    });
}
