//! The About screen: the installed family in one list, the selected app in the
//! detail.
//!
//! Every GPUI app carries About above Settings and draws the same screen. The
//! list holds the members installed on this machine — the row for the app you
//! are in carries a `This app` tag — and each row shows that binary's own
//! version. The detail shows the selected one's identity, a Build card and a
//! Legal card carrying that app's own licence and copyright. The table lives
//! here so a new app, a new blurb, a licence or a copyright change is one edit
//! for the whole family.
//!
//! SnapIt has no window of its own: it is a headless row where its binary is
//! installed, and its primary returns to Station's Tools on Windows and is
//! absent elsewhere.
//! The chassis is [`shell`]'s, the ink is [`palette`]'s, so a palette or text
//! size switch moves this screen with the rest of the family.
//!
//! ```ignore
//! let build = warpui_kit_core::build_info!();
//! let members = about::detect_installed(current, &build);
//! shell::panes()
//!     .child(about::list(width, selected, current, &members, on_pick))
//!     .child(about::detail(selected, current, &members, "Open controls", on_action, on_link))
//! ```

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FontWeight, IntoElement, MouseButton, Role,
    SharedString, Window, div, px, relative,
};

use crate::controls::{BtnKind, button};
use crate::fonts;
use crate::icon::icon_data;
use crate::palette;
use crate::shell;

/// The suite's members, in the About list's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppId {
    Station,
    Agent,
    Notes,
    Flow,
    Snapit,
    Pomodoro,
    Scribe,
}

impl AppId {
    /// The element-id stem for this app's row and buttons.
    pub fn key(self) -> &'static str {
        match self {
            AppId::Station => "station",
            AppId::Agent => "agent",
            AppId::Notes => "notes",
            AppId::Flow => "flow",
            AppId::Snapit => "snapit",
            AppId::Pomodoro => "pomodoro",
            AppId::Scribe => "scribe",
        }
    }
}

/// One member's fixed facts. Versions are per binary now, so they live on
/// [`Member`], not here.
#[derive(Clone, Copy, Debug)]
pub struct SuiteApp {
    pub id: AppId,
    pub name: &'static str,
    /// The short name in a button: `Open Notes`.
    pub short: &'static str,
    pub role: &'static str,
    pub blurb: &'static str,
    pub runtime: &'static str,
    /// SnapIt has no window of its own; Station hosts its controls.
    pub hosted: bool,
    /// The executable stem a sibling launch spawns.
    pub binary: &'static str,
    /// The app's own repository, which carries its LICENSE.
    pub repo: &'static str,
    /// The license the app's repository ships: `GPL-3.0` for the six GPL
    /// apps, `MIT` for Warp Scribe.
    pub license: &'static str,
    /// The copyright line this app's Legal card and the list colophon show.
    pub copyright: &'static str,
}

impl SuiteApp {
    /// The element-id stem: `station`, `agent`, `notes`, `flow`, `snapit`,
    /// `pomodoro`, `scribe`.
    pub fn key(&self) -> &'static str {
        self.id.key()
    }

    /// The list's colophon for this app:
    /// `© 2026 Engin Kirmaci · GPL-3.0 · kits MIT`.
    pub fn legal_line(&self) -> String {
        format!("{} · {} · kits MIT", self.copyright, self.license)
    }
}

/// The family, in the list's order.
pub const SUITE: [SuiteApp; 7] = [
    SuiteApp {
        id: AppId::Station,
        name: "Warp Station",
        short: "Station",
        role: "Repository workbench",
        blurb: "Every local repository, its changes, pull requests, issues and pipelines \
                in one window. One list, one detail pane and no second surface.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-station",
        repo: "https://github.com/enginkirmaci/warp-station",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Agent,
        name: "Warp Agent",
        short: "Agent",
        role: "Agent workspace",
        blurb: "A workspace tree on the left and one tile per chat on the right. Every \
                tile keeps its own harness, model, transcript and permission queue.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-agent",
        repo: "https://github.com/enginkirmaci/warp-agent",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Notes,
        name: "Warp Notes",
        short: "Notes",
        role: "Markdown notes",
        blurb: "Notes live in a tree, one store per repository. Preview tabs, quick open \
                and the outline stay out of the way of the page.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-notes",
        repo: "https://github.com/enginkirmaci/warp-notes",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Flow,
        name: "Warp Flow",
        short: "Flow",
        role: "Workflow engine",
        blurb: "Every run is one issue folder under .scratch/. The engine drives it from \
                Triage to Landed through harness steps and the repository's gates; the window \
                is where a person watches it and answers the engine.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-flow",
        repo: "https://github.com/enginkirmaci/warp-flow",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Snapit,
        name: "SnapIt",
        short: "SnapIt",
        role: "Headless snapping engine",
        blurb: "A Windows engine and zone overlay with no window of its own. Station \
                hosts its controls and layouts under Tools.",
        runtime: "Rust · Windows",
        hosted: true,
        binary: "warp-snapit",
        repo: "https://github.com/enginkirmaci/warp-snapit",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Pomodoro,
        name: "Warp Pomodoro",
        short: "Pomodoro",
        role: "Focus timer",
        blurb: "Work and break lengths, a long-break cycle and today's count in one \
                small window. Station's rail shows the live timer and starts or pauses it.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-pomodoro",
        repo: "https://github.com/enginkirmaci/warp-pomodoro",
        license: "GPL-3.0",
        copyright: COPYRIGHT,
    },
    SuiteApp {
        id: AppId::Scribe,
        name: "Warp Scribe",
        short: "Scribe",
        role: "Live dictation",
        blurb: "Hold one key and speak: live text lands at the cursor, with \
                history, a tray and an overlay beside it.",
        runtime: "Rust · GPUI",
        hosted: false,
        binary: "warp-scribe",
        repo: "https://github.com/enginkirmaci/warp-scribe",
        license: "MIT",
        copyright: COPYRIGHT,
    },
];

