//! Developer-machine setup and changed-app/plugin sync.

use anyhow::{Context, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::config::Suite;
use super::git::{self, SyncOutcome, SyncStatus};
use super::plugins;
use super::support::{canonicalize, output_of, require_success, text_of, write_text};

#[derive(Clone, Debug)]
pub struct SetupOptions {
    pub source: PathBuf,
    pub check: bool,
    pub dry_run: bool,
    pub clone_missing: bool,
    pub replace_target: bool,
}

/// Clone missing app repositories and repository-pinned plugin checkouts, link
/// them into `apps/` and `plugins/`, point app `target/` directories at the
/// shared cache and write the app-local kit paths.
pub fn setup(root: &Path, options: &SetupOptions) -> anyhow::Result<()> {
    validate_toolchain(root)?;
    let suite = Suite::load(root)?;
    let plugin_pins = plugins::repo_pins(&suite)?;
    let root = canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let source = canonicalize(&options.source).unwrap_or_else(|_| {
        std::path::absolute(&options.source).unwrap_or_else(|_| options.source.clone())
    });
    let shared_target = shared_target(&root);
    let mut errors = 0_u32;

    if !options.check && !options.dry_run {
        std::fs::create_dir_all(root.join("apps")).context("create apps/")?;
        std::fs::create_dir_all(&shared_target)
            .with_context(|| format!("create {}", shared_target.display()))?;
        if !plugin_pins.is_empty() {
            std::fs::create_dir_all(root.join("plugins")).context("create plugins/")?;
        }
    }

    for app in &suite.apps {
        let checkout = source.join(&app.name);
        if !checkout.join("Cargo.toml").is_file() {
            if options.check || options.dry_run {
                println!(
                    "{}   {}: checkout missing at {}",
                    if options.clone_missing {
                        "plan"
                    } else {
                        "missing"
                    },
                    app.name,
                    checkout.display()
                );
                continue;
            }
            if options.clone_missing {
                println!("clone  {} <- {}", app.name, app.pin.repo);
                if let Err(error) = git::clone_repo(&app.pin.repo, &checkout) {
                    println!("error  {}: {error:#}", app.name);
                    errors += 1;
                    continue;
                }
            } else {
                println!(
                    "missing {} (no checkout at {})",
                    app.name,
                    checkout.display()
                );
                continue;
            }
        }

        match link_checkout(&root.join("apps").join(&app.name), &checkout, options) {
            Ok(changed) => println!(
                "{} {} -> {}",
                if changed {
                    if options.dry_run || options.check {
                        "plan"
                    } else {
                        "linked"
                    }
                } else {
                    "ok"
                },
                app.name,
                checkout.display()
            ),
            Err(error) => {
                println!("error  {}: {error:#}", app.name);
                errors += 1;
                continue;
            }
        }

        if let Err(error) = link_target(&checkout, &shared_target, options) {
            println!("error  {}/target: {error:#}", app.name);
            errors += 1;
        }

        match write_kit_config(&checkout, &root, options) {
            Ok(changed) => println!(
                "{} {}/.cargo/config.toml -> kits/",
                if changed {
                    if options.dry_run || options.check {
                        "plan"
                    } else {
                        "wrote"
                    }
                } else {
                    "ok"
                },
                app.name
            ),
            Err(error) => {
                println!("error  {}/.cargo/config.toml: {error:#}", app.name);
                errors += 1;
            }
        }
    }

    for pin in &plugin_pins {
        let checkout = source.join(&pin.entry);
        if !checkout.join(plugins::PLUGIN_MANIFEST_FILE).is_file() {
            if options.check || options.dry_run {
                println!(
                    "{}   plugin:{}: checkout missing at {}",
                    if options.clone_missing {
                        "plan"
                    } else {
                        "missing"
                    },
                    pin.entry,
                    checkout.display()
                );
                continue;
            }
            if options.clone_missing {
                println!("clone  plugin:{} <- {}", pin.entry, pin.repo);
                if let Err(error) = git::clone_repo(&pin.repo, &checkout) {
                    println!("error  plugin:{}: {error:#}", pin.entry);
                    errors += 1;
                    continue;
                }
            } else {
                println!(
                    "missing plugin:{} (no checkout at {})",
                    pin.entry,
                    checkout.display()
                );
                continue;
            }
        }

        match link_checkout(&root.join("plugins").join(&pin.entry), &checkout, options) {
            Ok(changed) => println!(
                "{} plugin:{} -> {}",
                if changed {
                    if options.dry_run || options.check {
                        "plan"
                    } else {
                        "linked"
                    }
                } else {
                    "ok"
                },
                pin.entry,
                checkout.display()
            ),
            Err(error) => {
                println!("error  plugin:{}: {error:#}", pin.entry);
                errors += 1;
            }
        }
    }

    if errors > 0 {
        bail!("setup reported {errors} problem(s)");
    }
    Ok(())
}

fn validate_toolchain(root: &Path) -> anyhow::Result<()> {
    let mut git = Command::new("git");
    git.arg("--version");
    require_success(output_of(git, "git --version")?, "git --version")?;
    let toolchain = root.join("rust-toolchain.toml");
    let text = match std::fs::read_to_string(&toolchain) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).with_context(|| format!("read {}", toolchain.display())),
    };
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", toolchain.display()))?;
    let expected = value
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    if expected.is_empty() {
        return Ok(());
    }
    let mut rustc = Command::new("rustc");
    // rustup selects the toolchain from the current directory, so a
    // `setup --root <suite>` run from elsewhere must still see the root's
    // rust-toolchain.toml instead of the shell's default toolchain.
    rustc.arg("--version").current_dir(root);
    let output = require_success(output_of(rustc, "rustc --version")?, "rustc --version")?;
    let actual = text_of(&output.stdout);
    if !actual.contains(expected) {
        bail!(
            "rustc reports `{}` but {} pins `{}`; install that toolchain with rustup",
            actual.trim(),
            toolchain.display(),
            expected
        );
    }
    let mut cargo = Command::new("cargo");
    cargo.arg("--version").current_dir(root);
    require_success(output_of(cargo, "cargo --version")?, "cargo --version")?;
    Ok(())
}

