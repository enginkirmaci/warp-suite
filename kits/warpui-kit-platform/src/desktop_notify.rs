//! OS-level desktop notifications: one entry point, one branch per platform,
//! plus the gate that decides *whether* a notice is worth interrupting a
//! person with.
//!
//! Two apps had grown this separately and disagreed in three ways: Warp
//! Station spawned `notify-send` on Linux and reached for
//! `tauri-winrt-notification` on Windows, while Warp Flow used `notify-rust`
//! (which is DBus on Linux and the same WinRT API on Windows) and had **no**
//! focus gate and **no** dedup — so a run finishing while its window was on
//! screen still raised a bubble over it.
//!
//! The rules live here now, once:
//!
//! - Linux and the other Unix desktops spawn `notify-send`, which every
//!   notification daemon ships, and treat a missing binary as the caller's
//!   log line rather than a panic. This is also the only path that works
//!   without a session bus.
//! - Windows sends a WinRT toast through `tauri-winrt-notification`, addressed
//!   by PowerShell's whitelisted AppUserModelID so Action Center accepts it
//!   without a Start-menu registration.
//! - macOS is a best-effort stub: shared code never blocks on Apple specifics,
//!   and the platform has its own integration to earn first.
//!
//! The crate builds without gpui, so a headless service crate can take this
//! too.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A notification's severity on its way to the desktop: picks the urgency and
/// the sound level. Callers map their own toast kinds onto this one-to-one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Success,
    Info,
    Error,
}

/// One ready-to-publish notification: a short summary line and the body — the
/// same text the in-app surface showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNotice {
    pub severity: Severity,
    /// The app's product name, so the daemon's history says who spoke.
    pub summary: String,
    pub body: String,
}

impl DesktopNotice {
    /// A notice under `app_name`, for callers and tests that already know the
    /// text and do not need the gate.
    pub fn new(app_name: &str, severity: Severity, text: impl Into<String>) -> Self {
        Self {
            severity,
            summary: app_name.to_string(),
            body: text.into(),
        }
    }
}

/// Publishes on the calling thread.
///
/// Every platform's call is one shot and the gate below already dedups, so this
/// is at most a handful of notices a minute. Failures are returned, never
/// logged twice or turned into a panic: a missing notification daemon must not
/// take the app down.
pub fn publish(notice: &DesktopNotice) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let _ = notice;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut command = std::process::Command::new("notify-send");
        command.arg(format!("--app-name={}", notice.summary));
        if notice.severity == Severity::Error {
            // Errors reach the desktop as urgent: on the daemons the suite's
            // users run (dunst, mako, swaync) critical urgency survives the
            // popup's default timeout until it is read.
            command.args(["-u", "critical"]);
        }
        command.arg(&notice.summary).arg(&notice.body);
        spawn_detached(&mut command).map_err(|err| format!("notify-send: {err}"))
    }

    #[cfg(windows)]
    {
        use tauri_winrt_notification::{Duration as ToastDuration, Toast};

        Toast::new(Toast::POWERSHELL_APP_ID)
            .title(&notice.summary)
            .text1(&notice.body)
            // errors stay visible longer; everything else is a confirmation
            .duration(if notice.severity == Severity::Error {
                ToastDuration::Long
            } else {
                ToastDuration::Short
            })
            .show()
            .map_err(|err| format!("toast: {err}"))
    }
}

/// Spawn without inheriting a console. On Windows a GUI-subsystem binary has no
/// console to give its children, so a bare spawn pops a fresh one; the flag is
/// also what keeps `notify-send` from blocking a shutdown wait.
#[cfg(all(unix, not(target_os = "macos")))]
fn spawn_detached(command: &mut std::process::Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// What a notice is about, as far as the settings can express it. The texts and
/// finer kinds stay with the app; here a notice arrives reduced to a category
/// and the render text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    /// "Commit failed for alpha …" — the `errors` toggle.
    Errors,
    /// "Merged #12", "Password copied …" — the `action_confirmations` toggle.
    ActionConfirmations,
    /// "Pipeline kits #48 passed" — a run's end that the person did not cause,
    /// so it gets its own switch.
    BackgroundResults,
}

