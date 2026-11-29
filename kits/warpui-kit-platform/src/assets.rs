//! The embedded asset source: an app's rust-embed assets, then the family's
//! own glyphs, then gpui-kit's bundled Lucide icon set, so kit components
//! (Input decorations, popovers, …) resolve their IconName assets and every
//! app's `icons/icon-*.svg` can stay one file.

use gpui::AssetSource;
use rust_embed::RustEmbed;

/// The glyphs every app draws: arrows, chevrons, `check`, `close`, the window
/// controls, `search`, `cog`, `plus`, `trash` and the rest of the 24-grid set
/// the family actually shares.
///
/// Each app used to carry its own copy — 45 names shipped byte-identically in
/// two to five repositories, 249 files for 128 glyphs. The copies were the
/// problem, not the bytes: a stroke fix, a grid fix or a redraw had to land in
/// five places or it landed in none, and `scripts/meta/check-icons.py` could
/// only report the drift after the fact.
///
/// An app still wins on its own path, so an app that needs a *different*
/// glyph under one of these names keeps shipping its file and is unaffected.
#[derive(RustEmbed)]
#[folder = "assets"]
#[include = "icons/**/*.svg"]
pub struct FamilyAssets;

/// The app's `#[derive(RustEmbed)] #[folder = "assets"]` struct, layered over
/// gpui-kit's bundled assets. Own assets win; the kit's are the fallback.
///
/// ```ignore
/// #[derive(RustEmbed)]
/// #[folder = "assets"]
/// struct Assets;
///
/// pub type EmbedAssets = warpui_kit_platform::assets::KitBackedAssets<Assets>;
/// ```
pub struct KitBackedAssets<E: RustEmbed + 'static> {
    kit: gpui_kit::assets::Assets,
    // fn-pointer phantom: keeps Send+Sync (AssetSource needs both) without
    // demanding them of E
    _local: std::marker::PhantomData<fn() -> E>,
}

impl<E: RustEmbed + 'static> KitBackedAssets<E> {
    pub fn new() -> Self {
        Self {
            kit: gpui_kit::assets::Assets,
            _local: std::marker::PhantomData,
        }
    }
}

impl<E: RustEmbed + 'static> Default for KitBackedAssets<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: RustEmbed + 'static> AssetSource for KitBackedAssets<E> {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match E::get(path) {
            Some(file) => Ok(Some(file.data)),
            // the app's own file wins; the family's shared glyph is next; a
            // gpui-kit IconName is last
            None => match FamilyAssets::get(path) {
                Some(file) => Ok(Some(file.data)),
                None => self.kit.load(path),
            },
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<gpui::SharedString>> {
        let mut ours: Vec<gpui::SharedString> = E::iter()
            .filter(|p| p.starts_with(path))
            .map(gpui::SharedString::from)
            .collect();
        // The family's glyphs are listed too, or a caller walking the set
        // would not see a file it can load.
        ours.extend(
            FamilyAssets::iter()
                .filter(|p| p.starts_with(path))
                .map(gpui::SharedString::from),
        );
        let mut kit = self.kit.list(path)?;
        ours.append(&mut kit);
        Ok(ours)
    }
}