fn shared_target(root: &Path) -> PathBuf {
    let configured = root.join(".build").join("target");
    canonicalize(&configured).unwrap_or(configured)
}

/// Make `apps/<name>` a directory link to the checkout.
fn link_checkout(link: &Path, target: &Path, options: &SetupOptions) -> anyhow::Result<bool> {
    let resolved_target = canonicalize(target)
        .or_else(|_| std::path::absolute(target))
        .unwrap_or_else(|_| target.to_path_buf());
    let target = resolved_target.as_path();
    match std::fs::symlink_metadata(link) {
        Ok(metadata) => {
            if git::link_points_to(link, target) {
                return Ok(false);
            }
            if options.check {
                bail!(
                    "{} points at {} instead of {}",
                    link.display(),
                    std::fs::read_link(link)
                        .map(|target| target.display().to_string())
                        .unwrap_or_else(|_| "an incompatible entry".to_string()),
                    target.display()
                );
            }
            if options.dry_run {
                println!("wrong  {} -> (want {})", link.display(), target.display());
                return Ok(false);
            }
            if cfg!(windows) {
                bail!(
                    "{} is not a link to {}; remove it before linking",
                    link.display(),
                    target.display()
                );
            }
            if !metadata.file_type().is_symlink() {
                bail!(
                    "{} is not a symlink; move it aside before linking",
                    link.display()
                );
            }
            std::fs::remove_file(link)
                .with_context(|| format!("remove stale link {}", link.display()))?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).with_context(|| format!("inspect {}", link.display())),
    }
    if options.check || options.dry_run {
        return Ok(true);
    }
    git::ensure_dir_link(link, target)?;
    Ok(true)
}