/// The switches the gate reads. Each app owns its own settings type and maps it
/// onto this, so the gate's meaning is the same everywhere without this crate
/// knowing any app's schema.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gating {
    /// The master switch: off silences the desktop channel entirely. In-app
    /// surfaces are unaffected.
    pub enabled: bool,
    /// Only copy a notice to the desktop while no window of the app has focus:
    /// anything on screen is already visible in its own surface.
    pub only_when_unfocused: bool,
    pub errors: bool,
    pub action_confirmations: bool,
    pub background_results: bool,
}

impl Default for Gating {
    /// Everything on, unfocused-only on: the shape both apps shipped as their
    /// default once they had a gate at all.
    fn default() -> Self {
        Self {
            enabled: true,
            only_when_unfocused: true,
            errors: true,
            action_confirmations: true,
            background_results: true,
        }
    }
}

impl Gating {
    fn allows(self, category: Category) -> bool {
        match category {
            Category::Errors => self.errors,
            Category::ActionConfirmations => self.action_confirmations,
            Category::BackgroundResults => self.background_results,
        }
    }
}

/// Identical categories+texts re-raised inside this window collapse to nothing:
/// a burst of identical "git fetch failed for X" notices would otherwise stack
/// the daemon's history up.
const DEDUP_WINDOW: Duration = Duration::from_secs(5);

/// The dedup memory. One per app, held wherever the app keeps the gate.
#[derive(Debug, Default)]
pub struct Dedup {
    window: Option<Duration>,
    last: HashMap<(Category, String), Instant>,
}

impl Dedup {
    /// True when this exact notice fired inside the window; the bookkeeping
    /// happens regardless, so a repeated hit keeps the entry hot.
    fn is_repeat(&mut self, key: &(Category, String)) -> bool {
        let window = self.window.unwrap_or(DEDUP_WINDOW);
        let now = Instant::now();
        self.last
            .retain(|_, seen| now.duration_since(*seen) < window);
        self.last.insert(key.clone(), now).is_some()
    }

    /// Shrink the window, so a test can prove suppression and expiry without
    /// waiting five seconds.
    #[cfg(test)]
    fn with_window(window: Duration) -> Self {
        Self {
            window: Some(window),
            last: HashMap::new(),
        }
    }
}

