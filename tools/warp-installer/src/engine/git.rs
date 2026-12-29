//! Git operations shared by dev setup, changed-app sync and the team channel.

use anyhow::{Context, bail};
#[cfg(unix)]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::support::{canonicalize, output_of, require_success, text_of};

pub fn git(dir: &Path, args: &[&str]) -> anyhow::Result<Output> {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args);
    output_of(command, &format!("git {}", args.join(" ")))
}

/// A git invocation whose failure is reported with its stderr.
pub fn git_checked(dir: &Path, args: &[&str]) -> anyhow::Result<Output> {
    let output = git(dir, args)?;
    require_success(output, &format!("git {}", args.join(" ")))
}

pub fn git_text(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    Ok(text_of(&git_checked(dir, args)?.stdout))
}

pub fn git_text_opt(dir: &Path, args: &[&str]) -> Option<String> {
    let output = git(dir, args).ok()?;
    output
        .status
        .success()
        .then(|| text_of(&output.stdout))
        .filter(|text| !text.is_empty())
}

pub fn is_repo(dir: &Path) -> bool {
    git_text_opt(dir, &["rev-parse", "--is-inside-work-tree"]).as_deref() == Some("true")
}

pub fn current_branch(dir: &Path) -> Option<String> {
    git_text_opt(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
}

pub fn head(dir: &Path) -> Option<String> {
    git_text_opt(dir, &["rev-parse", "HEAD"])
}

pub fn short_head(dir: &Path) -> Option<String> {
    git_text_opt(dir, &["rev-parse", "--short=7", "HEAD"])
}

/// `git status --porcelain`; tracked-only when `untracked` is false.
pub fn status_lines(dir: &Path, untracked: bool) -> anyhow::Result<Vec<String>> {
    let args = if untracked {
        vec!["status", "--porcelain"]
    } else {
        vec!["status", "--porcelain", "--untracked-files=no"]
    };
    Ok(git_text(dir, &args)?.lines().map(str::to_string).collect())
}

pub fn is_clean(dir: &Path, untracked: bool) -> anyhow::Result<bool> {
    Ok(status_lines(dir, untracked)?.is_empty())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Updated,
    UpToDate,
    Skipped,
    Diverged,
    Behind,
    Error,
    Plan,
}

#[derive(Clone, Debug)]
pub struct SyncOutcome {
    pub status: SyncStatus,
    pub detail: String,
}

impl SyncOutcome {
    fn new(status: SyncStatus, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.status, SyncStatus::Error | SyncStatus::Diverged)
    }

    pub fn is_usable(&self) -> bool {
        matches!(self.status, SyncStatus::Updated | SyncStatus::UpToDate)
    }
}

fn commit_count(dir: &Path, spec: &str) -> Option<u32> {
    git_text_opt(dir, &["rev-list", "--count", spec])?
        .parse()
        .ok()
}

