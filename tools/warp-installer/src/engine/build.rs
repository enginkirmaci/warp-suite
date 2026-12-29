//! Building one app for the host platform, staging its canonical payload and
//! producing the platform packages.

use anyhow::{Context, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::config::{App, AppConfig, Standalone, Suite};
use super::facts::{self, BuildFacts};
use super::git;
use super::package;
use super::plugins::{self, PluginManifest, SuitePlugin};
use super::support::{
    self, copy_file, copy_tree, digest_of_file, host_platform, run_streaming, text_of, walk_files,
    write_text,
};
use warpui_kit_platform::packages::PackageId;

/// Bump when the payload or package layout changes; it is part of every app
/// fingerprint and forces a rebuild after a packaging change.
///
/// v2 also normalizes the workspace manifest: the suite PATCH used to live in
/// `[workspace.package] version` and made every app look changed after every
/// commit. The version is no longer a Cargo fact and is filtered out of the
/// hash, so a release-time manifest edit cannot do that either.
pub const FINGERPRINT_VERSION: &str = "warp-suite-packages-v2";

/// Prepended to a local-publish fingerprint. A local publish is defined by the
/// payload that was built, not by the source tree that happens to be checked
/// out now, so this identity cannot collide with a source-build fingerprint.
pub const LOCAL_PUBLISH_FINGERPRINT: &str = "warp-suite-local-publish-v1";

/// Bump when the plugin package layout or fingerprint inputs change. Plugins
/// are content-addressed separately from app builds: an app commit or kit
/// change must not make an unchanged plugin package look different.
pub const PLUGIN_FINGERPRINT_VERSION: &str = "warp-suite-plugin-packages-v1";
/// The native plugin build rules hashed into a native plugin fingerprint.
pub const PLUGIN_NATIVE_BUILD_RULES: &str = "warp-suite-native-plugin-build-v1";

#[derive(Clone, Debug)]
pub struct SourceFingerprint {
    pub value: String,
    pub commit: String,
    pub dirty: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    /// Reference builds must come from a clean commit. Local development can
    /// clear this to build a dirty checkout on purpose.
    pub require_clean: bool,
}

#[derive(Clone, Debug)]
pub struct PackageInfo {
    pub app_id: String,
    pub version: String,
    pub commit: String,
    pub display_name: String,
    pub platform: String,
    pub format: String,
    pub archive_name: String,
    pub archive: PathBuf,
    pub payload_dir: PathBuf,
    pub size: u64,
    pub digest: String,
    pub bins: Vec<String>,
    pub gui_bin: String,
    pub fingerprint: String,
    pub kit: Option<String>,
}

/// One packaged plugin package: its identity and metadata, its platform
/// archive and the fingerprint that produced it.
///
/// This is the build output Tasks 8 and 9 consume for channel publication and
/// suite assembly. The archive itself is self-describing (`plugin.json` sits
/// at the package root), while `requires`, `executable` and `window` are
/// already parsed and validated here.
#[derive(Clone, Debug)]
pub struct PluginPackageInfo {
    /// Canonical `plugin:<id>` identity.
    pub id: PackageId,
    /// The `[plugins.<name>]` suite entry that produced this package.
    pub entry: String,
    /// Display name from `plugin.json`.
    pub name: String,
    /// Package version from `plugin.json`.
    pub version: String,
    /// Platform this artifact was packaged for, e.g. `linux-x64`.
    pub platform: String,
    /// Archive format: `tar.gz` on Linux, `zip` on Windows.
    pub format: String,
    /// File name of the platform archive.
    pub archive_name: String,
    /// Absolute or suite-relative path of the archive.
    pub archive: PathBuf,
    /// Staged payload directory the archive was built from.
    pub payload_dir: PathBuf,
    /// Archive size in bytes.
    pub size: u64,
    /// `sha256:<hex>` digest of the archive.
    pub digest: String,
    /// Canonical package ids this plugin requires.
    pub requires: Vec<PackageId>,
    /// The current platform's executable path relative to the package, when
    /// the plugin is standalone; `None` for an app-backed plugin.
    pub executable: Option<String>,
    /// The current platform's library path relative to the package, when the
    /// plugin is native; `None` for a process or app-backed plugin.
    pub library: Option<String>,
    /// Whether the plugin presents a window.
    pub window: bool,
    /// Content fingerprint recorded by changed-only builds.
    pub fingerprint: String,
    /// Commit of the package checkout, or `unknown` for an untracked
    /// directory.
    pub commit: String,
}

/// A staged payload that has not been archived. Local development installs use
/// this to skip creating a `.tar.gz`/`.zip` for every build.
#[derive(Clone, Debug)]
pub struct BuiltPayload {
    pub app_id: String,
    pub version: String,
    pub commit: String,
    pub display_name: String,
    pub platform: String,
    pub payload_dir: PathBuf,
    pub bins: Vec<String>,
    pub gui_bin: String,
    pub fingerprint: String,
    pub kit: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    target_directory: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Package {
    name: String,
    version: String,
    targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
}

struct CargoInfo {
    target_dir: PathBuf,
    version: String,
    bins: Vec<String>,
}

fn cargo_metadata(root: &Path, locked: bool) -> anyhow::Result<Metadata> {
    let mut command = Command::new("cargo");
    command
        .arg("metadata")
        .arg("--no-deps")
        .arg("--format-version")
        .arg("1");
    if locked {
        command.arg("--locked");
    } else {
        apply_local_kit_redirect(&mut command, root);
    }
    command.current_dir(root);
    let output = support::output_of(command, "cargo metadata")?;
    let output = support::require_success(output, "cargo metadata")?;
    serde_json::from_slice(&output.stdout).context("parse cargo metadata JSON")
}

const KIT_GIT_URL: &str = "https://github.com/enginkirmaci/warp-suite";

fn local_git_url(root: &Path) -> String {
    let canonical = support::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let text = canonical.to_string_lossy().replace('\\', "/");
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

/// Redirect git fetches for the kit repository to this local suite checkout.
///
/// Cargo resolves a dependency's git tag ref (so it can load the source) before
/// the root `[patch]` table swaps `warpui-kit-*` for `kits/` paths. Without
/// this, a suite-local build (`install --local --build`, `build`) fetches
/// `https://github.com/enginkirmaci/warp-suite` from the network even though the
/// kits compile from local paths, and fails offline or behind broken TLS.
/// `url.<local>.insteadOf` keeps the canonical source URL (so `[patch]` and
/// `Cargo.lock` still match) while git reads refs and tags from local disk.
fn apply_local_kit_redirect(command: &mut Command, suite_root: &Path) {
    let index = std::env::var("GIT_CONFIG_COUNT")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    command.env("GIT_CONFIG_COUNT", (index + 1).to_string());
    command.env(
        format!("GIT_CONFIG_KEY_{index}"),
        format!("url.{}.insteadOf", local_git_url(suite_root)),
    );
    command.env(format!("GIT_CONFIG_VALUE_{index}"), KIT_GIT_URL);
}

fn cargo_package(root: &Path, package: &str, locked: bool) -> anyhow::Result<(CargoInfo, PathBuf)> {
    let metadata = cargo_metadata(root, locked)?;
    let found = metadata
        .packages
        .into_iter()
        .find(|candidate| candidate.name == package)
        .ok_or_else(|| {
            anyhow::anyhow!("package `{package}` is not a member of {}", root.display())
        })?;
    let bins = found
        .targets
        .into_iter()
        .filter(|target| target.kind.iter().any(|kind| kind == "bin"))
        .map(|target| target.name)
        .collect::<Vec<_>>();
    if bins.is_empty() {
        bail!("package `{package}` has no bin target");
    }
    Ok((
        CargoInfo {
            target_dir: metadata.target_directory,
            version: found.version,
            bins,
        },
        root.to_path_buf(),
    ))
}

fn gui_bin(manifest: &AppConfig, package: &str, bins: &[String]) -> anyhow::Result<String> {
    if let Some(gui) = manifest.gui_bin.as_deref() {
        if !bins.iter().any(|bin| bin == gui) {
            bail!(
                "gui_bin `{gui}` is not a bin target (bins: {})",
                bins.join(", ")
            );
        }
        return Ok(gui.to_string());
    }
    if bins.iter().any(|bin| bin == package) {
        return Ok(package.to_string());
    }
    bins.first()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("no bin target to use as the GUI executable"))
}

fn artifacts_root(root: &Path, app: &str) -> PathBuf {
    root.join("dist").join(host_platform()).join(app)
}

/// The fingerprint used to decide whether an app needs a new build. It covers
/// the things that can change the bytes without changing the app commit: the
/// workspace configuration, the kits this app compiles, the toolchain, the
/// packaging rules and platform.
pub fn fingerprint_suite(suite: &Suite, app: &App) -> anyhow::Result<SourceFingerprint> {
    if !app.dir.join("Cargo.toml").is_file() {
        bail!("app checkout is missing at {}", app.dir.display());
    }
    let dir = support::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
    let commit = git::head(&dir)
        .ok_or_else(|| anyhow::anyhow!("{} is not a git checkout", dir.display()))?;
    let dirty = !git::is_clean(&dir, true)?;
    let mut hasher = Sha256::new();
    hash_text(&mut hasher, "version", FINGERPRINT_VERSION);
    hash_text(&mut hasher, "platform", host_platform());
    hash_text(&mut hasher, "app-commit", &commit);
    hash_text(
        &mut hasher,
        "app-dirty",
        if dirty { "dirty" } else { "clean" },
    );
    hash_text(&mut hasher, "app-config", &toml::to_string(&app.manifest)?);
    hash_text(&mut hasher, "rustc", &rustc_version()?);
    hash_workspace(&mut hasher, &suite.root, &app.dir.join("Cargo.toml"))?;
    Ok(SourceFingerprint {
        value: hex(hasher.finalize()),
        commit,
        dirty,
    })
}

/// Fingerprint a payload that a previous local build already produced. Unlike
/// [`fingerprint_suite`], this does not hash the workspace, kits or toolchain:
/// those matter only when building. It records what was built (payload bytes,
/// app facts) so a publish reuses an unchanged local payload and republishes a
/// rebuilt one even when the checkout is dirty or not on `main`.
pub fn fingerprint_local_payload(
    app: &App,
    version: &str,
    payload_digest: &str,
) -> anyhow::Result<SourceFingerprint> {
    let dir = support::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
    let commit = git::head(&dir)
        .ok_or_else(|| anyhow::anyhow!("{} is not a git checkout", dir.display()))?;
    let dirty = !git::is_clean(&dir, true)?;
    let mut hasher = Sha256::new();
    hash_text(&mut hasher, "version", LOCAL_PUBLISH_FINGERPRINT);
    hash_text(&mut hasher, "platform", host_platform());
    hash_text(&mut hasher, "app", app.app_id());
    hash_text(&mut hasher, "app-version", version);
    hash_text(&mut hasher, "app-commit", &commit);
    hash_text(&mut hasher, "payload", payload_digest);
    Ok(SourceFingerprint {
        value: hex(hasher.finalize()),
        commit,
        dirty,
    })
}

pub fn fingerprint_standalone(app: &Standalone) -> anyhow::Result<SourceFingerprint> {
    let dir = support::canonicalize(&app.root).unwrap_or_else(|_| app.root.clone());
    let commit = git::head(&dir)
        .ok_or_else(|| anyhow::anyhow!("{} is not a git checkout", dir.display()))?;
    let dirty = !git::is_clean(&dir, true)?;
    let mut hasher = Sha256::new();
    hash_text(&mut hasher, "version", FINGERPRINT_VERSION);
    hash_text(&mut hasher, "platform", host_platform());
    hash_text(&mut hasher, "app-commit", &commit);
    hash_text(
        &mut hasher,
        "app-dirty",
        if dirty { "dirty" } else { "clean" },
    );
    hash_text(&mut hasher, "app-config", &toml::to_string(&app.manifest)?);
    hash_text(&mut hasher, "rustc", &rustc_version()?);
    Ok(SourceFingerprint {
        value: hex(hasher.finalize()),
        commit,
        dirty,
    })
}

fn hash_workspace(hasher: &mut Sha256, root: &Path, app_manifest: &Path) -> anyhow::Result<()> {
    // Cargo.lock is deliberately not part of the fingerprint: a linked app
    // build extends the suite lockfile, and that should not make the next
    // unchanged app look different. Kit manifests are covered by the relevant
    // kits hashes and the app manifest by the app commit.
    for relative in ["Cargo.toml", "rust-toolchain.toml", ".cargo/config.toml"] {
        let path = root.join(relative);
        if path.is_file() {
            if relative == "Cargo.toml" {
                hash_workspace_manifest(hasher, relative, &path)?;
            } else {
                hash_file(hasher, relative, &path)?;
            }
        }
    }
    let kits = kit_directories(root)?;
    let closure = kit_closure(app_manifest, &kits)?;
    for name in closure {
        let Some(directory) = kits.get(&name) else {
            continue;
        };
        for relative in walk_files(directory, &["target", ".git"])? {
            let path = directory.join(&relative);
            hash_file(
                hasher,
                &format!("kits/{name}/{}", relative.to_string_lossy()),
                &path,
            )?;
        }
    }
    Ok(())
}

/// Hash the workspace manifest with `[workspace.package] version` removed.
///
/// The suite line is not a build input: kit versions live in the kit
/// manifests and the engine's line covers the helper, so the workspace version
/// only ever changed the hash. Comment and key order are preserved so a real
/// dependency, patch or profile edit still changes the fingerprint.
fn hash_workspace_manifest(hasher: &mut Sha256, label: &str, path: &Path) -> anyhow::Result<()> {
    let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let mut in_workspace_package = false;
    let mut normalized = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_workspace_package = trimmed == "[workspace.package]";
        } else if in_workspace_package {
            let version_key = trimmed.strip_prefix("version").is_some_and(|rest| {
                rest.starts_with('=') || rest.starts_with(' ') || rest.starts_with('\t')
            });
            if version_key {
                continue;
            }
        }
        normalized.push_str(line);
        normalized.push('\n');
    }
    hash_text(hasher, label, &normalized);
    Ok(())
}