/// One installed member: the static table entry plus the facts its binary
/// reported. `released` is only known for the running app, whose build script
/// stamped it; a sibling's `--version` line carries version, commit and channel.
#[derive(Clone, Debug)]
pub struct Member {
    pub app: SuiteApp,
    pub version: String,
    pub commit: String,
    pub channel: String,
    pub released: Option<String>,
}

impl Member {
    pub fn id(&self) -> AppId {
        self.app.id
    }

    /// This member's support line:
    /// `Warp Station 0.1.51 (51c13d0) · dev`.
    pub fn version_line(&self) -> String {
        version_line(&self.app, &self.version, &self.commit, &self.channel)
    }
}

/// The installed members in the table's order: the running app from its own
/// build facts, every other app the suite's app registry names and that
/// answers `--version`. A registered sibling that cannot answer is logged and
/// left out, so the list never offers a version it could not read.
pub fn detect_installed(current: AppId, build: &Build) -> Vec<Member> {
    detect_installed_with(current, build, |binary| {
        if !warpui_kit_platform::sibling::installed(binary) {
            return None;
        }
        match warpui_kit_platform::sibling::version(binary) {
            Some(facts) => Some(facts),
            None => {
                tracing::warn!("about: {binary} is installed but did not answer --version");
                None
            }
        }
    })
}

/// The running app's member: its own build facts and no process probe, so a
/// render path may build it before the asynchronous scan lands.
pub fn current_member(current: AppId, build: &Build) -> Member {
    member_from_build(*app(current), build)
}

fn member_from_build(app: SuiteApp, build: &Build) -> Member {
    Member {
        app,
        version: build.version.to_string(),
        commit: build.commit.to_string(),
        channel: build.channel.to_string(),
        released: Some(build.released.to_string()),
    }
}

fn detect_installed_with(
    current: AppId,
    build: &Build,
    probe: impl Fn(&str) -> Option<warpui_kit_platform::sibling::VersionInfo>,
) -> Vec<Member> {
    SUITE
        .iter()
        .filter_map(|app| {
            if app.id == current {
                return Some(member_from_build(*app, build));
            }
            let facts = probe(app.binary)?;
            Some(Member {
                app: *app,
                version: facts.version,
                commit: facts.commit,
                channel: facts.channel,
                released: None,
            })
        })
        .collect()
}

/// The member behind an id, when it is installed.
pub fn member(members: &[Member], id: AppId) -> Option<&Member> {
    members.iter().find(|member| member.id() == id)
}

/// The member a detail should show: the picked one, the running app when the
/// pick is no longer installed, or the first installed row.
pub fn selected_member(members: &[Member], selected: AppId, current: AppId) -> Option<&Member> {
    member(members, selected)
        .or_else(|| member(members, current))
        .or_else(|| members.first())
}

/// The suite's GPL-3.0 defaults: the six GPL apps carry these on their
/// [`SuiteApp`] rows, and the shared kits are MIT. About's colophon and Legal
/// card read the selected member's row instead; Warp Scribe's row carries MIT.
/// The constants stay for existing callers outside About and for
/// `warpui-kit-build`'s Windows resource block.
pub const COPYRIGHT: &str = "© 2026 Engin Kirmaci";
pub const LICENSE: &str = "GPL-3.0";
/// The `warpui-kit-*` line's version, read from this crate's manifest: the
/// Legal card names the shared design language, not the selected app.
pub const KIT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The build an app was compiled from. Each app fills it from its own
/// `build.rs` through [`build_info!`]; the kit cannot hold the values because
/// `cargo:rustc-env` applies to the crate whose build script emitted it.
#[derive(Clone, Copy, Debug)]
pub struct Build {
    pub version: &'static str,
    pub commit: &'static str,
    pub channel: &'static str,
    pub released: &'static str,
}