/// Point an app's `target/` at the shared build cache.
fn link_target(
    checkout: &Path,
    shared_target: &Path,
    options: &SetupOptions,
) -> anyhow::Result<bool> {
    let link = checkout.join("target");
    // A junction on Windows looks like a directory; canonicalizing it follows
    // the junction and lets us compare it with the cache.
    if link.exists() || link.is_symlink() {
        if git::link_points_to(&link, shared_target) {
            return Ok(false);
        }
        if options.check {
            bail!(
                "{} is not the link to the shared cache at {}",
                link.display(),
                shared_target.display()
            );
        }
        if options.dry_run {
            println!(
                "wrong  {}/target -> (want {})",
                checkout.display(),
                shared_target.display()
            );
            return Ok(false);
        }
        let metadata = std::fs::symlink_metadata(&link)
            .with_context(|| format!("inspect {}", link.display()))?;
        if metadata.file_type().is_symlink() && !cfg!(windows) {
            std::fs::remove_file(&link)
                .with_context(|| format!("remove stale link {}", link.display()))?;
        } else {
            if !options.replace_target {
                println!(
                    "real   {}/target is not the shared cache (use --replace-target to move it aside)",
                    checkout.display()
                );
                return Ok(false);
            }
            let aside = link.with_file_name(format!("target.old-{}", std::process::id()));
            std::fs::rename(&link, &aside)
                .with_context(|| format!("move {} aside to {}", link.display(), aside.display()))?;
            println!(
                "moved  {}/target -> {}",
                checkout.display(),
                aside.display()
            );
        }
    }
    if options.check || options.dry_run {
        return Ok(true);
    }
    git::create_dir_link(&link, shared_target)?;
    Ok(true)
}

fn kit_paths(root: &Path) -> Vec<PathBuf> {
    let kits = root.join("kits");
    let Ok(entries) = std::fs::read_dir(&kits) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for entry in entries.flatten() {
        if entry.path().join("Cargo.toml").is_file() {
            paths.push(entry.path());
        }
    }
    paths.sort();
    paths
}

fn write_kit_config(checkout: &Path, root: &Path, options: &SetupOptions) -> anyhow::Result<bool> {
    let paths = kit_paths(root);
    if paths.is_empty() {
        return Ok(false);
    }
    let mut text = String::from(
        "# Machine-local: build this app against the sibling warp-suite kits/ checkout.\n\
         # Generated by `warp-installer setup`; the app's Cargo.lock keeps its pinned tags.\n\
         paths = [\n",
    );
    for path in &paths {
        let spelling = path.to_string_lossy().replace('\\', "/");
        text.push_str(&format!("    \"{spelling}\",\n"));
    }
    text.push_str("]\n");
    let config = checkout.join(".cargo").join("config.toml");
    let current = std::fs::read_to_string(&config).unwrap_or_default();
    if current == text {
        return Ok(false);
    }
    if options.check || options.dry_run {
        return Ok(true);
    }
    write_text(&config, &text)?;
    Ok(true)
}

/// Sync one checkout, or report why it could not be reached.
pub struct CheckoutSync {
    pub name: String,
    pub dir: Option<PathBuf>,
    pub outcome: SyncOutcome,
}

/// Fast-forward the warp-suite checkout itself so its pin table and engine
/// sources move with the linked apps.
pub fn sync_suite(root: &Path, check: bool, dry_run: bool) -> CheckoutSync {
    let dir = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    CheckoutSync {
        name: "suite".to_string(),
        outcome: git::sync_checkout(&dir, check, dry_run),
        dir: Some(dir),
    }
}

/// Fast-forward every linked app checkout. Missing checkouts are reported, not
/// cloned: cloning belongs to `setup`.
pub fn sync_apps(
    suite: &Suite,
    names: &[String],
    check: bool,
    dry_run: bool,
) -> anyhow::Result<Vec<CheckoutSync>> {
    let selected = suite.select(names)?;
    let mut results = Vec::with_capacity(selected.len());
    for app in selected {
        let link = &app.dir;
        if !link.join("Cargo.toml").is_file() {
            results.push(CheckoutSync {
                name: app.name.clone(),
                dir: None,
                outcome: SyncOutcome {
                    status: SyncStatus::Error,
                    detail: format!(
                        "no linked checkout at {}; run `warp-installer setup`",
                        link.display()
                    ),
                },
            });
            continue;
        }
        let dir = canonicalize(link).unwrap_or_else(|_| link.clone());
        let outcome = git::sync_checkout(&dir, check, dry_run);
        results.push(CheckoutSync {
            name: app.name.clone(),
            dir: Some(dir),
            outcome,
        });
    }
    Ok(results)
}