fn kit_directories(root: &Path) -> anyhow::Result<BTreeMap<String, PathBuf>> {
    let kits = root.join("kits");
    let mut directories = BTreeMap::new();
    let entries = match fs::read_dir(&kits) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(directories),
        Err(error) => return Err(error).with_context(|| format!("read {}", kits.display())),
    };
    for entry in entries {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = fs::read_to_string(&manifest) else {
            continue;
        };
        let value: toml::Value =
            toml::from_str(&text).with_context(|| format!("parse {}", manifest.display()))?;
        let name = value
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(toml::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("{} has no package.name", manifest.display()))?;
        directories.insert(name.to_string(), entry.path());
    }
    Ok(directories)
}

/// The kits whose bytes can affect this app: its direct kit dependencies plus
/// the kits those depend on. A kit that this app never compiles is not part of
/// its fingerprint, so a change there rebuilds only the apps that use it.
fn kit_closure(
    app_manifest: &Path,
    kits: &BTreeMap<String, PathBuf>,
) -> anyhow::Result<BTreeSet<String>> {
    let mut closure = BTreeSet::new();
    let mut pending = vec![app_manifest.to_path_buf()];
    let mut seen = BTreeSet::new();
    while let Some(manifest) = pending.pop() {
        if !seen.insert(manifest.clone()) {
            continue;
        }
        let text = match fs::read_to_string(&manifest) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", manifest.display()));
            }
        };
        let value: toml::Value =
            toml::from_str(&text).with_context(|| format!("parse {}", manifest.display()))?;
        let mut names = BTreeSet::new();
        collect_kit_dependencies(&value, kits, &mut names);
        for name in names {
            if closure.insert(name.clone())
                && let Some(directory) = kits.get(&name)
            {
                pending.push(directory.join("Cargo.toml"));
            }
        }
    }
    Ok(closure)
}

