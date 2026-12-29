//! Per-user installation of channel payloads and the state that lets a team
//! machine skip what it already has.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{lock_registry, register_at, scan_bundle};
use warpui_kit_platform::packages::{
    PackageId, PackageKind, PackageRecord, PackageRegistry, PackageSource, PackagesFile,
};
use warpui_kit_platform::{paths, registry};

use super::config::{App, Suite};
use super::git::{remove_file_if_exists, short_head};
use super::package;
use super::plugins;
use super::running::{self, ClosePrompt};
use super::support::{
    canonicalize, copy_file, copy_tree, host_platform, sha256_hex, walk_files, write_text,
};

const STATE_SCHEMA_VERSION: u32 = 1;
const BUNDLE_STATE_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelState {
    #[serde(default = "state_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub apps: BTreeMap<String, InstalledApp>,
    /// Channel-installed plugin packages, keyed by bare plugin id. Absent from
    /// state files written before plugin packages were installable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugins: BTreeMap<String, InstalledChannelPlugin>,
}

fn state_schema() -> u32 {
    STATE_SCHEMA_VERSION
}

impl Default for ChannelState {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            apps: BTreeMap::new(),
            plugins: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledApp {
    pub channel: String,
    pub platform: String,
    pub version: String,
    pub commit: String,
    pub digest: String,
    pub format: String,
    pub mode: String,
    pub executable: PathBuf,
    #[serde(default)]
    pub files: Vec<PathBuf>,
}

/// One channel-installed plugin package. It mirrors [`InstalledApp`] for the
/// fields `channel update` needs to skip an unchanged digest and remove stale
/// files; an app-backed plugin has no executable.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstalledChannelPlugin {
    pub channel: String,
    pub platform: String,
    pub version: String,
    pub commit: String,
    pub digest: String,
    pub format: String,
    #[serde(default)]
    pub executable: Option<PathBuf>,
    #[serde(default)]
    pub files: Vec<PathBuf>,
}

pub fn state_file() -> PathBuf {
    paths::suite_root().join("channel-state.json")
}

pub fn load_state(path: &Path) -> anyhow::Result<ChannelState> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ChannelState::default());
        }
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let state: ChannelState =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    if state.schema_version != STATE_SCHEMA_VERSION {
        bail!(
            "{} has schema_version {}, not the current {STATE_SCHEMA_VERSION}",
            path.display(),
            state.schema_version
        );
    }
    Ok(state)
}

pub fn save_state(path: &Path, state: &ChannelState) -> anyhow::Result<()> {
    let mut text = serde_json::to_string_pretty(state).context("serialize channel state")?;
    text.push('\n');
    write_text(path, &text)
}

/// What a combined-suite install wrote. This is separate from the channel
/// state: a combined bundle carries no per-app artifact digests.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BundleInstallState {
    #[serde(default = "bundle_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub files: Vec<PathBuf>,
    #[serde(default)]
    pub apps: BTreeMap<String, PathBuf>,
    /// Package records this bundle registered, in canonical id order.
    #[serde(default)]
    pub packages: Vec<PackageId>,
    /// The extracted bundle directory these packages came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<PathBuf>,
}

fn bundle_schema() -> u32 {
    BUNDLE_STATE_SCHEMA_VERSION
}

impl Default for BundleInstallState {
    fn default() -> Self {
        Self {
            schema_version: BUNDLE_STATE_SCHEMA_VERSION,
            platform: String::new(),
            files: Vec::new(),
            apps: BTreeMap::new(),
            packages: Vec::new(),
            bundle: None,
        }
    }
}

pub fn bundle_state_file() -> PathBuf {
    paths::suite_root().join("bundle-install.json")
}

pub fn load_bundle_state(path: &Path) -> anyhow::Result<BundleInstallState> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BundleInstallState::default());
        }
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let state: BundleInstallState =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    if state.schema_version != BUNDLE_STATE_SCHEMA_VERSION {
        bail!(
            "{} has schema_version {}, not the current {BUNDLE_STATE_SCHEMA_VERSION}",
            path.display(),
            state.schema_version
        );
    }
    Ok(state)
}

pub fn save_bundle_state(path: &Path, state: &BundleInstallState) -> anyhow::Result<()> {
    let mut text = serde_json::to_string_pretty(state).context("serialize bundle-install state")?;
    text.push('\n');
    write_text(path, &text)
}

/// Whether a combined suite bundle is installed, including a package-indexed
/// bundle whose app packages were all toggled off.
pub fn bundle_state_installed(state: &BundleInstallState) -> bool {
    state
        .bundle
        .as_ref()
        .is_some_and(|path| !path.as_os_str().is_empty())
        || !state.packages.is_empty()
        || !state.apps.is_empty()
        || !state.files.is_empty()
}

/// The package registry that shares its directory with a channel-state file.
pub fn package_registry_for(channel_state_path: &Path) -> PackageRegistry {
    PackageRegistry::at(channel_state_path.with_file_name("packages.json"))
}

/// The bundle install state beside a channel-state file.
pub fn bundle_state_for(channel_state_path: &Path) -> PathBuf {
    channel_state_path.with_file_name("bundle-install.json")
}

/// A copy of one file captured before a multi-file install operation so a
/// failed operation can restore it exactly. Restoring skips a file that still
/// has its captured contents, so read-only failure-injection directories are
/// not touched unnecessarily.
#[derive(Clone, Debug)]
pub(super) struct FileSnapshot {
    path: PathBuf,
    bytes: Option<Vec<u8>>,
    #[cfg(unix)]
    mode: Option<u32>,
}

impl FileSnapshot {
    pub(super) fn capture(path: &Path) -> anyhow::Result<Self> {
        let bytes = match fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", path.display()));
            }
        };
        #[cfg(unix)]
        let mode = if bytes.is_some() {
            use std::os::unix::fs::PermissionsExt as _;
            fs::metadata(path)
                .ok()
                .map(|metadata| metadata.permissions().mode() & 0o7777)
        } else {
            None
        };
        Ok(Self {
            path: path.to_path_buf(),
            bytes,
            #[cfg(unix)]
            mode,
        })
    }

    /// A snapshot of a path that did not exist before this operation.
    pub(super) fn missing(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            bytes: None,
            #[cfg(unix)]
            mode: None,
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn restore(&self) -> anyhow::Result<()> {
        let current = match fs::read(&self.path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                return Err(error).with_context(|| format!("read {}", self.path.display()));
            }
        };
        if current == self.bytes {
            return Ok(());
        }
        match &self.bytes {
            Some(bytes) => {
                super::support::write_bytes_atomic(&self.path, bytes)
                    .with_context(|| format!("restore {}", self.path.display()))?;
                #[cfg(unix)]
                if let Some(mode) = self.mode {
                    use std::os::unix::fs::PermissionsExt as _;
                    fs::set_permissions(&self.path, fs::Permissions::from_mode(mode))
                        .with_context(|| format!("restore mode of {}", self.path.display()))?;
                }
                Ok(())
            }
            None => {
                let _ = remove_file_if_exists(&self.path)?;
                Ok(())
            }
        }
    }
}

/// Where an install puts its files. The command uses environment defaults;
/// tests pass a temporary tree so nothing touches a real home directory.
#[derive(Clone, Debug)]
pub struct InstallRoots {
    pub windows_prefix: PathBuf,
    pub bin_root: PathBuf,
    pub data_root: PathBuf,
    pub appdata: PathBuf,
    /// Station's installed plugin packages, `~/.warp/station/plugins/`.
    pub station_plugins: PathBuf,
}

impl InstallRoots {
    pub fn from_env() -> Self {
        let home = paths::home();
        let windows_prefix = std::env::var_os("WARP_SUITE_PREFIX")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(|root| PathBuf::from(root).join("Programs").join("warp-suite"))
            })
            .unwrap_or_else(|| {
                home.join("AppData")
                    .join("Local")
                    .join("Programs")
                    .join("warp-suite")
            });
        let bin_root = std::env::var_os("WARP_SUITE_BIN")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("XDG_BIN_HOME").map(PathBuf::from))
            .unwrap_or_else(|| home.join(".local").join("bin"));
        let data_root = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        let station_plugins = paths::suite_root().join("station").join("plugins");
        Self {
            windows_prefix,
            bin_root,
            data_root,
            appdata,
            station_plugins,
        }
    }
}

pub struct PayloadInfo<'a> {
    pub app_id: &'a str,
    pub platform: &'a str,
    pub version: &'a str,
    pub commit: &'a str,
    pub digest: &'a str,
    pub format: &'a str,
    pub bins: &'a [String],
    pub gui_bin: &'a str,
    pub display_name: &'a str,
    pub channel: &'a str,
}

/// Per-install choices shared by the archive, local and bundle install paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstallOptions {
    /// Skip creating Windows Start Menu shortcuts for installed apps.
    pub no_shortcut: bool,
}

/// Install one verified payload. With `previous`, files the old version owned
/// but the new one does not are removed; the replace itself is stage-then-swap
/// on the per-app Windows directory and a recorded copy on Linux.
pub fn install_archive(
    archive: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
) -> anyhow::Result<InstalledApp> {
    install_archive_with(
        archive,
        info,
        previous,
        registry_path,
        roots,
        options,
        false,
    )
}

/// Install a fresh package payload for `packages on`; a failed install removes
/// the files this call wrote instead of leaving a partial install.
pub(super) fn install_archive_fresh(
    archive: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
) -> anyhow::Result<InstalledApp> {
    install_archive_with(archive, info, previous, registry_path, roots, options, true)
}

fn install_archive_with(
    archive: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
    cleanup_on_failure: bool,
) -> anyhow::Result<InstalledApp> {
    let tmp = tempfile::tempdir().context("create payload staging directory")?;
    let extracted = tmp.path().join("extracted");
    match info.format {
        "zip" => package::extract_zip(archive, &extracted)?,
        "tar.gz" => package::extract_tar_gz(archive, &extracted)?,
        other => bail!("unsupported payload format `{other}`"),
    }
    let payload = package::payload_root(&extracted)?;
    install_payload_dir_with(
        &payload,
        info,
        previous,
        registry_path,
        roots,
        options,
        cleanup_on_failure,
    )
}

/// Install a payload directory already staged by a build. This is the
/// archive-free path used by local development builds.
pub(super) fn install_payload_dir(
    payload: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
) -> anyhow::Result<InstalledApp> {
    install_payload_dir_with(
        payload,
        info,
        previous,
        registry_path,
        roots,
        options,
        false,
    )
}

/// Install a fresh local payload for `packages on`; a failed install removes
/// the files this call wrote instead of leaving a partial install.
pub(super) fn install_payload_dir_fresh(
    payload: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
) -> anyhow::Result<InstalledApp> {
    install_payload_dir_with(payload, info, previous, registry_path, roots, options, true)
}

fn install_payload_dir_with(
    payload: &Path,
    info: &PayloadInfo<'_>,
    previous: Option<&InstalledApp>,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
    cleanup_on_failure: bool,
) -> anyhow::Result<InstalledApp> {
    for bin in info.bins {
        let path = if info.platform == "windows-x64" {
            payload.join(bin)
        } else {
            payload.join("bin").join(bin)
        };
        if !path.is_file() {
            bail!("{} payload is missing {bin}", info.app_id);
        }
    }
    let (executable, files) = if info.platform == "windows-x64" {
        install_windows(
            payload,
            info,
            roots,
            registry_path,
            options,
            cleanup_on_failure,
        )?
    } else if info.platform == "linux-x64" {
        install_linux(payload, info, roots, registry_path, cleanup_on_failure)?
    } else {
        bail!("unsupported install platform `{}`", info.platform);
    };

    let installed = InstalledApp {
        channel: info.channel.to_string(),
        platform: info.platform.to_string(),
        version: info.version.to_string(),
        commit: info.commit.to_string(),
        digest: info.digest.to_string(),
        format: info.format.to_string(),
        mode: "installed".to_string(),
        executable,
        files,
    };

    if let Some(previous) = previous {
        let current: BTreeSet<&Path> = installed.files.iter().map(PathBuf::as_path).collect();
        for old in &previous.files {
            if !current.contains(old.as_path()) {
                let _ = remove_file_if_exists(old);
            }
        }
    }
    Ok(installed)
}

#[derive(Clone, Debug, Default)]
pub struct LocalInstallSummary {
    pub installed: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
}

/// One local app that passed the skip and dry-run checks and will be installed
/// after the running-process preflight.
struct PlannedLocal {
    app_name: String,
    version: String,
    payload_dir: PathBuf,
    bins: Vec<String>,
    gui_bin: String,
    digest: String,
    commit: String,
    display_name: String,
    previous: Option<InstalledApp>,
    updating: bool,
}

pub(super) fn payload_bins(payload: &Path, platform: &str) -> anyhow::Result<Vec<String>> {
    let directory = if platform == "windows-x64" {
        payload.to_path_buf()
    } else {
        payload.join("bin")
    };
    let mut bins = Vec::new();
    for entry in
        fs::read_dir(&directory).with_context(|| format!("read {}", directory.display()))?
    {
        let entry = entry?;
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if platform == "windows-x64" && !name.ends_with(".exe") {
            continue;
        }
        bins.push(name);
    }
    bins.sort();
    if bins.is_empty() {
        bail!("{} has no {} binaries", payload.display(), platform);
    }
    Ok(bins)
}

pub(super) fn digest_of_payload(root: &Path) -> anyhow::Result<String> {
    let mut hasher = Sha256::new();
    for relative in walk_files(root, &[])? {
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        hasher.update((relative_text.len() as u64).to_le_bytes());
        hasher.update(relative_text.as_bytes());
        let path = root.join(&relative);
        let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(&data);
    }
    Ok(format!(
        "sha256:{}",
        sha256_hex(hasher.finalize().as_slice())
    ))
}

pub(super) fn payload_gui_bin(
    app: &App,
    bins: &[String],
    platform: &str,
) -> anyhow::Result<String> {
    let suffix = if platform == "windows-x64" {
        ".exe"
    } else {
        ""
    };
    let candidate = |stem: &str| format!("{stem}{suffix}");
    if let Some(gui) = app.manifest.gui_bin.as_deref() {
        let gui = candidate(gui);
        if bins.iter().any(|bin| bin == &gui) {
            return Ok(gui);
        }
        bail!(
            "{} gui_bin `{gui}` is not in the built payload (bins: {})",
            app.name,
            bins.join(", ")
        );
    }
    let package = candidate(app.package());
    if bins.iter().any(|bin| bin == &package) {
        return Ok(package);
    }
    bins.first()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("{} built payload has no binaries", app.name))
}

