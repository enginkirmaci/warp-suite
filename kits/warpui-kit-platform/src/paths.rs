//! The suite's per-user layout: one `~/.warp` tree holds every app's own
//! data — settings, caches, logs — plus the shared text size and the SnapIt
//! settings. The notes store is user content rather than app data, so it
//! lives in `~/notes`:
//!
//! ```text
//! ~/.warp/
//! ├── ui.json      the shared text size and palette (warpui-kit-core owns it)
//! ├── logs/        every app's daily rolling log, kept for 30 days
//! ├── station/     warp-station: settings, repo and model caches, prompts
//! ├── agent/       warp-agent: settings, chat state, the door endpoint
//! ├── notes/       warp-notes: its own settings
//! ├── pomodoro/    warp-pomodoro: its settings, history and live snapshot
//! └── snapit/      the SnapIt settings and layouts Warp Station reads
//! ~/notes/         the notes store, one folder per repository
//! ```
//!
//! These paths are current-only; an app reads and writes only its own folder
//! and never adopts an older location.

use std::path::PathBuf;

/// `$HOME` on unix; `USERPROFILE` first on Windows — a POSIX-style `$HOME`
/// leaked from a Git Bash parent shell is not a valid Win32 path.
pub fn home() -> PathBuf {
    let keys: [&str; 2] = if cfg!(windows) {
        ["USERPROFILE", "HOME"]
    } else {
        ["HOME", "USERPROFILE"]
    };
    keys.iter()
        .find_map(|key| std::env::var_os(key).filter(|value| !value.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The suite's data root, `~/.warp`, shared by every app.
pub fn suite_root() -> PathBuf {
    home().join(".warp")
}

/// One app's own folder inside the suite root, e.g. `~/.warp/agent`.
pub fn app_dir(app: &str) -> PathBuf {
    suite_root().join(app)
}

/// The one logs folder, `~/.warp/logs`; the apps' file prefixes keep their
/// daily files apart, each retained for 30 days.
pub fn logs_dir() -> PathBuf {
    suite_root().join("logs")
}

/// The notes store, `~/notes` — user content, not app data.
pub fn notes_store_root() -> PathBuf {
    home().join("notes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_hangs_off_the_home_suite_root() {
        assert_eq!(app_dir("agent"), suite_root().join("agent"));
        assert_eq!(logs_dir(), suite_root().join("logs"));
        assert_eq!(notes_store_root(), home().join("notes"));
    }
}
