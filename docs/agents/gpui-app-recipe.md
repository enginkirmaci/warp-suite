# GPUI Kit app recipe

The annotated skeleton for a new app in this suite, extracted from the apps
already here (`apps/warp-notes` is the closest whole example, then
`apps/warp-station` and `apps/warp-agent`; `apps/warp-pomodoro` is the compact
one, with the headless-state-machine split and a loopback door another app
reads). Everything below is conventions they already follow — match them rather
than inventing variants. `apps/warp-snapit` is the exception: a Windows-only
Win32 binary that does not link the kit and does not follow this recipe.
`apps/warp-scribe` is the Linux + Windows specialist: a tray-first GPUI host
over a headless `warp-scribe-core` crate, with a raw layer-shell overlay and
fcitx5 addon hook on Linux and native Windows tray/overlay/input/audio backends
for its Windows slice. Its README, `AGENTS.md` and `docs/adr/0007-windows-platform.md`
own those specifics.

The blocks build together on **gpui-kit 1.0.0 + official `gpui = "=0.3.0"`** (the pins
in this checkout) and pass the gates; `logging.rs` and `paths.rs` are thin
wrappers over `warpui-kit-platform` and can be copied from
`apps/warp-notes/src/`.

**Where a new app goes.** Inside warp-suite, under `apps/<name>/`, imported with
`git subtree add --prefix=apps/<name>` so it keeps its history. The workspace
dependency table below assumes that layout. A standalone checkout is the
exception now, not the rule.

## 1. Cargo.toml

```toml
[package]
name = "myapp"
version.workspace = true
edition.workspace = true
description = "One line"
license.workspace = true
publish = false

# src/lib.rs is the probe boundary (tests/ build the real views); the binary is
# a thin bootstrap over it. Both targets come from cargo's defaults.

[dependencies]
# suite crates — the paths live in the root [workspace.dependencies]
warpui-kit-core = { workspace = true }
warpui-kit-platform = { workspace = true }

# the gpui stack, pinned at the workspace root
gpui = { workspace = true }
gpui_platform = { workspace = true }
gpui-kit = { workspace = true }

# third-party
anyhow = { workspace = true }
tracing = { workspace = true }
tracing-appender = { workspace = true }
tracing-subscriber = { workspace = true }

# debug-embed: embed assets at compile time in debug builds too — without it
# rust-embed resolves "assets" against the process CWD at runtime, so the app
# only finds its icons when launched from the repo root
rust-embed = { workspace = true, features = ["debug-embed"] }

[dev-dependencies]
# headless UI probes (tests/); feature-unifies with the normal gpui-kit dep
# only under `cargo test`
gpui-kit = { workspace = true, features = ["test-support"] }

[target.'cfg(windows)'.build-dependencies]
winresource = { workspace = true }
```

Notes:

- Every shared version, path and universal feature lives in the root
  `[workspace.dependencies]`; a member writes `{ workspace = true }` and adds
  only the features it needs. Adding a crate to the suite is an edit there,
  not per app.
- `gpui` and `gpui_platform` must match the kit exactly. gpui-kit 1.0 pins
  official `gpui = "=0.3.0"`; the suite pins `gpui` and `gpui-kit` once in
  `[workspace.dependencies]`, and an app repository repeats both plus
  `gpui_platform` because it builds standalone. Move them together, or the
  graph resolves two GPUI versions and the types do not unify.
- `gpui` is the real crates.io `gpui` (0.3.0), not a `gpui-pre` remap. Do not
  add `gpui-pre` or `gpui-pre-platform`.
- Windows-only deps go under `[target.'cfg(windows)'.dependencies]`
  (e.g. the `windows` crate with explicit features, as in
  `apps/warp-snapit/Cargo.toml`).
- Add `warpui-kit-diff`, `-markdown` or `-picker` when the app shows diffs,
  edits markdown or needs a filtered picker; the language features hang off
  the kit (`features = ["all-languages"]`), not off `gpui-kit`.
- No `[lib]` or `[[bin]]` table: cargo names the library and the binary after
  `[package] name`, and `src/lib.rs` / `src/main.rs` are the default paths.

## 2. lib.rs and main.rs — bootstrap order

`lib.rs` is the module list; probes depend on it. All five GPUI apps have the
boundary now, `apps/warp-agent` included. Its `run()` owns startup and
`main.rs` is a thin launcher; a new app should follow the same split:

```rust
//! MyApp — one-line purpose. The library boundary exists so the headless
//! probes (tests/) can build the real views.

pub mod assets;
pub mod logging;
pub mod paths;
pub mod services;
pub mod theme;
pub mod ui;
```

The order in `main.rs` matters; copy it:

```rust
//! MyApp — one-line purpose, on GPUI.
// no console window behind the packaged Windows exe; debug builds keep it for logs
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use myapp::ui::window::MainWindow;
use myapp::{assets, logging, services, theme};

use gpui::prelude::*;
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use gpui_platform::application;

fn main() {
    // 1. logging first — everything after can log. Keep the guard in main
    //    so the file stays open for the process lifetime.
    let _log_guard = logging::initialize();
    // 2. panic hook so crashes reach the log
    services::install_panic_hook();

    // 3. single instance (when it makes sense): a live door owner takes the
    //    launch args (a bare liveness probe when there are none) and this
    //    launch exits — see apps/warp-agent/src/ipc.rs
    // if ipc::try_forward(&folders) { return; }

    application()
        .with_assets(assets::EmbedAssets::new())
        .run(|cx: &mut App| {
            // 5. kit components (input decorations, popovers), the shared text
            //    size and palette from ~/.warp/ui.json, the follow hooks, the
            //    first kit-theme pass and reduced motion — all before any kit
            //    component renders. A new app has no old text size and no
            //    reduced-motion preference, hence `None, false`.
            warpui_kit_core::bootstrap::init(cx, None, false, |cx: &mut App| {
                theme::apply_kit_theme(cx);
            });

            // 6. app key bindings AFTER the bootstrap, so ours win "Input" context
            //    ties (later registration wins at the same depth)
            // cx.bind_keys([gpui::KeyBinding::new(...)]);

            // 7. spawn background threads / build the store, then open windows.
            //    gpui_kit::open_window wraps the view in the kit's Root, which
            //    dialogs, sheets and notifications need.
            let bounds = Bounds::centered(None, size(px(980.), px(700.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // empty by default in GPUI — needed so Hyprland/launchers
                    // match StartupWMClass in the desktop entry
                    app_id: Some("myapp".into()),
                    titlebar: Some(TitlebarOptions {
                        title: Some("MyApp".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| MainWindow),
            )
            .expect("failed to open window");
            cx.activate(true);
        });
}
```

The startup order lives in `bootstrap::init`
(`kits/warpui-kit-core/src/bootstrap.rs`). It is the only place that calls
`gpui_kit::init`, `adopt_text_size`, `adopt_palette`, `follow_palette`,
`follow_ui_scale` and `motion::set_reduced`; do not hand-roll that sequence.
`docs/agents/design-system.md` explains what each step settles.

`logging.rs` is `apps/warp-notes/src/logging.rs` — one call to
`warpui_kit_platform::logging::init(&AppPaths::logs_dir(), "myapp-")`, returning
the guard. `services::install_panic_hook` is in `apps/warp-agent/src/services.rs`.

`ui/mod.rs` is `pub mod window;`, and each view renders from the kit theme:

```rust
//! The main window: one sentence on its layout and design language.

use gpui::prelude::*;
use gpui::{Context, Window, div};
use gpui_kit::component::ActiveTheme;

pub struct MainWindow;

impl Render for MainWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(cx.theme().background)
    }
}
```

## 3. theme.rs — re-export the family

Colors, fonts, sizes and the kit mapping live in `warpui-kit-core`. An app's
`theme.rs` re-exports them and adds only its layout constants. Copy
`apps/warp-agent/src/theme.rs` for the live-accent shape; `warp-notes` and
Warp Station still pin the accent and should not be copied until they follow
the ramp. warp-agent's `apply_kit_theme` takes `(AccentColors, &FontTokens,
&mut App)` because its store holds snapshots; the snippet below reads the live
values itself, which suits a new app. `docs/agents/design-system.md` has what
is in there.

```rust
//! The MyApp theme: the family palette, type and scale from warpui-kit-core,
//! re-exported under the app's `theme::` paths, plus the kit mapping.

use warpui_kit_core::palette;
// every shared font step and color const stays reachable as `theme::X`
pub use warpui_kit_core::fonts::*;
pub use warpui_kit_core::shell::scaled;

/// Map the family palette onto gpui-kit's shadcn-style theme tokens. Called by
/// `bootstrap::init` before the first frame, and again after a palette or
/// text-size change.
pub fn apply_kit_theme(cx: &mut gpui::App) {
    let ramp = palette::current_ramp();
    warpui_kit_core::apply_kit_theme(
        // the accent follows the live palette: one switch moves surfaces and accent
        ramp.accent_colors(),
        &warpui_kit_core::fonts::active_tokens(),
        // the step the kit's sidebar token paints; a new app with no
        // full-height rail passes the canvas, as here. warp-agent passes
        // window_chrome(), Warp Station surface().
        ramp.base,
        cx,
    );
}

