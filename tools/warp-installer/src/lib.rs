//! The `warp-installer` engine: the only writer of the suite's app registry.
//!
//! Installers, dev setup scripts and the portable first-run path call it to
//! publish where the suite apps live. Apps read the resulting
//! `~/.warp/apps.json` through `warpui_kit_platform::registry`; they never
//! write it. Keeping every write here gives the file one schema, one atomic
//! replace, and one place to repair it.

use anyhow::{Context, anyhow, bail};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use warpui_kit_platform::registry::{self, AppsFile, SUITE_APPS};

pub mod engine;

pub const USAGE: &str = "\
warp-installer — the suite's delivery engine and app registry helper

The registry is ~/.warp/apps.json and is the one source of truth for where
the suite apps live. Apps only read it.

Usage:
  warp-installer list
  warp-installer register [--bundle DIR] [--replace]
  warp-installer ensure [--bundle DIR]
  warp-installer set APP PATH [APP PATH ...]
  warp-installer doctor
  warp-installer help

register/ensure scan DIR (default: the helper's own folder) for suite apps:
flat binaries, a bundle's bin/, apps/<id>/<id>, and an installed
<id>/<id>. register replaces the entries it finds; ensure fills only missing
or invalid entries and leaves valid ones alone. set records explicit paths
and is meant for installers and deployment scripts.
";

/// Serialize the read-modify-write helpers. The registry's atomic replace
/// protects readers; this OS file lock protects two helpers from each other.
/// The sidecar file is never deleted, and the OS releases the lock when the
/// holder exits or drops the handle, so a crashed helper cannot leave a lock
/// behind and a slow live holder's lock is never stolen.
pub(crate) struct RegistryLock {
    file: std::fs::File,
}

impl Drop for RegistryLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(crate) fn lock_registry(registry_path: &Path) -> anyhow::Result<RegistryLock> {
    let name = registry_path
        .file_name()
        .map(|name| format!("{}.lock", name.to_string_lossy()))
        .unwrap_or_else(|| "apps.json.lock".to_string());
    let lock_path = registry_path.with_file_name(name);
    if let Some(parent) = lock_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .with_context(|| format!("open lock {}", lock_path.display()))?;
    file.lock()
        .with_context(|| format!("lock {}", lock_path.display()))?;
    Ok(RegistryLock { file })
}

/// Run the helper against the user's registry.
pub fn run(args: Vec<String>) -> anyhow::Result<()> {
    run_with_registry(&registry::file(), args)
}

/// Run the helper against a specific registry file (tests and tools use this).
pub fn run_with_registry(registry_path: &Path, args: Vec<String>) -> anyhow::Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{USAGE}");
        print!("\n{}", engine::cli::usage());
        return Ok(());
    };

    match command {
        "help" | "--help" | "-h" => {
            print!("{USAGE}");
            print!("\n{}", engine::cli::usage());
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("warp-installer {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "list" => list_at(registry_path),
        "doctor" => doctor_at(registry_path),
        "ensure" => {
            let (bundle, rest) = parse_bundle(&args[1..])?;
            if let Some(extra) = rest {
                bail!("ensure: unexpected argument `{extra}`\n\n{USAGE}");
            }
            let root = bundle.unwrap_or_else_default()?;
            let changed = ensure_at(registry_path, &root)?;
            println!("ensured {changed} app(s) from {}", root.display());
            Ok(())
        }
        "register" => {
            let (bundle, replace) = parse_register(&args[1..])?;
            let root = bundle.unwrap_or_else_default()?;
            let scanned = scan_bundle(&root);
            if scanned.is_empty() {
                bail!("no suite apps found under {}", root.display());
            }
            let count = register_at(registry_path, &scanned, replace)?;
            println!("registered {count} app(s) from {}", root.display());
            Ok(())
        }
        "set" => set_from_cli(registry_path, &args[1..]),
        "setup" | "sync" | "build" | "channel" | "update" | "install" | "uninstall" | "status"
        | "packages" | "suite" | "kit" => engine::cli::run(&args, registry_path),
        other => bail!("unknown command `{other}`\n\n{USAGE}"),
    }
}

fn list_at(registry_path: &Path) -> anyhow::Result<()> {
    let file = registry::read_at(registry_path)?;
    if file.apps.is_empty() {
        println!("no apps registered");
        return Ok(());
    }
    for (app, path) in &file.apps {
        let suffix = if registry::is_executable(path) {
            ""
        } else {
            " (missing)"
        };
        println!("{app} -> {}{suffix}", path.display());
    }
    Ok(())
}

fn doctor_at(registry_path: &Path) -> anyhow::Result<()> {
    if !registry_path.exists() {
        bail!(
            "no app registry at {}; run `warp-installer register` or the suite installer",
            registry_path.display()
        );
    }
    let file = registry::read_at(registry_path)?;
    let mut problems = 0;
    for (app, path) in &file.apps {
        if !registry::is_executable(path) {
            println!("missing: {app} -> {}", path.display());
            problems += 1;
        }
    }
    if problems > 0 {
        bail!(
            "registry has {problems} invalid app path(s); run `warp-installer register` or `warp-installer ensure`"
        );
    }
    println!("registry ok ({} app(s))", file.apps.len());
    Ok(())
}

fn set_from_cli(registry_path: &Path, args: &[String]) -> anyhow::Result<()> {
    if args.is_empty() || !args.len().is_multiple_of(2) {
        bail!("set needs APP PATH pairs\n\n{USAGE}");
    }
    let mut entries = Vec::new();
    let (pairs, _) = args.as_chunks::<2>();
    for pair in pairs {
        let app = &pair[0];
        if !registry::is_suite_app(app) {
            bail!(
                "unknown suite app `{app}` (known: {})",
                SUITE_APPS.join(", ")
            );
        }
        let path = absolute(Path::new(&pair[1]));
        if !registry::is_executable(&path) {
            bail!("not an executable: {}", path.display());
        }
        entries.push((app.clone(), path));
    }
    let _lock = lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    for (app, path) in &entries {
        file.set(app, path);
    }
    registry::write_at(registry_path, &file)?;
    println!("set {} app path(s)", entries.len());
    Ok(())
}

fn parse_bundle(args: &[String]) -> anyhow::Result<(Option<PathBuf>, Option<String>)> {
    let mut bundle = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--bundle" => {
                let value = iter
                    .next()
                    .ok_or_else(|| anyhow!("--bundle needs a directory"))?;
                bundle = Some(PathBuf::from(value));
            }
            other if other.starts_with('-') => {
                bail!("unknown option `{other}` for ensure")
            }
            other => return Ok((bundle, Some(other.to_string()))),
        }
    }
    Ok((bundle, None))
}

