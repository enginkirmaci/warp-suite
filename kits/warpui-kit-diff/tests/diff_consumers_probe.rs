//! The diff's consumers agree on how a patch becomes pixels.
//!
//! `plans/diff-view.md` phase 6 is "point the history detail and warp-agent's
//! tile at the same document and renderer". They always were: both funnels are
//! `render_diff_with` → `cached_document` → `render_document`. The plan read as
//! "open" for a while because it described the endpoints rather than what they
//! shared. Since 2026-12-02 both consumers reach it through the scrolling
//! entry, so each owns its viewport; warp-agent's `diff_fold_probe` is the
//! drawn-window half of that claim.
//!
//! What matters now is that it stays that way. A second renderer is not a
//! compile error and not a visible bug: one consumer would simply stop picking
//! up a fix — the hunk rows D7 removed, the wash D14 corrected, the wrap mode
//! D13 added would silently half-apply.
//!
//! This is a source scan, the same shape as the kit's `palette_follows_probe`:
//! gpui reports bounds, not "which function drew this".

use std::path::{Path, PathBuf};

/// One app consumer and the kit entry points it may call.
const CONSUMERS: [(&str, &[&str]); 2] = [
    (
        "warp-station/src/ui/changes.rs",
        &["render_diff_with_scroll"],
    ),
    // The tile's patch folds scroll: both of them go through the scrolling
    // entry, which is the endpoint phase 6 asked for. `render_code` stays
    // because a tool's plain output is not a patch.
    (
        "warp-agent/src/ui/tile.rs",
        &["render_diff_with_scroll", "render_code"],
    ),
];

/// Where the app checkouts live beside this one, if they are linked.
fn app_checkout(relative: &str) -> Option<PathBuf> {
    // The kit's own tests run from `kits/warpui-kit-diff`, and the suite root
    // is two levels up: that is the only place `apps/` exists.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)?;
    let path = root.join("apps").join(relative);
    path.is_file().then_some(path)
}

#[test]
fn every_consumer_renders_through_the_kits_entry_points() {
    // A kit-only checkout has no app sources; CI builds exactly that, and
    // `scripts/dev/link-apps.sh --check` is what reports the links.
    let linked: Vec<_> = CONSUMERS
        .iter()
        .filter_map(|(path, allowed)| app_checkout(path).map(|full| (path, allowed, full)))
        .collect();
    if linked.is_empty() {
        return;
    }

    for (relative, allowed, path) in linked {
        let source = std::fs::read_to_string(&path).expect("a consumer's source reads");
        for (index, line) in source.lines().enumerate() {
            let trimmed = line.trim_start();
            // A call site is where a second renderer would creep in. The kit's
            // own names are the only ones a consumer may reach.
            for forbidden in [
                "render_document(",
                "cached_document(",
                // the two funnels a consumer must not reach around
                "render_diff_with(",
            ] {
                if !trimmed.contains(forbidden) {
                    continue;
                }
                let name = forbidden.trim_end_matches('(');
                assert!(
                    allowed.contains(&name),
                    "{relative}:{} calls `{name}`; this consumer's entry point is one of \
                     {allowed:?}. A second renderer means it silently stops picking up kit \
                     fixes to the wash, the wrap or the hunk rows.",
                    index + 1
                );
            }
        }
    }
}

#[test]
fn the_entry_points_share_one_parse_cache() {
    // The claim phase 6 makes is about the *document*, not only the layout: a
    // second parser would drift from the first the moment the format changes.
    let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
    let source = std::fs::read_to_string(&lib).expect("the kit's lib reads");

    fn body<'a>(source: &'a str, signature: &str) -> &'a str {
        let start = source
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} exists"));
        let rest = &source[start..];
        let end = rest.find("\n}\n").unwrap_or(rest.len());
        &rest[..end]
    }

    // `render_diff` is the unified-only wrapper and delegates to the funnel, so
    // the two reaching `render_document` in one hop each is the contract:
    // `render_diff` → `render_diff_with` → `cached_document` → `render_document`,
    // and `render_diff_with_scroll` the same. What must never happen is a third
    // path that parses its own text.
    assert!(
        body(&source, "pub fn render_diff(").contains("render_diff_with("),
        "render_diff no longer delegates to the funnel"
    );
    for funnel in [
        "pub fn render_diff_with(",
        "pub fn render_diff_with_scroll(",
    ] {
        assert!(
            body(&source, funnel).contains("cached_document("),
            "{funnel} does not parse through the shared cache"
        );
    }
    assert!(
        source.contains("fn cached_document("),
        "the parse cache the consumers share is gone"
    );
}