impl Build {
    /// This binary's support line:
    /// `Warp Station 0.1.0 (1b7d006) · dev`.
    pub fn version_line(&self, app: &SuiteApp) -> String {
        version_line(app, self.version, self.commit, self.channel)
    }
}

fn version_line(app: &SuiteApp, version: &str, commit: &str, channel: &str) -> String {
    format!("{} {} ({}) · {}", app.name, version, commit, channel)
}

/// The build facts, read where they were stamped: **in the app crate**. Every
/// suite `build.rs` sets these, with `dev`/`unknown` fallbacks, so a plain
/// `cargo run` still compiles and says it is not a release.
#[macro_export]
macro_rules! build_info {
    () => {
        $crate::about::Build {
            version: env!("CARGO_PKG_VERSION"),
            commit: env!("WARP_SUITE_COMMIT"),
            channel: env!("WARP_SUITE_CHANNEL"),
            released: env!("WARP_SUITE_RELEASED"),
        }
    };
}

/// What the detail's primary does; the app owns the effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Open the suite's releases page.
    ReleaseNotes,
    /// Bring a sibling app up.
    OpenApp(AppId),
    /// Station's Tools › SnapIt page. On a sibling's About screen the app maps
    /// this to "open Station", which is the closest it can get to that page.
    SnapIt,
    /// Put [`Member::version_line`] on the clipboard.
    CopyVersion,
}

/// A link under the hero, or the Legal card's license row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Repository,
    Changelog,
    Issues,
    License,
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Link::Repository => "Repository",
            Link::Changelog => "Changelog",
            Link::Issues => "Report an issue",
            Link::License => "View license",
        }
    }

    /// The row's element-id stem.
    pub fn key(self) -> &'static str {
        match self {
            Link::Repository => "repository",
            Link::Changelog => "changelog",
            Link::Issues => "issues",
            Link::License => "license",
        }
    }
}

/// The suite repository, from the kit's own manifest: one source, no literal
/// URL in the UI code.
pub fn repository() -> &'static str {
    env!("CARGO_PKG_REPOSITORY")
}

impl Link {
    pub fn url(self, app: &SuiteApp) -> String {
        match self {
            Link::Repository => repository().to_string(),
            Link::Changelog => format!("{}/releases", repository()),
            Link::Issues => format!("{}/issues/new", repository()),
            Link::License => format!("{}/blob/main/LICENSE", app.repo),
        }
    }
}

/// The app behind an id. Total by construction, but a missing row falls back to
/// Station instead of panicking in a render path.
pub fn app(id: AppId) -> &'static SuiteApp {
    SUITE.iter().find(|app| app.id == id).unwrap_or(&SUITE[0])
}

/// The app's mark on its own ground: the two shapes stacked, because gpui
/// tints a whole svg with one colour and this mark carries two.
pub fn mark(id: AppId, size: f32) -> Div {
    let glyph = px(shell::scaled(size));
    let lead = icon_data(mark_bytes(id), glyph, palette::mark_lead())
        .absolute()
        .top_0()
        .left_0();
    let mut tile = div().flex_shrink_0().relative().size(glyph).child(lead);
    if let Some(second) = mark_second_bytes(id) {
        tile = tile.child(
            icon_data(second, glyph, palette::mark_second())
                .absolute()
                .top_0()
                .left_0(),
        );
    }
    tile
}

/// The mark in its tile: what a titlebar and the About list both draw.
pub fn brand_tile(id: AppId, box_size: f32, glyph: f32) -> Div {
    div()
        .flex_shrink_0()
        .size(px(shell::scaled(box_size)))
        .rounded(px(if box_size > 40. { 8. } else { 6. }))
        .bg(palette::brand_ground())
        .flex()
        .items_center()
        .justify_center()
        .child(mark(id, glyph))
}

/// The app's mark alone, tinted one colour: what a title bar draws.
///
/// This is [`mark`]'s two-tone drawing collapsed to a single voice — the
/// leading shape at full strength and the second at 45%, both in `color` — so
/// a title bar carries the same glyph the About screen does without the
/// graphite [`brand_tile`] ground behind it. The About screen keeps its tiled
/// mark; only the bar is bare.
///
/// The shape is the family's own, not a redrawing: each file in
/// `assets/glyphs/` is that app's `marks/<id>.svg` plus its `-second.svg`
/// merged, so a mark edited in one place is edited in both. `include_bytes`
/// keeps the kit free of a runtime asset lookup.
pub fn glyph(id: AppId, size: gpui::Pixels, color: impl Into<gpui::Hsla>) -> gpui::Svg {
    crate::icon::icon_data(glyph_bytes(id), size, color)
}