fn parse_register(args: &[String]) -> anyhow::Result<(Option<PathBuf>, bool)> {
    let mut bundle = None;
    let mut replace = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--bundle" => {
                let value = iter
                    .next()
                    .ok_or_else(|| anyhow!("--bundle needs a directory"))?;
                bundle = Some(PathBuf::from(value));
            }
            "--replace" => replace = true,
            other => bail!("unknown option `{other}` for register"),
        }
    }
    Ok((bundle, replace))
}

trait OrHelperDir {
    fn unwrap_or_else_default(self) -> anyhow::Result<PathBuf>;
}

impl OrHelperDir for Option<PathBuf> {
    fn unwrap_or_else_default(self) -> anyhow::Result<PathBuf> {
        if let Some(path) = self {
            return Ok(path);
        }
        let exe = std::env::current_exe().context("find the helper executable")?;
        exe.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| anyhow!("helper executable has no parent directory"))
    }
}

/// Every suite app binary found under `root`. The helper accepts the layouts
/// the suite ships: a flat bin directory, a bundle root with `bin/`, the
/// portable `apps/<id>/<id>` tree, and the installed `<id>/<id>` tree.
pub fn scan_bundle(root: &Path) -> BTreeMap<String, PathBuf> {
    let mut found = BTreeMap::new();
    for &app in SUITE_APPS {
        for candidate in candidates(root, app) {
            if registry::is_executable(&candidate) {
                found.insert(app.to_string(), absolute(&candidate));
                break;
            }
        }
    }
    found
}

