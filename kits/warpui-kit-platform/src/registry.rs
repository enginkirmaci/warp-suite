//! The suite's active app map, `~/.warp/apps.json`.
//!
//! One versioned file names where each suite app's executable is. The file is
//! written only by the `warp-installer` engine (installers and dev scripts call
//! it), and read by apps through [`resolve`]. No app scans `PATH` or its own
//! directory for a sibling: the registry is the one source of truth.

use crate::io;
use anyhow::{Context, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The only schema this build reads or writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The binary stems of the suite apps, in the suite's app-table order. The
/// registry is keyed by these ids; a new app adds its stem here.
pub const SUITE_APPS: &[&str] = &[
    "warp-station",
    "warp-agent",
    "warp-flow",
    "warp-notes",
    "warp-pomodoro",
    "warp-snapit",
    "warp-scribe",
];

/// The on-disk document. `apps` maps a suite app id to the absolute executable
/// path the active install recorded for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppsFile {
    pub schema_version: u32,
    pub apps: BTreeMap<String, PathBuf>,
}

impl Default for AppsFile {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            apps: BTreeMap::new(),
        }
    }
}

impl AppsFile {
    /// The executable this file names for `app`, only when it still exists and
    /// is executable. A stale entry resolves to `None`, never to a fallback.
    pub fn path(&self, app: &str) -> Option<PathBuf> {
        self.apps
            .get(app)
            .filter(|path| is_executable(path))
            .cloned()
    }

    /// Record or replace one app's path.
    pub fn set(&mut self, app: &str, path: impl Into<PathBuf>) {
        self.apps.insert(app.to_string(), path.into());
    }

    /// Drop one app's entry, if present.
    pub fn remove(&mut self, app: &str) -> bool {
        self.apps.remove(app).is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }
}

/// The registry file inside the suite's per-user tree.
pub fn file() -> PathBuf {
    crate::paths::suite_root().join("apps.json")
}

/// Whether `app` is one of the suite's own binaries.
pub fn is_suite_app(app: &str) -> bool {
    SUITE_APPS.contains(&app)
}

/// Whether `path` is an executable file on this platform. Unix checks the
/// executable bits; Windows has no such bit, so an existing file is enough.
pub fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Read one registry document. A missing file is the empty current registry;
/// an unreadable, malformed or wrong-version file is an error.
pub fn read_at(path: &Path) -> anyhow::Result<AppsFile> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(AppsFile::default()),
        Err(err) => return Err(err).with_context(|| format!("read {}", path.display())),
    };
    let file: AppsFile = serde_json::from_str(&text)
        .with_context(|| format!("parse {} as an app registry", path.display()))?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(anyhow!(
            "{} has schema_version {}, not the current {SCHEMA_VERSION}",
            path.display(),
            file.schema_version
        ));
    }
    Ok(file)
}

/// Replace one registry document atomically. The schema version is always the
/// current one; the helper is the only caller.
pub fn write_at(path: &Path, file: &AppsFile) -> anyhow::Result<()> {
    let mut file = file.clone();
    file.schema_version = SCHEMA_VERSION;
    io::write_json(path, &file).with_context(|| format!("write {}", path.display()))
}

/// Read the active registry.
pub fn load() -> anyhow::Result<AppsFile> {
    read_at(&file())
}

/// Write the active registry.
pub fn save(registry: &AppsFile) -> anyhow::Result<()> {
    write_at(&file(), registry)
}

/// Resolve `app` from the active registry. Missing or invalid files and stale
/// paths all read as `None`; callers show a repair message, never a fallback.
pub fn resolve(app: &str) -> Option<PathBuf> {
    load().ok()?.path(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn executable(path: &Path) {
        std::fs::write(path, b"fake executable").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            std::fs::set_permissions(path, permissions).expect("chmod");
        }
    }

    #[test]
    fn a_missing_file_is_the_empty_current_registry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = read_at(&dir.path().join("apps.json")).expect("missing reads empty");
        assert_eq!(file, AppsFile::default());
        assert!(file.is_empty());
    }

    #[test]
    fn round_trip_resolves_only_executable_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry = dir.path().join("apps.json");
        let agent = dir.path().join("warp-agent");
        executable(&agent);

        let mut file = AppsFile::default();
        file.set("warp-agent", &agent);
        file.set("warp-notes", dir.path().join("missing-warp-notes"));
        write_at(&registry, &file).expect("write");

        let read = read_at(&registry).expect("read");
        assert_eq!(read.schema_version, SCHEMA_VERSION);
        assert_eq!(read.path("warp-agent"), Some(agent));
        assert_eq!(read.path("warp-notes"), None, "a stale path never resolves");
        assert_eq!(
            read.path("warp-station"),
            None,
            "an absent app never resolves"
        );
    }

    #[test]
    fn a_file_that_is_not_executable_does_not_resolve() {
        let dir = tempfile::tempdir().expect("tempdir");
        let agent = dir.path().join("warp-agent");
        std::fs::write(&agent, b"not executable").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = std::fs::metadata(&agent).expect("metadata").permissions();
            permissions.set_mode(0o644);
            std::fs::set_permissions(&agent, permissions).expect("chmod");
        }

        let mut file = AppsFile::default();
        file.set("warp-agent", &agent);
        assert_eq!(file.path("warp-agent"), None);
    }

    #[test]
    fn wrong_and_missing_schema_versions_are_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry = dir.path().join("apps.json");
        std::fs::write(&registry, r#"{"schema_version": 0, "apps": {}}"#).expect("write");
        let error = read_at(&registry).expect_err("wrong version").to_string();
        assert!(error.contains("schema_version 0"), "{error}");

        std::fs::write(&registry, r#"{"apps": {}}"#).expect("write");
        assert!(
            read_at(&registry).is_err(),
            "an unversioned file is rejected"
        );
    }

    #[test]
    fn writing_always_uses_the_current_schema_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry = dir.path().join("apps.json");
        let file = AppsFile {
            schema_version: 0,
            apps: BTreeMap::new(),
        };
        write_at(&registry, &file).expect("write");
        let text = std::fs::read_to_string(&registry).expect("read");
        assert!(text.contains("\"schema_version\": 1"), "{text}");
    }
}