fn glyph_bytes(id: AppId) -> &'static [u8] {
    match id {
        AppId::Station => include_bytes!("../assets/glyphs/station.svg"),
        AppId::Agent => include_bytes!("../assets/glyphs/agent.svg"),
        AppId::Notes => include_bytes!("../assets/glyphs/notes.svg"),
        AppId::Flow => include_bytes!("../assets/glyphs/flow.svg"),
        AppId::Snapit => include_bytes!("../assets/glyphs/snapit.svg"),
        AppId::Pomodoro => include_bytes!("../assets/glyphs/pomodoro.svg"),
        AppId::Scribe => include_bytes!("../assets/glyphs/scribe.svg"),
    }
}

fn mark_bytes(id: AppId) -> &'static [u8] {
    match id {
        AppId::Station => include_bytes!("../assets/marks/station.svg"),
        AppId::Agent => include_bytes!("../assets/marks/agent.svg"),
        AppId::Notes => include_bytes!("../assets/marks/notes.svg"),
        AppId::Flow => include_bytes!("../assets/marks/flow.svg"),
        AppId::Snapit => include_bytes!("../assets/marks/snapit.svg"),
        AppId::Pomodoro => include_bytes!("../assets/marks/pomodoro.svg"),
        AppId::Scribe => include_bytes!("../assets/marks/scribe.svg"),
    }
}

/// The second shape, for the marks that carry one. Station's mark is a single
/// tone, so it has no second file.
fn mark_second_bytes(id: AppId) -> Option<&'static [u8]> {
    match id {
        AppId::Station => None,
        AppId::Agent => Some(include_bytes!("../assets/marks/agent-second.svg")),
        AppId::Notes => Some(include_bytes!("../assets/marks/notes-second.svg")),
        AppId::Flow => Some(include_bytes!("../assets/marks/flow-second.svg")),
        AppId::Snapit => Some(include_bytes!("../assets/marks/snapit-second.svg")),
        AppId::Pomodoro => Some(include_bytes!("../assets/marks/pomodoro-second.svg")),
        AppId::Scribe => Some(include_bytes!("../assets/marks/scribe-second.svg")),
    }
}

/// A link row's monochrome glyph, inline so the kit keeps shipping no assets.
fn link_glyph(link: Link) -> &'static [u8] {
    match link {
        Link::Repository => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>"##,
        Link::Changelog => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 3-6.7L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l3 2"/></svg>"##,
        Link::Issues => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"/><circle cx="12" cy="12" r="2" fill="currentColor"/></svg>"##,
        Link::License => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z"/><path d="M14 2v6h6"/></svg>"##,
    }
}

type PickFn = Rc<dyn Fn(AppId, &ClickEvent, &mut Window, &mut App)>;
type ActionFn = Rc<dyn Fn(Action, &ClickEvent, &mut Window, &mut App)>;
type LinkFn = Rc<dyn Fn(Link, &ClickEvent, &mut Window, &mut App)>;