/// An absolute spelling for the registry: relative `--bundle` paths and `set`
/// arguments must not make the file depend on the app's working directory.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn candidates(root: &Path, app: &str) -> Vec<PathBuf> {
    let names = [app.to_string(), format!("{app}.exe")];
    let mut paths = Vec::new();
    for name in names {
        paths.push(root.join(&name));
        paths.push(root.join("bin").join(&name));
        paths.push(root.join("apps").join(app).join(&name));
        paths.push(root.join(app).join(&name));
    }
    paths
}

/// Fill missing or invalid entries from `root`, never replacing a valid
/// entry. This is the portable-safe operation: a healthy installed suite is
/// left alone, a stale entry is repaired, and a clean machine is registered.
pub fn ensure_at(registry_path: &Path, root: &Path) -> anyhow::Result<usize> {
    let scanned = scan_bundle(root);
    if scanned.is_empty() {
        return Ok(0);
    }
    let _lock = lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    let mut changed = 0;
    for (app, path) in &scanned {
        if file.path(app).is_none() {
            file.set(app, path);
            changed += 1;
        }
    }
    if changed > 0 {
        registry::write_at(registry_path, &file)?;
    }
    Ok(changed)
}

/// Publish every app found under `root`. With `replace`, the registry becomes
/// exactly this set; otherwise the found entries are merged into the current
/// set. A malformed registry is replaced rather than blocking repair.
pub fn register_at(
    registry_path: &Path,
    scanned: &BTreeMap<String, PathBuf>,
    replace: bool,
) -> anyhow::Result<usize> {
    let _lock = lock_registry(registry_path)?;
    let mut file = match registry::read_at(registry_path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("warning: {error:#}; starting a fresh registry");
            AppsFile::default()
        }
    };
    if replace {
        file.apps = scanned.clone();
    } else {
        for (app, path) in scanned {
            file.set(app, path);
        }
    }
    registry::write_at(registry_path, &file)?;
    Ok(scanned.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn executable(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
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
    fn scan_finds_flat_bin_portable_and_installed_layouts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        executable(&root.join("warp-agent"));
        executable(&root.join("bin/warp-flow"));
        executable(&root.join("apps/warp-notes/warp-notes"));
        executable(&root.join("warp-scribe/warp-scribe"));

        let found = scan_bundle(root);
        assert_eq!(found.get("warp-agent"), Some(&root.join("warp-agent")));
        assert_eq!(found.get("warp-flow"), Some(&root.join("bin/warp-flow")));
        assert_eq!(
            found.get("warp-notes"),
            Some(&root.join("apps/warp-notes/warp-notes"))
        );
        assert_eq!(
            found.get("warp-scribe"),
            Some(&root.join("warp-scribe/warp-scribe"))
        );
        assert!(!found.contains_key("warp-station"));
    }

    #[test]
    fn ensure_fills_only_missing_or_invalid_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        let installed_agent = dir.path().join("installed/warp-agent");
        let broken_notes = dir.path().join("gone/warp-notes");
        executable(&installed_agent);
        let mut file = AppsFile::default();
        file.set("warp-agent", &installed_agent);
        file.set("warp-notes", &broken_notes);
        registry::write_at(&registry_path, &file).expect("write");

        let root = dir.path().join("bundle");
        executable(&root.join("warp-agent"));
        executable(&root.join("warp-notes"));
        executable(&root.join("warp-flow"));

        assert_eq!(ensure_at(&registry_path, &root).expect("ensure"), 2);
        let after = registry::read_at(&registry_path).expect("read");
        assert_eq!(
            after.path("warp-agent"),
            Some(installed_agent),
            "a valid installed entry is not replaced"
        );
        assert_eq!(
            after.path("warp-notes"),
            Some(root.join("warp-notes")),
            "a broken entry is repaired"
        );
        assert_eq!(
            after.path("warp-flow"),
            Some(root.join("warp-flow")),
            "a missing entry is filled"
        );
        assert_eq!(ensure_at(&registry_path, &root).expect("second ensure"), 0);
    }

    #[test]
    fn register_merges_and_replace_prunes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        let existing = dir.path().join("installed/warp-station");
        executable(&existing);
        let mut file = AppsFile::default();
        file.set("warp-station", &existing);
        registry::write_at(&registry_path, &file).expect("write");

        let root = dir.path().join("target");
        executable(&root.join("warp-agent"));
        executable(&root.join("warp-notes"));
        let scanned = scan_bundle(&root);

        register_at(&registry_path, &scanned, false).expect("merge");
        let merged = registry::read_at(&registry_path).expect("read");
        assert_eq!(merged.apps.len(), 3);
        assert_eq!(merged.path("warp-station"), Some(existing));
        assert_eq!(merged.path("warp-agent"), Some(root.join("warp-agent")));

        register_at(&registry_path, &scanned, true).expect("replace");
        let replaced = registry::read_at(&registry_path).expect("read");
        assert_eq!(replaced.apps.len(), 2);
        assert_eq!(replaced.path("warp-station"), None);
        assert_eq!(replaced.path("warp-notes"), Some(root.join("warp-notes")));
    }

    #[test]
    fn set_rejects_unknown_apps_and_missing_binaries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        let agent = dir.path().join("warp-agent");
        executable(&agent);

        let error = set_from_cli(
            &registry_path,
            &["not-a-suite-app".into(), agent.display().to_string()],
        )
        .expect_err("unknown app");
        assert!(error.to_string().contains("unknown suite app"), "{error}");

        let error = set_from_cli(
            &registry_path,
            &[
                "warp-agent".into(),
                dir.path().join("gone").display().to_string(),
            ],
        )
        .expect_err("missing path");
        assert!(error.to_string().contains("not an executable"), "{error}");

        set_from_cli(
            &registry_path,
            &["warp-agent".into(), agent.display().to_string()],
        )
        .expect("set");
        let file = registry::read_at(&registry_path).expect("read");
        assert_eq!(file.path("warp-agent"), Some(agent));
    }

    #[test]
    fn register_recovers_from_a_malformed_registry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        std::fs::write(&registry_path, "not json").expect("write");
        let root = dir.path().join("target");
        executable(&root.join("warp-agent"));
        let scanned = scan_bundle(&root);

        register_at(&registry_path, &scanned, false).expect("recover");
        let file = registry::read_at(&registry_path).expect("read");
        assert_eq!(file.path("warp-agent"), Some(root.join("warp-agent")));
    }

    #[test]
    fn concurrent_ensures_do_not_lose_each_others_apps() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        let agent_bundle = dir.path().join("agent-bundle");
        let notes_bundle = dir.path().join("notes-bundle");
        executable(&agent_bundle.join("warp-agent"));
        executable(&notes_bundle.join("warp-notes"));

        std::thread::scope(|scope| {
            let first = scope.spawn(|| ensure_at(&registry_path, &agent_bundle).expect("agent"));
            let second = scope.spawn(|| ensure_at(&registry_path, &notes_bundle).expect("notes"));
            assert_eq!(first.join().expect("thread"), 1);
            assert_eq!(second.join().expect("thread"), 1);
        });

        let file = registry::read_at(&registry_path).expect("read");
        assert_eq!(
            file.path("warp-agent"),
            Some(agent_bundle.join("warp-agent"))
        );
        assert_eq!(
            file.path("warp-notes"),
            Some(notes_bundle.join("warp-notes"))
        );
    }

    #[test]
    fn registry_lock_is_os_backed_and_survives_existing_sidecar_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let registry_path = dir.path().join("apps.json");
        let lock_path = registry_path.with_file_name("apps.json.lock");
        // Pre-existing sidecar files (e.g. left by an earlier run) never block acquisition.
        std::fs::write(&lock_path, b"").expect("seed lock file");

        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let holder_path = registry_path.clone();
            let holder = scope.spawn(move || {
                let _guard = lock_registry(&holder_path).expect("first lock");
                held_tx.send(()).expect("signal held");
                release_rx.recv().expect("wait release");
            });
            held_rx.recv().expect("wait lock held");
            // A second open handle cannot take the OS lock while the first holds it.
            let contender = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock_path)
                .expect("open sidecar");
            assert!(
                contender.try_lock().is_err(),
                "live holder's lock must not be acquirable by another handle"
            );
            drop(contender);
            release_tx.send(()).expect("signal release");
            holder.join().expect("holder thread");
        });

        // Drop must release the lock without deleting the sidecar file from under others.
        assert!(lock_path.is_file(), "sidecar lock file is left in place");
        let reacquired = lock_registry(&registry_path).expect("reacquire after release");
        assert!(lock_path.is_file(), "live lock file is never unlinked");
        drop(reacquired);
    }
}