fn collect_kit_dependencies(
    value: &toml::Value,
    kits: &BTreeMap<String, PathBuf>,
    out: &mut BTreeSet<String>,
) {
    let Some(table) = value.as_table() else {
        return;
    };
    for key in ["dependencies", "build-dependencies"] {
        if let Some(deps) = table.get(key).and_then(toml::Value::as_table) {
            for (name, spec) in deps {
                let package = spec
                    .as_table()
                    .and_then(|spec| spec.get("package"))
                    .and_then(toml::Value::as_str)
                    .unwrap_or(name);
                if kits.contains_key(package) {
                    out.insert(package.to_string());
                }
            }
        }
    }
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            collect_kit_dependencies(target, kits, out);
        }
    }
}

fn hash_text(hasher: &mut Sha256, label: &str, value: &str) {
    hasher.update(label.as_bytes());
    hasher.update(b"\0");
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn hash_file(hasher: &mut Sha256, label: &str, path: &Path) -> anyhow::Result<()> {
    hasher.update(label.as_bytes());
    hasher.update(b"\0");
    let mut file =
        fs::File::open(path).with_context(|| format!("open {} for fingerprint", path.display()))?;
    let length = file.metadata().map(|metadata| metadata.len()).unwrap_or(0);
    hasher.update(length.to_le_bytes());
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
    Ok(())
}

fn rustc_version() -> anyhow::Result<String> {
    rustc_version_in(Path::new("."))
}

fn rustc_version_in(dir: &Path) -> anyhow::Result<String> {
    let output = support::output_of(
        {
            let mut command = Command::new("rustc");
            command.arg("--version");
            command.current_dir(dir);
            command
        },
        "rustc --version",
    )?;
    let output = support::require_success(output, "rustc --version")?;
    Ok(text_of(&output.stdout))
}

fn hex(digest: impl AsRef<[u8]>) -> String {
    let mut text = String::new();
    for byte in digest.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn prepare_suite_build<'a>(
    suite: &'a Suite,
    app: &'a App,
    options: &BuildOptions,
) -> anyhow::Result<(BuildInput<'a>, CargoInfo)> {
    if !app.dir.join("Cargo.toml").is_file() {
        bail!("app checkout is missing at {}", app.dir.display());
    }
    let dir = support::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
    let fingerprint = fingerprint_suite(suite, app)?;
    if options.require_clean && fingerprint.dirty {
        bail!(
            "{} has uncommitted or untracked files; commit or clean it before building a reference artifact",
            app.name
        );
    }
    let facts = facts::facts_for(&dir)?;
    let (cargo, _) = cargo_package(&suite.root, app.package(), false)?;
    Ok((
        BuildInput {
            app_id: app.app_id(),
            package: app.package(),
            display_name: app.display_name(),
            version: facts.version.clone(),
            facts,
            manifest: app.manifest.clone(),
            source_dir: dir,
            cargo_root: suite.root.clone(),
            kit: Some(suite.kits_tag().to_string()).filter(|kit| !kit.is_empty()),
            standalone: false,
            fingerprint,
        },
        cargo,
    ))
}

/// Build one app in the suite workspace. The payload and archive are written
/// under `dist/<platform>/<app>/`.
pub fn build_suite_app(
    suite: &Suite,
    app: &App,
    options: &BuildOptions,
) -> anyhow::Result<PackageInfo> {
    let (input, cargo) = prepare_suite_build(suite, app, options)?;
    build_app(input, cargo)
}

/// Build one app in the suite workspace without creating its release archive.
/// Local development installs consume the staged payload directly.
pub fn build_suite_payload(
    suite: &Suite,
    app: &App,
    options: &BuildOptions,
) -> anyhow::Result<BuiltPayload> {
    let (input, cargo) = prepare_suite_build(suite, app, options)?;
    build_payload(input, cargo)
}

/// Build an app in its own repository, as the app release workflow does.
pub fn build_standalone_app(
    app: &Standalone,
    options: &BuildOptions,
) -> anyhow::Result<PackageInfo> {
    let dir = support::canonicalize(&app.root).unwrap_or_else(|_| app.root.clone());
    let fingerprint = fingerprint_standalone(app)?;
    if options.require_clean && fingerprint.dirty {
        bail!(
            "{} has uncommitted or untracked files; commit or clean it before building a release",
            app.app_id
        );
    }
    let facts = facts::facts_for(&dir)?;
    if facts.version != app.version {
        bail!(
            "version.toml says {} but the app facts say {}",
            app.version,
            facts.version
        );
    }
    let (cargo, _) = cargo_package(&dir, app.package(), true)?;
    build_app(
        BuildInput {
            app_id: &app.app_id,
            package: app.package(),
            display_name: app.display_name(),
            version: facts.version.clone(),
            facts,
            manifest: app.manifest.clone(),
            source_dir: dir,
            cargo_root: app.root.clone(),
            kit: None,
            standalone: true,
            fingerprint,
        },
        cargo,
    )
}

struct BuildInput<'a> {
    app_id: &'a str,
    package: &'a str,
    display_name: String,
    version: String,
    facts: BuildFacts,
    manifest: AppConfig,
    source_dir: PathBuf,
    cargo_root: PathBuf,
    kit: Option<String>,
    standalone: bool,
    fingerprint: SourceFingerprint,
}