/// Fast-forward every linked repository-pinned plugin checkout. Missing
/// checkouts are reported, not cloned: cloning belongs to `setup`.
///
/// An empty name list syncs every repository-pinned plugin; explicit names
/// may narrow the run. A `path`-sourced entry has no checkout to sync and is
/// reported as skipped when explicitly selected.
pub fn sync_plugins(
    suite: &Suite,
    names: &[String],
    check: bool,
    dry_run: bool,
) -> anyhow::Result<Vec<CheckoutSync>> {
    let pins = plugins::repo_pins(suite)?;
    let mut results = Vec::new();
    if names.is_empty() {
        for pin in &pins {
            results.push(sync_plugin_checkout(pin, check, dry_run));
        }
        return Ok(results);
    }
    for name in names {
        if !suite.config.plugins.contains_key(name) {
            let known = suite
                .config
                .plugins
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            bail!("unknown plugin `{name}` (known: {known})");
        }
        match pins.iter().find(|pin| &pin.entry == name) {
            Some(pin) => results.push(sync_plugin_checkout(pin, check, dry_run)),
            None => {
                let detail = if suite
                    .config
                    .plugins
                    .get(name)
                    .is_some_and(|pin| pin.app.is_some())
                {
                    "app-sourced plugin; sync the app checkout instead".to_string()
                } else {
                    "local package directory; nothing to sync".to_string()
                };
                results.push(CheckoutSync {
                    name: format!("plugin:{name}"),
                    dir: None,
                    outcome: SyncOutcome {
                        status: SyncStatus::Skipped,
                        detail,
                    },
                })
            }
        }
    }
    Ok(results)
}

fn sync_plugin_checkout(pin: &plugins::PluginRepoPin, check: bool, dry_run: bool) -> CheckoutSync {
    let link = &pin.checkout;
    if !link.join(plugins::PLUGIN_MANIFEST_FILE).is_file() {
        return CheckoutSync {
            name: format!("plugin:{}", pin.entry),
            dir: None,
            outcome: SyncOutcome {
                status: SyncStatus::Error,
                detail: format!(
                    "no linked checkout at {}; run `warp-installer setup`",
                    link.display()
                ),
            },
        };
    }
    let dir = canonicalize(link).unwrap_or_else(|_| link.clone());
    let outcome = git::sync_checkout(&dir, check, dry_run);
    CheckoutSync {
        name: format!("plugin:{}", pin.entry),
        dir: Some(dir),
        outcome,
    }
}