/// Fetch `origin` and fast-forward `main`. Uncommitted tracked changes, a
/// non-main branch, a detached HEAD and diverged history are left alone.
pub fn sync_checkout(dir: &Path, check: bool, dry_run: bool) -> SyncOutcome {
    if !is_repo(dir) {
        return SyncOutcome::new(SyncStatus::Error, "not a git checkout");
    }
    if git_text_opt(dir, &["remote", "get-url", "origin"]).is_none() {
        return SyncOutcome::new(SyncStatus::Error, "no origin remote");
    }
    let Some(branch) = current_branch(dir) else {
        return SyncOutcome::new(SyncStatus::Skipped, "detached HEAD");
    };
    if branch != "main" {
        return SyncOutcome::new(
            SyncStatus::Skipped,
            format!("on {branch}; only main is refreshed"),
        );
    }
    match is_clean(dir, false) {
        Ok(true) => {}
        Ok(false) => return SyncOutcome::new(SyncStatus::Skipped, "uncommitted changes"),
        Err(error) => return SyncOutcome::new(SyncStatus::Error, error.to_string()),
    }
    if dry_run {
        return SyncOutcome::new(
            SyncStatus::Plan,
            "git fetch --prune origin && git merge --ff-only origin/main",
        );
    }
    if let Err(error) = git_checked(dir, &["fetch", "--prune", "--quiet", "origin"]) {
        return SyncOutcome::new(SyncStatus::Error, format!("fetch failed: {error:#}"));
    }
    let before = short_head(dir).unwrap_or_else(|| "?".to_string());
    let (Some(ahead), Some(behind)) = (
        commit_count(dir, "origin/main..HEAD"),
        commit_count(dir, "HEAD..origin/main"),
    ) else {
        return SyncOutcome::new(
            SyncStatus::Error,
            "could not compare with origin/main (fetch did not provide origin/main)".to_string(),
        );
    };
    if check {
        if behind == 0 {
            return SyncOutcome::new(SyncStatus::UpToDate, format!("{before} up to date"));
        }
        if ahead > 0 {
            return SyncOutcome::new(
                SyncStatus::Diverged,
                format!("{ahead} ahead, {behind} behind origin/main"),
            );
        }
        return SyncOutcome::new(
            SyncStatus::Behind,
            format!("{before}; {behind} behind origin/main"),
        );
    }
    if behind == 0 {
        return SyncOutcome::new(SyncStatus::UpToDate, format!("{before} up to date"));
    }
    if ahead > 0 {
        return SyncOutcome::new(
            SyncStatus::Diverged,
            format!("{ahead} ahead, {behind} behind origin/main"),
        );
    }
    if let Err(error) = git_checked(
        dir,
        &[
            "-c",
            "merge.autoStash=false",
            "merge",
            "--ff-only",
            "origin/main",
        ],
    ) {
        return SyncOutcome::new(SyncStatus::Error, format!("merge failed: {error:#}"));
    }
    let after = short_head(dir).unwrap_or_else(|| "?".to_string());
    SyncOutcome::new(
        SyncStatus::Updated,
        format!(
            "{before} -> {after} ({behind} commit{})",
            if behind == 1 { "" } else { "s" }
        ),
    )
}

/// The clone URL for a suite pin. Normal pins are `owner/repo`; a full URL or
/// a local path is used as written so tests and internal mirrors work.
pub fn repo_url(spec: &str) -> String {
    if spec.starts_with('/') || spec.starts_with('.') || spec.starts_with('~') {
        return spec.to_string();
    }
    if spec.contains("://") || spec.starts_with("git@") {
        return spec.to_string();
    }
    format!("https://github.com/{spec}.git")
}

/// Clone a suite app checkout into `dest`. The parent directory is created.
pub fn clone_repo(spec: &str, dest: &Path) -> anyhow::Result<()> {
    match std::fs::read_dir(dest) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                bail!("{} already exists and is not empty", dest.display());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) if dest.is_file() => bail!("{} already exists", dest.display()),
        Err(error) => return Err(error).with_context(|| format!("inspect {}", dest.display())),
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let mut command = Command::new("git");
    command
        .args(["clone", "--quiet", &repo_url(spec)])
        .arg(dunce::simplified(dest));
    let output = output_of(command, "git clone")?;
    require_success(output, "git clone")?;
    Ok(())
}

/// Whether `link` (a symlink or a Windows junction) resolves to `target`.
pub fn link_points_to(link: &Path, target: &Path) -> bool {
    let Ok(link_target) = canonicalize(link) else {
        return false;
    };
    let Ok(target) = canonicalize(target) else {
        return false;
    };
    link_target == target
}

/// A relative path from the directory `from_dir` to `to`, when both have a
/// common root; otherwise the absolute `to`.
#[cfg(unix)]
fn relative_link_target(link: &Path, target: &Path) -> PathBuf {
    if cfg!(windows) {
        return target.to_path_buf();
    }
    let from = link.parent().unwrap_or(link);
    let from_components: Vec<Component<'_>> = from.components().collect();
    let target_components: Vec<Component<'_>> = target.components().collect();
    let common = from_components
        .iter()
        .zip(&target_components)
        .take_while(|(left, right)| left == right)
        .count();
    let mut result = PathBuf::new();
    for _ in common..from_components.len() {
        result.push("..");
    }
    for component in &target_components[common..] {
        result.push(component.as_os_str());
    }
    if result.as_os_str().is_empty() {
        target.to_path_buf()
    } else {
        result
    }
}