fn build_payload(input: BuildInput<'_>, cargo: CargoInfo) -> anyhow::Result<BuiltPayload> {
    let platform = host_platform();
    let supported = match platform {
        "windows-x64" => !input.manifest.windows_skip,
        "linux-x64" => !input.manifest.linux_skip,
        _ => false,
    };
    if !supported {
        bail!("{} does not support {platform}", input.app_id);
    }
    if cargo.version != input.version {
        bail!(
            "{} Cargo package version {} does not match version.toml {}",
            input.app_id,
            cargo.version,
            input.version
        );
    }
    let gui = gui_bin(&input.manifest, input.package, &cargo.bins)?;
    let mut bins = cargo.bins.clone();
    bins.sort();

    let root = if input.standalone {
        input.source_dir.clone()
    } else {
        input.cargo_root.clone()
    };
    // App release workflows expect flat `dist/<archive>` assets, matching the
    // names their GitHub releases have always carried. A suite-local build
    // keeps one directory per platform and app so several apps can be built
    // into the same suite checkout.
    let out_dir = if input.standalone {
        root.join("dist")
    } else {
        artifacts_root(&root, input.app_id)
    };
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(&out_dir).with_context(|| format!("create {}", out_dir.display()))?;
    let archive_name = package::archive_name(input.app_id, &input.version, platform)?;
    let payload_name = archive_name
        .strip_suffix(".zip")
        .or_else(|| archive_name.strip_suffix(".tar.gz"))
        .unwrap_or(&archive_name)
        .to_string();
    let payload_dir = out_dir.join(&payload_name);
    fs::create_dir_all(&payload_dir)
        .with_context(|| format!("create {}", payload_dir.display()))?;

    let mut command = Command::new("cargo");
    if input.standalone {
        command.current_dir(&input.source_dir);
        command.args(["build", "--release", "--locked", "--bins"]);
    } else {
        command.current_dir(&input.cargo_root);
        command.args(["build", "--release", "-p", input.package]);
        if platform == "linux-x64"
            && let Some(extra) = input.manifest.linux_build.as_deref()
        {
            command.args(extra.split_whitespace());
        }
    }
    if !input.standalone {
        apply_local_kit_redirect(&mut command, &input.cargo_root);
        for arg in cargo_patch_args(&input.source_dir, &input.manifest)? {
            command.arg(arg);
        }
    }
    facts::apply_to(&mut command, &input.facts);
    run_streaming(command, &format!("cargo build for {}", input.app_id))?;

    let release_dir = cargo.target_dir.join("release");
    let bin_files = bins
        .iter()
        .map(|bin| format!("{bin}{}", support::exe_suffix()))
        .collect::<Vec<_>>();
    let gui_file = format!("{gui}{}", support::exe_suffix());
    if platform == "windows-x64" {
        for bin in &bin_files {
            let source = release_dir.join(bin);
            if !source.is_file() {
                bail!("release binary missing: {}", source.display());
            }
            copy_file(&source, &payload_dir.join(bin))?;
        }
        stage_windows_extras(&input.source_dir, &input.manifest, &payload_dir)?;
    } else {
        let bin_dir = payload_dir.join("bin");
        fs::create_dir_all(&bin_dir).with_context(|| format!("create {}", bin_dir.display()))?;
        for bin in &bin_files {
            let source = release_dir.join(bin);
            if !source.is_file() {
                bail!("release binary missing: {}", source.display());
            }
            let destination = bin_dir.join(bin);
            copy_file(&source, &destination)?;
            make_executable(&destination)?;
        }
        stage_linux_payload(
            &input.source_dir,
            input.app_id,
            &gui,
            &input.manifest,
            &payload_dir,
        )?;
    }

    Ok(BuiltPayload {
        app_id: input.app_id.to_string(),
        version: input.version,
        commit: input.fingerprint.commit,
        display_name: input.display_name,
        platform: platform.to_string(),
        payload_dir,
        bins: bin_files,
        gui_bin: gui_file,
        fingerprint: input.fingerprint.value,
        kit: input.kit,
    })
}

/// `--config` arguments that apply the app's `cargo_patch` entries when its
/// manifest is a member of the suite workspace (which ignores member-level
/// `[patch]` tables). Standalone builds use the app manifest's own patch.
fn cargo_patch_args(source_dir: &Path, manifest: &AppConfig) -> anyhow::Result<Vec<String>> {
    let mut args = Vec::new();
    for (package, relative) in &manifest.cargo_patch {
        let path = source_dir.join(relative);
        if !path.join("Cargo.toml").is_file() {
            bail!(
                "cargo_patch `{package}` has no Cargo.toml at {}",
                path.display()
            );
        }
        let path = support::canonicalize(&path).unwrap_or(path);
        let path = toml::Value::String(path.to_string_lossy().into_owned());
        args.push("--config".to_string());
        args.push(format!("patch.crates-io.{package}.path = {path}"));
    }
    Ok(args)
}