// The live palette reads through core's readers (they follow the ramp the
// settings page switches); these aliases are the app's own vocabulary.
pub use warpui_kit_core::palette::{
    accent, accent_hover, accent_ink, accent_soft, border_light, hairline, line_strong, on_accent,
    panel, popup, raised, surface, text, text_dim, text_muted, well, window_chrome,
};
```

- `apply_kit_theme` registers the bundled **Inter and JetBrains Mono** faces
  and resolves the families itself, so `main.rs` needs no font code and
  `assets/` holds no font files. `ui_font()` and `code_font()` return what it
  picked.
- Don't hardcode font families: naming a missing family makes gpui fall back per
  text run and skip the kit's own probe.
- Surface order is **well < chrome < base < panel < raised < overlay**, four to
  eleven points apart, so a panel needs a border and not just a tone. Font/icon
  size tokens ride one factor so a text size change rescales the whole UI.
- Show `warpui_kit_core::text_size_control()` and `palette_control()` in the
  app's Appearance settings; the app stores nothing for either.
- The accent is a parameter of `apply_kit_theme`, not a setting: pass
  `current_ramp().accent_colors()` so a palette switch carries it. warp-notes and
  warp-station still pass a fixed family and their accent does not follow yet;
  do not copy their signature for a new app (the design doc records the status).
- gpui's `rgba()` is not const in this rev; const colors use
  `warpui_kit_core::rgba_hex`.
- `theme.rs` must not keep palette values as constants: the palette is
  switchable at runtime (see `docs/agents/design-system.md`).

## 4. assets.rs — embed icons, fall back to the kit

```rust
//! Embedded asset source: our icons ship inside the binary, with gpui-kit's
//! bundled Lucide set as the fallback so kit components (input decorations,
//! popovers, …) can resolve their IconName assets.

use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "assets"]
pub struct Assets;

pub type EmbedAssets = warpui_kit_platform::assets::KitBackedAssets<Assets>;
```

- `rust-embed`'s `debug-embed` feature is not optional here: without it the
  crate resolves `assets` against the process CWD at runtime, so the app only
  finds its icons when launched from the repo root.
- `KitBackedAssets<E>` owns the `AssetSource` impl (`load` then `list`), with the
  app's own files first and the kit's as the fallback. Add
  `warpui-kit-platform` with its default `assets` feature; `rust-embed` still
  needs `debug-embed` in the app's own dependency.
- Warp Station outgrew this: `rust-embed` silently drops every file whose
  `canonicalize` fails (mapped/subst Windows volumes fail it for everything),
  leaving an empty set, so its `build.rs` generates an `include_bytes!` table
  from plain `fs` reads and `assets.rs` `include!`s it. Copy that if an app
  ships a large icon set on Windows.

## 5. paths.rs — per-user locations

Suite apps keep everything in one folder under `~/.warp`, one subfolder each,
with `warpui_kit_platform::paths` owning the layout (the notes content is the
exception, at `~/notes`):

```rust
//! Global per-user locations: settings and rolling logs under ~/.warp/myapp.

use std::path::PathBuf;
use warpui_kit_platform::paths;

pub struct AppPaths;

impl AppPaths {
    pub fn config_dir() -> PathBuf {
        paths::app_dir("myapp")
    }

    pub fn logs_dir() -> PathBuf {
        paths::logs_dir() // the suite's shared ~/.warp/logs
    }