/// The list pane: one row per member, then the suite's colophon.
pub fn list(
    width: f32,
    selected: AppId,
    current: AppId,
    members: &[Member],
    on_pick: impl Fn(AppId, &ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let selected =
        selected_member(members, selected, current).map_or(current, |member| member.id());
    let colophon_app = app(selected);
    let on_pick: PickFn = Rc::new(on_pick);
    let mut rows = div()
        .id("about-list-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col();
    for member in members {
        rows = rows.child(row(member, selected, current, on_pick.clone()));
    }
    // the colophon follows the rows, not the pane: a short list
    // and the design keeps the note right under them
    rows = rows.child(suite_note(colophon_app));

    shell::list_pane(width)
        .debug_selector(|| "about-list".to_string())
        .child(list_head(current, members))
        .child(rows)
}

/// The detail pane: the head's actions, the hero, Build and Legal.
///
/// `snap_it_label` is the SnapIt row's primary on Windows: Station passes
/// `Open controls` (it can reach its own Tools page), a sibling passes
/// `Open Station`.
pub fn detail(
    selected: AppId,
    current: AppId,
    members: &[Member],
    snap_it_label: &'static str,
    on_action: impl Fn(Action, &ClickEvent, &mut Window, &mut App) + 'static,
    on_link: impl Fn(Link, &ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let Some(member) = selected_member(members, selected, current) else {
        return shell::detail_pane().debug_selector(|| "about-detail".to_string());
    };
    let is_current = member.id() == current;
    let on_action: ActionFn = Rc::new(on_action);
    let on_link: LinkFn = Rc::new(on_link);

    let mut actions: Vec<AnyElement> = Vec::new();
    if is_current {
        actions.push(primary(
            "about-primary",
            "Release notes",
            on_action.clone(),
            Action::ReleaseNotes,
        ));
    } else if member.app.id == AppId::Snapit {
        if cfg!(windows) {
            actions.push(primary(
                "about-primary",
                snap_it_label,
                on_action.clone(),
                Action::SnapIt,
            ));
        }
    } else {
        actions.push(primary(
            "about-primary",
            format!("Open {}", member.app.short),
            on_action.clone(),
            Action::OpenApp(member.app.id),
        ));
    }
    let copy = on_action.clone();
    actions.push(
        div()
            .debug_selector(|| "about-copy-version".to_string())
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(button(
                ElementId::Name("about-copy".into()),
                "Copy version",
                BtnKind::Chip,
                palette::accent(),
                fonts::font_control(),
                true,
                move |event, window, cx| copy(Action::CopyVersion, event, window, cx),
            ))
            .into_any_element(),
    );

    let body = div()
        .id("about-detail-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(shell::DETAIL_PADDING))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .w_full()
                .max_w(px(shell::GRID_WIDTH))
                .child(hero(member, on_link.clone()))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .child(build_card(member).flex_1().min_w(px(shell::scaled(320.))))
                        .child(
                            legal_card(member, on_link)
                                .flex_1()
                                .min_w(px(shell::scaled(320.))),
                        ),
                ),
        );

    shell::detail_pane()
        .debug_selector(|| "about-detail".to_string())
        .child(head(member, actions))
        .child(body)
}

/// The app's LICENSE in a modal card over the caller's root. The body is the
/// caller's own rendered document — an app passes its `include_str!` through
/// `warpui_kit_markdown::read_only_document`, so the text is selectable,
/// scrollable prose in the family's type instead of one preformatted block.
/// The license title and text belong to the app crate they ship in, not to
/// this MIT kit: a GPL app passes its GPL text, Warp Scribe its MIT text.
pub fn license_dialog(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    body: impl IntoElement,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id = id.into();
    let title = title.into();
    let close = Rc::new(on_close);
    let close_on_scrim = close.clone();
    let close_on_button = close;

    div()
        .id(id)
        .debug_selector(|| "about-license-dialog".to_string())
        .role(Role::Dialog)
        .aria_label(title.clone())
        .absolute()
        .inset_0()
        .occlude()
        .bg(palette::SCRIM)
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .on_click(move |event, window, cx| close_on_scrim(event, window, cx))
        .child(
            div()
                .id("about-license-card")
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .w(px(shell::scaled(760.)))
                .max_w(relative(1.))
                .h(px(shell::scaled(620.)))
                .max_h(relative(1.))
                .flex()
                .flex_col()
                .rounded(px(10.))
                .border_1()
                .border_color(palette::line_strong())
                .bg(palette::popup())
                .shadow_lg()
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .h(px(shell::scaled(44.)))
                        .px_4()
                        .border_b_1()
                        .border_color(palette::hairline())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(fonts::font_name()))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette::text())
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .debug_selector(|| "about-license-close".to_string())
                                .flex_shrink_0()
                                .child(
                                    crate::controls::quiet_close(
                                        ElementId::Name("about-license-close-btn".into()),
                                        "Close",
                                    )
                                    .on_click(
                                        move |event, window, cx| close_on_button(event, window, cx),
                                    ),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("about-license-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        // the document brings its own top margin and gutter;
                        // the card only owes it a side margin and a small
                        // lead-in, not a second frame of padding
                        .px_4()
                        .pt_2()
                        .pb_4()
                        .text_size(px(fonts::font_meta()))
                        .text_color(palette::text_dim())
                        .child(body),
                )
                .into_any_element(),
        )
        .into_any_element()
}

// ---- pieces ----------------------------------------------------------------

fn row(member: &Member, selected: AppId, current: AppId, on_pick: PickFn) -> gpui::Stateful<Div> {
    let is_selected = member.id() == selected;
    let app_id = member.id();
    let id = ElementId::Name(SharedString::from(format!(
        "about-row-{}",
        member.app.key()
    )));
    let selector = format!("about-row-{}", member.app.key());
    let version_selector = format!("about-version-{}", member.app.key());
    let pick = on_pick;

    shell::list_row(id, is_selected)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(member.app.name)
        .on_click(move |event, window, cx| pick(app_id, event, window, cx))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(brand_tile(member.app.id, 30., 18.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(fonts::font_name()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette::text())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(member.app.name),
                )
                .child(
                    div()
                        .debug_selector(move || version_selector)
                        .flex_shrink_0()
                        .text_size(px(fonts::font_row_meta()))
                        .text_color(palette::text_muted())
                        .child(format!("Version {}", member.version)),
                ),
        )
        .child(
            div()
                .mt_1()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(fonts::font_row_meta()))
                        .text_color(palette::text_dim())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(member.app.role),
                )
                .when(member.app.id == current, |row| row.child(tag("This app"))),
        )
}