fn build_app(input: BuildInput<'_>, cargo: CargoInfo) -> anyhow::Result<PackageInfo> {
    let BuiltPayload {
        app_id,
        version,
        commit,
        display_name,
        platform,
        payload_dir,
        bins,
        gui_bin,
        fingerprint,
        kit,
    } = build_payload(input, cargo)?;
    let out_dir = payload_dir
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no output directory", payload_dir.display()))?;
    let archive_name = package::archive_name(&app_id, &version, &platform)?;
    let payload_name = payload_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            anyhow::anyhow!("{} has no payload directory name", payload_dir.display())
        })?;
    let archive = out_dir.join(&archive_name);
    if platform == "windows-x64" {
        package::create_zip(&payload_dir, &archive)?;
    } else {
        package::create_tar_gz(&payload_dir, payload_name, &archive)?;
    }
    let digest = digest_of_file(&archive)?;
    let size = fs::metadata(&archive)
        .with_context(|| format!("stat {}", archive.display()))?
        .len();
    let format = package::archive_format(&platform)?.to_string();
    Ok(PackageInfo {
        app_id,
        version,
        commit,
        display_name,
        platform,
        format,
        archive_name,
        archive,
        payload_dir,
        size,
        digest,
        bins,
        gui_bin,
        fingerprint,
        kit,
    })
}

/// The directory a plugin package's platform payload and archive are written
/// to: `dist/<platform>/plugins/<plugin-id>/`.
pub fn plugin_dist_dir(root: &Path, plugin_id: &str, platform: &str) -> PathBuf {
    root.join("dist")
        .join(platform)
        .join("plugins")
        .join(plugin_id)
}

/// The archive path a build of `plugin` writes for `platform`.
pub fn plugin_archive_path(
    root: &Path,
    plugin: &SuitePlugin,
    platform: &str,
) -> anyhow::Result<PathBuf> {
    let archive_name = package::archive_name(plugin.id.name(), &plugin.manifest.version, platform)?;
    Ok(plugin_dist_dir(root, plugin.id.name(), platform).join(archive_name))
}

/// The fingerprint used to decide whether a plugin package needs a new
/// archive. Unlike an app build it is a hash of the package contents and
/// manifest metadata, not of the repository commit: packaging copies files, so
/// the bytes being packaged are exactly what can change. The platform and the
/// plugin packaging version are inputs too, matching app fingerprints.
pub fn fingerprint_plugin(plugin: &SuitePlugin) -> anyhow::Result<SourceFingerprint> {
    plugins::validate_artifact_version(&plugin.id, &plugin.manifest.version)?;
    let dir = support::canonicalize(plugin.dir()).unwrap_or_else(|_| plugin.dir().to_path_buf());
    let commit = git::head(&dir).unwrap_or_else(|| "unknown".to_string());
    let dirty = if git::is_repo(&dir) {
        // Scope the status to the package directory so unrelated changes in a
        // parent suite checkout do not mark every plugin dirty.
        git::git_text_opt(
            &dir,
            &[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--",
                ".",
            ],
        )
        .is_some()
    } else {
        false
    };

    let mut hasher = Sha256::new();
    hash_text(&mut hasher, "version", PLUGIN_FINGERPRINT_VERSION);
    hash_text(&mut hasher, "platform", host_platform());
    hash_text(&mut hasher, "plugin-id", &plugin.id.to_string());
    hash_text(&mut hasher, "plugin-version", &plugin.manifest.version);
    hash_text(&mut hasher, "plugin-name", &plugin.manifest.name);
    hash_text(
        &mut hasher,
        "plugin-description",
        &plugin.manifest.description,
    );
    hash_text(
        &mut hasher,
        "plugin-window",
        if plugin.manifest.window {
            "true"
        } else {
            "false"
        },
    );
    let requires = plugin
        .requires
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    hash_text(&mut hasher, "plugin-requires", &requires);
    hash_text(
        &mut hasher,
        "plugin-platforms",
        &plugin.manifest.platforms.join(","),
    );
    for (platform, path) in &plugin.manifest.executable {
        hash_text(&mut hasher, &format!("plugin-executable-{platform}"), path);
    }
    if plugin.manifest.is_native() {
        hash_text(
            &mut hasher,
            "plugin-native-rules",
            PLUGIN_NATIVE_BUILD_RULES,
        );
        hash_text(
            &mut hasher,
            "plugin-abi-version",
            &plugin
                .manifest
                .abi_version
                .map(|version| version.to_string())
                .unwrap_or_default(),
        );
        for (platform, path) in &plugin.manifest.library {
            hash_text(&mut hasher, &format!("plugin-library-{platform}"), path);
        }
        hash_text(&mut hasher, "rustc", &rustc_version_in(&plugin.suite_root)?);
        let toolchain = plugin.suite_root.join("rust-toolchain.toml");
        if toolchain.is_file() {
            hash_file(&mut hasher, "rust-toolchain.toml", &toolchain)?;
        }
    }

    let files = if plugin.manifest.is_native() {
        native_source_files(plugin.dir(), &plugin.manifest)?
    } else {
        plugins::package_files(plugin.dir())?
    };
    let listing = files
        .iter()
        .map(|relative| relative.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>()
        .join("\n");
    hash_text(&mut hasher, "plugin-files", &listing);
    for relative in &files {
        let path = plugin.dir().join(relative);
        let label = format!(
            "plugin-file:{}",
            relative.to_string_lossy().replace('\\', "/")
        );
        hash_text(&mut hasher, &label, "");
        hash_text(
            &mut hasher,
            "mode",
            &format!("{:o}", plugin_file_mode(&path)),
        );
        hash_file(&mut hasher, &label, &path)?;
    }

    Ok(SourceFingerprint {
        value: hex(hasher.finalize()),
        commit,
        dirty,
    })
}

/// Package one configured plugin for the host platform.
///
/// The payload directory receives the package contents (`plugin.json`, assets
/// and, for a standalone plugin, its executables), and the platform archive is
/// written beside it under `dist/<platform>/plugins/<id>/`. An app-backed
/// plugin is packaged as a manifest-only directory with no binary.
pub fn build_suite_plugin(
    suite: &Suite,
    plugin: &SuitePlugin,
    options: &BuildOptions,
) -> anyhow::Result<PluginPackageInfo> {
    let platform = host_platform();
    // Re-read the package so a build never archives a directory whose manifest
    // or executable changed after the suite was loaded. A native library is
    // produced by this build and is not expected in the source tree yet.
    let manifest = PluginManifest::from_source_package(plugin.dir())
        .with_context(|| format!("plugin `{}` package {}", plugin.id, plugin.dir().display()))?;
    if !manifest.supports(platform) {
        bail!(
            "plugin `{}` is not available on {platform} (platforms: {})",
            plugin.id,
            manifest.platforms.join(", ")
        );
    }
    if manifest != plugin.manifest {
        bail!(
            "plugin `{plugin_id}` changed after it was loaded; load the suite again before building",
            plugin_id = plugin.id
        );
    }
    plugins::validate_source_package_members(plugin.dir(), &manifest)
        .with_context(|| format!("plugin `{}` package {}", plugin.id, plugin.dir().display()))?;
    plugins::validate_artifact_version(&plugin.id, &manifest.version)?;
    let fingerprint = fingerprint_plugin(plugin)?;
    if options.require_clean && fingerprint.dirty {
        bail!(
            "plugin `{}` has uncommitted or untracked files; commit or clean it before building a reference artifact",
            plugin.id
        );
    }

    let out_dir = plugin_dist_dir(&suite.root, plugin.id.name(), platform);
    let _ = fs::remove_dir_all(&out_dir);
    fs::create_dir_all(&out_dir).with_context(|| format!("create {}", out_dir.display()))?;
    let archive_name = package::archive_name(plugin.id.name(), &manifest.version, platform)?;
    let payload_name = archive_name
        .strip_suffix(".zip")
        .or_else(|| archive_name.strip_suffix(".tar.gz"))
        .unwrap_or(&archive_name)
        .to_string();
    let payload_dir = out_dir.join(&payload_name);
    if manifest.is_native() {
        build_native_plugin_payload(suite, plugin, &manifest, platform, &payload_dir)?;
    } else {
        copy_plugin_package(plugin.dir(), &payload_dir)?;
    }

    let archive = out_dir.join(&archive_name);
    if platform == "windows-x64" {
        package::create_zip(&payload_dir, &archive)?;
    } else {
        package::create_tar_gz(&payload_dir, &payload_name, &archive)?;
    }
    let digest = digest_of_file(&archive)?;
    let size = fs::metadata(&archive)
        .with_context(|| format!("stat {}", archive.display()))?
        .len();
    let format = package::archive_format(platform)?.to_string();
    let executable = manifest
        .executable_for(executable_platform_key(platform))
        .map(str::to_string);
    let library = manifest
        .library_for(executable_platform_key(platform))
        .map(str::to_string);

    Ok(PluginPackageInfo {
        id: plugin.id.clone(),
        entry: plugin.entry.clone(),
        name: manifest.name,
        version: manifest.version,
        platform: platform.to_string(),
        format,
        archive_name,
        archive,
        payload_dir,
        size,
        digest,
        requires: manifest.requires,
        executable,
        library,
        window: manifest.window,
        fingerprint: fingerprint.value,
        commit: fingerprint.commit,
    })
}

fn copy_plugin_package(source_dir: &Path, payload_dir: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(payload_dir).with_context(|| format!("create {}", payload_dir.display()))?;
    for relative in plugins::package_files(source_dir)? {
        let source = source_dir.join(&relative);
        let destination = payload_dir.join(&relative);
        copy_file(&source, &destination)?;
    }
    Ok(())
}

/// Regular source files that produce a native plugin library, used by the
/// content fingerprint. The build target directory, git metadata and any
/// pre-existing declared library outputs are not build inputs.
fn native_source_files(
    source_dir: &Path,
    manifest: &PluginManifest,
) -> anyhow::Result<Vec<PathBuf>> {
    let library_paths: BTreeSet<String> = manifest
        .library
        .values()
        .map(|path| plugins::normalize_manifest_path(path))
        .collect();
    let files = walk_files(source_dir, &["target", ".git"])?;
    Ok(files
        .into_iter()
        .filter(|relative| {
            let normalized = relative.to_string_lossy().replace('\\', "/");
            !library_paths.contains(&normalized)
        })
        .collect())
}

fn native_cargo_metadata(suite: &Suite, manifest_path: &Path) -> anyhow::Result<Metadata> {
    let mut command = Command::new("cargo");
    command.current_dir(&suite.root);
    command
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--locked",
            "--manifest-path",
        ])
        .arg(manifest_path);
    let output = support::output_of(command, "cargo metadata")?;
    let output = support::require_success(output, "cargo metadata")?;
    serde_json::from_slice(&output.stdout).context("parse cargo metadata JSON")
}

