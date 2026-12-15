//! The About screen: the installed member table, the clipboard line, and the two panes
//! the shell expects. The apps host the same content, so this is where the
//! shape is measured.

use gpui::{Context, IntoElement, Render, TestAppContext, Window, div, prelude::*, px, size};
use warpui_kit_core::about::{self, AppId, Build, Link, Member};

const BUILD: Build = Build {
    version: "0.1.0",
    commit: "1b7d006",
    channel: "dev",
    released: "2026-11-10",
};

#[test]
fn the_windows_copyright_matches_the_legal_card() {
    assert_eq!(warpui_kit_build::COPYRIGHT, about::COPYRIGHT);
}

struct Page {
    selected: AppId,
    current: AppId,
    members: Vec<Member>,
}

impl Page {
    fn new(selected: AppId, current: AppId) -> Self {
        Self {
            selected,
            current,
            members: all_members(),
        }
    }
}

fn member(app: AppId, version: &str, commit: &str, released: Option<&str>) -> Member {
    Member {
        app: *about::app(app),
        version: version.into(),
        commit: commit.into(),
        channel: "dev".into(),
        released: released.map(str::to_string),
    }
}

fn all_members() -> Vec<Member> {
    vec![
        member(AppId::Station, "0.1.0", "1b7d006", Some("2026-11-10")),
        member(AppId::Agent, "0.1.4", "c0b868a", None),
        member(AppId::Notes, "0.1.4", "ca22cdd", None),
        member(AppId::Flow, "0.1.0", "f10a4ce", None),
        member(AppId::Snapit, "0.1.4", "2b7f3c5", None),
        member(AppId::Pomodoro, "0.2.5", "2ec12a8", None),
        member(AppId::Scribe, "0.1.13", "9f3c2a1", None),
    ]
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .debug_selector(|| "about-root".to_string())
            .child(
                warpui_kit_core::shell::stage().child(
                    warpui_kit_core::shell::panes()
                        .child(about::list(
                            432.,
                            self.selected,
                            self.current,
                            &self.members,
                            |_, _, _, _| {},
                        ))
                        .child(about::detail(
                            self.selected,
                            self.current,
                            &self.members,
                            "Open controls",
                            |_, _, _, _| {},
                            |_, _, _, _| {},
                        )),
                ),
            )
    }
}

struct ScribeBrand;

impl Render for ScribeBrand {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                about::brand_tile(AppId::Scribe, 56., 32.)
                    .debug_selector(|| "scribe-tile".to_string()),
            )
            .child(
                about::glyph(
                    AppId::Scribe,
                    px(20.),
                    warpui_kit_core::palette::accent_ink(),
                )
                .debug_selector(|| "scribe-glyph".to_string()),
            )
    }
}

#[test]
fn the_clipboard_line_is_one_line() {
    let station = about::app(AppId::Station);
    assert_eq!(
        BUILD.version_line(station),
        "Warp Station 0.1.0 (1b7d006) · dev"
    );
    assert_eq!(
        member(AppId::Station, "0.1.0", "1b7d006", Some("2026-11-10")).version_line(),
        "Warp Station 0.1.0 (1b7d006) · dev"
    );
    assert_eq!(
        member(AppId::Notes, "0.1.4", "ca22cdd", None).version_line(),
        "Warp Notes 0.1.4 (ca22cdd) · dev"
    );
    assert_eq!(
        member(AppId::Scribe, "0.1.13", "9f3c2a1", None).version_line(),
        "Warp Scribe 0.1.13 (9f3c2a1) · dev"
    );
}

#[test]
fn the_suite_is_the_seven_members_in_order() {
    let ids: Vec<AppId> = about::SUITE.iter().map(|app| app.id).collect();
    assert_eq!(
        ids,
        vec![
            AppId::Station,
            AppId::Agent,
            AppId::Notes,
            AppId::Flow,
            AppId::Snapit,
            AppId::Pomodoro,
            AppId::Scribe
        ]
    );
    let keys: Vec<&str> = about::SUITE.iter().map(|app| app.key()).collect();
    assert_eq!(
        keys,
        vec![
            "station", "agent", "notes", "flow", "snapit", "pomodoro", "scribe"
        ]
    );
    // Flow is a window of its own, and its license lives in its repository.
    let flow = about::app(AppId::Flow);
    assert_eq!(flow.short, "Flow");
    assert_eq!(flow.role, "Workflow engine");
    assert_eq!(flow.binary, "warp-flow");
    assert_eq!(flow.repo, "https://github.com/enginkirmaci/warp-flow");
    assert_eq!(flow.runtime, "Rust · GPUI");
    assert!(!flow.hosted);
    // SnapIt is the headless one: hosted, and its license lives in its own app.
    let snapit = about::app(AppId::Snapit);
    assert!(snapit.hosted);
    assert_eq!(snapit.repo, "https://github.com/enginkirmaci/warp-snapit");
    // Warp Scribe is the MIT dictation app: its row names its own binary,
    // repository, runtime and licence.
    let scribe = about::app(AppId::Scribe);
    assert_eq!(scribe.name, "Warp Scribe");
    assert_eq!(scribe.short, "Scribe");
    assert_eq!(scribe.role, "Live dictation");
    assert!(!scribe.blurb.is_empty());
    assert_eq!(scribe.runtime, "Rust · GPUI");
    assert_eq!(scribe.binary, "warp-scribe");
    assert_eq!(scribe.repo, "https://github.com/enginkirmaci/warp-scribe");
    assert!(!scribe.hosted);
    assert_eq!(scribe.license, "MIT");
    // The suite links come from the kit's repository; a license links into the
    // app's own repository, where its LICENSE lives.
    assert!(about::repository().contains("github.com"));
    assert_eq!(
        Link::License.url(about::app(AppId::Notes)),
        "https://github.com/enginkirmaci/warp-notes/blob/main/LICENSE"
    );
    assert!(
        Link::Repository
            .url(about::app(AppId::Notes))
            .contains("github.com")
    );
    assert_eq!(
        Link::License.url(scribe),
        "https://github.com/enginkirmaci/warp-scribe/blob/main/LICENSE"
    );
}

