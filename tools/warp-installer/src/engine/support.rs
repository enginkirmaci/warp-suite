//! Small shared helpers for the delivery engine: process output, hashing,
//! file copying and path handling.

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The platform name written into the channel manifest and artifact tags.
pub fn host_platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "linux-x64"
    }
}

pub fn is_windows() -> bool {
    cfg!(windows)
}

pub fn exe_suffix() -> &'static str {
    if cfg!(windows) { ".exe" } else { "" }
}

/// Resolve a path for commands and generated config without the Windows
/// verbatim (`\\?\`) prefix. Git and Cargo accept the regular form everywhere.
pub fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(path)
}

/// Run a command and capture its output, naming the program in the error.
pub fn output_of(mut command: Command, what: &str) -> anyhow::Result<Output> {
    command
        .output()
        .with_context(|| format!("could not start {what}"))
}

/// Fail with the command's stderr when it exited unsuccessfully.
pub fn require_success(output: Output, what: &str) -> anyhow::Result<Output> {
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() {
        stdout.trim()
    } else {
        stderr.trim()
    };
    bail!(
        "{what} failed ({}): {}",
        output.status,
        if detail.is_empty() {
            "no output"
        } else {
            detail
        }
    )
}

/// The text of a captured stream with the trailing newline removed.
pub fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches(['\r', '\n'])
        .to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

pub fn sha256_file(path: &Path) -> anyhow::Result<String> {
    let mut file =
        fs::File::open(path).with_context(|| format!("open {} for hashing", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("hash {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    Ok(text)
}

/// A digest as it appears in the channel manifest.
pub fn digest_of_file(path: &Path) -> anyhow::Result<String> {
    Ok(format!("sha256:{}", sha256_file(path)?))
}

/// Replace a file atomically and create its parent directory.
pub fn write_text(path: &Path, text: &str) -> anyhow::Result<()> {
    warpui_kit_platform::io::write_atomically(path, text)
        .with_context(|| format!("write {}", path.display()))
}

/// Write binary contents through a sibling temp file and rename.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, bytes).with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path)
        .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;
    Ok(())
}

/// Copy one regular file, creating parents and preserving Unix mode bits.
pub fn copy_file(src: &Path, dest: &Path) -> anyhow::Result<()> {
    if src == dest
        || canonicalize(src)
            .ok()
            .zip(canonicalize(dest).ok())
            .is_some_and(|(source, target)| source == target)
    {
        // Copying a file onto itself truncates it to zero bytes with fs::copy.
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    fs::copy(src, dest).with_context(|| format!("copy {} -> {}", src.display(), dest.display()))?;
    Ok(())
}

/// Copy a directory tree of regular files. Symlinks are refused: a payload
/// must contain exactly the files it declares, not links to the build host.
pub fn copy_tree(src: &Path, dest: &Path) -> anyhow::Result<()> {
    let metadata =
        fs::symlink_metadata(src).with_context(|| format!("inspect {}", src.display()))?;
    if metadata.file_type().is_symlink() {
        bail!("refusing to copy symlink {} into a payload", src.display());
    }
    if metadata.is_file() {
        return copy_file(src, dest);
    }
    if !metadata.is_dir() {
        bail!("{} is neither a file nor a directory", src.display());
    }
    fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    let mut entries = fs::read_dir(src)
        .with_context(|| format!("read {}", src.display()))?
        .collect::<Result<Vec<_>, _>>()
        .with_context(|| format!("read {}", src.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        copy_tree(&entry.path(), &dest.join(entry.file_name()))?;
    }
    Ok(())
}

/// Recursively list regular files below `root`, sorted and relative to it.
/// Symlinks and the named skip directories are not descended into.
pub fn walk_files(root: &Path, skip_dirs: &[&str]) -> anyhow::Result<Vec<PathBuf>> {
    fn visit(
        base: &Path,
        dir: &Path,
        skip_dirs: &[&str],
        out: &mut Vec<PathBuf>,
    ) -> anyhow::Result<()> {
        let mut entries = fs::read_dir(dir)
            .with_context(|| format!("read {}", dir.display()))?
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("read {}", dir.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if metadata.file_type().is_symlink() {
                continue;
            }
            let name = entry.file_name();
            if metadata.is_dir() {
                if skip_dirs.iter().any(|skip| name == *skip) {
                    continue;
                }
                visit(base, &path, skip_dirs, out)?;
            } else if metadata.is_file() {
                let relative = path
                    .strip_prefix(base)
                    .with_context(|| format!("strip {} from {}", base.display(), path.display()))?;
                out.push(relative.to_path_buf());
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    if root.is_dir() {
        visit(root, root, skip_dirs, &mut files)?;
    }
    files.sort();
    Ok(files)
}

/// A path relative to `root`, spelled with forward slashes for archives and
/// manifests regardless of the host.
pub fn relative_slash(root: &Path, path: &Path) -> anyhow::Result<String> {
    let relative = path
        .strip_prefix(root)
        .with_context(|| format!("{} is outside {}", path.display(), root.display()))?;
    let mut parts = Vec::new();
    for component in relative.components() {
        parts.push(component.as_os_str().to_string_lossy().to_string());
    }
    Ok(parts.join("/"))
}

/// Spawn a command and stream its output to the terminal. Used for long build
/// commands where hiding progress would make a slow build look stuck.
pub fn run_streaming(mut command: Command, what: &str) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("could not start {what}"))?;
    if !status.success() {
        bail!("{what} failed ({status})");
    }
    Ok(())
}