fn cdylib_file_name(target: &str, platform: &str) -> String {
    if platform == "windows-x64" {
        format!("{target}.dll")
    } else {
        format!("lib{target}.so")
    }
}

/// Build a native plugin's single cdylib target for the host platform with the
/// suite's pinned toolchain and shared target directory, then stage only
/// `plugin.json` and the declared platform library in the payload.
fn build_native_plugin_payload(
    suite: &Suite,
    plugin: &SuitePlugin,
    manifest: &PluginManifest,
    platform: &str,
    payload_dir: &Path,
) -> anyhow::Result<()> {
    let platform_key = executable_platform_key(platform);
    let relative = manifest.library_for(platform_key).ok_or_else(|| {
        anyhow::anyhow!(
            "native plugin `{}` has no {platform_key} library",
            plugin.id
        )
    })?;
    let source_dir = plugin.dir();
    let cargo_toml = source_dir.join("Cargo.toml");
    if !cargo_toml.is_file() {
        bail!(
            "native plugin `{}` has no Cargo.toml at {}",
            plugin.id,
            cargo_toml.display()
        );
    }
    // A plugin source inside an app checkout may be reached through the
    // suite's `apps/<app>` link. Cargo locates the workspace from the manifest
    // path as spelled, so canonicalize it: the app's own nested package must
    // not look like a member of the suite workspace.
    let cargo_toml = support::canonicalize(&cargo_toml).unwrap_or(cargo_toml);
    let metadata = native_cargo_metadata(suite, &cargo_toml)
        .with_context(|| format!("inspect Cargo package for plugin `{}`", plugin.id))?;
    if metadata.packages.len() != 1 {
        bail!(
            "native plugin `{}` source {} must be one Cargo package with exactly one cdylib target (found {} packages)",
            plugin.id,
            source_dir.display(),
            metadata.packages.len()
        );
    }
    let package = &metadata.packages[0];
    let cdylibs: Vec<&Target> = package
        .targets
        .iter()
        .filter(|target| target.kind.iter().any(|kind| kind == "cdylib"))
        .collect();
    if cdylibs.len() != 1 {
        bail!(
            "native plugin `{}` must define exactly one cdylib target (found {})",
            plugin.id,
            cdylibs.len()
        );
    }
    let target_name = &cdylibs[0].name;
    let built_name = cdylib_file_name(target_name, platform);
    let declared_name = Path::new(relative)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if declared_name != built_name {
        bail!(
            "native plugin `{}` declares {platform_key} library {relative:?}, but cdylib target `{target_name}` builds {built_name:?}; make the manifest library path end in {built_name:?}",
            plugin.id
        );
    }

    let target_dir = suite.root.join(".build").join("target");
    fs::create_dir_all(&target_dir).with_context(|| format!("create {}", target_dir.display()))?;
    let mut command = Command::new("cargo");
    command.current_dir(&suite.root);
    command
        .args(["build", "--release", "--locked", "--manifest-path"])
        .arg(&cargo_toml)
        .arg("--target-dir")
        .arg(&target_dir);
    run_streaming(
        command,
        &format!("cargo build for native plugin {}", plugin.id),
    )?;

    let built = target_dir.join("release").join(&built_name);
    if !built.is_file() {
        bail!(
            "native plugin `{}` build did not produce {}",
            plugin.id,
            built.display()
        );
    }
    fs::create_dir_all(payload_dir).with_context(|| format!("create {}", payload_dir.display()))?;
    copy_file(
        &source_dir.join(plugins::PLUGIN_MANIFEST_FILE),
        &payload_dir.join(plugins::PLUGIN_MANIFEST_FILE),
    )?;
    let destination = payload_dir.join(Path::new(&plugins::normalize_manifest_path(relative)));
    copy_file(&built, &destination)?;
    let packaged = PluginManifest::from_package(payload_dir).with_context(|| {
        format!(
            "validate native plugin `{}` payload at {}",
            plugin.id,
            payload_dir.display()
        )
    })?;
    if &packaged != manifest {
        bail!(
            "native plugin `{}` payload manifest does not match the source manifest",
            plugin.id
        );
    }
    Ok(())
}