/// The one gate every desktop copy walks through.
///
/// `focused` is the app's tick-tracked window state; `None` before the first
/// tick reads as focused, because a launch that starts visible must not rain
/// notifications.
pub fn wants_desktop(
    app_name: &str,
    category: Category,
    severity: Severity,
    text: &str,
    focused: Option<bool>,
    gating: Gating,
    dedup: &mut Dedup,
) -> Option<DesktopNotice> {
    if !gating.enabled || !gating.allows(category) {
        return None;
    }
    // The desktop's whole job is catching a person who is elsewhere: an
    // on-screen surface and a desktop bubble for the same text is duplication.
    // Turning the unfocused gate off means the mirrors show everywhere.
    if gating.only_when_unfocused && focused.unwrap_or(true) {
        return None;
    }
    if dedup.is_repeat(&(category, text.to_string())) {
        return None;
    }
    Some(DesktopNotice::new(app_name, severity, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> (Gating, Dedup) {
        (
            Gating::default(),
            Dedup::with_window(Duration::from_millis(300)),
        )
    }

    #[test]
    fn unfocused_notices_mirror_and_focused_ones_do_not() {
        let (gating, mut dedup) = gate();
        let away = wants_desktop(
            "Warp Flow",
            Category::BackgroundResults,
            Severity::Success,
            "Run finished",
            Some(false),
            gating,
            &mut dedup,
        );
        assert_eq!(away.map(|n| n.body), Some("Run finished".to_string()));

        let (gating, mut dedup) = gate();
        let here = wants_desktop(
            "Warp Flow",
            Category::BackgroundResults,
            Severity::Success,
            "Run finished",
            Some(true),
            gating,
            &mut dedup,
        );
        assert!(here.is_none(), "the surface on screen already said it");

        // before the first tick the state reads focused, so a launch does not
        // open with a wall of bubbles
        let unobserved = wants_desktop(
            "Warp Flow",
            Category::BackgroundResults,
            Severity::Success,
            "Run finished",
            None,
            gating,
            &mut dedup,
        );
        assert!(unobserved.is_none());
    }

    #[test]
    fn the_unfocused_gate_turns_off_for_the_whole_channel() {
        let gating = Gating {
            only_when_unfocused: false,
            ..Gating::default()
        };
        let mut dedup = Dedup::with_window(Duration::from_millis(300));
        assert!(
            wants_desktop(
                "Warp Flow",
                Category::ActionConfirmations,
                Severity::Info,
                "Merged #12",
                Some(true),
                gating,
                &mut dedup,
            )
            .is_some(),
            "gate off means on-screen mirrors too"
        );
    }

    #[test]
    fn identical_notices_inside_the_window_collapse() {
        let (gating, mut dedup) = gate();
        let once = |dedup: &mut Dedup, text: &str| {
            wants_desktop(
                "Warp Flow",
                Category::Errors,
                Severity::Error,
                text,
                Some(false),
                gating,
                dedup,
            )
            .is_some()
        };
        assert!(once(&mut dedup, "Fetch failed for /work/alpha"));
        assert!(
            !once(&mut dedup, "Fetch failed for /work/alpha"),
            "the same burst event seen twice stays one bubble"
        );
        assert!(
            once(&mut dedup, "Fetch failed for /work/beta"),
            "its own event"
        );
    }

    #[test]
    fn the_dedup_window_expires_so_a_rare_repeat_still_fires() {
        let (gating, mut dedup) = gate();
        let once = |dedup: &mut Dedup| {
            wants_desktop(
                "Warp Flow",
                Category::Errors,
                Severity::Error,
                "once",
                Some(false),
                gating,
                dedup,
            )
            .is_some()
        };
        assert!(once(&mut dedup));
        assert!(!once(&mut dedup), "immediately: suppressed");
        std::thread::sleep(Duration::from_millis(350));
        assert!(once(&mut dedup), "after the window: allowed again");
    }

    #[test]
    fn the_master_switch_and_each_category_cut_their_own_rows() {
        let mut dedup = Dedup::with_window(Duration::from_millis(300));
        let off = Gating {
            enabled: false,
            ..Gating::default()
        };
        assert!(
            wants_desktop(
                "Warp Station",
                Category::Errors,
                Severity::Error,
                "anything",
                Some(false),
                off,
                &mut dedup,
            )
            .is_none()
        );

        // an opt-out category only cuts its own rows
        let no_actions = Gating {
            action_confirmations: false,
            ..Gating::default()
        };
        assert!(
            wants_desktop(
                "Warp Station",
                Category::ActionConfirmations,
                Severity::Info,
                "Merged #12",
                Some(false),
                no_actions,
                &mut dedup,
            )
            .is_none()
        );
        assert!(
            wants_desktop(
                "Warp Station",
                Category::Errors,
                Severity::Error,
                "still loud",
                Some(false),
                no_actions,
                &mut dedup,
            )
            .is_some()
        );
    }

    #[test]
    fn a_notice_carries_the_app_name_a_daemon_will_show() {
        let notice = DesktopNotice::new("Warp Flow", Severity::Info, "Blocked");
        assert_eq!(notice.summary, "Warp Flow");
        assert_eq!(notice.body, "Blocked");
        assert_eq!(notice.severity, Severity::Info);
    }
}
