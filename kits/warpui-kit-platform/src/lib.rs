//! warpui-kit-platform: the platform plumbing the suite apps had each re-grown
//! by hand — atomic file replace, file logging, the per-user layout, the
//! notes store's shared read side, the prompt-template registry/IO, the
//! warp-agent door's wire contract, the hidden-console spawn helper — plus,
//! under the `assets` feature, the rust-embed-over-gpui-kit `AssetSource`.
//!
//! Unlike the rest of the family this crate carries no design system; it
//! exists so the per-app copies (which had already drifted in their error
//! paths) collapse into one tested implementation. It builds without gpui
//! (`default-features = false`) so headless service crates can take the
//! io/logging halves.

pub mod agent;
pub mod ai_action;
pub mod alert;
pub mod config;
pub mod desktop_notify;
pub mod door;
pub mod io;
pub mod logging;
pub mod notes;
pub mod packages;
pub mod paths;
pub mod process;
pub mod prompt_template;
pub mod registry;
pub mod sibling;

#[cfg(feature = "assets")]
pub mod assets;