/// The legal labels follow the selected member: the six GPL apps still show
/// GPL-3.0, while Warp Scribe shows MIT in both the Legal card and the list
/// colophon. The fake Build stamps the row the render path sees.
#[test]
fn the_suite_keeps_each_apps_own_licence() {
    assert_eq!(about::LICENSE, "GPL-3.0");
    for id in [
        AppId::Station,
        AppId::Agent,
        AppId::Notes,
        AppId::Flow,
        AppId::Snapit,
        AppId::Pomodoro,
    ] {
        let app = about::app(id);
        assert_eq!(app.license, "GPL-3.0", "{id:?}");
        assert_eq!(app.copyright, about::COPYRIGHT, "{id:?}");
        assert_eq!(
            app.legal_line(),
            format!("{} · GPL-3.0 · kits MIT", about::COPYRIGHT),
            "{id:?}"
        );
    }

    let scribe = about::current_member(AppId::Scribe, &BUILD);
    assert_eq!(scribe.version_line(), "Warp Scribe 0.1.0 (1b7d006) · dev");
    assert_eq!(scribe.app.license, "MIT");
    assert_eq!(scribe.app.copyright, about::COPYRIGHT);
    assert_eq!(
        scribe.app.legal_line(),
        "© 2026 Engin Kirmaci · MIT · kits MIT"
    );

    let notes = about::current_member(AppId::Notes, &BUILD);
    assert_eq!(notes.app.license, "GPL-3.0");
    assert_eq!(
        notes.app.legal_line(),
        "© 2026 Engin Kirmaci · GPL-3.0 · kits MIT"
    );
}

#[gpui_kit::gpui::test]
fn warp_scribe_about_shows_mit_not_gpl(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let members = vec![
        about::current_member(AppId::Station, &BUILD),
        about::current_member(AppId::Notes, &BUILD),
        about::current_member(AppId::Scribe, &BUILD),
    ];
    let (_root, cx) = cx.add_window_view(|_, _| Page {
        selected: AppId::Scribe,
        current: AppId::Scribe,
        members,
    });
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.debug_bounds("about-row-scribe").expect("scribe row");
    cx.debug_bounds("about-legal-license-MIT")
        .expect("the Legal card names MIT");
    cx.debug_bounds("about-legal-copyright")
        .expect("the Legal card names the copyright");
    cx.debug_bounds("about-note-license-MIT")
        .expect("the colophon names MIT");
    assert!(
        cx.debug_bounds("about-legal-license-GPL-3.0").is_none(),
        "Warp Scribe's Legal card must not say GPL-3.0"
    );
    assert!(
        cx.debug_bounds("about-note-license-GPL-3.0").is_none(),
        "Warp Scribe's colophon must not say GPL-3.0"
    );
}

#[gpui_kit::gpui::test]
fn gpl_apps_still_show_gpl_3_0(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let members = vec![
        about::current_member(AppId::Station, &BUILD),
        about::current_member(AppId::Notes, &BUILD),
        about::current_member(AppId::Scribe, &BUILD),
    ];
    let (_root, cx) = cx.add_window_view(|_, _| Page {
        selected: AppId::Notes,
        current: AppId::Station,
        members,
    });
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.debug_bounds("about-row-notes").expect("notes row");
    cx.debug_bounds("about-legal-license-GPL-3.0")
        .expect("the Legal card names GPL-3.0");
    cx.debug_bounds("about-legal-copyright")
        .expect("the Legal card names the copyright");
    cx.debug_bounds("about-note-license-GPL-3.0")
        .expect("the colophon names GPL-3.0");
    assert!(
        cx.debug_bounds("about-legal-license-MIT").is_none(),
        "a GPL app's Legal card must not say MIT"
    );
}