fn list_head(current: AppId, members: &[Member]) -> Div {
    let channel = member(members, current).map_or("dev", |member| member.channel.as_str());
    let count = members.len();
    let noun = if count == 1 { "app" } else { "apps" };
    div()
        .flex_shrink_0()
        .px_4()
        .pt_3p5()
        .pb_3()
        .border_b_1()
        .border_color(palette::hairline())
        .child(
            div()
                .text_size(px(fonts::font_list_title()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::text())
                .child("About"),
        )
        .child(
            div()
                .mt_0p5()
                .text_size(px(fonts::font_meta()))
                .text_color(palette::text_dim())
                .child(format!("Warp Suite · {channel} · {count} {noun}")),
        )
}

fn suite_note(app: &SuiteApp) -> Div {
    let license = app.license;
    let line = app.legal_line();
    div()
        .debug_selector(|| "about-note".to_string())
        .flex_shrink_0()
        .mt(px(shell::scaled(18.)))
        .mx_4()
        .pt_3p5()
        .pb_2p5()
        .border_t_1()
        .border_color(palette::hairline())
        .flex()
        .flex_col()
        .gap_0p5()
        .text_size(px(fonts::font_micro()))
        .text_color(palette::text_muted())
        .child("One shell, one design language.")
        .child(
            div()
                .debug_selector(move || format!("about-note-license-{license}"))
                .child(line),
        )
}

fn head(member: &Member, actions: Vec<AnyElement>) -> Div {
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_shrink_0();
    for action in actions {
        row = row.child(action);
    }
    div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .px(px(shell::DETAIL_PADDING))
        .py_4()
        .border_b_1()
        .border_color(palette::hairline())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(fonts::font_screen_title()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette::text())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!("About {}", member.app.name)),
                )
                .child(
                    div()
                        .mt_0p5()
                        .text_size(px(fonts::font_meta()))
                        .text_color(palette::text_dim())
                        .child(format!("{} · {}", member.app.role, family(member))),
                ),
        )
        .child(row)
}

fn family(member: &Member) -> String {
    if member.app.hosted {
        "Hosted by Warp Station".to_string()
    } else {
        "Part of Warp Suite".to_string()
    }
}