struct KnownLocalPayload {
    app_id: String,
    display_name: String,
    payload_dir: PathBuf,
}

/// Staged plugin build payload directory under `dist/<platform>/plugins/<id>/`.
pub(super) fn local_plugin_payload_dir(
    root: &Path,
    id: &str,
    version: &str,
    platform: &str,
) -> anyhow::Result<PathBuf> {
    let archive_name = package::archive_name(id, version, platform)?;
    let payload_name = archive_name
        .strip_suffix(".zip")
        .or_else(|| archive_name.strip_suffix(".tar.gz"))
        .unwrap_or(&archive_name);
    Ok(super::build::plugin_dist_dir(root, id, platform).join(payload_name))
}

/// A validated plugin package payload staged by a local build, ready to copy
/// into Station's plugin folder.
pub(super) struct LocalPluginInstallSpec {
    pub id: PackageId,
    pub manifest: plugins::PluginManifest,
    pub payload_root: PathBuf,
    pub install_dir: PathBuf,
    pub copies: Vec<(PathBuf, PathBuf)>,
    pub files: Vec<PathBuf>,
    pub executable: Option<PathBuf>,
}

pub(super) fn prepare_local_plugin_payload(
    id: &PackageId,
    payload_root: &Path,
    roots: &InstallRoots,
) -> anyhow::Result<LocalPluginInstallSpec> {
    if id.kind() != PackageKind::Plugin {
        bail!("`{id}` is not a plugin package");
    }
    let manifest = plugins::PluginManifest::from_package(payload_root).with_context(|| {
        format!(
            "validate plugin package `{id}` at {}",
            payload_root.display()
        )
    })?;
    if manifest.id != id.name() {
        bail!(
            "plugin package `{id}` contains a manifest for `plugin:{}`",
            manifest.id
        );
    }
    let platform = host_platform();
    if !manifest.supports(platform) {
        bail!(
            "plugin `{id}` is not available on {platform} (platforms: {})",
            manifest.platforms.join(", ")
        );
    }
    plugins::validate_staged_package_members(payload_root, &manifest, true).with_context(|| {
        format!(
            "validate plugin package `{id}` at {}",
            payload_root.display()
        )
    })?;
    let relative_files = plugins::staged_package_files(payload_root)
        .with_context(|| format!("list plugin package `{id}` at {}", payload_root.display()))?;
    let install_dir = roots.station_plugins.join(id.name());
    let mut copies = Vec::with_capacity(relative_files.len());
    let mut files = Vec::with_capacity(relative_files.len());
    for relative in relative_files {
        let destination = install_dir.join(&relative);
        copies.push((relative, destination.clone()));
        files.push(destination);
    }
    files.sort();
    let platform_key = if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    };
    let executable = manifest
        .executable_for(platform_key)
        .map(|relative| install_dir.join(plugins::normalize_manifest_path(relative)));
    Ok(LocalPluginInstallSpec {
        id: id.clone(),
        manifest,
        payload_root: payload_root.to_path_buf(),
        install_dir,
        copies,
        files,
        executable,
    })
}

pub(super) fn local_plugin_record(
    id: &PackageId,
    spec: &LocalPluginInstallSpec,
    files: &[PathBuf],
) -> anyhow::Result<PackageRecord> {
    let mut record = PackageRecord::new(
        id.clone(),
        spec.manifest.name.clone(),
        spec.manifest.version.clone(),
        host_platform(),
        PackageSource::LocalBuild {
            payload_root: spec.payload_root.clone(),
        },
    );
    record.files = files.to_vec();
    record.executable = spec.executable.clone();
    record.install_dir = Some(spec.install_dir.clone());
    record.requires = spec.manifest.requires.clone();
    record
        .validate()
        .with_context(|| format!("package record `{id}`"))?;
    Ok(record)
}

/// Copy a prepared local plugin payload into its install directory and remove
/// files an earlier payload owned that this one no longer carries.
pub(super) fn write_local_plugin_payload(
    spec: &LocalPluginInstallSpec,
    previous_files: &[PathBuf],
) -> anyhow::Result<Vec<PathBuf>> {
    for (relative, destination) in &spec.copies {
        copy_file(&spec.payload_root.join(relative), destination)?;
    }
    let mut written = spec.files.clone();
    written.sort();
    written.dedup();
    for old in previous_files {
        if !written.contains(old) {
            let _ = remove_file_if_exists(old);
        }
    }
    Ok(written)
}

struct PlannedLocalPlugin {
    spec: LocalPluginInstallSpec,
    previous_files: Vec<PathBuf>,
    updating: bool,
}

