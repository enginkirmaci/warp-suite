//! The shared app bootstrap. Every GPUI app in the suite ran the same startup
//! dance by hand — gpui-kit's init, the persisted text size and palette, the
//! follow hooks, the first kit-theme pass, reduced motion — each with its own
//! copy of the ordering comments; this bundles it so a change to the sequence
//! lands once.

use gpui::App;
use std::rc::Rc;

use crate::fonts;
use crate::motion;
use crate::scale::{adopt_palette, adopt_text_size, follow_palette, follow_ui_scale};

/// Run the shared startup inside `application().run(...)`, before opening
/// windows: `gpui_kit::init` (kit components must init before any kit
/// component renders), the shared text size (seeded once from an app's old
/// setting, hence `text_size`) and palette, the follow hooks, the first
/// kit-theme pass and reduced motion (`reduced` ORs in the desktop's
/// preference).
///
/// `retheme` is the app's kit-theme mapping; it runs once here and again on
/// every palette or desktop-scale change, followed by a window refresh.
///
/// Bind app keybindings *after* this call: they must win ties against the
/// bindings `gpui_kit::init` installs.
pub fn init(
    cx: &mut App,
    text_size: Option<&str>,
    reduced: bool,
    retheme: impl Fn(&mut App) + 'static,
) {
    let seeded_theme = seed_theme_fonts(cx);
    gpui_kit::init(cx);
    if seeded_theme {
        restore_default_theme_configs(cx);
    }
    // the shared text size, seeded once from this app's old setting
    adopt_text_size(text_size);
    // the shared palette, before the first kit theme pass so the first frame
    // already draws in it
    adopt_palette(None);
    // a palette switch or a desktop scale change re-maps the kit and repaints
    // every window; `retheme` closes over whatever it needs (a store, statics)
    let retheme = Rc::new(retheme);
    follow_palette({
        let retheme = retheme.clone();
        move |cx: &mut App| {
            retheme(cx);
            cx.refresh_windows();
        }
    });
    retheme(cx);
    follow_ui_scale(cx, move |cx: &mut App| retheme(cx));
    // the family motion setting, or the desktop's preference, applies before
    // the first frame
    motion::set_reduced(reduced || motion::system_prefers_reduced());
}

/// Name the bundled families on the component theme before gpui-kit's init
/// runs. `gpui_component::init`'s first `Theme::change` probes the platform's
/// default mono family (DejaVu Sans Mono on Linux) and a deliberately missing
/// sentinel family; when the default is not installed GPUI logs warnings even
/// though every suite app maps the theme to the bundled Inter/JetBrains Mono
/// right after init. Seeding a theme makes that probe return early because
/// the family it would probe is no longer the platform default. The bundled
/// faces are loaded here too, so even an app whose retheme is a no-op can
/// draw text in the seeded family.
fn seed_theme_fonts(cx: &mut App) -> bool {
    use gpui_kit::component::Theme;

    if cx.has_global::<Theme>() {
        return false;
    }
    fonts::resolve_fonts(cx);
    let mut theme = Theme::default();
    theme.font_family = gpui::SharedString::from(fonts::ui_font());
    theme.mono_font_family = gpui::SharedString::from(fonts::code_font());
    cx.set_global(theme);
    true
}

/// The pre-seeded theme carries empty placeholder light/dark configs because
/// the registry does not exist until gpui-component's init creates it. Once
/// init has run, put the registry's real default configs back and re-apply
/// the light one, leaving the component theme exactly where a normal init
/// would have left it (apart from the already-seeded fonts).
fn restore_default_theme_configs(cx: &mut App) {
    use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};

    let (light, dark) = {
        let registry = ThemeRegistry::global(cx);
        (
            registry.default_light_theme().clone(),
            registry.default_dark_theme().clone(),
        )
    };
    {
        let theme = Theme::global_mut(cx);
        theme.light_theme = light;
        theme.dark_theme = dark;
    }
    Theme::change(ThemeMode::Light, None, cx);
}