/// Print sync outcomes and return the number that need attention.
pub fn report_sync(results: &[CheckoutSync]) -> usize {
    let width = results
        .iter()
        .map(|result| result.name.len())
        .max()
        .unwrap_or(0);
    let mut failed = 0;
    for result in results {
        let status = format!("{:?}", result.outcome.status).to_lowercase();
        println!(
            "{:<width$}  {:<8}  {}",
            result.name,
            status,
            result.outcome.detail,
            width = width
        );
        if result.outcome.is_error() || matches!(result.outcome.status, SyncStatus::Behind) {
            failed += 1;
        }
    }
    failed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, text).expect("write");
    }

    #[test]
    fn setup_links_the_checkout_target_and_kit_paths() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let source = tmp.path().join("Developments");
        let root = source.join("warp-suite");
        let checkout = source.join("demo");
        write(&root.join("Cargo.toml"), "[workspace]\n");
        write(
            &root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
        );
        write(
            &root.join("kits/k1/Cargo.toml"),
            "[package]\nname = \"k1\"\n",
        );
        write(&checkout.join("Cargo.toml"), "[package]\nname = \"demo\"\n");
        let options = SetupOptions {
            source: source.clone(),
            check: false,
            dry_run: false,
            clone_missing: true,
            replace_target: false,
        };
        setup(&root, &options).expect("setup");
        let link = root.join("apps/demo");
        assert!(link.is_symlink());
        assert_eq!(
            canonicalize(&link).expect("link target"),
            canonicalize(&checkout).expect("checkout")
        );
        let target = checkout.join("target");
        assert!(target.is_symlink());
        assert_eq!(
            canonicalize(&target).expect("target link"),
            canonicalize(&root.join(".build/target")).expect("shared target")
        );
        let kit_config = fs::read_to_string(checkout.join(".cargo/config.toml")).expect("config");
        assert!(kit_config.contains("kits/k1"), "{kit_config}");
        // A second run is a no-op and remains healthy.
        setup(&root, &options).expect("second setup");
    }

    #[test]
    fn setup_clones_a_missing_app_into_an_existing_empty_checkout() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let origin = tmp.path().join("origins/demo");
        fs::create_dir_all(&origin).expect("origin");
        let git = |args: &[&str]| {
            let mut command = Command::new("git");
            command.arg("-C").arg(&origin).args(args);
            require_success(output_of(command, "git").expect("run git"), "git").expect("git");
        };
        git(&["init", "--quiet", "-b", "main"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "commit.gpgsign", "false"]);
        fs::write(
            origin.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .expect("manifest");
        git(&["add", "Cargo.toml"]);
        git(&["commit", "--quiet", "-m", "initial"]);
        let spec = if cfg!(windows) {
            format!("file:///{}", origin.to_string_lossy().replace('\\', "/"))
        } else {
            origin.to_string_lossy().into_owned()
        };

        let source = tmp.path().join("Developments");
        let root = source.join("warp-suite");
        let checkout = source.join("demo");
        write(&root.join("Cargo.toml"), "[workspace]\n");
        write(
            &root.join("suite.toml"),
            &format!(
                "[suite]\nversion = \"0.1.0\"\n[apps.demo]\nrepo = \"{spec}\"\ntag = \"v0.1.0\"\n"
            ),
        );
        write(
            &root.join("kits/k1/Cargo.toml"),
            "[package]\nname = \"k1\"\n",
        );
        // Git clones into an existing empty directory, and setup should use it.
        fs::create_dir_all(&checkout).expect("empty checkout");
        let options = SetupOptions {
            source: source.clone(),
            check: false,
            dry_run: false,
            clone_missing: true,
            replace_target: false,
        };

        setup(&root, &options).expect("setup");

        assert!(checkout.join("Cargo.toml").is_file());
        assert!(checkout.join(".git").is_dir());
        assert!(root.join("apps/demo").is_dir());
        assert!(checkout.join("target").exists());
        let kit_config = fs::read_to_string(checkout.join(".cargo/config.toml")).expect("config");
        assert!(
            !kit_config.contains(r"\\?\"),
            "verbatim path in {kit_config}"
        );
        setup(&root, &options).expect("second setup");
    }

    #[test]
    fn link_checkout_resolves_relative_targets_from_cwd() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let target = tmp.path().join("checkout-dir");
        fs::create_dir_all(&target).expect("target dir");
        let cwd = std::env::current_dir().expect("cwd");
        let canonical_target = canonicalize(&target).expect("canonical target");
        let canonical_cwd = canonicalize(&cwd).expect("canonical cwd");

        // Build a relative path from cwd to target without changing process cwd.
        let base_components: Vec<_> = canonical_cwd.components().collect();
        let target_components: Vec<_> = canonical_target.components().collect();
        let common = base_components
            .iter()
            .zip(&target_components)
            .take_while(|(a, b)| a == b)
            .count();
        let mut relative = PathBuf::new();
        for _ in common..base_components.len() {
            relative.push("..");
        }
        for component in &target_components[common..] {
            relative.push(component.as_os_str());
        }

        let link = tmp.path().join("link");
        let options = SetupOptions {
            source: cwd,
            check: false,
            dry_run: false,
            clone_missing: true,
            replace_target: false,
        };
        link_checkout(&link, &relative, &options).expect("link relative target");
        assert!(
            git::link_points_to(&link, &target),
            "link resolves to target"
        );
    }
}