/// Create a directory symlink (POSIX) or junction (Windows).
pub fn create_dir_link(link: &Path, target: &Path) -> anyhow::Result<()> {
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    #[cfg(windows)]
    {
        let mut command = Command::new("cmd");
        command.args(["/C", "mklink", "/J"]);
        command.arg(link).arg(target);
        require_success(output_of(command, "mklink /J")?, "mklink /J")?;
    }
    #[cfg(unix)]
    {
        let destination = relative_link_target(link, target);
        std::os::unix::fs::symlink(&destination, link)
            .with_context(|| format!("link {} -> {}", link.display(), destination.display()))?;
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (link, target);
        bail!("directory links are not supported on this platform");
    }
    Ok(())
}

/// Make `link` point at `target`, replacing a wrong POSIX symlink. A real
/// directory is never removed; callers report it instead.
pub fn ensure_dir_link(link: &Path, target: &Path) -> anyhow::Result<bool> {
    let metadata = std::fs::symlink_metadata(link);
    match metadata {
        Ok(metadata) => {
            if cfg!(windows) {
                if link_points_to(link, target) {
                    return Ok(false);
                }
                if metadata.file_type().is_symlink() || metadata.is_dir() {
                    bail!(
                        "{} already exists and is not the expected link to {}; remove it first",
                        link.display(),
                        target.display()
                    );
                }
                bail!(
                    "{} already exists and is not a link to {}",
                    link.display(),
                    target.display()
                );
            } else if metadata.file_type().is_symlink() {
                if link_points_to(link, target) {
                    return Ok(false);
                }
                std::fs::remove_file(link)
                    .with_context(|| format!("remove stale link {}", link.display()))?;
            } else {
                bail!(
                    "{} is not a symlink; move it aside before linking {}",
                    link.display(),
                    target.display()
                );
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("inspect {}", link.display()));
        }
    }
    create_dir_link(link, target)?;
    Ok(true)
}

/// Remove a directory symlink/junction or file recorded by an installer.
pub fn remove_file_if_exists(path: &Path) -> anyhow::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => {
            std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("inspect {}", path.display())),
    }
}

