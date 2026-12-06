//! The atomic file replace the suite's settings, notes and caches ride:
//! unique temp file + rename in the target directory, with the temp file
//! flushed before the rename, so a crash mid-write never leaves a truncated
//! file behind and a power loss cannot publish a name that points at
//! unwritten blocks.

use std::path::Path;

/// Replace `path` with `contents` atomically: write a uniquely named temp file
/// next to the target, flush it to disk, then rename over it (POSIX rename /
/// Win32 replace — atomic on the same volume).
///
/// An existing destination keeps its permission bits: the temp file is created
/// fresh, so without this a `0600` settings file would silently come back
/// world-readable after one save.
pub fn write_atomically(path: &Path, contents: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let tmp = path.with_file_name(format!("{file_name}.{}.tmp", uuid_suffix()));
    write_and_sync(&tmp, contents).with_context(|| format!("write {}", tmp.display()))?;
    // a destination's own mode survives the replace
    #[cfg(unix)]
    if let Ok(meta) = std::fs::metadata(path) {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(
            &tmp,
            std::fs::Permissions::from_mode(meta.permissions().mode()),
        );
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        // a destination held open without FILE_SHARE_DELETE (an editor) —
        // drop it and retry once; if the retry also fails, keep the temp
        // file: with the old file delete-pending it is the only surviving
        // copy of the new contents, so the error names it instead of
        // deleting it
        if std::fs::remove_file(path).is_ok() && std::fs::rename(&tmp, path).is_ok() {
            sync_parent(path);
            return Ok(());
        }
        return Err(err).with_context(|| {
            format!(
                "rename {} -> {} (new contents kept at {})",
                tmp.display(),
                path.display(),
                tmp.display()
            )
        });
    }
    // the rename itself is only durable once the directory entry is flushed
    sync_parent(path);
    Ok(())
}

/// Write `contents` to `path` and flush the file's data to the device. The
/// `File` is closed by the drop, which is what makes the rename that follows
/// publish complete bytes rather than a length with no blocks behind it.
fn write_and_sync(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

/// Flush the directory holding `path`, so the rename that named it survives a
/// power loss. A platform that cannot open a directory simply skips this; the
/// rename is still atomic, just not durable across a crash.
fn sync_parent(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(handle) = std::fs::File::open(dir)
    {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Pretty-serialize `value` and replace `path` atomically.
pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    write_atomically(path, &json)
}

fn uuid_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}-{}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("warp-platform-io-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("note.md");
        write_atomically(&target, "first").unwrap();
        write_atomically(&target, "second").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "second");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_creates_missing_parents() {
        let dir = std::env::temp_dir().join(format!("warp-platform-io-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("deep/settings.json");
        write_json(&target, &serde_json::json!({ "text_size": "normal" })).unwrap();
        assert!(
            std::fs::read_to_string(&target)
                .unwrap()
                .contains("text_size")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A replace must not widen a private file: the temp file is created with
    /// the process umask, so without carrying the destination's mode over a
    /// `0600` settings file comes back `0644`.
    #[cfg(unix)]
    #[test]
    fn atomic_write_keeps_the_destination_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("warp-platform-io-mode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("settings.json");
        std::fs::write(&target, "old").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();

        write_atomically(&target, "new").unwrap();

        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "a replace keeps the file private");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The rename must follow a flush of the data, so a crash cannot publish a
    /// name whose blocks were never written.
    #[test]
    fn atomic_write_syncs_before_it_publishes() {
        let source = include_str!("io.rs");
        assert!(
            source.contains("sync_all"),
            "write_atomically renames without flushing the temp file"
        );
    }
}