fn hero(member: &Member, on_link: LinkFn) -> Div {
    let mut links = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_4()
        .pt_0p5();
    for link in [Link::Repository, Link::Changelog, Link::Issues] {
        links = links.child(link_row(link, on_link.clone()));
    }

    shell::card().child(
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap_4()
            .pt(px(shell::scaled(18.)))
            .px_4()
            .pb_4()
            .child(brand_tile(member.app.id, 56., 32.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(tag(member.channel.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(fonts::font_name()))
                            .line_height(relative(1.5))
                            .text_color(palette::text_dim())
                            .child(member.app.blurb),
                    )
                    .child(links),
            ),
    )
}

fn build_card(member: &Member) -> Div {
    shell::card()
        .child(card_head(
            "Build",
            Some(format!("{} channel", member.channel)),
        ))
        .child(
            div()
                .px_4()
                .pt_2()
                .pb_3()
                .child(kv("Version", member.version.clone()))
                .child(kv("Commit", member.commit.clone()))
                .child(kv("Channel", member.channel.clone()))
                .when_some(member.released.clone(), |card, released| {
                    card.child(kv("Released", released))
                })
                .child(kv("Runtime", member.app.runtime.to_string())),
        )
}

fn legal_card(member: &Member, on_link: LinkFn) -> Div {
    let app = member.app;
    let license = app.license;
    shell::card().child(card_head("Legal", None)).child(
        div()
            .px_4()
            .pt_2()
            .pb_3()
            .child(
                kv("License", license.to_string())
                    .debug_selector(move || format!("about-legal-license-{license}")),
            )
            .child(
                kv("Copyright", app.copyright.to_string())
                    .debug_selector(|| "about-legal-copyright".to_string()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_4()
                    .pt_2()
                    .text_size(px(fonts::font_meta()))
                    .text_color(palette::text_muted())
                    .child(format!("Shared design language {KIT_VERSION}"))
                    .child(link_row(Link::License, on_link)),
            ),
    )
}

fn card_head(title: &'static str, aside: Option<String>) -> Div {
    let mut head = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(shell::scaled(44.)))
        .px_4()
        .border_b_1()
        .border_color(palette::border_light())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(fonts::font_name()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(palette::text())
                .child(title),
        );
    if let Some(aside) = aside {
        head = head.child(
            div()
                .flex_shrink_0()
                .text_size(px(fonts::font_meta()))
                .text_color(palette::text_muted())
                .child(aside),
        );
    }
    head
}

fn kv(label: &'static str, value: String) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .min_h(px(shell::scaled(34.)))
        .child(
            div()
                .flex_shrink_0()
                .w(px(shell::scaled(112.)))
                .text_size(px(fonts::font_meta()))
                .text_color(palette::text_dim())
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(fonts::font_mono_meta()))
                .text_color(palette::text())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
}

fn link_row(link: Link, on_link: LinkFn) -> gpui::Stateful<Div> {
    let selector = format!("about-link-{}", link.key());
    div()
        .id(ElementId::Name(SharedString::from(format!(
            "about-link-btn-{}",
            link.key()
        ))))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(link.label())
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .h(px(shell::scaled(28.)))
        .cursor_pointer()
        .text_size(px(fonts::font_row_meta()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette::accent_ink())
        .hover(move |style| style.text_color(palette::text()))
        .on_click(move |event, window, cx| on_link(link, event, window, cx))
        .child(icon_data(
            link_glyph(link),
            px(fonts::icon_tiny()),
            palette::accent_ink(),
        ))
        .child(link.label())
}

fn tag(label: impl Into<SharedString>) -> Div {
    let label = label.into();
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .h(px(shell::scaled(18.)))
        .px_1p5()
        .rounded_full()
        .bg(palette::raised())
        .text_size(px(fonts::font_micro()))
        .font_weight(FontWeight::MEDIUM)
        .text_color(palette::text_muted())
        .child(label)
}

fn primary(
    id: &'static str,
    label: impl Into<SharedString>,
    on_action: ActionFn,
    action: Action,
) -> AnyElement {
    div()
        .debug_selector(move || id.to_string())
        .flex_shrink_0()
        .flex()
        .items_center()
        .child(button(
            ElementId::Name(id.into()),
            label,
            BtnKind::Primary(palette::on_accent()),
            palette::accent(),
            fonts::font_control(),
            true,
            move |event, window, cx| on_action(action, event, window, cx),
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use warpui_kit_platform::sibling::VersionInfo;

    const BUILD: Build = Build {
        version: "0.1.51",
        commit: "51c13d0",
        channel: "dev",
        released: "2026-11-16",
    };

    fn facts(version: &str, commit: &str, channel: &str) -> VersionInfo {
        VersionInfo {
            version: version.into(),
            commit: commit.into(),
            channel: channel.into(),
        }
    }

    /// Every app has a titlebar glyph, and none of them carries a literal
    /// colour: `icon_data` paints a whole document in one tint, so a literal
    /// `#rrggbb` inside the file would survive the tint and break it. The
    /// icon audit checks the shipped files too; this asserts the same rule
    /// where the bytes are chosen, so a new arm that points at the wrong file
    /// fails here rather than in a script.
    #[test]
    fn every_app_mark_has_a_single_tint_glyph() {
        for id in [
            AppId::Station,
            AppId::Agent,
            AppId::Notes,
            AppId::Flow,
            AppId::Snapit,
            AppId::Pomodoro,
            AppId::Scribe,
        ] {
            let bytes = glyph_bytes(id);
            assert!(!bytes.is_empty(), "{id:?} ships a glyph");
            let text = std::str::from_utf8(bytes).expect("a glyph is utf-8");
            assert!(text.contains("<svg"), "{id:?}'s glyph is an svg document");
            assert!(
                text.contains("currentColor"),
                "{id:?}'s glyph is tinted by the caller"
            );
            assert!(
                !text.contains('#'),
                "{id:?}'s glyph carries no literal colour, or the tint breaks"
            );
        }
    }

    /// The glyph is the mark's own drawing, not a redrawing: a single-tint
    /// file and the two-tone pair share their lead shapes' path data. Checked
    /// by bytes because a shape that drifted by a control point is invisible
    /// at 20px and permanent once five apps draw it.
    #[test]
    fn a_glyph_is_derived_from_the_apps_own_mark() {
        for id in [
            AppId::Station,
            AppId::Agent,
            AppId::Notes,
            AppId::Flow,
            AppId::Pomodoro,
            AppId::Scribe,
        ] {
            let glyph = std::str::from_utf8(glyph_bytes(id)).expect("utf-8");
            let lead = std::str::from_utf8(mark_bytes(id)).expect("utf-8");
            // the lead mark's first path or rect is the glyph's own first shape
            let shape_of = |svg: &str| {
                let start = match (svg.find("<path"), svg.find("<rect")) {
                    (Some(path), Some(rect)) => path.min(rect),
                    (Some(path), None) => path,
                    (None, Some(rect)) => rect,
                    (None, None) => return None,
                };
                let rest = &svg[start..];
                // `d=` for a path, the x/y/width/height run for a rect
                let end = rest.find("/>").or_else(|| rest.find('>'))?;
                Some(rest[..end].to_owned())
            };
            assert_eq!(
                shape_of(glyph),
                shape_of(lead),
                "{id:?}'s glyph leads with its mark's own first shape"
            );
        }
    }

    #[test]
    fn only_installed_members_are_listed() {
        let members = detect_installed_with(AppId::Station, &BUILD, |binary| match binary {
            "warp-notes" => Some(facts("0.1.4", "0b621c1", "dev")),
            _ => None,
        });
        assert_eq!(
            members.iter().map(Member::id).collect::<Vec<_>>(),
            vec![AppId::Station, AppId::Notes]
        );
        assert_eq!(members[0].version, "0.1.51");
        assert_eq!(members[0].released.as_deref(), Some("2026-11-16"));
        assert_eq!(members[1].version, "0.1.4");
        assert_eq!(members[1].commit, "0b621c1");
        assert_eq!(members[1].released, None);
    }

    /// The About screen names each app's own licence: the six GPL apps stay
    /// GPL-3.0 and Warp Scribe is MIT. `about::LICENSE` stays the GPL-3.0
    /// default existing callers compile and read against.
    #[test]
    fn every_app_reports_its_own_licence_and_copyright() {
        for id in [
            AppId::Station,
            AppId::Agent,
            AppId::Notes,
            AppId::Flow,
            AppId::Snapit,
            AppId::Pomodoro,
        ] {
            let app = app(id);
            assert_eq!(app.license, "GPL-3.0", "{id:?}");
            assert_eq!(app.copyright, COPYRIGHT, "{id:?}");
            assert_eq!(
                app.legal_line(),
                format!("{COPYRIGHT} · GPL-3.0 · kits MIT"),
                "{id:?}"
            );
        }

        let scribe = app(AppId::Scribe);
        assert_eq!(scribe.name, "Warp Scribe");
        assert_eq!(scribe.license, "MIT");
        assert_eq!(scribe.copyright, COPYRIGHT);
        assert_eq!(scribe.legal_line(), "© 2026 Engin Kirmaci · MIT · kits MIT");
        assert_eq!(LICENSE, "GPL-3.0");
    }

    /// An installed Warp Scribe joins the list after the current app when its
    /// binary answers `--version`, carrying its own MIT row.
    #[test]
    fn an_installed_scribe_is_listed_when_its_binary_answers() {
        let members = detect_installed_with(AppId::Station, &BUILD, |binary| match binary {
            "warp-scribe" => Some(facts("0.1.13", "9f3c2a1", "dev")),
            _ => None,
        });
        assert_eq!(
            members.iter().map(Member::id).collect::<Vec<_>>(),
            vec![AppId::Station, AppId::Scribe]
        );
        assert_eq!(members[1].app.name, "Warp Scribe");
        assert_eq!(members[1].version, "0.1.13");
        assert_eq!(members[1].app.license, "MIT");
    }

    #[test]
    fn a_missing_pick_falls_back_to_the_running_app() {
        let members = detect_installed_with(AppId::Station, &BUILD, |_| None);
        assert_eq!(
            selected_member(&members, AppId::Agent, AppId::Station).map(Member::id),
            Some(AppId::Station)
        );
        assert_eq!(
            members[0].version_line(),
            "Warp Station 0.1.51 (51c13d0) · dev"
        );
    }

    #[test]
    fn the_current_member_matches_the_scans_own_row() {
        let member = current_member(AppId::Agent, &BUILD);
        assert_eq!(member.app.id, AppId::Agent);
        assert_eq!(member.version, "0.1.51");
        assert_eq!(member.commit, "51c13d0");
        assert_eq!(member.channel, "dev");
        assert_eq!(member.released.as_deref(), Some("2026-11-16"));

        // the scan builds the running app's row from the same helper, so the
        // rendered first frame and the probed list cannot drift
        let scanned = detect_installed_with(AppId::Agent, &BUILD, |_| None);
        assert_eq!(scanned[0].version_line(), member.version_line());
    }
}