/// Install the current suite-local builds under `<root>/dist/<platform>/<app>/`
/// and plugin builds under `<root>/dist/<platform>/plugins/<id>/`.
/// Local app builds share the per-user installation and state with channel
/// installs; their state entries carry `channel = "local"` so they are visible
/// to `status` and removable with `uninstall --app`. Local plugin builds install
/// into `station_plugins` and are recorded as `local-build` packages.
///
/// Running suite apps and their CLI companions are closed (after asking,
/// unless `close` already approves) before any file is replaced.
#[expect(
    clippy::too_many_arguments,
    reason = "the local install path carries the suite root, selection, dry-run \
              switch, app and plugin selectors, registry and state paths, install \
              roots, options and close prompt; grouping them into a struct would \
              only move the positional list to every caller"
)]
pub fn install_local(
    root: &Path,
    apps: &[String],
    plugin_names: &[String],
    dry_run: bool,
    registry_path: &Path,
    roots: &InstallRoots,
    state_path: &Path,
    options: &InstallOptions,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<LocalInstallSummary> {
    let suite = Suite::load(root)?;
    let platform = host_platform();
    let explicit = !apps.is_empty();
    let explicit_plugins = !plugin_names.is_empty();
    let select_apps = explicit || plugin_names.is_empty();
    let select_plugins = explicit_plugins || apps.is_empty();
    let selected = if select_apps {
        suite.select(apps)?
    } else {
        Vec::new()
    };
    let selected_plugins = if select_plugins {
        super::plugins::suite_plugins_for(&suite, plugin_names)?
    } else {
        Vec::new()
    };
    let dist_root = root.join("dist").join(platform);
    let mut state = load_state(state_path)?;
    let before_state = state.clone();
    let package_registry = package_registry_for(state_path);
    let raw_packages = package_registry.load().with_context(|| {
        format!(
            "read package registry {}",
            package_registry.path().display()
        )
    })?;
    let mut effective_packages = raw_packages.clone();
    super::packages::migrate_legacy_records(&mut effective_packages, &before_state)?;
    let bundle_state = load_bundle_state(&bundle_state_for(state_path))?;
    if !selected.is_empty()
        && super::packages::bundle_mode_active(&effective_packages, &bundle_state)
    {
        bail!(
            "a combined suite bundle is installed; run `warp-installer uninstall --bundle` \
             before installing local builds"
        );
    }
    let mut known_payloads: BTreeMap<String, KnownLocalPayload> = BTreeMap::new();
    let mut summary = LocalInstallSummary::default();
    let mut available = 0usize;
    let mut planned: Vec<PlannedLocal> = Vec::new();
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut refreshed: Vec<(String, InstalledApp)> = Vec::new();

    for app in selected {
        if !app.supports(platform) {
            if explicit {
                bail!("{} does not support {platform}", app.name);
            }
            println!("skip         {}: not built for {platform}", app.name);
            summary.skipped.push(app.name.clone());
            continue;
        }
        let version = app
            .version()
            .with_context(|| format!("read the version for {}", app.name))?;
        let archive_name = package::archive_name(&app.name, &version, platform)?;
        let payload_name = archive_name
            .strip_suffix(".zip")
            .or_else(|| archive_name.strip_suffix(".tar.gz"))
            .unwrap_or(&archive_name);
        let out_dir = dist_root.join(&app.name);
        let payload_dir = out_dir.join(payload_name);
        if !payload_dir.is_dir() {
            if explicit {
                bail!(
                    "no local build for {} at {}; run `warp-installer build --app {}` or \
                     `warp-installer install --local --build --app {}` first",
                    app.name,
                    out_dir.display(),
                    app.name,
                    app.name
                );
            }
            println!(
                "skip         {}: no local build under {}",
                app.name,
                out_dir.display()
            );
            summary.skipped.push(app.name.clone());
            continue;
        }
        available += 1;
        let package_id = PackageId::app(app.app_id())
            .with_context(|| format!("app `{}` is not a valid package id", app.app_id()))?;
        known_payloads.insert(
            app.name.clone(),
            KnownLocalPayload {
                app_id: app.app_id().to_string(),
                display_name: app.display_name(),
                payload_dir: canonicalize(&payload_dir).unwrap_or_else(|_| payload_dir.clone()),
            },
        );
        let previous = state.apps.get(&app.name).cloned();
        if let Some(existing) = &previous
            && existing.channel != "local"
        {
            bail!(
                "{} is managed by channel `{}`; uninstall it first with \
                 `warp-installer uninstall --app {}`",
                app.name,
                existing.channel,
                app.name
            );
        }
        if let Some(record) = effective_packages.installed(&package_id)
            && let PackageSource::Channel { channel } = &record.source
        {
            bail!(
                "{} is managed by channel `{}`; uninstall it first with \
                 `warp-installer uninstall --app {}`",
                app.name,
                channel,
                app.name
            );
        }
        let bins = payload_bins(&payload_dir, platform)?;
        let gui_bin = payload_gui_bin(app, &bins, platform)?;
        let format = "dir";
        let digest = digest_of_payload(&payload_dir)?;
        let commit = short_head(&app.dir).unwrap_or_else(|| "unknown".to_string());
        let unchanged = previous.as_ref().is_some_and(|existing| {
            existing.channel == "local"
                && existing.platform == platform
                && existing.version == version
                && existing.format == format
                && existing.digest == digest
                && registry::is_executable(&existing.executable)
        });
        if unchanged {
            if let Some(existing) = previous.as_ref()
                && existing.commit != commit
                && !dry_run
            {
                let mut entry = existing.clone();
                entry.commit = commit.clone();
                refreshed.push((app.name.clone(), entry));
            }
            println!(
                "skip         {}: already up to date at {} [local]",
                app.name, version
            );
            summary.skipped.push(app.name.clone());
            continue;
        }
        let updating = previous.is_some();
        let action = if updating { "update" } else { "install" };
        if dry_run {
            println!("would {action:<6} {}: {} [local]", app.name, version);
            if updating {
                summary.updated.push(app.name.clone());
            } else {
                summary.installed.push(app.name.clone());
            }
            continue;
        }
        let display_name = app.display_name();
        let target_dir = if platform == "windows-x64" {
            roots.windows_prefix.join(&app.name)
        } else {
            roots.bin_root.clone()
        };
        for bin in &bins {
            targets.push(target_dir.join(bin));
        }
        if let Some(previous) = &previous {
            targets.extend(previous.files.iter().cloned());
        }
        planned.push(PlannedLocal {
            app_name: app.name.clone(),
            version: version.clone(),
            payload_dir,
            bins,
            gui_bin,
            digest,
            commit,
            display_name,
            previous,
            updating,
        });
    }

    let mut plugin_available = 0usize;
    let mut planned_plugins: Vec<PlannedLocalPlugin> = Vec::new();
    let mut known_plugin_records: Vec<PackageRecord> = Vec::new();
    for plugin in &selected_plugins {
        if !plugin.manifest.supports(platform) {
            if explicit_plugins {
                bail!(
                    "plugin `{}` is not available on {platform} (platforms: {})",
                    plugin.id,
                    plugin.manifest.platforms.join(", ")
                );
            }
            println!("skip         {}: not built for {platform}", plugin.id);
            summary.skipped.push(plugin.id.to_string());
            continue;
        }
        let version = &plugin.manifest.version;
        let out_dir = super::build::plugin_dist_dir(root, plugin.id.name(), platform);
        let payload_dir = local_plugin_payload_dir(root, plugin.id.name(), version, platform)?;
        if !payload_dir.is_dir() {
            if explicit_plugins {
                bail!(
                    "no local build for plugin `{}` at {}; run `warp-installer build --plugin {}` or \
                     `warp-installer install --local --build --plugin {}` first",
                    plugin.id,
                    out_dir.display(),
                    plugin.entry,
                    plugin.entry
                );
            }
            println!(
                "skip         {}: no local build under {}",
                plugin.id,
                out_dir.display()
            );
            summary.skipped.push(plugin.id.to_string());
            continue;
        }
        let conflict_reason = if let Some(record) = effective_packages.installed(&plugin.id) {
            match &record.source {
                PackageSource::Channel { channel } => Some(format!(
                    "managed by channel `{channel}`; remove it first with `warp-installer packages off {}`",
                    plugin.id
                )),
                PackageSource::Suite { .. } => Some(format!(
                    "managed by the installed suite bundle; remove it first with `warp-installer packages off {}`",
                    plugin.id
                )),
                PackageSource::LocalPlugin { .. } => Some(format!(
                    "a registered local plugin source; remove it first with `warp-installer packages off {}` before installing a local build",
                    plugin.id
                )),
                PackageSource::LocalBuild { .. } => None,
            }
        } else if bundle_state.packages.contains(&plugin.id) {
            Some(format!(
                "belongs to the installed suite bundle; remove it first with `warp-installer packages off {}`",
                plugin.id
            ))
        } else if state.plugins.contains_key(plugin.id.name()) {
            Some(format!(
                "managed by a channel; remove it first with `warp-installer packages off {}`",
                plugin.id
            ))
        } else {
            None
        };
        if let Some(reason) = conflict_reason {
            let message = format!("{} is {reason}", plugin.id);
            if explicit_plugins {
                bail!("{message}");
            }
            println!("skip         {}: {reason}", plugin.id);
            summary.skipped.push(plugin.id.to_string());
            continue;
        }
        let payload_root = canonicalize(&payload_dir).unwrap_or_else(|_| payload_dir.clone());
        let spec = prepare_local_plugin_payload(&plugin.id, &payload_root, roots)?;
        plugin_available += 1;
        let previous_record = effective_packages.installed(&plugin.id).and_then(|record| {
            matches!(record.source, PackageSource::LocalBuild { .. }).then(|| record.clone())
        });
        let previous_files = previous_record
            .as_ref()
            .map(|record| record.files.clone())
            .unwrap_or_default();
        let digest = digest_of_payload(&payload_root)?;
        let unchanged = previous_record.is_some()
            && spec.install_dir.is_dir()
            && digest_of_payload(&spec.install_dir).ok().as_deref() == Some(digest.as_str());
        if unchanged {
            let record = local_plugin_record(&plugin.id, &spec, &spec.files)?;
            known_plugin_records.push(record);
            println!(
                "skip         {}: already up to date at {} [local]",
                plugin.id, version
            );
            summary.skipped.push(plugin.id.to_string());
            continue;
        }
        let updating = previous_record.is_some();
        if dry_run {
            let action = if updating { "update" } else { "install" };
            println!("would {action:<6} {}: {} [local]", plugin.id, version);
            if updating {
                summary.updated.push(plugin.id.to_string());
            } else {
                summary.installed.push(plugin.id.to_string());
            }
            continue;
        }
        for file in &spec.files {
            targets.push(file.clone());
        }
        targets.extend(previous_files.iter().cloned());
        planned_plugins.push(PlannedLocalPlugin {
            spec,
            previous_files,
            updating,
        });
    }

    if available + plugin_available == 0 {
        bail!(
            "no local builds found for {platform} under {} (or its plugins/ folder); run `warp-installer build` or \
             `warp-installer install --local --build` first",
            dist_root.display()
        );
    }
    if !planned.is_empty() || !planned_plugins.is_empty() {
        running::close_running(&targets, close)?;
    }
    let mut state_changed = false;
    for (name, installed) in refreshed {
        state.apps.insert(name, installed);
        state_changed = true;
    }
    if state_changed {
        save_state(state_path, &state)?;
    }
    let mut registry_baseline = raw_packages.clone();
    for step in planned {
        let payload = PayloadInfo {
            app_id: &step.app_name,
            platform,
            version: &step.version,
            commit: &step.commit,
            digest: &step.digest,
            format: "dir",
            bins: &step.bins,
            gui_bin: &step.gui_bin,
            display_name: &step.display_name,
            channel: "local",
        };
        let mut installed = install_payload_dir(
            &step.payload_dir,
            &payload,
            step.previous.as_ref(),
            registry_path,
            roots,
            options,
        )
        .with_context(|| {
            format!(
                "install {} from {}",
                step.app_name,
                step.payload_dir.display()
            )
        })?;
        installed.mode = "local".to_string();
        state.apps.insert(step.app_name.clone(), installed);
        save_state(state_path, &state)?;
        if let Some(record) =
            local_app_record(&known_payloads, &effective_packages, &state, &step.app_name)?
        {
            write_step_record(&package_registry, &mut registry_baseline, &state, &record)?;
        }
        if step.updating {
            summary.updated.push(step.app_name.clone());
            println!("updated      {}: {} [local]", step.app_name, step.version);
        } else {
            summary.installed.push(step.app_name.clone());
            println!("installed    {}: {} [local]", step.app_name, step.version);
        }
    }
    for step in planned_plugins {
        let files = write_local_plugin_payload(&step.spec, &step.previous_files)
            .with_context(|| format!("install plugin from {}", step.spec.payload_root.display()))?;
        let record = local_plugin_record(&step.spec.id, &step.spec, &files)?;
        write_step_record(&package_registry, &mut registry_baseline, &state, &record)?;
        known_plugin_records.push(record);
        let version = &step.spec.manifest.version;
        if step.updating {
            summary.updated.push(step.spec.id.to_string());
            println!("updated      {}: {} [local]", step.spec.id, version);
        } else {
            summary.installed.push(step.spec.id.to_string());
            println!("installed    {}: {} [local]", step.spec.id, version);
        }
    }
    if !dry_run {
        let mut local_records = Vec::new();
        for app_name in known_payloads.keys() {
            if let Some(record) =
                local_app_record(&known_payloads, &effective_packages, &state, app_name)?
            {
                local_records.push(record);
            }
        }
        local_records.extend(known_plugin_records);
        super::packages::write_registry_transition(
            &package_registry,
            &registry_baseline,
            &state,
            &local_records,
            &[],
        )?;
    }
    Ok(summary)
}

fn local_app_record(
    known_payloads: &BTreeMap<String, KnownLocalPayload>,
    effective_packages: &PackagesFile,
    state: &ChannelState,
    app_name: &str,
) -> anyhow::Result<Option<PackageRecord>> {
    let Some(known) = known_payloads.get(app_name) else {
        return Ok(None);
    };
    let Some(installed) = state.apps.get(app_name) else {
        return Ok(None);
    };
    if installed.channel != "local" {
        return Ok(None);
    }
    let id = PackageId::app(&known.app_id)
        .with_context(|| format!("app `{}` is not a valid package id", app_name))?;
    let mut record = PackageRecord::new(
        id.clone(),
        known.display_name.clone(),
        installed.version.clone(),
        installed.platform.clone(),
        PackageSource::LocalBuild {
            payload_root: known.payload_dir.clone(),
        },
    );
    record.files = installed.files.clone();
    record.executable = Some(installed.executable.clone());
    record.requires = effective_packages
        .record(&id)
        .map(|record| record.requires.clone())
        .unwrap_or_default();
    record
        .validate()
        .with_context(|| format!("package record `{id}`"))?;
    Ok(Some(record))
}

fn write_step_record(
    package_registry: &PackageRegistry,
    baseline: &mut PackagesFile,
    state: &ChannelState,
    record: &PackageRecord,
) -> anyhow::Result<()> {
    super::packages::write_registry_transition(
        package_registry,
        baseline,
        state,
        std::slice::from_ref(record),
        &[],
    )?;
    baseline.insert(record.clone())?;
    Ok(())
}

fn install_windows(
    payload: &Path,
    info: &PayloadInfo<'_>,
    roots: &InstallRoots,
    registry_path: &Path,
    options: &InstallOptions,
    cleanup_on_failure: bool,
) -> anyhow::Result<(PathBuf, Vec<PathBuf>)> {
    if info.gui_bin.is_empty() {
        bail!("{} has no GUI executable name in the manifest", info.app_id);
    }
    if !payload.join(info.gui_bin).is_file() {
        bail!(
            "{} payload has no {}",
            info.app_id,
            payload.join(info.gui_bin).display()
        );
    }
    let prefix = &roots.windows_prefix;
    fs::create_dir_all(prefix).with_context(|| format!("create {}", prefix.display()))?;
    let app_dir = prefix.join(info.app_id);
    let staging = prefix.join(format!(
        ".warp-suite-stage-{}-{}",
        info.app_id,
        std::process::id()
    ));
    let backup = prefix.join(format!(
        ".warp-suite-old-{}-{}",
        info.app_id,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(&backup);
    if let Err(error) = copy_tree(payload, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }

    let had_old = app_dir.exists();
    if had_old {
        fs::rename(&app_dir, &backup).with_context(|| {
            format!("move old {} aside (is the app running?)", app_dir.display())
        })?;
    }
    if let Err(error) = fs::rename(&staging, &app_dir) {
        if had_old {
            let _ = fs::rename(&backup, &app_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(error).with_context(|| {
            format!(
                "replace {} with the staged payload; is the app running?",
                app_dir.display()
            )
        });
    }
    if had_old && !cleanup_on_failure {
        let _ = fs::remove_dir_all(&backup);
    }

    let installed = (|| -> anyhow::Result<(PathBuf, Vec<PathBuf>)> {
        let executable = app_dir.join(info.gui_bin);
        let mut files = walk_files(&app_dir, &[])?
            .into_iter()
            .map(|relative| app_dir.join(relative))
            .collect::<Vec<_>>();
        files.sort();
        if !files.contains(&executable) {
            // walk_files is relative to the app directory, so the executable is in
            // the list; this is a defensive check for a broken payload copy.
            bail!("installed payload has no {}", executable.display());
        }
        registry_set(registry_path, info.app_id, &executable)?;
        if let Some(shortcut) =
            create_start_menu_shortcut(info, &executable, &roots.appdata, options)
        {
            files.push(shortcut);
        }
        Ok((executable, files))
    })();
    match installed {
        Ok(value) => {
            if had_old && cleanup_on_failure {
                let _ = fs::remove_dir_all(&backup);
            }
            Ok(value)
        }
        Err(error) => {
            if cleanup_on_failure {
                let _ = fs::remove_dir_all(&app_dir);
                if had_old {
                    let _ = fs::rename(&backup, &app_dir);
                } else {
                    let _ = fs::remove_dir_all(&backup);
                }
            }
            Err(error)
        }
    }
}

fn install_linux(
    payload: &Path,
    info: &PayloadInfo<'_>,
    roots: &InstallRoots,
    registry_path: &Path,
    cleanup_on_failure: bool,
) -> anyhow::Result<(PathBuf, Vec<PathBuf>)> {
    let gui_source = payload.join("bin").join(info.gui_bin);
    if !gui_source.is_file() {
        bail!("{} payload has no bin/{}", info.app_id, info.gui_bin);
    }
    for entry in fs::read_dir(payload).with_context(|| format!("read {}", payload.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let known = matches!(
            name.to_str(),
            Some("bin" | "applications" | "icons" | "share" | "LICENSE" | "NOTICE")
        );
        if !known {
            bail!(
                "unexpected payload entry {}/{}",
                payload.display(),
                name.to_string_lossy()
            );
        }
    }

    let mut written = BTreeSet::new();
    let result = (|| -> anyhow::Result<(PathBuf, Vec<PathBuf>)> {
        let bin_dir = payload.join("bin");
        for relative in walk_files(&bin_dir, &[])? {
            let source = bin_dir.join(&relative);
            let destination = roots.bin_root.join(&relative);
            // A running Linux app keeps its executable open. Replace by rename so
            // installing or updating it from `install --local` does not fail with
            // ETXTBSY; the old inode survives until the process exits.
            replace_file(&source, &destination)?;
            written.insert(destination.clone());
            make_executable(&destination)?;
        }
        let applications = payload.join("applications");
        for relative in walk_files(&applications, &[])? {
            let source = applications.join(&relative);
            let text = fs::read_to_string(&source)
                .with_context(|| format!("read {}", source.display()))?;
            let text = text.replace("__WARP_SUITE_BIN__", &roots.bin_root.to_string_lossy());
            let destination = roots.data_root.join("applications").join(&relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("create {}", parent.display()))?;
            }
            write_text(&destination, &text)?;
            written.insert(destination);
        }
        let icons = payload.join("icons");
        for relative in walk_files(&icons, &[])? {
            let source = icons.join(&relative);
            let destination = roots.data_root.join("icons").join(&relative);
            replace_file(&source, &destination)?;
            written.insert(destination);
        }
        let share = payload.join("share");
        for relative in walk_files(&share, &[])? {
            let source = share.join(&relative);
            let destination = roots.data_root.join(&relative);
            replace_file(&source, &destination)?;
            written.insert(destination);
        }
        for name in ["LICENSE", "NOTICE"] {
            let source = payload.join(name);
            if source.is_file() {
                let destination = roots.data_root.join("doc").join(info.app_id).join(name);
                replace_file(&source, &destination)?;
                written.insert(destination);
            }
        }

        let executable = roots.bin_root.join(info.gui_bin);
        written.insert(executable.clone());
        registry_set(registry_path, info.app_id, &executable)?;
        refresh_desktop_caches(&roots.data_root);
        Ok((executable, written.iter().cloned().collect()))
    })();
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            if cleanup_on_failure {
                for path in &written {
                    let _ = remove_file_if_exists(path);
                }
            }
            Err(error)
        }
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

fn registry_set(registry_path: &Path, app_id: &str, executable: &Path) -> anyhow::Result<()> {
    let _lock = lock_registry(registry_path)?;
    let mut file = match registry::read_at(registry_path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("warning: {error:#}; starting a fresh registry");
            registry::AppsFile::default()
        }
    };
    file.set(app_id, executable);
    registry::write_at(registry_path, &file)
}

fn create_start_menu_shortcut(
    info: &PayloadInfo<'_>,
    executable: &Path,
    appdata: &Path,
    options: &InstallOptions,
) -> Option<PathBuf> {
    create_shortcut(info.display_name, executable, appdata, options)
}

fn shortcut_link(display_name: &str, appdata: &Path) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let menu = appdata
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("warp-suite");
    Some(menu.join(format!("{display_name}.lnk")))
}

fn create_shortcut(
    display_name: &str,
    executable: &Path,
    appdata: &Path,
    options: &InstallOptions,
) -> Option<PathBuf> {
    if options.no_shortcut {
        return None;
    }
    let link = shortcut_link(display_name, appdata)?;
    if let Some(parent) = link.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return None;
    }
    match write_shortcut_link(&link, executable, display_name) {
        Ok(()) => Some(link),
        Err(error) => {
            eprintln!(
                "warning: could not create Start Menu shortcut {} ({error:#})",
                link.display()
            );
            None
        }
    }
}

/// Write a Windows `.lnk` through the shell's COM `IShellLinkW`/`IPersistFile`
/// interfaces. This replaces spawning `powershell` (WScript.Shell), which
/// locked-down machines often refuse to launch.
#[cfg(windows)]
fn write_shortcut_link(link: &Path, executable: &Path, description: &str) -> anyhow::Result<()> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize, IPersistFile,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    use windows::core::{Interface as _, PCWSTR};

    let wide = |value: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt as _;
        value.encode_wide().chain(std::iter::once(0)).collect()
    };
    let link_wide = wide(link.as_os_str());
    let executable_wide = wide(executable.as_os_str());
    let workdir = executable.parent().unwrap_or(Path::new("."));
    let workdir_wide = wide(workdir.as_os_str());
    let description_wide: Vec<u16> = description
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // Shell links live in the shell COM apartment. Balance a successful
    // initialization; if the thread already initialized COM in another mode,
    // `CoCreateInstance` can still resolve the in-process shell link.
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let uninitialize = initialized.is_ok();
    let result = (|| -> anyhow::Result<()> {
        // SAFETY: `CoCreateInstance` writes a valid `IShellLinkW` on success and
        // takes a null outer unknown; the shell link class is in-process.
        let link_object: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
                .context("create the Windows shell link object")?;
        // SAFETY: every wide buffer is NUL-terminated and outlives its call;
        // `link_object` was created above, and `IPersistFile::Save` writes the
        // link to `link_wide`, whose parent directory already exists.
        unsafe {
            link_object
                .SetPath(PCWSTR(executable_wide.as_ptr()))
                .context("set the shortcut target")?;
            link_object
                .SetWorkingDirectory(PCWSTR(workdir_wide.as_ptr()))
                .context("set the shortcut working directory")?;
            link_object
                .SetDescription(PCWSTR(description_wide.as_ptr()))
                .context("set the shortcut description")?;
            let file: IPersistFile = link_object
                .cast()
                .context("query the shell link file interface")?;
            file.Save(PCWSTR(link_wide.as_ptr()), true)
                .context("save the shortcut file")?;
        }
        Ok(())
    })();
    if uninitialize {
        // SAFETY: balances the successful `CoInitializeEx` above on this thread.
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(not(windows))]
fn write_shortcut_link(_link: &Path, _executable: &Path, _description: &str) -> anyhow::Result<()> {
    bail!("Windows shortcuts are only available on Windows")
}

pub(super) fn refresh_desktop_caches(data_root: &Path) {
    let applications = data_root.join("applications");
    if applications.is_dir()
        && Command::new("update-desktop-database")
            .arg(&applications)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
    {
        // The cache command is a convenience; its absence is not an install
        // failure on a headless machine.
    }
    let icons = data_root.join("icons").join("hicolor");
    if icons.is_dir()
        && Command::new("gtk-update-icon-cache")
            .arg("-t")
            .arg("-f")
            .arg(&icons)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_err()
    {}
}

/// The executable path that may own an HKCU Run value, or `None` for an empty
/// path. An empty filter would match every Run value in the registry.
fn autostart_target(executable: &Path) -> Option<&Path> {
    (!executable.as_os_str().is_empty()).then_some(executable)
}

/// Remove HKCU Run values that launch the app being uninstalled. Apps own
/// their autostart setting; this only clears the dangling value left behind
/// when the installed executable disappears (for example Warp Scribe's
/// `WarpScribe` value).
#[cfg(windows)]
fn remove_autostart_values(executable: &Path) {
    let Some(target) = autostart_target(executable) else {
        return;
    };
    if let Err(error) = clear_autostart_values(target) {
        eprintln!(
            "warning: could not clear autostart entries for {} ({error:#})",
            target.display()
        );
    }
}

#[cfg(not(windows))]
fn remove_autostart_values(_executable: &Path) {}

#[cfg(windows)]
fn clear_autostart_values(target: &Path) -> anyhow::Result<()> {
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
    };
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_SZ,
        REG_VALUE_TYPE, RegCloseKey, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows::core::{PCWSTR, PWSTR};

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut key = HKEY::default();
    // SAFETY: `subkey` is NUL-terminated and `key` receives the opened handle.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            &mut key,
        )
    };
    if opened == ERROR_FILE_NOT_FOUND || opened == ERROR_PATH_NOT_FOUND {
        return Ok(());
    }
    if opened != ERROR_SUCCESS {
        bail!("open HKCU Run key failed (error {})", opened.0);
    }

    let needle = target.to_string_lossy().to_lowercase();
    let result = (|| -> anyhow::Result<()> {
        let mut index = 0u32;
        loop {
            let mut name = vec![0u16; 16_384];
            let mut name_len = name.len() as u32;
            // SAFETY: `key` is open and `name` is writable for `name_len`
            // UTF-16 code units.
            let enumerated = unsafe {
                RegEnumValueW(
                    key,
                    index,
                    Some(PWSTR(name.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if enumerated == ERROR_NO_MORE_ITEMS {
                return Ok(());
            }
            if enumerated != ERROR_SUCCESS {
                bail!("enumerate HKCU Run values failed (error {})", enumerated.0);
            }
            name.truncate(name_len as usize);
            name.push(0);

            let mut value_type = REG_VALUE_TYPE(0);
            let mut data_len = 0u32;
            // SAFETY: `name` is NUL-terminated and the output pointers are
            // valid for this call; a null data pointer asks for the size only.
            let sized = unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut value_type),
                    None,
                    Some(&mut data_len),
                )
            };
            if sized != ERROR_SUCCESS || data_len == 0 {
                index += 1;
                continue;
            }
            let mut data = vec![0u8; data_len as usize];
            let mut read_len = data_len;
            // SAFETY: `data` has `read_len` writable bytes and `name` is
            // NUL-terminated.
            let read = unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(name.as_ptr()),
                    None,
                    Some(&mut value_type),
                    Some(data.as_mut_ptr()),
                    Some(&mut read_len),
                )
            };
            if read != ERROR_SUCCESS {
                index += 1;
                continue;
            }
            let matches = if value_type == REG_SZ || value_type == REG_EXPAND_SZ {
                let (pairs, _) = data[..read_len as usize].as_chunks::<2>();
                let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
                String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_lowercase()
                    .contains(&needle)
            } else {
                false
            };
            if matches {
                // SAFETY: `name` is NUL-terminated and `key` has KEY_SET_VALUE.
                let deleted = unsafe { RegDeleteValueW(key, PCWSTR(name.as_ptr())) };
                if deleted != ERROR_SUCCESS {
                    eprintln!(
                        "warning: could not remove autostart value `{}` (error {})",
                        String::from_utf16_lossy(&name[..name.len().saturating_sub(1)]),
                        deleted.0
                    );
                    index += 1;
                }
                // On success the next value shifts into this index; retry it.
            } else {
                index += 1;
            }
        }
    })();
    // SAFETY: closes the key opened above.
    let _ = unsafe { RegCloseKey(key) };
    result
}

