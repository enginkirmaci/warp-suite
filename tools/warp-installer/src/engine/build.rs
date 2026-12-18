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
use super::support::{
    self, copy_file, copy_tree, digest_of_file, host_platform, run_streaming, text_of, walk_files,
    write_text,
};

/// Bump when the payload or package layout changes; it is part of every app
/// fingerprint and forces a rebuild after a packaging change.
pub const FINGERPRINT_VERSION: &str = "warp-suite-packages-v1";

const WINDOWS_INSTALLER_TEMPLATE: &str = include_str!("../../templates/windows-installer.iss");

#[derive(Clone, Debug)]
pub struct SourceFingerprint {
    pub value: String,
    pub commit: String,
    pub dirty: bool,
}

#[derive(Clone, Debug, Default)]
pub struct BuildOptions {
    pub installer: bool,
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
    pub installer: Option<PathBuf>,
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
    }
    command.current_dir(root);
    let output = support::output_of(command, "cargo metadata")?;
    let output = support::require_success(output, "cargo metadata")?;
    serde_json::from_slice(&output.stdout).context("parse cargo metadata JSON")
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
    let dir = std::fs::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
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

pub fn fingerprint_standalone(app: &Standalone) -> anyhow::Result<SourceFingerprint> {
    let dir = std::fs::canonicalize(&app.root).unwrap_or_else(|_| app.root.clone());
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
            hash_file(hasher, relative, &path)?;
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
    let output = support::output_of(
        {
            let mut command = Command::new("rustc");
            command.arg("--version");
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

/// Build one app in the suite workspace. The payload and archive are written
/// under `dist/<platform>/<app>/`.
pub fn build_suite_app(
    suite: &Suite,
    app: &App,
    options: &BuildOptions,
) -> anyhow::Result<PackageInfo> {
    if !app.dir.join("Cargo.toml").is_file() {
        bail!("app checkout is missing at {}", app.dir.display());
    }
    let dir = std::fs::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
    let fingerprint = fingerprint_suite(suite, app)?;
    if options.require_clean && fingerprint.dirty {
        bail!(
            "{} has uncommitted or untracked files; commit or clean it before building a reference artifact",
            app.name
        );
    }
    let facts = facts::facts_for(&dir)?;
    let (cargo, _) = cargo_package(&suite.root, app.package(), false)?;
    build_app(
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
        options,
    )
}

/// Build an app in its own repository, as the app release workflow does.
pub fn build_standalone_app(
    app: &Standalone,
    options: &BuildOptions,
) -> anyhow::Result<PackageInfo> {
    let dir = std::fs::canonicalize(&app.root).unwrap_or_else(|_| app.root.clone());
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
        options,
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

fn build_app(
    input: BuildInput<'_>,
    cargo: CargoInfo,
    options: &BuildOptions,
) -> anyhow::Result<PackageInfo> {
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
    let installer = if platform == "windows-x64" && options.installer {
        build_windows_installer(&InstallerRequest {
            source_dir: &input.source_dir,
            app_id: input.app_id,
            display_name: &input.display_name,
            gui_file: &gui_file,
            version: &input.version,
            manifest: &input.manifest,
            payload_dir: &payload_dir,
            out_dir: &out_dir,
        })?
    } else {
        None
    };

    Ok(PackageInfo {
        app_id: input.app_id.to_string(),
        version: input.version,
        commit: input.fingerprint.commit,
        display_name: input.display_name,
        platform: platform.to_string(),
        format: package::archive_format(platform)?.to_string(),
        archive_name,
        archive,
        payload_dir,
        size,
        digest,
        bins: bin_files,
        gui_bin: gui_file,
        fingerprint: input.fingerprint.value,
        kit: input.kit,
        installer,
    })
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

struct InstallerRequest<'a> {
    source_dir: &'a Path,
    app_id: &'a str,
    display_name: &'a str,
    gui_file: &'a str,
    version: &'a str,
    manifest: &'a AppConfig,
    payload_dir: &'a Path,
    out_dir: &'a Path,
}

fn build_windows_installer(request: &InstallerRequest<'_>) -> anyhow::Result<Option<PathBuf>> {
    let InstallerRequest {
        source_dir,
        app_id,
        display_name,
        gui_file,
        version,
        manifest,
        payload_dir,
        out_dir,
    } = request;
    let Some(app_guid) = manifest.windows_app_id.as_deref() else {
        return Ok(None);
    };
    if !is_inno_guid(app_guid) {
        bail!(
            "{app_id}: windows_app_id `{app_guid}` is not a bare GUID \
             (XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX)"
        );
    }
    let icon_source = source_dir
        .join("packaging")
        .join("windows")
        .join(format!("{app_id}.ico"));
    if !icon_source.is_file() {
        bail!(
            "{app_id}: windows_app_id is set but the installer icon is missing: {}",
            icon_source.display()
        );
    }
    let icon_name = format!("{app_id}.ico");
    let temp = tempfile::tempdir().context("create Windows installer temp directory")?;
    copy_file(&icon_source, &temp.path().join(&icon_name))?;
    let script = render_windows_installer_script(
        app_id,
        app_guid,
        display_name,
        gui_file,
        &icon_name,
        manifest.windows_installer_code.as_deref(),
    );
    let script_path = temp.path().join(format!("{app_id}.iss"));
    write_text(&script_path, &script)?;
    let payload_dir = std::path::absolute(payload_dir)
        .with_context(|| format!("resolve {}", payload_dir.display()))?;
    let out_dir =
        std::path::absolute(out_dir).with_context(|| format!("resolve {}", out_dir.display()))?;
    let mut command = Command::new("iscc");
    command.current_dir(temp.path());
    command
        .arg(format!("/DMyAppVersion={version}"))
        .arg(format!("/DMySourceDir={}", payload_dir.display()))
        .arg(format!("/DMyOutputDir={}", out_dir.display()))
        .arg(&script);
    let output = support::output_of(command, "Inno Setup compiler (iscc)")?;
    support::require_success(output, "Inno Setup compiler (iscc)")?;
    let mut installers = Vec::new();
    for entry in fs::read_dir(&out_dir).with_context(|| format!("read {}", out_dir.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with("-setup-x64.exe") {
            installers.push(entry.path());
        }
    }
    if installers.len() > 1 {
        bail!(
            "iscc wrote more than one installer under {}: {}",
            out_dir.display(),
            installers
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(installers.pop())
}

fn is_inno_guid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                *byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

fn render_windows_installer_script(
    app_key: &str,
    app_guid: &str,
    display_name: &str,
    gui_exe: &str,
    icon_file: &str,
    extra_code: Option<&str>,
) -> String {
    WINDOWS_INSTALLER_TEMPLATE
        .replace("@APP_KEY@", app_key)
        .replace("@APP_GUID@", app_guid)
        .replace("@DISPLAY_NAME@", display_name)
        .replace("@GUI_EXE@", gui_exe)
        .replace("@ICON_FILE@", icon_file)
        .replace(
            "@EXTRA_CODE@",
            extra_code.map(str::trim_end).unwrap_or_default(),
        )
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
    fn shared_installer_template_consumes_app_metadata() {
        let guid = "38C4E2B5-E78B-47BE-8243-65CB710D75AA";
        let code = "[Code]\nprocedure RemoveOwnedValue;\nbegin\nend;";
        let script = render_windows_installer_script(
            "warp-scribe",
            guid,
            "Warp Scribe",
            "warp-scribe.exe",
            "warp-scribe.ico",
            Some(code),
        );
        assert!(script.contains(&format!("AppId={{{{{guid}}}")), "{script}");
        assert!(script.contains("AppName=Warp Scribe"), "{script}");
        assert!(
            script.contains("OutputBaseFilename=warp-scribe-{#MyAppVersion}-setup-x64"),
            "{script}"
        );
        assert!(script.contains("SetupIconFile=warp-scribe.ico"), "{script}");
        assert!(
            script.contains("Source: \"{#MySourceDir}\\*\"; DestDir: \"{app}\"; Flags: ignoreversion recursesubdirs createallsubdirs"),
            "{script}"
        );
        assert!(script.contains(code), "{script}");
        assert!(!script.contains("@APP_"), "{script}");
        assert!(!script.contains("@EXTRA_CODE@"), "{script}");

        let plain = render_windows_installer_script(
            "warp-notes",
            "7C41E3D8-52A6-4B19-9F0E-2D8B6A5C4E11",
            "Warp Notes",
            "warp-notes.exe",
            "warp-notes.ico",
            None,
        );
        assert!(!plain.contains("[Code]"), "{plain}");
        assert!(!plain.contains("@EXTRA_CODE@"), "{plain}");
        assert!(is_inno_guid(guid));
        assert!(!is_inno_guid(&format!("{{{guid}}}")));
        assert!(!is_inno_guid("not-a-guid"));
    }

    #[test]
    fn installer_is_only_built_for_a_valid_windows_app_id() {
        let manifest = AppConfig::default();
        let none = build_windows_installer(&InstallerRequest {
            source_dir: Path::new("."),
            app_id: "warp-pomodoro",
            display_name: "Warp Pomodoro",
            gui_file: "warp-pomodoro.exe",
            version: "1.0.0",
            manifest: &manifest,
            payload_dir: Path::new("."),
            out_dir: Path::new("."),
        })
        .expect("no installer declaration");
        assert!(none.is_none());

        let invalid = AppConfig {
            windows_app_id: Some("{not-a-guid}".to_string()),
            ..AppConfig::default()
        };
        let error = build_windows_installer(&InstallerRequest {
            source_dir: Path::new("."),
            app_id: "warp-pomodoro",
            display_name: "Warp Pomodoro",
            gui_file: "warp-pomodoro.exe",
            version: "1.0.0",
            manifest: &invalid,
            payload_dir: Path::new("."),
            out_dir: Path::new("."),
        })
        .expect_err("invalid installer id")
        .to_string();
        assert!(error.contains("windows_app_id"), "{error}");
    }
}