/// The path used for a Windows junction is absolute; keep the helper
/// available for callers that need to build one from a relative target.
pub fn absolute_target(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn init_repo(path: &Path) {
        fs::create_dir_all(path).expect("mkdir");
        for args in [
            vec!["init", "--quiet", "-b", "main"],
            vec!["config", "user.email", "test@example.com"],
            vec!["config", "user.name", "Test"],
        ] {
            let mut command = Command::new("git");
            command.arg("-C").arg(path).args(args);
            require_success(output_of(command, "git").expect("run"), "git").expect("git");
        }
    }

    fn commit(path: &Path, file: &str, body: &str) -> String {
        fs::write(path.join(file), body).expect("write");
        for args in [vec!["add", "."], vec!["commit", "--quiet", "-m", body]] {
            let mut command = Command::new("git");
            command.arg("-C").arg(path).args(args);
            require_success(output_of(command, "git").expect("run"), "git").expect("git");
        }
        head(path).expect("head")
    }

    fn local_repo_spec(repo: &Path) -> String {
        if cfg!(windows) {
            format!("file:///{}", repo.to_string_lossy().replace('\\', "/"))
        } else {
            repo.to_string_lossy().into_owned()
        }
    }

    #[test]
    fn sync_fast_forwards_from_a_bare_origin() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origin.git");
        let mut command = Command::new("git");
        command
            .args(["init", "--quiet", "--bare", "-b", "main"])
            .arg(&origin);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");
        let seed = tmp.path().join("seed");
        init_repo(&seed);
        fs::write(seed.join("file"), "one").expect("write");
        for args in [vec!["add", "."], vec!["commit", "--quiet", "-m", "one"]] {
            let mut command = Command::new("git");
            command.arg("-C").arg(&seed).args(args);
            require_success(output_of(command, "git").expect("run"), "git").expect("git");
        }
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&seed)
            .args(["remote", "add", "origin"])
            .arg(&origin);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&seed)
            .args(["push", "--quiet", "-u", "origin", "main"]);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");

        let clone = tmp.path().join("clone");
        let mut command = Command::new("git");
        command.arg("clone").arg("--quiet").arg(&origin).arg(&clone);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");
        let before = head(&clone).expect("head");
        let after = commit(&seed, "file", "two");
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&seed)
            .args(["push", "--quiet", "origin", "main"]);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");

        let outcome = sync_checkout(&clone, false, false);
        assert_eq!(outcome.status, SyncStatus::Updated, "{}", outcome.detail);
        assert_eq!(head(&clone).expect("head"), after);
        assert_ne!(before, after);
        assert_eq!(
            sync_checkout(&clone, false, false).status,
            SyncStatus::UpToDate
        );
    }

    #[test]
    fn dirty_checkout_is_not_merged() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let repo = tmp.path().join("repo");
        init_repo(&repo);
        commit(&repo, "file", "one");
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&repo)
            .args(["remote", "add", "origin", "/nonexistent"]);
        require_success(output_of(command, "git").expect("run"), "git").expect("git");
        fs::write(repo.join("file"), "changed").expect("write");
        let outcome = sync_checkout(&repo, false, false);
        assert_eq!(outcome.status, SyncStatus::Skipped);
        assert!(outcome.detail.contains("uncommitted"));
    }

    #[test]
    fn sync_reports_error_when_origin_main_does_not_exist() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origin.git");
        init_repo(&origin);
        commit(&origin, "file", "master branch only");
        git_checked(&origin, &["branch", "-M", "master"]).expect("rename branch master");

        let repo = tmp.path().join("repo");
        init_repo(&repo);
        commit(&repo, "file", "local main");
        let origin_str = origin.to_str().expect("utf8 origin");
        git_checked(&repo, &["remote", "add", "origin", origin_str]).expect("add origin");
        // Fetch only master so origin/main never materializes.
        git_checked(
            &repo,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/master:refs/remotes/origin/master",
            ],
        )
        .expect("narrow fetch refspec");

        for check in [true, false] {
            let outcome = sync_checkout(&repo, check, false);
            assert_eq!(
                outcome.status,
                SyncStatus::Error,
                "missing origin/main must be an error (check={check}): {}",
                outcome.detail
            );
        }
    }

    #[test]
    fn repo_url_keeps_urls_and_paths() {
        assert_eq!(
            repo_url("enginkirmaci/warp-notes"),
            "https://github.com/enginkirmaci/warp-notes.git"
        );
        assert_eq!(repo_url("/tmp/a"), "/tmp/a");
        assert_eq!(
            repo_url("https://example.com/a.git"),
            "https://example.com/a.git"
        );
        assert_eq!(
            repo_url("git@example.com:a/b.git"),
            "git@example.com:a/b.git"
        );
    }

    #[test]
    fn clone_repo_accepts_an_existing_empty_directory() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origin");
        init_repo(&origin);
        commit(&origin, "Cargo.toml", "[package]\nname = \"demo\"\n");
        let dest = tmp.path().join("empty-checkout");
        fs::create_dir(&dest).expect("empty checkout");

        clone_repo(&local_repo_spec(&origin), &dest).expect("clone into empty directory");

        assert!(dest.join("Cargo.toml").is_file());
        assert!(dest.join(".git").is_dir());
    }

    #[test]
    fn clone_repo_refuses_a_non_empty_directory() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origin");
        init_repo(&origin);
        commit(&origin, "Cargo.toml", "[package]\nname = \"demo\"\n");
        let dest = tmp.path().join("occupied");
        fs::create_dir(&dest).expect("occupied directory");
        fs::write(dest.join("keep.txt"), "mine").expect("existing file");

        let error = clone_repo(&local_repo_spec(&origin), &dest).expect_err("must refuse");

        assert!(error.to_string().contains("not empty"), "{error:#}");
        assert_eq!(
            fs::read_to_string(dest.join("keep.txt")).expect("existing file"),
            "mine"
        );
    }

    #[cfg(windows)]
    #[test]
    fn clone_repo_accepts_a_verbatim_destination() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origin");
        init_repo(&origin);
        commit(&origin, "Cargo.toml", "[package]\nname = \"demo\"\n");
        let dest = tmp.path().join("verbatim-checkout");
        let verbatim = PathBuf::from(format!(r"\\?\{}", dest.display()));

        clone_repo(&local_repo_spec(&origin), &verbatim).expect("clone into verbatim path");

        assert!(dest.join("Cargo.toml").is_file());
        assert!(dest.join(".git").is_dir());
    }
}