/// Remove one managed app and its recorded files. A registry entry is removed
/// only when it still points at the executable this helper installed.
/// Running processes from those files are closed after asking, unless `close`
/// already approves.
pub fn uninstall(
    app_id: &str,
    installed: &InstalledApp,
    registry_path: &Path,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<usize> {
    running::close_running(&installed.files, close)?;
    let removed = uninstall_files(
        &installed.executable,
        &installed.platform,
        &installed.files,
        app_id,
    )?;
    remove_app_registry_entry(registry_path, app_id, &installed.executable)?;
    Ok(removed)
}

/// Remove files only, without autostart or app-directory side effects.
pub(super) fn remove_files_only(files: &[PathBuf], app_id: &str) -> anyhow::Result<usize> {
    let mut removed = 0;
    let mut failures = Vec::new();
    for path in files {
        match remove_file_if_exists(path) {
            Ok(true) => removed += 1,
            Ok(false) => {}
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }
    if !failures.is_empty() {
        bail!(
            "could not remove {} file(s) for {app_id} (close the app and retry):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
    Ok(removed)
}

/// Remove an empty Windows app directory after its files are gone. Never
/// touches autostart values or a non-empty directory.
pub(super) fn prune_empty_app_dir(executable: &Path, app_id: &str) {
    let Some(target) = autostart_target(executable) else {
        return;
    };
    let app_dir = target
        .parent()
        .filter(|parent| parent.file_name().is_some_and(|name| name == app_id));
    if let Some(app_dir) = app_dir
        && app_dir.is_dir()
        && walk_files(app_dir, &[]).is_ok_and(|remaining| remaining.is_empty())
    {
        let _ = fs::remove_dir_all(app_dir);
    }
}

/// Remove empty directories at and below `install_dir` after a plugin's owned
/// files are gone. Files are never removed; a folder holding any unowned file
/// stays. Returns whether `install_dir` itself was removed.
pub(super) fn prune_empty_plugin_dir(install_dir: &Path) -> bool {
    fn prune(directory: &Path) -> bool {
        let Ok(entries) = fs::read_dir(directory) else {
            return false;
        };
        let mut empty = true;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                empty = false;
                continue;
            };
            if metadata.is_dir() {
                if !prune(&path) {
                    empty = false;
                }
            } else {
                empty = false;
            }
        }
        empty && fs::remove_dir(directory).is_ok()
    }
    fs::symlink_metadata(install_dir).is_ok_and(|metadata| metadata.is_dir()) && prune(install_dir)
}

/// Remove the given files of one installed package. Windows app directories
/// are pruned only when no files remain under them, so a shared or user file
/// keeps its directory.
pub(super) fn uninstall_files(
    executable: &Path,
    platform: &str,
    files: &[PathBuf],
    app_id: &str,
) -> anyhow::Result<usize> {
    let removed = remove_files_only(files, app_id)?;
    if platform == "windows-x64"
        && let Some(target) = autostart_target(executable)
    {
        remove_autostart_values(target);
        prune_empty_app_dir(target, app_id);
    }
    Ok(removed)
}

/// Remove one app registry entry only when it still points at the executable
/// this package owns.
pub(super) fn remove_app_registry_entry(
    registry_path: &Path,
    app_id: &str,
    executable: &Path,
) -> anyhow::Result<()> {
    let _lock = lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    if file.apps.get(app_id).is_some_and(|path| path == executable) {
        file.remove(app_id);
        registry::write_at(registry_path, &file)?;
    }
    Ok(())
}

enum BundleKind {
    Linux,
    Windows,
}

fn detect_bundle(bundle: &Path) -> anyhow::Result<BundleKind> {
    if bundle.join("apps").is_dir()
        && (bundle.join("warp-installer.exe").is_file() || bundle.join("warp-suite.exe").is_file())
    {
        return Ok(BundleKind::Windows);
    }
    if bundle.join("bin").join("warp-installer").is_file()
        || bundle.join("bin").join("warp-suite").is_file()
    {
        return Ok(BundleKind::Linux);
    }
    bail!(
        "{} is not an extracted warp-suite bundle \
         (no bin/warp-installer or apps + warp-installer.exe)",
        bundle.display()
    )
}

/// Install an extracted combined bundle. A previous combined install is
/// removed first so that upgrades do not leave files behind.
/// Running suite apps and CLIs from the old install or the new bundle are
/// closed after asking, unless `close` already approves.
pub fn install_bundle(
    bundle: &Path,
    roots: &InstallRoots,
    registry_path: &Path,
    packages: &PackageRegistry,
    state_path: &Path,
    options: &InstallOptions,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<BundleInstallState> {
    let kind = detect_bundle(bundle)?;
    let platform = match kind {
        BundleKind::Linux => "linux-x64",
        BundleKind::Windows => "windows-x64",
    };
    let index = package::load_index(bundle)?;
    if index.is_some() {
        // Refuse a corrupt registry and a mode conflict before touching the
        // installed bundle.
        let existing = packages
            .load()
            .with_context(|| format!("read package registry {}", packages.path().display()))?;
        let blocking: Vec<PackageId> = existing
            .installed_packages()
            .filter(|record| {
                record.kind == warpui_kit_platform::packages::PackageKind::App
                    && !matches!(record.source, PackageSource::Suite { .. })
            })
            .map(|record| record.id.clone())
            .collect();
        if !blocking.is_empty() {
            bail!(
                "cannot install a combined suite bundle while channel/local app packages are \
                 installed ({}); remove them first with `warp-installer uninstall --app <name>` \
                 or `warp-installer packages off <id>`",
                blocking
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        if let Some(index) = &index {
            let conflicts: Vec<PackageId> = existing
                .installed_packages()
                .filter(|record| {
                    record.kind == PackageKind::Plugin
                        && !matches!(record.source, PackageSource::Suite { .. })
                        && index.package(&record.id).is_some()
                })
                .map(|record| record.id.clone())
                .collect();
            if !conflicts.is_empty() {
                bail!(
                    "cannot install the combined suite bundle while plugin package(s) {} are \
                     installed from channel or local-plugin sources; turn them off first with \
                     `warp-installer packages off <id>`",
                    conflicts
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
        }
    }
    let plans = match &index {
        Some(index) => {
            let plans = plan_bundle_packages(bundle, platform, index, roots)?;
            validate_bundle_requires(&plans)?;
            Some(plans)
        }
        None => None,
    };
    let source = canonicalize(bundle).unwrap_or_else(|_| bundle.to_path_buf());
    let previous = if state_path.is_file() {
        Some(load_bundle_state(state_path)?)
    } else {
        None
    };
    let mut targets = bundle_targets(&kind, bundle, roots)?;
    if let Some(plans) = &plans {
        for plan in plans {
            if let Some(executable) = &plan.executable {
                targets.push(executable.clone());
            }
        }
    }
    let mut previous_package_files = Vec::new();
    if let Some(previous) = &previous {
        targets.extend(previous.files.iter().cloned());
        previous_package_files = bundle_package_files_for_state(packages, previous)?;
        targets.extend(previous_package_files.iter().cloned());
    }
    running::close_running(&targets, close)?;
    if let Some(previous) = &previous {
        let previous_swept = if is_legacy_bundle_state(previous) {
            Vec::new()
        } else {
            suite_records_to_sweep(packages, previous)?
        };
        remove_bundle_state_files(
            previous,
            &previous_package_files,
            registry_path,
            packages,
            &previous_swept,
        )?;
    }
    let (mut state, shortcuts) = match kind {
        BundleKind::Linux => (
            install_linux_bundle(bundle, roots, registry_path)?,
            BTreeMap::new(),
        ),
        BundleKind::Windows => install_windows_bundle(bundle, roots, registry_path, options)?,
    };
    if index.is_some() {
        state.bundle = Some(source.clone());
    }
    let records = match plans {
        Some(plans) => {
            state.packages = plans.iter().map(|plan| plan.package.id.clone()).collect();
            Some(
                plans
                    .into_iter()
                    .map(|plan| bundle_package_record(plan, &source, &shortcuts, &state, roots))
                    .collect::<anyhow::Result<Vec<_>>>()?,
            )
        }
        None => None,
    };
    let records = records.unwrap_or_default();
    // Write the registry before the new bundle state so a failed registry write
    // leaves the previous state and registry membership consistent. If the
    // state write then fails, undo only the records this run actually changed.
    // Legacy installs with no package state never read or write the registry.
    let needs_registry = !records.is_empty()
        || previous
            .as_ref()
            .is_some_and(|state| !state.packages.is_empty() || bundle_source_present(state));
    if needs_registry {
        let previous_for_cleanup = previous.clone();
        let records_for_insert = records.clone();
        let undo = super::packages::update_registry_recording(packages, |file| {
            if let Some(previous) = &previous_for_cleanup {
                for id in bundle_package_ids_for_state(file, previous) {
                    file.remove(&id);
                }
            }
            for record in &records_for_insert {
                file.insert(record.clone())?;
            }
            Ok(())
        })
        .with_context(|| format!("register bundle packages in {}", packages.path().display()))?;
        if let Err(error) = save_bundle_state(state_path, &state) {
            let rollback = super::packages::undo_registry_change(packages, &undo);
            if let Err(rollback) = rollback {
                return Err(error.context(format!(
                    "the previous package registry could not be restored: {rollback:#}"
                )));
            }
            return Err(error);
        }
    } else {
        save_bundle_state(state_path, &state)?;
    }
    Ok(state)
}

pub(super) struct PlannedBundlePackage {
    pub(super) package: package::BundlePackage,
    pub(super) files: Vec<PathBuf>,
    pub(super) executable: Option<PathBuf>,
    /// Bundle-relative path, source file and installed destination for each
    /// owned file, in index order.
    pub(super) placements: Vec<(String, PathBuf, PathBuf)>,
}

/// The installed destination of a bundle-relative file owned by a package.
pub(super) fn bundle_destination(
    platform: &str,
    relative: &str,
    roots: &InstallRoots,
) -> anyhow::Result<PathBuf> {
    if let Some(rest) = relative.strip_prefix("plugins/") {
        let (plugin, inner) = rest.split_once('/').ok_or_else(|| {
            anyhow::anyhow!("package file `{relative}` has no path below plugins/<plugin-id>/")
        })?;
        if plugin.is_empty()
            || plugin == "."
            || plugin == ".."
            || inner.is_empty()
            || inner
                .split('/')
                .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        {
            bail!("package file `{relative}` is not a normalized plugin package path");
        }
        return Ok(roots.station_plugins.join(plugin).join(inner));
    }
    match platform {
        "linux-x64" => {
            let (folder, rest) = relative.split_once('/').ok_or_else(|| {
                anyhow::anyhow!("bundle path `{relative}` has no top-level folder")
            })?;
            match folder {
                "bin" => Ok(roots.bin_root.join(rest)),
                "applications" => Ok(roots.data_root.join("applications").join(rest)),
                "icons" => Ok(roots.data_root.join("icons").join(rest)),
                "share" => Ok(roots.data_root.join(rest)),
                other => bail!(
                    "package file `{relative}` is in unsupported Linux bundle folder `{other}`"
                ),
            }
        }
        "windows-x64" => {
            let rest = relative.strip_prefix("apps/").ok_or_else(|| {
                anyhow::anyhow!("package file `{relative}` is not under apps/ in a Windows bundle")
            })?;
            if rest.is_empty() {
                bail!("package file `{relative}` has no path below apps/");
            }
            Ok(roots.windows_prefix.join(rest))
        }
        other => bail!("unsupported install platform `{other}`"),
    }
}

fn plan_bundle_packages(
    bundle: &Path,
    platform: &str,
    index: &package::BundlePackageIndex,
    roots: &InstallRoots,
) -> anyhow::Result<Vec<PlannedBundlePackage>> {
    index
        .packages
        .iter()
        .map(|package| plan_bundle_package(bundle, platform, package, roots))
        .collect()
}

/// Resolve one bundle index entry's owned files to installed destinations and
/// check that its sources exist in the bundle.
pub(super) fn plan_bundle_package(
    bundle: &Path,
    platform: &str,
    package: &package::BundlePackage,
    roots: &InstallRoots,
) -> anyhow::Result<PlannedBundlePackage> {
    if package.platform != platform {
        bail!(
            "package `{}` in {} is for {}, but the bundle is {platform}",
            package.id,
            bundle.display(),
            package.platform
        );
    }
    let mut files = Vec::with_capacity(package.files.len());
    let mut placements = Vec::with_capacity(package.files.len());
    for relative in &package.files {
        let source = bundle.join(relative);
        if !source.is_file() {
            bail!(
                "package `{}` lists `{relative}`, which is missing from {}",
                package.id,
                bundle.display()
            );
        }
        let destination = bundle_destination(platform, relative, roots)?;
        files.push(destination.clone());
        placements.push((relative.clone(), source, destination));
    }
    files.sort();
    files.dedup();
    let executable = match &package.executable {
        Some(relative) => {
            let source = bundle.join(relative);
            if !source.is_file() {
                bail!(
                    "package `{}` executable `{relative}` is missing from {}",
                    package.id,
                    bundle.display()
                );
            }
            Some(bundle_destination(platform, relative, roots)?)
        }
        None => None,
    };
    if package.kind == PackageKind::Plugin {
        validate_bundle_plugin_package(bundle, platform, package)?;
    }
    Ok(PlannedBundlePackage {
        package: package.clone(),
        files,
        executable,
        placements,
    })
}

/// Reject an indexed bundle before install when a package requires an id the
/// index does not carry, or when requirements form a cycle.
fn validate_bundle_requires(plans: &[PlannedBundlePackage]) -> anyhow::Result<()> {
    let positions: BTreeMap<PackageId, usize> = plans
        .iter()
        .enumerate()
        .map(|(index, plan)| (plan.package.id.clone(), index))
        .collect();
    let mut state = vec![0_u8; plans.len()];
    let mut stack = Vec::new();
    for index in 0..plans.len() {
        visit_bundle_requires(index, plans, &positions, &mut state, &mut stack)?;
    }
    Ok(())
}

fn visit_bundle_requires(
    index: usize,
    plans: &[PlannedBundlePackage],
    positions: &BTreeMap<PackageId, usize>,
    state: &mut [u8],
    stack: &mut Vec<usize>,
) -> anyhow::Result<()> {
    if state[index] == 2 {
        return Ok(());
    }
    if state[index] == 1 {
        let start = stack.iter().position(|entry| *entry == index).unwrap_or(0);
        let mut chain: Vec<String> = stack[start..]
            .iter()
            .map(|entry| plans[*entry].package.id.to_string())
            .collect();
        chain.push(plans[index].package.id.to_string());
        bail!(
            "dependency cycle in the bundle package index: {}",
            chain.join(" -> ")
        );
    }
    state[index] = 1;
    stack.push(index);
    for requirement in &plans[index].package.requires {
        let Some(&position) = positions.get(requirement) else {
            bail!(
                "package `{}` requires `{requirement}`, which is not in the bundle's package index",
                plans[index].package.id
            );
        };
        visit_bundle_requires(position, plans, positions, state, stack)?;
    }
    stack.pop();
    state[index] = 2;
    Ok(())
}

/// Validate a bundle's plugin payload against the package-index entry with the
/// same manifest rules a plugin build uses: the entry must own `plugin.json`,
/// and on the host platform the packaged manifest must match the entry's id,
/// name, version, requirements and declared executable.
fn validate_bundle_plugin_package(
    bundle: &Path,
    platform: &str,
    package: &package::BundlePackage,
) -> anyhow::Result<()> {
    let id = package.id.name();
    let manifest_relative = format!("plugins/{id}/{}", plugins::PLUGIN_MANIFEST_FILE);
    if !package.files.iter().any(|file| file == &manifest_relative) {
        bail!(
            "plugin package `{}` does not own its {}",
            package.id,
            plugins::PLUGIN_MANIFEST_FILE
        );
    }
    if platform != host_platform() {
        return Ok(());
    }
    let payload = bundle.join("plugins").join(id);
    let manifest = plugins::PluginManifest::from_package(&payload).with_context(|| {
        format!(
            "validate plugin package `{}` in {}",
            package.id,
            bundle.display()
        )
    })?;
    if manifest.id != id {
        bail!(
            "plugin package `{}` contains a manifest for `{}`",
            package.id,
            manifest.id
        );
    }
    if manifest.name != package.name {
        bail!(
            "plugin package `{}` manifest name {:?} does not match the package index name {:?}",
            package.id,
            manifest.name,
            package.name
        );
    }
    if manifest.version != package.version {
        bail!(
            "plugin package `{}` manifest version {} does not match the package index version {}",
            package.id,
            manifest.version,
            package.version
        );
    }
    if manifest.requires != package.requires {
        bail!(
            "plugin package `{}` manifest requirements do not match the package index",
            package.id
        );
    }
    let platform_key = if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    };
    if let Some(library) = manifest.library_for(platform_key) {
        let expected = format!("plugins/{id}/{}", plugins::normalize_manifest_path(library));
        if !package.files.iter().any(|file| file == &expected) {
            bail!(
                "plugin package `{}` library in the package index does not match its manifest",
                package.id
            );
        }
    }
    let declared = manifest.executable_for(platform_key).map(|relative| {
        format!(
            "plugins/{id}/{}",
            plugins::normalize_manifest_path(relative)
        )
    });
    if declared != package.executable {
        bail!(
            "plugin package `{}` executable in the package index does not match its manifest",
            package.id
        );
    }
    Ok(())
}

/// The package files a bundle install-created record owns. The index files are
/// always present; `shortcuts` adds the Windows Start Menu links an install may
/// create for the same executable (`--no-shortcut` installs carry none).
pub(super) fn expected_bundle_record_files(
    plan: &PlannedBundlePackage,
    state: &BundleInstallState,
    roots: &InstallRoots,
    shortcuts: bool,
) -> Vec<PathBuf> {
    let mut files = plan.files.clone();
    if shortcuts
        && plan.package.kind == PackageKind::App
        && let Some(executable) = &plan.executable
    {
        for (app, installed) in &state.apps {
            if installed == executable
                && let Some(shortcut) = shortcut_link(&bundle_display_name(app), &roots.appdata)
            {
                files.push(shortcut);
            }
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Install one indexed package from the installed bundle into the user's
/// installed layout, updating the bundle membership and the app registry.
pub(super) fn install_bundle_package(
    bundle: &Path,
    platform: &str,
    plan: &PlannedBundlePackage,
    state: &mut BundleInstallState,
    registry_path: &Path,
    roots: &InstallRoots,
    options: &InstallOptions,
) -> anyhow::Result<PackageRecord> {
    for (relative, source, destination) in &plan.placements {
        match platform {
            "linux-x64" => {
                let folder = relative
                    .split_once('/')
                    .map(|(folder, _)| folder)
                    .unwrap_or_default();
                match folder {
                    "bin" => {
                        replace_file(source, destination)?;
                        make_executable(destination)?;
                    }
                    "applications" => {
                        let text = fs::read_to_string(source)
                            .with_context(|| format!("read {}", source.display()))?;
                        let text =
                            text.replace("__WARP_SUITE_BIN__", &roots.bin_root.to_string_lossy());
                        write_text(destination, &text)?;
                    }
                    "icons" | "share" | "plugins" => copy_file(source, destination)?,
                    other => bail!(
                        "package file `{relative}` is in unsupported Linux bundle folder `{other}`"
                    ),
                }
            }
            "windows-x64" => copy_file(source, destination)?,
            other => bail!("unsupported install platform `{other}`"),
        }
    }
    let mut shortcut = None;
    if plan.package.kind == PackageKind::App
        && let Some(executable) = &plan.executable
    {
        let key = if platform == "windows-x64" {
            plan.package.files.iter().find_map(|relative| {
                relative
                    .strip_prefix("apps/")
                    .and_then(|rest| rest.split('/').next())
                    .map(str::to_string)
            })
        } else {
            executable
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
        };
        if let Some(key) = key {
            let suite_app = registry::is_suite_app(&key);
            if platform == "windows-x64" || suite_app {
                state.apps.insert(key.clone(), executable.clone());
            }
            if suite_app {
                registry_set(registry_path, &key, executable)?;
            }
            if platform == "windows-x64"
                && let Some(link) = create_shortcut(
                    &bundle_display_name(&key),
                    executable,
                    &roots.appdata,
                    options,
                )
            {
                if !state.files.contains(&link) {
                    state.files.push(link.clone());
                    state.files.sort();
                    state.files.dedup();
                }
                shortcut = Some(link);
            }
        }
    }
    let mut files = plan.files.clone();
    if let Some(shortcut) = shortcut {
        files.push(shortcut);
    }
    files.sort();
    files.dedup();
    let bundle = canonicalize(bundle).unwrap_or_else(|_| bundle.to_path_buf());
    let mut record = PackageRecord::new(
        plan.package.id.clone(),
        plan.package.name.clone(),
        plan.package.version.clone(),
        plan.package.platform.clone(),
        PackageSource::Suite { bundle },
    );
    record.files = files;
    record.executable = plan.executable.clone();
    record.requires = plan.package.requires.clone();
    if record.kind == PackageKind::Plugin {
        record.install_dir = Some(roots.station_plugins.join(plan.package.id.name()));
    }
    for file in &record.files {
        if !file.is_file() {
            bail!(
                "package `{}` file `{}` was not installed",
                record.id,
                file.display()
            );
        }
    }
    record
        .validate()
        .with_context(|| format!("package record `{}`", record.id))?;
    if !state.packages.contains(&record.id) {
        state.packages.push(record.id.clone());
        state.packages.sort();
    }
    Ok(record)
}

fn bundle_package_record(
    plan: PlannedBundlePackage,
    source: &Path,
    shortcuts: &BTreeMap<String, PathBuf>,
    state: &BundleInstallState,
    roots: &InstallRoots,
) -> anyhow::Result<PackageRecord> {
    let PlannedBundlePackage {
        package,
        files,
        executable,
        ..
    } = plan;
    let mut record = PackageRecord::new(
        package.id,
        package.name,
        package.version,
        package.platform,
        PackageSource::Suite {
            bundle: source.to_path_buf(),
        },
    );
    record.files = files;
    if let Some(executable) = executable {
        if record.kind == PackageKind::App {
            for (app, installed) in &state.apps {
                if installed == &executable
                    && let Some(shortcut) = shortcuts.get(app)
                {
                    record.files.push(shortcut.clone());
                }
            }
        }
        record.executable = Some(executable);
    }
    record.files.sort();
    record.files.dedup();
    record.requires = package.requires;
    if record.kind == PackageKind::Plugin {
        record.install_dir = Some(roots.station_plugins.join(record.id.name()));
    }
    for file in &record.files {
        if !file.is_file() {
            bail!(
                "package `{}` file `{}` was not installed",
                record.id,
                file.display()
            );
        }
    }
    record
        .validate()
        .with_context(|| format!("package record `{}`", record.id))?;
    Ok(record)
}

fn bundle_source_present(state: &BundleInstallState) -> bool {
    state
        .bundle
        .as_ref()
        .is_some_and(|bundle| !bundle.as_os_str().is_empty())
}

fn suite_record_matches_state_bundle(record: &PackageRecord, state: &BundleInstallState) -> bool {
    let PackageSource::Suite { bundle } = &record.source else {
        return false;
    };
    state
        .bundle
        .as_ref()
        .filter(|bundle| !bundle.as_os_str().is_empty())
        .is_some_and(|installed| same_path(installed, bundle))
}

/// Every Suite record that belongs to `state`: its listed membership plus any
/// matching Suite record left behind by an interrupted removal. Legacy bundles
/// without a recorded source still match by membership only.
fn bundle_package_ids_for_state(
    file: &PackagesFile,
    state: &BundleInstallState,
) -> BTreeSet<PackageId> {
    file.packages
        .iter()
        .filter_map(|(id, record)| {
            if !matches!(record.source, PackageSource::Suite { .. }) {
                return None;
            }
            (state.packages.contains(id) || suite_record_matches_state_bundle(record, state))
                .then(|| id.clone())
        })
        .collect()
}

fn bundle_package_records_for_state(
    packages: &PackageRegistry,
    state: &BundleInstallState,
) -> anyhow::Result<Vec<PackageRecord>> {
    if state.packages.is_empty() && !bundle_source_present(state) {
        return Ok(Vec::new());
    }
    let file = packages
        .load()
        .with_context(|| format!("read package registry {}", packages.path().display()))?;
    let ids = bundle_package_ids_for_state(&file, state);
    Ok(ids
        .iter()
        .filter_map(|id| file.record(id).cloned())
        .collect())
}

fn bundle_package_files_for_state(
    packages: &PackageRegistry,
    state: &BundleInstallState,
) -> anyhow::Result<Vec<PathBuf>> {
    let records = bundle_package_records_for_state(packages, state)?;
    let mut files = BTreeSet::new();
    for record in records {
        files.extend(record.files);
    }
    Ok(files.into_iter().collect())
}

fn normalize_path_for_install(path: &Path) -> PathBuf {
    canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn bundle_derived_files(bundle: &Path, platform: &str, roots: &InstallRoots) -> Vec<PathBuf> {
    let mut files = BTreeSet::new();
    let folders: &[&str] = if platform == "windows-x64" {
        &["apps"]
    } else {
        &["bin", "applications", "icons", "share"]
    };
    for folder in folders {
        let directory = bundle.join(folder);
        if !directory.is_dir() {
            continue;
        }
        let Ok(relatives) = walk_files(&directory, &[]) else {
            continue;
        };
        for relative in relatives {
            let relative = relative.to_string_lossy().replace('\\', "/");
            let bundle_relative = format!("{folder}/{relative}");
            if let Ok(destination) = bundle_destination(platform, &bundle_relative, roots) {
                files.insert(destination);
            }
        }
    }
    if platform == "windows-x64" {
        for name in ["warp-installer.exe", "warp-suite.exe"] {
            if bundle.join(name).is_file() {
                files.insert(roots.windows_prefix.join(name));
            }
        }
    }
    files.into_iter().collect()
}

fn is_legacy_bundle_state(state: &BundleInstallState) -> bool {
    !bundle_source_present(state)
        && state.packages.is_empty()
        && (!state.apps.is_empty() || !state.files.is_empty())
}

/// Every Suite record uninstall --bundle may sweep: records identified by the
/// bundle state, plus records whose own source bundle/index still validates
/// (recovery from missing or stale bundle state). Unresolvable records fail
/// clearly instead of being left behind.
fn suite_records_to_sweep(
    packages: &PackageRegistry,
    state: &BundleInstallState,
) -> anyhow::Result<Vec<PackageRecord>> {
    let file = packages
        .load()
        .with_context(|| format!("read package registry {}", packages.path().display()))?;
    let matched = bundle_package_ids_for_state(&file, state);
    let roots = InstallRoots::from_env();
    let mut sweep = Vec::new();
    let mut unresolved = Vec::new();
    for (id, record) in &file.packages {
        if !matches!(record.source, PackageSource::Suite { .. }) {
            continue;
        }
        if matched.contains(id)
            || super::packages::suite_record_validates_own_source(record, state, &roots)
        {
            sweep.push(record.clone());
        } else {
            unresolved.push(id.clone());
        }
    }
    if !unresolved.is_empty() {
        bail!(
            "the installed bundle state does not identify and the record's own bundle/index \
             does not validate these suite packages ({}); restore the bundle install state or \
             remove them with `warp-installer packages off <id>` before uninstalling the bundle",
            unresolved
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(sweep)
}

/// Remove app-registry entries whose path is one of the swept package
/// executables, including entries the bundle state no longer lists.
fn remove_app_registry_executables(
    registry_path: &Path,
    executables: &[PathBuf],
) -> anyhow::Result<()> {
    if executables.is_empty() {
        return Ok(());
    }
    let _lock = lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    let before = file.apps.len();
    file.apps
        .retain(|_, path| !executables.iter().any(|executable| executable == path));
    if file.apps.len() != before {
        registry::write_at(registry_path, &file)?;
    }
    Ok(())
}

/// The executables an install of `bundle` is about to write, so a process
/// running from them can be closed first.
fn bundle_targets(
    kind: &BundleKind,
    bundle: &Path,
    roots: &InstallRoots,
) -> anyhow::Result<Vec<PathBuf>> {
    let mut targets = Vec::new();
    match kind {
        BundleKind::Linux => {
            let source_bin = bundle.join("bin");
            for entry in fs::read_dir(&source_bin)
                .with_context(|| format!("read {}", source_bin.display()))?
            {
                let entry = entry?;
                if entry.path().is_file() {
                    targets.push(roots.bin_root.join(entry.file_name()));
                }
            }
        }
        BundleKind::Windows => {
            for relative in walk_files(&bundle.join("apps"), &[])? {
                if relative
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                {
                    targets.push(roots.windows_prefix.join(relative));
                }
            }
        }
    }
    Ok(targets)
}

fn install_linux_bundle(
    bundle: &Path,
    roots: &InstallRoots,
    registry_path: &Path,
) -> anyhow::Result<BundleInstallState> {
    let source_bin = bundle.join("bin");
    if !source_bin.join("warp-installer").is_file() && !source_bin.join("warp-suite").is_file() {
        bail!("{} has no bin/warp-installer", bundle.display());
    }
    let mut files = BTreeSet::new();
    let mut apps = BTreeMap::new();
    for entry in
        fs::read_dir(&source_bin).with_context(|| format!("read {}", source_bin.display()))?
    {
        let entry = entry?;
        if !entry.path().is_file() {
            continue;
        }
        let name = entry.file_name();
        let destination = roots.bin_root.join(&name);
        replace_file(&entry.path(), &destination)?;
        make_executable(&destination)?;
        files.insert(destination);
    }
    for &app in registry::SUITE_APPS {
        if source_bin.join(app).is_file() {
            apps.insert(app.to_string(), roots.bin_root.join(app));
        }
    }
    let applications = bundle.join("applications");
    for relative in walk_files(&applications, &[])? {
        let source = applications.join(&relative);
        let text =
            fs::read_to_string(&source).with_context(|| format!("read {}", source.display()))?;
        let text = text.replace("__WARP_SUITE_BIN__", &roots.bin_root.to_string_lossy());
        let destination = roots.data_root.join("applications").join(&relative);
        write_text(&destination, &text)?;
        files.insert(destination);
    }
    for (payload, installed) in [
        (bundle.join("icons"), roots.data_root.join("icons")),
        (bundle.join("share"), roots.data_root.clone()),
    ] {
        for relative in walk_files(&payload, &[])? {
            let destination = installed.join(&relative);
            copy_file(&payload.join(&relative), &destination)?;
            files.insert(destination);
        }
    }
    install_bundle_plugins(bundle, roots, &mut files)?;
    let scanned = scan_bundle(&roots.bin_root);
    register_at(registry_path, &scanned, false)?;
    refresh_desktop_caches(&roots.data_root);
    Ok(BundleInstallState {
        platform: "linux-x64".to_string(),
        files: files.into_iter().collect(),
        apps,
        ..BundleInstallState::default()
    })
}

/// Put a file in place with a rename, so replacing a running Linux helper does
/// not fail the way truncating it in place would.
fn replace_file(source: &Path, destination: &Path) -> anyhow::Result<()> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".to_string());
    let temporary = destination.with_file_name(format!(".{name}.tmp-{}", std::process::id()));
    fs::copy(source, &temporary)
        .with_context(|| format!("copy {} -> {}", source.display(), temporary.display()))?;
    #[cfg(windows)]
    let _ = fs::remove_file(destination);
    fs::rename(&temporary, destination)
        .with_context(|| format!("replace {}", destination.display()))?;
    Ok(())
}

fn install_windows_bundle(
    bundle: &Path,
    roots: &InstallRoots,
    registry_path: &Path,
    options: &InstallOptions,
) -> anyhow::Result<(BundleInstallState, BTreeMap<String, PathBuf>)> {
    let source_helper = ["warp-installer.exe", "warp-suite.exe"]
        .into_iter()
        .map(|name| bundle.join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{} has no warp-installer.exe (or legacy warp-suite.exe)",
                bundle.display()
            )
        })?;
    let prefix = &roots.windows_prefix;
    fs::create_dir_all(prefix).with_context(|| format!("create {}", prefix.display()))?;
    let mut files = BTreeSet::new();
    let current = std::env::current_exe().ok();
    // Installed apps built against the previous kit look for warp-suite.exe;
    // keep both names beside the apps until every published app has migrated.
    for name in ["warp-installer.exe", "warp-suite.exe"] {
        let helper = prefix.join(name);
        let same_process = current
            .as_deref()
            .is_some_and(|current| same_path(current, &helper));
        if !same_process {
            copy_file(&source_helper, &helper)?;
        }
        files.insert(helper);
    }

    let source_apps = bundle.join("apps");
    let mut apps = BTreeMap::new();
    for entry in
        fs::read_dir(&source_apps).with_context(|| format!("read {}", source_apps.display()))?
    {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        let app = entry.file_name().to_string_lossy().to_string();
        let destination = prefix.join(&app);
        replace_directory(&entry.path(), &destination)?;
        let executable = destination.join(format!("{app}.exe"));
        if executable.is_file() {
            apps.insert(app.clone(), executable);
        }
        for relative in walk_files(&destination, &[])? {
            files.insert(destination.join(relative));
        }
    }
    install_bundle_plugins(bundle, roots, &mut files)?;
    let scanned = scan_bundle(prefix);
    register_at(registry_path, &scanned, false)?;
    let mut shortcuts = BTreeMap::new();
    for (app, executable) in &apps {
        if let Some(shortcut) = create_shortcut(
            &bundle_display_name(app),
            executable,
            &roots.appdata,
            options,
        ) {
            shortcuts.insert(app.clone(), shortcut.clone());
            files.insert(shortcut);
        }
    }
    Ok((
        BundleInstallState {
            platform: "windows-x64".to_string(),
            files: files.into_iter().collect(),
            apps,
            ..BundleInstallState::default()
        },
        shortcuts,
    ))
}

/// Copy the plugin payloads carried by a combined bundle into Station's
/// installed plugin folder. The files land at
/// `~/.warp/station/plugins/<plugin-id>/` on both platforms and are recorded so
/// the bundle uninstall removes exactly what this install wrote.
fn install_bundle_plugins(
    bundle: &Path,
    roots: &InstallRoots,
    files: &mut BTreeSet<PathBuf>,
) -> anyhow::Result<()> {
    let plugins_dir = bundle.join("plugins");
    if !plugins_dir.is_dir() {
        return Ok(());
    }
    for entry in
        fs::read_dir(&plugins_dir).with_context(|| format!("read {}", plugins_dir.display()))?
    {
        let entry = entry?;
        if !entry.path().is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        let destination_root = roots.station_plugins.join(&id);
        for relative in walk_files(&entry.path(), &[])? {
            let destination = destination_root.join(&relative);
            copy_file(&entry.path().join(&relative), &destination)?;
            files.insert(destination);
        }
    }
    Ok(())
}

fn replace_directory(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no parent", destination.display()))?;
    fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".to_string());
    let stage = parent.join(format!(".{name}.stage-{}", std::process::id()));
    let backup = parent.join(format!(".{name}.old-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    let _ = fs::remove_dir_all(&backup);
    copy_tree(source, &stage)?;
    let had_old = destination.exists();
    if had_old {
        fs::rename(destination, &backup)
            .with_context(|| format!("move {} aside", destination.display()))?;
    }
    if let Err(error) = fs::rename(&stage, destination) {
        if had_old {
            let _ = fs::rename(&backup, destination);
        }
        let _ = fs::remove_dir_all(&stage);
        return Err(error).with_context(|| format!("replace {}", destination.display()));
    }
    if had_old {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

fn same_path(left: &Path, right: &Path) -> bool {
    match (canonicalize(left), canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

fn bundle_display_name(app: &str) -> String {
    let known = match app {
        "warp-station" => Some("Warp Station"),
        "warp-agent" => Some("Warp Agent"),
        "warp-flow" => Some("Warp Flow"),
        "warp-notes" => Some("Warp Notes"),
        "warp-snapit" => Some("Warp SnapIt"),
        "warp-scribe" => Some("Warp Scribe"),
        _ => None,
    };
    if let Some(name) = known {
        return name.to_string();
    }
    app.split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Remove what `install_bundle` wrote. The helper executable currently running
/// is left behind when it is one of the recorded files (Windows cannot unlink
/// a running image).
/// Running processes from the recorded files are closed after asking, unless
/// `close` already approves.
pub fn uninstall_bundle(
    state_path: &Path,
    registry_path: &Path,
    packages: &PackageRegistry,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<usize> {
    let state = load_bundle_state(state_path)?;
    let records = if is_legacy_bundle_state(&state) {
        Vec::new()
    } else {
        suite_records_to_sweep(packages, &state)?
    };
    let mut targets = state.files.clone();
    for record in &records {
        targets.extend(record.files.iter().cloned());
        if let Some(executable) = &record.executable {
            targets.push(executable.clone());
        }
    }
    running::close_running(&targets, close)?;
    uninstall_bundle_files(state_path, registry_path, packages, &records)
}

fn remove_bundle_state_files(
    state: &BundleInstallState,
    package_files: &[PathBuf],
    registry_path: &Path,
    packages: &PackageRegistry,
    swept: &[PackageRecord],
) -> anyhow::Result<usize> {
    let mut files = BTreeSet::new();
    files.extend(state.files.iter().cloned());
    files.extend(package_files.iter().cloned());
    // Files may have been removed with `packages off` and then reinstalled from
    // a channel or local build at the same paths. Never delete files currently
    // owned by a package outside the records this bundle sweep removes. Legacy
    // bundles never read the package registry.
    if !is_legacy_bundle_state(state) {
        let swept_ids: BTreeSet<&PackageId> = swept.iter().map(|record| &record.id).collect();
        let current_packages = packages.load()?;
        let protected: BTreeSet<&PathBuf> = current_packages
            .packages
            .values()
            .filter(|record| !swept_ids.contains(&record.id))
            .flat_map(|record| record.files.iter().chain(record.executable.iter()))
            .collect();
        files.retain(|file| !protected.contains(file));
    }
    let current = std::env::current_exe().ok();
    let mut removed = 0;
    let mut failures = Vec::new();
    for path in &files {
        if cfg!(windows) && current.as_deref().is_some_and(|exe| same_path(exe, path)) {
            eprintln!(
                "note: the running helper cannot remove itself ({}); delete it after this command exits",
                path.display()
            );
            continue;
        }
        match remove_file_if_exists(path) {
            Ok(true) => removed += 1,
            Ok(false) => {}
            Err(error) => failures.push(format!("{}: {error}", path.display())),
        }
    }
    if !failures.is_empty() {
        bail!(
            "could not remove {} installed file(s) (close running apps and retry):\n{}",
            failures.len(),
            failures.join("\n")
        );
    }
    if state.platform == "windows-x64" {
        for executable in state.apps.values() {
            remove_autostart_values(executable);
        }
        for (app, executable) in &state.apps {
            prune_empty_app_dir(executable, app);
        }
    }
    let _lock = lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    let mut changed = false;
    for (app, executable) in &state.apps {
        if file.apps.get(app) == Some(executable) {
            file.remove(app);
            changed = true;
        }
    }
    if changed {
        registry::write_at(registry_path, &file)?;
    }
    Ok(removed)
}

fn uninstall_bundle_files(
    state_path: &Path,
    registry_path: &Path,
    packages: &PackageRegistry,
    records: &[PackageRecord],
) -> anyhow::Result<usize> {
    let state = load_bundle_state(state_path)?;
    let mut package_files = BTreeSet::new();
    let mut executables = Vec::new();
    for record in records {
        package_files.extend(record.files.iter().cloned());
        if let Some(executable) = &record.executable {
            executables.push(executable.clone());
        }
    }
    if state.files.is_empty() {
        // The bundle state was lost or never recorded its shared files; derive
        // the bundle's own files from each validated record's source bundle.
        let roots = InstallRoots::from_env();
        let mut bundles = BTreeSet::new();
        for record in records {
            if let PackageSource::Suite { bundle } = &record.source {
                let platform = if record.platform.trim().is_empty() {
                    host_platform()
                } else {
                    record.platform.as_str()
                };
                bundles.insert((normalize_path_for_install(bundle), platform.to_string()));
            }
        }
        for (bundle, platform) in bundles {
            package_files.extend(bundle_derived_files(&bundle, &platform, &roots));
        }
    }
    let package_files: Vec<PathBuf> = package_files.into_iter().collect();
    let removed =
        remove_bundle_state_files(&state, &package_files, registry_path, packages, records)?;
    for record in records {
        if record.kind == PackageKind::Plugin
            && let Some(install_dir) = &record.install_dir
        {
            // Only empty directories are removed; unowned files and the
            // separate plugin-data directory are never touched.
            prune_empty_plugin_dir(install_dir);
        }
    }
    remove_app_registry_executables(registry_path, &executables)?;
    if !records.is_empty() {
        packages
            .update(|file| {
                for record in records {
                    if file
                        .record(&record.id)
                        .is_some_and(|current| current.source == record.source)
                    {
                        file.remove(&record.id);
                    }
                }
                Ok(())
            })
            .with_context(|| {
                format!("remove bundle packages from {}", packages.path().display())
            })?;
    }
    let _ = fs::remove_file(state_path);
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tar_payload(root: &Path) -> PathBuf {
        let payload = root.join("payload");
        fs::create_dir_all(payload.join("bin")).expect("mkdir");
        fs::create_dir_all(payload.join("applications")).expect("mkdir");
        fs::create_dir_all(payload.join("icons/hicolor/16x16/apps")).expect("mkdir");
        fs::create_dir_all(payload.join("share/demo")).expect("mkdir");
        fs::write(payload.join("bin/demo"), "#!/bin/sh\necho demo\n").expect("write");
        fs::write(
            payload.join("applications/demo.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/demo\n",
        )
        .expect("write");
        fs::write(payload.join("icons/hicolor/16x16/apps/demo.png"), "png").expect("write");
        fs::write(payload.join("share/demo/data"), "data").expect("write");
        fs::write(payload.join("LICENSE"), "license text").expect("write");
        let archive = root.join("demo-1-linux.tar.gz");
        package::create_tar_gz(&payload, "demo-1-linux", &archive).expect("tar");
        archive
    }

    fn info<'a>(bins: &'a [String]) -> PayloadInfo<'a> {
        PayloadInfo {
            app_id: "warp-demo",
            platform: "linux-x64",
            version: "1.0.0",
            commit: "abc",
            digest: "sha256:00",
            format: "tar.gz",
            bins,
            gui_bin: "demo",
            display_name: "Warp Demo",
            channel: "test",
        }
    }

    #[test]
    fn installs_a_linux_payload_and_skips_stale_files_on_update() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let archive = tar_payload(tmp.path());
        let bins = vec!["demo".to_string()];
        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("apps.json");
        let installed = install_archive(
            &archive,
            &info(&bins),
            None,
            &registry_path,
            &roots,
            &InstallOptions::default(),
        )
        .expect("install");
        assert!(installed.executable.is_file());
        assert_eq!(installed.mode, "installed");
        assert!(roots.data_root.join("applications/demo.desktop").is_file());
        assert!(roots.data_root.join("doc/warp-demo/LICENSE").is_file());
        let desktop =
            fs::read_to_string(roots.data_root.join("applications/demo.desktop")).expect("read");
        assert!(
            desktop.contains(&format!("Exec={}", roots.bin_root.join("demo").display())),
            "{desktop}"
        );
        let file = registry::read_at(&registry_path).expect("registry");
        assert_eq!(file.path("warp-demo"), Some(installed.executable.clone()));
        let mut applied = ChannelState::default();
        applied.apps.insert("warp-demo".into(), installed.clone());
        let state_path = tmp.path().join("state.json");
        save_state(&state_path, &applied).expect("save state");
        let reloaded = load_state(&state_path).expect("load state");
        assert_eq!(reloaded.apps.len(), 1);
        let removed = uninstall(
            "warp-demo",
            &installed,
            &registry_path,
            &mut ClosePrompt::Yes,
        )
        .expect("uninstall");
        assert!(removed > 0);
        assert!(!roots.bin_root.join("demo").exists());
        assert!(!roots.data_root.join("applications/demo.desktop").exists());
        let after = registry::read_at(&registry_path).expect("registry");
        assert!(!after.apps.contains_key("warp-demo"));
    }

    #[cfg(not(windows))]
    #[test]
    fn installs_a_suite_local_build_and_records_local_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        let app_dir = root.join("apps/warp-demo");
        fs::create_dir_all(&app_dir).expect("mkdir app");
        fs::write(
            root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\
             [apps.warp-demo]\nrepo = \"example/warp-demo\"\ntag = \"v0.1.0\"\n",
        )
        .expect("suite");
        fs::write(
            app_dir.join("app.toml"),
            "[app]\npackage = \"warp-demo\"\ndisplay_name = \"Warp Demo\"\n",
        )
        .expect("app");
        fs::write(app_dir.join("version.toml"), "version = \"0.1.0\"\n").expect("version");

        let out_dir = root.join("dist/linux-x64/warp-demo");
        let payload = out_dir.join("warp-demo-0.1.0-linux");
        fs::create_dir_all(payload.join("bin")).expect("mkdir bin");
        fs::create_dir_all(payload.join("applications")).expect("mkdir applications");
        fs::write(payload.join("bin/warp-demo"), "#!/bin/sh\necho demo\n").expect("binary");
        fs::write(
            payload.join("applications/warp-demo.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-demo\n",
        )
        .expect("desktop");
        fs::write(payload.join("LICENSE"), "license").expect("license");
        let archive = out_dir.join("warp-demo-0.1.0-linux.tar.gz");
        package::create_tar_gz(&payload, "warp-demo-0.1.0-linux", &archive).expect("archive");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let state_path = tmp.path().join("state.json");
        let summary = install_local(
            &root,
            &["warp-demo".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("install local");
        assert_eq!(summary.installed, vec!["warp-demo"]);

        let state = load_state(&state_path).expect("state");
        let installed = state.apps.get("warp-demo").expect("local app");
        assert_eq!(installed.channel, "local");
        assert_eq!(installed.mode, "local");
        assert!(roots.bin_root.join("warp-demo").is_file());
        assert!(roots.data_root.join("doc/warp-demo/LICENSE").is_file());
        assert!(
            registry::read_at(&registry_path)
                .expect("registry")
                .apps
                .contains_key("warp-demo")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn installs_a_suite_local_payload_without_an_archive() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        let app_dir = root.join("apps/warp-demo");
        fs::create_dir_all(&app_dir).expect("mkdir app");
        fs::write(
            root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\
             [apps.warp-demo]\nrepo = \"example/warp-demo\"\ntag = \"v0.1.0\"\n",
        )
        .expect("suite");
        fs::write(
            app_dir.join("app.toml"),
            "[app]\npackage = \"warp-demo\"\ndisplay_name = \"Warp Demo\"\n",
        )
        .expect("app");
        fs::write(app_dir.join("version.toml"), "version = \"0.1.0\"\n").expect("version");

        let out_dir = root.join("dist/linux-x64/warp-demo");
        let payload = out_dir.join("warp-demo-0.1.0-linux");
        fs::create_dir_all(payload.join("bin")).expect("mkdir bin");
        fs::create_dir_all(payload.join("applications")).expect("mkdir applications");
        fs::write(payload.join("bin/warp-demo"), "#!/bin/sh\necho demo\n").expect("binary");
        fs::write(
            payload.join("applications/warp-demo.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-demo\n",
        )
        .expect("desktop");
        fs::write(payload.join("LICENSE"), "license").expect("license");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let state_path = tmp.path().join("state.json");
        let summary = install_local(
            &root,
            &["warp-demo".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("install local payload");
        assert_eq!(summary.installed, vec!["warp-demo"]);

        let state = load_state(&state_path).expect("state");
        let installed = state.apps.get("warp-demo").expect("local app");
        assert_eq!(installed.channel, "local");
        assert_eq!(installed.mode, "local");
        assert_eq!(installed.format, "dir");
        assert!(
            installed.digest.starts_with("sha256:"),
            "{}",
            installed.digest
        );
        assert!(roots.bin_root.join("warp-demo").is_file());

        let repeat = install_local(
            &root,
            &["warp-demo".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("repeat local install");
        assert!(repeat.installed.is_empty(), "{repeat:?}");
        assert!(repeat.updated.is_empty(), "{repeat:?}");
        assert_eq!(repeat.skipped, vec!["warp-demo"]);

        fs::write(payload.join("bin/warp-demo"), "#!/bin/sh\necho changed\n")
            .expect("change binary");
        let changed = install_local(
            &root,
            &["warp-demo".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("changed local install");
        assert!(changed.installed.is_empty(), "{changed:?}");
        assert_eq!(changed.updated, vec!["warp-demo"]);
        assert!(changed.skipped.is_empty(), "{changed:?}");
        let state = load_state(&state_path).expect("state");
        let updated = state.apps.get("warp-demo").expect("local app");
        assert_ne!(updated.digest, installed.digest);
    }

    #[test]
    fn replaces_a_windows_payload_in_its_own_directory() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let first_payload = tmp.path().join("first");
        fs::create_dir_all(first_payload.join("settings")).expect("mkdir");
        fs::write(first_payload.join("demo.exe"), "version one").expect("write");
        fs::write(first_payload.join("old.txt"), "old").expect("write");
        fs::write(first_payload.join("settings/seed"), "seed").expect("write");
        let first_zip = tmp.path().join("demo-0.1.0-windows-x64.zip");
        package::create_zip(&first_payload, &first_zip).expect("zip");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let bins = vec!["demo.exe".to_string()];
        let first_info = PayloadInfo {
            app_id: "warp-demo",
            platform: "windows-x64",
            version: "0.1.0",
            commit: "abc",
            digest: "sha256:01",
            format: "zip",
            bins: &bins,
            gui_bin: "demo.exe",
            display_name: "Warp Demo",
            channel: "test",
        };
        let installed = install_archive(
            &first_zip,
            &first_info,
            None,
            &registry_path,
            &roots,
            &InstallOptions::default(),
        )
        .expect("install");
        let app_dir = roots.windows_prefix.join("warp-demo");
        assert_eq!(installed.executable, app_dir.join("demo.exe"));
        assert_eq!(
            fs::read_to_string(app_dir.join("demo.exe")).expect("read"),
            "version one"
        );
        let registry_after = registry::read_at(&registry_path).expect("registry");
        assert_eq!(
            registry_after.apps.get("warp-demo"),
            Some(&installed.executable)
        );

        let second_payload = tmp.path().join("second");
        fs::create_dir_all(second_payload.join("settings")).expect("mkdir");
        fs::write(second_payload.join("demo.exe"), "version two").expect("write");
        fs::write(second_payload.join("settings/seed"), "new seed").expect("write");
        let second_zip = tmp.path().join("demo-0.1.1-windows-x64.zip");
        package::create_zip(&second_payload, &second_zip).expect("zip");
        let second_info = PayloadInfo {
            version: "0.1.1",
            digest: "sha256:02",
            ..first_info
        };
        let updated = install_archive(
            &second_zip,
            &second_info,
            Some(&installed),
            &registry_path,
            &roots,
            &InstallOptions::default(),
        )
        .expect("update");
        assert_eq!(
            fs::read_to_string(app_dir.join("demo.exe")).expect("read"),
            "version two"
        );
        assert!(!app_dir.join("old.txt").exists());
        assert_eq!(
            fs::read_to_string(app_dir.join("settings/seed")).expect("read"),
            "new seed"
        );
        let _ = uninstall("warp-demo", &updated, &registry_path, &mut ClosePrompt::Yes)
            .expect("uninstall");
        assert!(!app_dir.exists());
        assert!(
            !registry::read_at(&registry_path)
                .expect("registry")
                .apps
                .contains_key("warp-demo")
        );
    }

    #[test]
    fn no_shortcut_install_does_not_record_a_start_menu_shortcut() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let payload = tmp.path().join("payload");
        fs::create_dir_all(payload.join("settings")).expect("mkdir");
        fs::write(payload.join("demo.exe"), "version one").expect("write");
        fs::write(payload.join("settings/seed"), "seed").expect("write");
        let archive = tmp.path().join("demo-0.1.0-windows-x64.zip");
        package::create_zip(&payload, &archive).expect("zip");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let bins = vec!["demo.exe".to_string()];
        let info = PayloadInfo {
            app_id: "warp-demo",
            platform: "windows-x64",
            version: "0.1.0",
            commit: "abc",
            digest: "sha256:01",
            format: "zip",
            bins: &bins,
            gui_bin: "demo.exe",
            display_name: "Warp Demo",
            channel: "test",
        };
        let installed = install_archive(
            &archive,
            &info,
            None,
            &registry_path,
            &roots,
            &InstallOptions { no_shortcut: true },
        )
        .expect("install");
        assert!(
            installed.files.iter().all(|file| {
                file.extension().and_then(|extension| extension.to_str()) != Some("lnk")
            }),
            "{:?}",
            installed.files
        );
        if let Some(link) = shortcut_link("Warp Demo", &roots.appdata) {
            assert!(!link.exists(), "{}", link.display());
        }
    }

    #[cfg(windows)]
    #[test]
    fn native_shell_link_writes_a_windows_shortcut() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let executable = tmp.path().join("demo.exe");
        fs::write(&executable, "demo").expect("write executable");
        let link = tmp.path().join("Warp Demo.lnk");
        write_shortcut_link(&link, &executable, "Warp Demo").expect("write shortcut");
        let bytes = fs::read(&link).expect("read shortcut");
        assert!(bytes.len() > 4, "{bytes:?}");
        assert_eq!(&bytes[..4], &[0x4c, 0, 0, 0], "shell link header");
    }

    #[test]
    fn installs_and_removes_a_linux_combined_bundle() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bundle = tmp.path().join("bundle");
        fs::create_dir_all(bundle.join("bin")).expect("mkdir");
        fs::create_dir_all(bundle.join("applications")).expect("mkdir");
        fs::create_dir_all(bundle.join("icons/hicolor/16x16/apps")).expect("mkdir");
        fs::create_dir_all(bundle.join("share/warp-notes")).expect("mkdir");
        fs::write(bundle.join("bin/warp-installer"), "helper").expect("write");
        fs::write(bundle.join("bin/warp-suite"), "helper").expect("write");
        fs::write(bundle.join("bin/warp-notes"), "app").expect("write");
        make_executable(&bundle.join("bin/warp-suite")).expect("chmod helper");
        make_executable(&bundle.join("bin/warp-installer")).expect("chmod helper");
        make_executable(&bundle.join("bin/warp-notes")).expect("chmod app");
        fs::write(
            bundle.join("applications/warp-notes.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
        )
        .expect("write");
        fs::write(bundle.join("icons/hicolor/16x16/apps/warpnotes.png"), "png").expect("write");
        fs::write(bundle.join("share/warp-notes/data"), "data").expect("write");
        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let packages = PackageRegistry::at(tmp.path().join("registry/packages.json"));
        let state_path = tmp.path().join("bundle-state.json");
        let state = install_bundle(
            &bundle,
            &roots,
            &registry_path,
            &packages,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("install bundle");
        assert_eq!(state.platform, "linux-x64");
        assert_eq!(
            state.apps.get("warp-notes"),
            Some(&roots.bin_root.join("warp-notes"))
        );
        assert!(roots.bin_root.join("warp-installer").is_file());
        assert!(roots.bin_root.join("warp-suite").is_file());
        let registered = registry::read_at(&registry_path).expect("registry");
        assert!(registered.apps.contains_key("warp-notes"));
        let desktop = fs::read_to_string(roots.data_root.join("applications/warp-notes.desktop"))
            .expect("desktop");
        assert!(!desktop.contains("__WARP_SUITE_BIN__"), "{desktop}");
        assert!(roots.data_root.join("warp-notes/data").is_file());
        let removed = uninstall_bundle(
            &state_path,
            &registry_path,
            &packages,
            &mut ClosePrompt::Yes,
        )
        .expect("uninstall bundle");
        assert!(removed > 0);
        assert!(!roots.bin_root.join("warp-notes").exists());
        assert!(!state_path.exists());
        assert!(
            !registry::read_at(&registry_path)
                .expect("registry")
                .apps
                .contains_key("warp-notes")
        );
        assert!(
            !packages.path().exists(),
            "a legacy bundle must not create or touch the package registry"
        );
    }

    #[test]
    fn detects_bundles_with_the_legacy_suite_helper_name() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let legacy_linux = tmp.path().join("legacy-linux");
        fs::create_dir_all(legacy_linux.join("bin")).expect("mkdir");
        fs::write(legacy_linux.join("bin/warp-suite"), "helper").expect("write");
        assert!(matches!(
            detect_bundle(&legacy_linux).expect("legacy linux"),
            BundleKind::Linux
        ));

        let legacy_windows = tmp.path().join("legacy-windows");
        fs::create_dir_all(legacy_windows.join("apps")).expect("mkdir");
        fs::write(legacy_windows.join("warp-suite.exe"), "helper").expect("write");
        assert!(matches!(
            detect_bundle(&legacy_windows).expect("legacy windows"),
            BundleKind::Windows
        ));
    }

    #[test]
    fn installs_and_removes_a_windows_combined_bundle() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let bundle = tmp.path().join("bundle");
        fs::create_dir_all(bundle.join("apps/warp-notes")).expect("mkdir");
        fs::write(bundle.join("warp-installer.exe"), "helper").expect("write");
        fs::write(bundle.join("apps/warp-notes/warp-notes.exe"), "app").expect("write");
        make_executable(&bundle.join("apps/warp-notes/warp-notes.exe")).expect("chmod app");
        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let packages = PackageRegistry::at(tmp.path().join("registry/packages.json"));
        let state_path = tmp.path().join("bundle-state.json");
        let state = install_bundle(
            &bundle,
            &roots,
            &registry_path,
            &packages,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("install bundle");
        assert_eq!(state.platform, "windows-x64");
        let app_dir = roots.windows_prefix.join("warp-notes");
        assert_eq!(
            state.apps.get("warp-notes"),
            Some(&app_dir.join("warp-notes.exe"))
        );
        assert!(roots.windows_prefix.join("warp-installer.exe").is_file());
        assert!(roots.windows_prefix.join("warp-suite.exe").is_file());
        assert!(app_dir.join("warp-notes.exe").is_file());
        assert!(
            registry::read_at(&registry_path)
                .expect("registry")
                .apps
                .contains_key("warp-notes")
        );
        uninstall_bundle(
            &state_path,
            &registry_path,
            &packages,
            &mut ClosePrompt::Yes,
        )
        .expect("uninstall bundle");
        assert!(!app_dir.exists());
        assert!(!roots.windows_prefix.join("warp-installer.exe").exists());
        assert!(!roots.windows_prefix.join("warp-suite.exe").exists());
        assert!(!state_path.exists());
        assert!(!packages.path().exists());
    }

    #[cfg(target_os = "linux")]
    fn spawn_sleep(path: &Path) -> std::process::Child {
        use std::process::{Command, Stdio};

        for _ in 0..100 {
            match Command::new(path)
                .arg("60")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => return child,
                Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => panic!("spawn sleep: {error}"),
            }
        }
        panic!("spawn sleep: executable stayed busy");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_install_asks_before_closing_a_running_app() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::time::{Duration, Instant};

        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        let app_dir = root.join("apps/warp-demo-running");
        fs::create_dir_all(&app_dir).expect("mkdir app");
        fs::write(
            root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\
             [apps.warp-demo-running]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
        )
        .expect("suite");
        fs::write(
            app_dir.join("app.toml"),
            "[app]\npackage = \"warp-demo-running\"\ndisplay_name = \"Warp Demo Running\"\n",
        )
        .expect("app");
        fs::write(app_dir.join("version.toml"), "version = \"0.1.0\"\n").expect("version");

        let out_dir = root.join("dist/linux-x64/warp-demo-running");
        let payload = out_dir.join("warp-demo-running-0.1.0-linux");
        fs::create_dir_all(payload.join("bin")).expect("mkdir bin");
        fs::create_dir_all(payload.join("applications")).expect("mkdir applications");
        fs::write(
            payload.join("bin/warp-demo-running"),
            "#!/bin/sh\necho demo\n",
        )
        .expect("binary");
        fs::write(
            payload.join("applications/warp-demo-running.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-demo-running\n",
        )
        .expect("desktop");
        fs::write(payload.join("LICENSE"), "license").expect("license");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let state_path = tmp.path().join("state.json");
        let target = roots.bin_root.join("warp-demo-running");
        fs::create_dir_all(&roots.bin_root).expect("mkdir bin root");
        fs::copy("/bin/sleep", &target).expect("copy sleep");
        let mut permissions = fs::metadata(&target).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&target, permissions).expect("chmod");
        let before = fs::read(&target).expect("read running binary");
        let mut child = spawn_sleep(&target);
        let deadline = Instant::now() + Duration::from_secs(5);
        while running::find(std::slice::from_ref(&target)).is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }

        let mut decline = |_: &str| Ok(false);
        let error = install_local(
            &root,
            &["warp-demo-running".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Ask(&mut decline),
        )
        .expect_err("declined install");
        assert!(error.to_string().contains("left running"), "{error}");
        assert!(
            !state_path.exists(),
            "a declined install must not write state"
        );
        assert_eq!(
            fs::read(&target).expect("read binary after decline"),
            before,
            "a declined install must not replace the running binary"
        );

        let mut approve = |_: &str| Ok(true);
        let summary = install_local(
            &root,
            &["warp-demo-running".to_string()],
            &[],
            false,
            &registry_path,
            &roots,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Ask(&mut approve),
        )
        .expect("approved install");
        assert_eq!(summary.installed, vec!["warp-demo-running"]);
        assert!(
            !running::find(std::slice::from_ref(&target))
                .iter()
                .any(|process| process.pid == child.id()),
            "the approved install must close the running process"
        );
        let _ = child.wait();
        assert!(roots.bin_root.join("warp-demo-running").is_file());
    }
    #[cfg(unix)]
    #[test]
    fn install_bundle_does_not_save_state_when_the_registry_write_fails() {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = tempfile::tempdir().expect("tempdir");
        let bundle = tmp.path().join("bundle");
        fs::create_dir_all(bundle.join("bin")).expect("mkdir bin");
        fs::create_dir_all(bundle.join("applications")).expect("mkdir applications");
        fs::write(bundle.join("bin/warp-installer"), "helper").expect("write helper");
        fs::write(bundle.join("bin/warp-notes"), "app").expect("write app");
        make_executable(&bundle.join("bin/warp-installer")).expect("chmod helper");
        make_executable(&bundle.join("bin/warp-notes")).expect("chmod app");
        fs::write(
            bundle.join("applications/warp-notes.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
        )
        .expect("write desktop");
        let index = package::BundlePackageIndex::new(vec![package::BundlePackage {
            id: "app:warp-notes".parse().expect("app id"),
            kind: warpui_kit_platform::packages::PackageKind::App,
            name: "Warp Notes".to_string(),
            version: "0.1.71".to_string(),
            platform: "linux-x64".to_string(),
            files: vec![
                "applications/warp-notes.desktop".to_string(),
                "bin/warp-notes".to_string(),
            ],
            requires: Vec::new(),
            executable: Some("bin/warp-notes".to_string()),
        }]);
        package::save_index(&bundle, &index).expect("save index");

        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("station-plugins"),
        };
        let registry_path = tmp.path().join("registry/apps.json");
        let registry_dir = tmp.path().join("readonly-registry");
        fs::create_dir_all(&registry_dir).expect("mkdir registry dir");
        let packages = PackageRegistry::at(registry_dir.join("packages.json"));
        let state_path = tmp.path().join("bundle-state.json");

        fs::set_permissions(&registry_dir, fs::Permissions::from_mode(0o555))
            .expect("make registry read-only");
        let failed = install_bundle(
            &bundle,
            &roots,
            &registry_path,
            &packages,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        );
        fs::set_permissions(&registry_dir, fs::Permissions::from_mode(0o755))
            .expect("restore registry permissions");
        let error = failed.expect_err("the registry write must fail");
        assert!(
            format!("{error:#}").contains("package registry"),
            "{error:#}"
        );
        assert!(
            !state_path.exists(),
            "bundle state must not claim packages when the registry write failed"
        );
        assert!(
            !packages.path().exists(),
            "the failed registry write must not create a package registry"
        );
        assert!(
            roots.bin_root.join("warp-notes").is_file(),
            "the bundle files were installed before the registry failure"
        );

        let state = install_bundle(
            &bundle,
            &roots,
            &registry_path,
            &packages,
            &state_path,
            &InstallOptions::default(),
            &mut ClosePrompt::Yes,
        )
        .expect("retry after the registry becomes writable");
        assert_eq!(
            state.bundle,
            Some(canonicalize(&bundle).expect("canonical bundle"))
        );
        assert_eq!(
            state.packages,
            vec![PackageId::app("warp-notes").expect("app id")]
        );
        let file = packages.load().expect("package registry");
        assert!(
            file.installed(&PackageId::app("warp-notes").expect("app id"))
                .is_some()
        );
    }
    #[test]
    fn empty_autostart_target_is_ignored_portably() {
        assert_eq!(autostart_target(Path::new("")), None);
        assert_eq!(
            autostart_target(Path::new("warp-notes")),
            Some(Path::new("warp-notes"))
        );

        let tmp = tempfile::tempdir().expect("tempdir");
        let plain = tmp.path().join("plain-file");
        fs::write(&plain, "content").expect("write plain file");
        let removed = uninstall_files(
            Path::new(""),
            "windows-x64",
            std::slice::from_ref(&plain),
            "warp-demo",
        )
        .expect("files-only uninstall with an empty executable");
        assert_eq!(removed, 1);
        assert!(!plain.exists());
    }

    #[test]
    fn failed_fresh_install_cleans_written_files_but_update_does_not() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let archive = tar_payload(tmp.path());
        let bins = vec!["demo".to_string()];
        let roots = InstallRoots {
            windows_prefix: tmp.path().join("prefix"),
            bin_root: tmp.path().join("bin"),
            data_root: tmp.path().join("share-root"),
            appdata: tmp.path().join("appdata"),
            station_plugins: tmp.path().join("plugins"),
        };
        let registry_path = tmp.path().join("apps.json");
        let obstruction = roots.data_root.join("applications");
        if let Some(parent) = obstruction.parent() {
            fs::create_dir_all(parent).expect("mkdir data root");
        }
        fs::write(&obstruction, "not a directory").expect("write obstruction");

        let fresh = install_archive_fresh(
            &archive,
            &info(&bins),
            None,
            &registry_path,
            &roots,
            &InstallOptions::default(),
        );
        assert!(fresh.is_err(), "fresh install must fail at the obstruction");
        assert!(
            !roots.bin_root.join("demo").exists(),
            "fresh install cleanup must remove the binary it wrote"
        );

        fs::create_dir_all(&roots.bin_root).expect("mkdir bin root");
        fs::write(roots.bin_root.join("demo"), "previous binary").expect("write previous binary");
        let update = install_archive(
            &archive,
            &info(&bins),
            None,
            &registry_path,
            &roots,
            &InstallOptions::default(),
        );
        assert!(
            update.is_err(),
            "update install must fail at the obstruction"
        );
        assert!(
            roots.bin_root.join("demo").is_file(),
            "an update failure must not delete the previously installed binary"
        );
    }
}