#[gpui_kit::gpui::test]
fn warp_scribe_mark_and_glyph_render(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| ScribeBrand);
    cx.simulate_resize(size(px(400.), px(300.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let tile = cx.debug_bounds("scribe-tile").expect("scribe mark tile");
    assert_eq!(tile.size.width, tile.size.height, "the mark tile is square");
    let glyph = cx.debug_bounds("scribe-glyph").expect("scribe glyph");
    assert!(glyph.size.width > px(0.), "the glyph lays out");
}

#[gpui_kit::gpui::test]
fn the_two_panes_split_the_window(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page::new(AppId::Station, AppId::Station));
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let root = cx.debug_bounds("about-root").expect("root");
    let list = cx.debug_bounds("about-list").expect("list");
    let detail = cx.debug_bounds("about-detail").expect("detail");
    assert_eq!(list.size.width, px(432.));
    assert_eq!(detail.origin.x, list.origin.x + list.size.width);
    assert_eq!(
        detail.size.width,
        root.size.width - list.size.width,
        "the detail takes what the list leaves"
    );
}

#[gpui_kit::gpui::test]
fn every_member_has_a_row_and_the_current_app_is_the_primary(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page::new(AppId::Station, AppId::Station));
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    for key in [
        "about-row-station",
        "about-row-agent",
        "about-row-notes",
        "about-row-flow",
        "about-row-snapit",
        "about-row-pomodoro",
        "about-row-scribe",
    ] {
        cx.debug_bounds(key).expect(key);
    }
    // The current app owns one filled primary and the copy verb.
    cx.debug_bounds("about-primary").expect("primary");
    cx.debug_bounds("about-copy-version").expect("copy version");
}

#[gpui_kit::gpui::test]
fn only_installed_members_have_rows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page {
        selected: AppId::Station,
        current: AppId::Station,
        members: vec![
            member(AppId::Station, "0.1.0", "1b7d006", Some("2026-11-10")),
            member(AppId::Notes, "0.1.4", "ca22cdd", None),
        ],
    });
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    cx.debug_bounds("about-row-station").expect("station row");
    cx.debug_bounds("about-row-notes").expect("notes row");
    cx.debug_bounds("about-version-station")
        .expect("station version");
    cx.debug_bounds("about-version-notes")
        .expect("notes version");
    for key in [
        "about-row-agent",
        "about-row-flow",
        "about-row-snapit",
        "about-row-pomodoro",
        "about-row-scribe",
    ] {
        assert!(
            cx.debug_bounds(key).is_none(),
            "{key} is not installed and must not render"
        );
    }
    for key in [
        "about-version-agent",
        "about-version-flow",
        "about-version-snapit",
        "about-version-pomodoro",
        "about-version-scribe",
    ] {
        assert!(
            cx.debug_bounds(key).is_none(),
            "{key} belongs to an app that is not installed"
        );
    }
}

/// The head's two verbs are one control shape: a filled primary and the quiet
/// chip share the control height and sit on one baseline, so the fill is the
/// only thing that tells them apart (a heavier label made the primary read as
/// a bigger button).
#[gpui_kit::gpui::test]
fn the_head_actions_are_one_control_size(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page::new(AppId::Station, AppId::Station));
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let primary = cx.debug_bounds("about-primary").expect("primary");
    let copy = cx.debug_bounds("about-copy-version").expect("copy version");
    assert_eq!(
        primary.size.height, copy.size.height,
        "the head's actions are one control height"
    );
    assert_eq!(
        primary.origin.y, copy.origin.y,
        "the head's actions sit on one baseline"
    );
}

#[gpui_kit::gpui::test]
fn snap_it_has_no_primary_on_linux(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page::new(AppId::Snapit, AppId::Station));
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    // The row stays (the family is discoverable), the launch verb does not:
    // there is nothing on Linux for it to start.
    cx.debug_bounds("about-row-snapit").expect("snapit row");
    if cfg!(windows) {
        cx.debug_bounds("about-primary").expect("open controls");
    } else {
        assert!(
            cx.debug_bounds("about-primary").is_none(),
            "SnapIt must not offer a launch on Linux"
        );
    }
    // A sibling's About still offers Copy version.
    cx.debug_bounds("about-copy-version").expect("copy version");
}

#[gpui_kit::gpui::test]
fn the_colophon_follows_the_rows(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_root, cx) = cx.add_window_view(|_, _| Page::new(AppId::Station, AppId::Station));
    cx.simulate_resize(size(px(1280.), px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));

    let last_row = cx.debug_bounds("about-row-scribe").expect("the last row");
    let note = cx.debug_bounds("about-note").expect("the colophon");
    let list = cx.debug_bounds("about-list").expect("the list");
    let row_bottom = last_row.origin.y + last_row.size.height;
    assert!(
        note.origin.y >= row_bottom,
        "the note sits under the rows: row bottom {row_bottom:?}, note {:?}",
        note.origin.y
    );
    assert!(
        note.origin.y < row_bottom + px(80.),
        "the note follows the rows instead of the pane's foot: row bottom {row_bottom:?}, note {:?}",
        note.origin.y
    );
    assert!(
        note.origin.y < list.origin.y + list.size.height - px(100.),
        "the note is not pinned to the bottom of a short list"
    );
}