fn plugin_file_mode(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o777)
            .unwrap_or(0o644)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0o644
    }
}

fn executable_platform_key(platform: &str) -> &'static str {
    if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    }
}

fn make_executable(path: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = fs::metadata(path)
            .with_context(|| format!("stat {}", path.display()))?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions)
            .with_context(|| format!("chmod {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn stage_windows_extras(
    source_dir: &Path,
    manifest: &AppConfig,
    payload_dir: &Path,
) -> anyhow::Result<()> {
    let settings = source_dir
        .join("packaging")
        .join("windows")
        .join("settings");
    if settings.is_dir() {
        copy_tree(&settings, &payload_dir.join("settings"))?;
    }
    let mut extras = BTreeMap::<String, PathBuf>::new();
    for name in ["LICENSE", "NOTICE"] {
        let candidate = source_dir.join(name);
        if candidate.is_file() {
            extras.insert(name.to_string(), candidate);
        }
    }
    for relative in &manifest.windows_extra {
        let source = source_dir.join(relative);
        if !source.is_file() {
            bail!(
                "{}: windows_extra file is missing: {}",
                source_dir.display(),
                relative
            );
        }
        let name = source
            .file_name()
            .map(|value| value.to_string_lossy().to_string())
            .ok_or_else(|| anyhow::anyhow!("{} has no file name", source.display()))?;
        if extras.insert(name.clone(), source.clone()).is_some() {
            bail!("windows_extra has two files named {name}");
        }
    }
    for (name, source) in extras {
        copy_file(&source, &payload_dir.join(name))?;
    }
    Ok(())
}

fn stage_linux_payload(
    source_dir: &Path,
    app_id: &str,
    gui: &str,
    manifest: &AppConfig,
    payload_dir: &Path,
) -> anyhow::Result<()> {
    let desktop = source_dir
        .join("packaging")
        .join("linux")
        .join(format!("{app_id}.desktop"));
    let desktop_text =
        fs::read_to_string(&desktop).with_context(|| format!("read {}", desktop.display()))?;
    let mut replaced = false;
    let desktop_text = desktop_text
        .lines()
        .map(|line| {
            if line.starts_with("Exec=") {
                replaced = true;
                format!("Exec=__WARP_SUITE_BIN__/{gui}")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    if !replaced {
        bail!("{} has no Exec= line", desktop.display());
    }
    let applications = payload_dir.join("applications");
    fs::create_dir_all(&applications)
        .with_context(|| format!("create {}", applications.display()))?;
    write_text(
        &applications.join(format!("{app_id}.desktop")),
        &desktop_text,
    )?;

    let fallback_prefix = app_id.replace('-', "");
    let prefix = manifest.icon_prefix.as_deref().unwrap_or(&fallback_prefix);
    let icons_dir = source_dir.join("packaging").join("linux").join("icons");
    let mut copied_png = false;
    if icons_dir.is_dir() {
        for entry in
            fs::read_dir(&icons_dir).with_context(|| format!("read {}", icons_dir.display()))?
        {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            let Some(rest) = name.strip_prefix(&format!("{prefix}-")) else {
                continue;
            };
            let Some(size) = rest.strip_suffix(".png") else {
                continue;
            };
            if size.parse::<u32>().is_err() {
                continue;
            }
            let target = payload_dir
                .join("icons")
                .join("hicolor")
                .join(format!("{size}x{size}"))
                .join("apps")
                .join(format!("{prefix}.png"));
            copy_file(&entry.path(), &target)?;
            copied_png = true;
        }
    }
    if !copied_png {
        bail!("no PNG icons match packaging/linux/icons/{prefix}-*.png");
    }
    if let Some(svg) = manifest.scalable_svg.as_deref() {
        let source = source_dir.join(svg);
        let target = payload_dir
            .join("icons")
            .join("hicolor")
            .join("scalable")
            .join("apps")
            .join(format!("{prefix}.svg"));
        copy_file(&source, &target)?;
    }
    let share = source_dir.join("share");
    if share.is_dir() {
        copy_tree(&share, &payload_dir.join("share"))?;
    }
    if let Some(hook) = manifest.linux_extra_build.as_deref() {
        if cfg!(windows) {
            bail!("{app_id} declares a Linux-only build hook on Windows");
        }
        let hook_path = if Path::new(hook).is_absolute() {
            PathBuf::from(hook)
        } else {
            source_dir.join(hook)
        };
        if !hook_path.is_file() {
            bail!("linux_extra_build hook is missing: {}", hook_path.display());
        }
        let mut command = Command::new(&hook_path);
        command.current_dir(source_dir).arg(payload_dir);
        run_streaming(command, &format!("{app_id} linux_extra_build hook"))?;
    }
    // Keep the Linux tarball's top-level licence files in step with the
    // Windows payload. The suite assembler still merges only the documented
    // bin/applications/icons/share trees, so these never leak into a combined
    // suite by accident.
    for name in ["LICENSE", "NOTICE"] {
        let source = source_dir.join(name);
        if source.is_file() {
            copy_file(&source, &payload_dir.join(name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn fixture() -> (tempfile::TempDir, Suite, App) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        fs::create_dir_all(root.join("kits/k1/src")).expect("mkdir");
        fs::create_dir_all(root.join("kits/k2/src")).expect("mkdir");
        fs::write(root.join("Cargo.toml"), "[workspace]\n").expect("write");
        fs::write(root.join("Cargo.lock"), "lock").expect("write");
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.100\"\n",
        )
        .expect("write");
        fs::write(
            root.join("kits/k1/Cargo.toml"),
            "[package]\nname = \"k1\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("write");
        fs::write(root.join("kits/k1/src/lib.rs"), "pub fn one() {}\n").expect("write");
        fs::write(
            root.join("kits/k2/Cargo.toml"),
            "[package]\nname = \"k2\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        )
        .expect("write");
        fs::write(root.join("kits/k2/src/lib.rs"), "pub fn other() {}\n").expect("write");
        let app = root.join("apps/app");
        fs::create_dir_all(&app).expect("mkdir");
        fs::write(
            app.join("Cargo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
             [dependencies]\nk1 = { path = \"../../kits/k1\" }\n",
        )
        .expect("write");
        fs::write(app.join("app.toml"), "[app]\npackage = \"app\"\n").expect("write");
        fs::write(app.join("version.toml"), "version = \"0.1.0\"\n").expect("write");
        git(&app, &["init", "--quiet", "-b", "main"]);
        git(&app, &["config", "user.email", "test@example.com"]);
        git(&app, &["config", "user.name", "Test"]);
        git(&app, &["add", "."]);
        git(&app, &["commit", "--quiet", "-m", "init"]);
        fs::write(
            root.join("suite.toml"),
            "[suite]\nversion = \"0.2.0\"\n[kits]\ntag = \"kits-v0.2.0\"\n\
             [apps.app]\nrepo = \"x/app\"\ntag = \"v0.1.0\"\n",
        )
        .expect("write");
        let suite = Suite::load(&root).expect("load suite");
        let app = suite.app("app").expect("app").clone();
        (tmp, suite, app)
    }

    #[test]
    fn fingerprint_is_stable_and_changes_with_kits_or_the_app_commit() {
        let (_tmp, suite, app) = fixture();
        let first = fingerprint_suite(&suite, &app).expect("fingerprint");
        assert!(!first.dirty);
        assert_eq!(
            first.value,
            fingerprint_suite(&suite, &app).expect("fingerprint").value
        );

        fs::write(suite.root.join("kits/k1/src/lib.rs"), "pub fn two() {}\n").expect("write");
        let kit_changed = fingerprint_suite(&suite, &app).expect("fingerprint");
        assert_ne!(first.value, kit_changed.value);

        let before = kit_changed.value;
        // This app does not depend on k2, so a change there leaves it alone.
        fs::write(
            suite.root.join("kits/k2/src/lib.rs"),
            "pub fn changed() {}\n",
        )
        .expect("write");
        assert_eq!(
            fingerprint_suite(&suite, &app).expect("fingerprint").value,
            before
        );
        fs::write(
            app.dir.join("app.toml"),
            "[app]\npackage = \"app\"\nnotes = \"x\"\n",
        )
        .expect("write");
        let dirty = fingerprint_suite(&suite, &app).expect("fingerprint");
        assert!(dirty.dirty);
        git(&app.dir, &["add", "."]);
        git(&app.dir, &["commit", "--quiet", "-m", "two"]);
        let committed = fingerprint_suite(&suite, &app).expect("fingerprint");
        assert!(!committed.dirty);
        assert_ne!(before, committed.value);
    }

    #[test]
    fn fingerprint_ignores_suite_and_workspace_version_churn() {
        let (_tmp, suite, app) = fixture();
        fs::write(
            suite.root.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\n\n[workspace.package]\n\
             version = \"0.2.0\"\nedition = \"2024\"\n",
        )
        .expect("write");
        let first = fingerprint_suite(&suite, &app).expect("fingerprint");

        // The old hook rewrote both of these on every commit. Neither is a
        // build input, so neither may invalidate the app.
        fs::write(suite.root.join("version.toml"), "version = \"9.9.9\"\n").expect("write");
        fs::write(
            suite.root.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\n\n[workspace.package]\n\
             version = \"9.9.9\"\nedition = \"2024\"\n",
        )
        .expect("write");
        assert_eq!(
            fingerprint_suite(&suite, &app).expect("fingerprint").value,
            first.value
        );

        // A real workspace edit still counts.
        fs::write(
            suite.root.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = []\n\n[workspace.package]\n\
             version = \"9.9.9\"\nedition = \"2024\"\n",
        )
        .expect("write");
        let workspace_changed = fingerprint_suite(&suite, &app).expect("fingerprint").value;
        assert_ne!(workspace_changed, first.value);

        // A kit manifest version does count: warpui-kit-core embeds it.
        fs::write(
            suite.root.join("kits/k1/Cargo.toml"),
            "[package]\nname = \"k1\"\nversion = \"0.2.225\"\nedition = \"2024\"\n",
        )
        .expect("write");
        assert_ne!(
            fingerprint_suite(&suite, &app).expect("fingerprint").value,
            workspace_changed
        );
    }

    #[test]
    fn cargo_patch_entries_become_quoted_config_arguments() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("vendor/dep")).expect("mkdir");
        fs::write(
            dir.path().join("vendor/dep/Cargo.toml"),
            "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n",
        )
        .expect("write");
        let manifest: AppConfig =
            toml::from_str("package = \"app\"\ncargo_patch = { dep = \"vendor/dep\" }\n")
                .expect("manifest");
        let args = cargo_patch_args(dir.path(), &manifest).expect("args");
        let expected_path =
            support::canonicalize(&dir.path().join("vendor/dep")).expect("canonical");
        let expected_path = toml::Value::String(expected_path.to_string_lossy().into_owned());
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "--config");
        assert_eq!(
            args[1],
            format!("patch.crates-io.dep.path = {expected_path}")
        );
    }

    #[test]
    fn cargo_patch_rejects_a_missing_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let manifest: AppConfig =
            toml::from_str("package = \"app\"\ncargo_patch = { dep = \"missing\" }\n")
                .expect("manifest");
        let error = cargo_patch_args(dir.path(), &manifest).expect_err("missing path");
        assert!(error.to_string().contains("no Cargo.toml at"), "{error}");
    }

    #[test]
    fn local_kit_redirect_points_git_fetch_at_local_checkout() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut command = Command::new("cargo");
        apply_local_kit_redirect(&mut command, dir.path());
        let envs: std::collections::HashMap<String, String> = command
            .get_envs()
            .filter_map(|(key, value)| {
                Some((
                    key.to_string_lossy().into_owned(),
                    value?.to_string_lossy().into_owned(),
                ))
            })
            .collect();
        assert_eq!(envs.get("GIT_CONFIG_COUNT").map(String::as_str), Some("1"));
        let key = format!("url.{}.insteadOf", local_git_url(dir.path()));
        assert!(key.starts_with("url.file://"), "{key}");
        assert!(!key.contains('\\'), "{key}");
        assert_eq!(
            envs.get("GIT_CONFIG_KEY_0").map(String::as_str),
            Some(key.as_str())
        );
        assert_eq!(
            envs.get("GIT_CONFIG_VALUE_0").map(String::as_str),
            Some(KIT_GIT_URL)
        );
    }
}