    pub fn settings_file() -> PathBuf {
        Self::config_dir().join("settings.json")
    }
}
```

Settings are serde JSON loaded from `AppPaths::settings_file()`. warp-agent's
`Store` owns them, notes' `UiPrefs` owns its `settings.json`, and Warp Station's
`Store` wraps an `Arc<SettingsService>` from `warp-station-core`; KwmSwitcher
(outside the suite) shares an `Arc<RwLock<AppConfig>>` across its threads.
New settings use `warpui_kit_platform::config::Store` and the versioned
snake_case contract in [`settings-schema.md`](settings-schema.md); the store
adds and checks `schema_version`, and the app owns the typed document. Only
the current schema is read: a pre-versioning or older document is not an
import source, and the app falls back to its defaults while leaving the file
untouched.

The layouts and schemas are current-only: there is no startup migration and no
adoption of older folders. A startup reads the `~/.warp` paths above and
ignores any older location.

## 6. Packaging and the suite

- Windows exe icon: `winresource` in `build.rs`, windows-gated — see
  `apps/warp-notes/build.rs`. Console hiding: the `windows_subsystem` cfg_attr
  in the main.rs snippet above.
- **The app ships assets only.** `packaging/linux/` (`<app>.desktop`, `icons/`)
  and `packaging/windows/` (`.ico`, `settings/`); there is no `.iss`,
  `install.sh`, `build.ps1` or release staging script in an app. The suite owns
  every build and install step through the `warp-installer` engine: `warp-installer
  build --standalone` packages the app, the reusable `app-release.yml` writes
  `SHA256SUMS` and publishes the GitHub release, and the combined installer and
  channel updater use `warp-installer`. The app repository's `ci.yml` and
  `release.yml` are thin calls to the reusable workflows. The engine rewrites
  the desktop entry's `Exec=` line with the `__WARP_SUITE_BIN__` placeholder
  resolved at install time, so a `.desktop` file must keep that placeholder.
- A shipped app lives in `apps/<name>/` and carries build knobs in its own
  `app.toml` (`package`, `linux_build`, `linux_skip`, `linux_extra_build`,
  `gui_bin`, `windows_skip`, `windows_extra`, `display_name`, `icon_prefix`,
  `windows_app_id`, `windows_installer_code`, `scalable_svg`); it documents its
  contracts under *Cross-app contracts* in the suite README and carries its own
  `AGENTS.md`; the suite-wide rules are in the root `AGENTS.md` and the deep
  guides live in `docs/agents/`. Existing apps may omit the optional keys; the
  engine falls back to the package name / first bin and never installs a hook's
  output system-wide.
- **Multi-bin apps, payloads and build hooks.** The engine stages every bin
  target of a package; `gui_bin` selects which one the desktop entry launches
  (`Exec=__WARP_SUITE_BIN__/<gui_bin>`), instead of depending on bin order. An
  app may ship a top-level `share/` tree; it is merged into the bundle's
  `share/` and installed to `~/.local/share/<path>`, licences included. An app
  whose Linux build needs an extra step (a CMake addon, generated data)
  declares `linux_extra_build = "scripts/<hook>"`; the suite build invokes that
  hook with the payload root and the hook stages files under the payload only.
  The engine never silently omits a declared hook: a missing or failing hook
  stops the build with its diagnostic. Linux build prerequisites for such a
  hook are CMake plus the headers it builds against (Warp Scribe's fcitx5
  addon: fcitx5 5.1.x development headers). A kit-only or CI build that does
  not request that app does not run the hook.
- Windows builds an installer only when `app.toml` declares `windows_app_id`;
  without one, the engine ships a portable ZIP. The engine generates the
  installer script from
  `tools/warp-installer/templates/windows-installer.iss`; the app supplies the
  bare GUID, its `packaging/windows/<app>.ico` setup icon, and optional Pascal
  in `windows_installer_code`. The generated `[Files]` section installs the
  whole payload. Like Linux, the engine stages
  **every** bin target of the package (plus `packaging/windows/settings` and
  `windows_extra` when present), so a GUI + console app keeps both exes: Warp
  Scribe ships `warp-scribe.exe` and `warp-scribe-cli.exe`, Warp Flow keeps
  `warp-flow-cli.exe`. `warp-installer build --standalone --no-installer` (and the
  automated channel path) skips installer compilation for a portable-only
  build; otherwise a declared installer needs `iscc` on PATH and a missing
  compiler is a named failure. A Windows-only app sets `linux_skip = true` (see
  `apps/warp-snapit` in its `app.toml`); a Linux-only app may set
  `windows_skip = true` and is skipped for a Windows host build instead of
  failing (no current app does: Warp Scribe removed it when its Windows slice
  landed). Neither flag affects the other platform's build.
- Linux system tray: `ksni` with `blocking`/`async-io` features
  (`KwmSwitcher/src/tray.rs`, outside the suite).
- Autostart: FreeDesktop `.desktop` entry in the user autostart dir
  (`apps/warp-station/crates/warp-station-core/src/autostart.rs`).

## 7. UI tests recap

- `gpui-kit = { version = "1.0", features = ["test-support"] }` under
  `[dev-dependencies]` only.
- `tests/<name>_probe.rs`, `#[gpui_kit::gpui::test]`,
  `cx.update(gpui_kit::init)` plus the app's `theme::apply_kit_theme`, real views
  through the `lib.rs` boundary in headless windows,
  `VisualTestContext::from_window(handle.into(), cx).into_mut()`.
- Explicit imports in probe files: a glob of GPUI breaks
  `#[gpui_kit::gpui::test]` (see `docs/agents/testing-and-captures.md`).
- Geometry assertions via `cx.debug_bounds("selector")`; input via
  `cx.simulate_click`/`simulate_mouse_move`, keyboard through the focus path;
  always `run_until_parked()` and force a draw (`drop(window.draw(cx))`) before
  asserting.
- Examples to copy: `apps/warp-notes/tests/notes_probe.rs` (a real view),
  `apps/warp-station/crates/warp-station/tests/split_probe.rs` (layout probes),
  `apps/warp-station/crates/warp-station/tests/settings_probe.rs` (controls),
  and `kits/warpui-kit-core/tests/` for the shared controls under a scratch
  `HOME`.
