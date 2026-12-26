//! Plugin package sources, package validation and suite configuration.
//!
//! The Installer builds and packages plugin packages without linking Warp
//! Station's core crate: the manifest rules below mirror the Station plugin
//! contract (`plugin.json`, schema version 1), sharing only the canonical
//! [`PackageId`] grammar from `warpui-kit-platform`.
//!
//! A plugin package is a directory (or a checkout) whose root carries
//! `plugin.json` and, when it is standalone, its platform executables and
//! assets. An app-backed plugin omits `executable` and declares a non-empty
//! `requires` list; the first-party `plugin:pomodoro` package is app-backed
//! and requires `app:warp-pomodoro`, while the reserved `pomodoro` id remains a
//! valid package id here (the local-install reservation is Station's rule).
//!
//! # Suite configuration
//!
//! `[plugins.<name>]` in `suite.toml` picks exactly one source:
//!
//! - `path = "plugins/<name>"` (or an absolute local directory) is a package
//!   directory beside the suite configuration;
//! - `repo = "owner/repo"` with `tag = "vX.Y.Z"` pins a plugin repository whose
//!   checkout lives at `plugins/<name>`, mirroring an app pin's
//!   `apps/<name>` checkout. Builds read that checkout and record the pin.
//!
//! Every entry also carries `requires`, its package dependency declaration.
//! The declaration must match the package manifest exactly (order aside); a
//! mismatch, a duplicated requirement, a self-reference or two entries that
//! resolve to the same plugin id are rejected before any packaging starts.
//! Dependency cycles are deliberately not checked here: the publish and
//! install paths (Tasks 8 and 9) resolve the dependency graph.

use anyhow::{Context, anyhow, bail};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use warpui_kit_platform::packages::{PackageId, PackageKind};

use super::config::{PluginPin, Suite};

/// File name of the manifest at a plugin package's root.
pub const PLUGIN_MANIFEST_FILE: &str = "plugin.json";
/// The manifest schema version this build understands.
pub const PLUGIN_MANIFEST_SCHEMA_VERSION: u32 = 1;
/// Longest plugin id accepted, in ASCII bytes.
pub const MAX_PLUGIN_ID_LEN: usize = 40;

/// One validated `plugin.json` manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginManifest {
    /// The manifest schema version; only [`PLUGIN_MANIFEST_SCHEMA_VERSION`] is
    /// accepted.
    pub schema_version: u32,
    /// Bare plugin slug (`plugin:<id>` in the package registry).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description; empty when omitted.
    pub description: String,
    /// Package version used in artifact names and package records.
    pub version: String,
    /// Relative executable paths keyed by the platform keys `linux` and
    /// `windows`. Empty for an app-backed plugin. When `executable` is
    /// declared, the current platform's key is always present after parsing.
    pub executable: BTreeMap<String, String>,
    /// Canonical package ids this plugin requires, in manifest order. Empty
    /// for a self-contained plugin; non-empty whenever `executable` is absent.
    pub requires: Vec<PackageId>,
    /// Whether the plugin presents a window.
    pub window: bool,
}

/// The unchecked manifest shape. Every required field is optional here so a
/// missing field gets a clear plugin error instead of a raw serde message;
/// unknown fields are ignored for forward compatibility.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
struct RawManifest {
    #[serde(default)]
    schema_version: Option<u32>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    executable: Option<BTreeMap<String, String>>,
    #[serde(default)]
    requires: Option<Vec<String>>,
    #[serde(default)]
    window: bool,
}

impl PluginManifest {
    /// Parse and validate a manifest from JSON. This checks structure, ids,
    /// requirements, path shape and, when declared, the current platform's
    /// executable entry; use [`Self::from_package`] to also require a declared
    /// executable file to exist on disk.
    pub fn parse(json: &str) -> anyhow::Result<Self> {
        let raw: RawManifest =
            serde_json::from_str(json).map_err(|err| anyhow!("invalid plugin.json: {err}"))?;

        let schema_version = raw
            .schema_version
            .ok_or_else(|| anyhow!("plugin.json is missing schema_version"))?;
        if schema_version != PLUGIN_MANIFEST_SCHEMA_VERSION {
            bail!(
                "plugin.json schema_version {schema_version} is not supported (expected {PLUGIN_MANIFEST_SCHEMA_VERSION})"
            );
        }

        let id = raw.id.unwrap_or_default();
        validate_plugin_id(&id)?;

        let name = required_text(raw.name, "name")?;
        let version = required_text(raw.version, "version")?;
        let description = raw.description.unwrap_or_default().trim().to_string();

        let requires = validate_requirements(raw.requires, &id)?;
        let executable = match raw.executable {
            Some(executable) => {
                let platform = platform_key()?;
                if !executable.contains_key(platform) {
                    bail!("plugin.json has no executable for {platform}");
                }
                for (platform, path) in &executable {
                    validate_executable_path(platform, path)?;
                }
                executable
            }
            None => {
                if requires.is_empty() {
                    bail!("plugin.json must declare an executable or a non-empty requires list");
                }
                BTreeMap::new()
            }
        };

        Ok(Self {
            schema_version,
            id,
            name,
            description,
            version,
            executable,
            requires,
            window: raw.window,
        })
    }

    /// Read `plugin.json` from `package_dir`, validate it and, when the
    /// manifest declares an executable, require the current platform's
    /// executable to exist inside the package. App-backed manifests omit
    /// `executable` and load without one.
    pub fn from_package(package_dir: &Path) -> anyhow::Result<Self> {
        let manifest_path = package_dir.join(PLUGIN_MANIFEST_FILE);
        let json = std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("cannot read {}", manifest_path.display()))?;
        let manifest = Self::parse(&json)?;
        if !manifest.executable.is_empty() {
            manifest.executable_path(package_dir)?;
        }
        Ok(manifest)
    }

    /// Resolve the current platform's executable inside `package_dir`. The
    /// path must stay inside the package even after symlinks are resolved, be
    /// a regular file, and (on Unix) carry an execute bit. An app-backed
    /// manifest has no executable and returns an error.
    pub fn executable_path(&self, package_dir: &Path) -> anyhow::Result<PathBuf> {
        let platform = platform_key()?;
        let relative = self
            .executable
            .get(platform)
            .ok_or_else(|| anyhow!("plugin manifest has no executable for {platform}"))?;

        let root = package_dir.canonicalize().map_err(|err| {
            anyhow!(
                "cannot resolve plugin package {}: {err}",
                package_dir.display()
            )
        })?;
        let resolved = package_dir
            .join(relative)
            .canonicalize()
            .map_err(|err| anyhow!("plugin executable {relative:?} is missing: {err}"))?;
        if !resolved.starts_with(&root) {
            bail!("plugin executable {relative:?} resolves outside the package");
        }

        let metadata = std::fs::metadata(&resolved)
            .map_err(|err| anyhow!("plugin executable {relative:?} cannot be read: {err}"))?;
        if !metadata.is_file() {
            bail!("plugin executable {relative:?} is not a file");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            if metadata.permissions().mode() & 0o111 == 0 {
                bail!("plugin executable {relative:?} is not executable");
            }
        }

        Ok(resolved)
    }

    /// The canonical `plugin:<id>` package id for this manifest.
    pub fn package_id(&self) -> PackageId {
        PackageId::plugin(&self.id).expect("plugin id is validated during parsing")
    }

    /// The executable relative path declared for `platform`, when any.
    pub fn executable_for(&self, platform: &str) -> Option<&str> {
        self.executable.get(platform).map(String::as_str)
    }
}

/// Where a configured plugin package is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginSource {
    /// A package directory: suite-relative (`plugins/pomodoro`) or an absolute
    /// local directory.
    Directory {
        /// The resolved package directory.
        path: PathBuf,
    },
    /// A plugin repository pinned by tag, checked out at `plugins/<name>` in
    /// the suite checkout.
    Repo {
        /// The repository pin from `suite.toml`.
        repo: String,
        /// The tag pin from `suite.toml`.
        tag: String,
        /// The linked checkout directory.
        dir: PathBuf,
    },
}

impl PluginSource {
    /// The package directory this source resolves to.
    pub fn dir(&self) -> &Path {
        match self {
            Self::Directory { path } => path,
            Self::Repo { dir, .. } => dir,
        }
    }
}

/// One configured plugin package resolved and validated from `suite.toml`.
#[derive(Clone, Debug)]
pub struct SuitePlugin {
    /// The `[plugins.<name>]` entry name, used as the build selector and build
    /// record key.
    pub entry: String,
    /// The resolved package source.
    pub source: PluginSource,
    /// The validated package manifest.
    pub manifest: PluginManifest,
    /// Canonical `plugin:<id>` identity.
    pub id: PackageId,
    /// Validated requirements (the manifest order, matching the suite entry).
    pub requires: Vec<PackageId>,
}

impl SuitePlugin {
    /// The package directory on disk.
    pub fn dir(&self) -> &Path {
        self.source.dir()
    }
}

/// Resolve every `[plugins.<name>]` entry, validate its package manifest and
/// suite declaration, and reject duplicate package ids.
///
/// Entries are returned in suite-config table order (name order).
pub fn suite_plugins(suite: &Suite) -> anyhow::Result<Vec<SuitePlugin>> {
    let mut plugins = Vec::with_capacity(suite.config.plugins.len());
    for (entry, pin) in &suite.config.plugins {
        let source = resolve_source(&suite.root, entry, pin)?;
        let manifest = load_manifest(entry, &source)?;
        let requires = validate_pin_requires(entry, pin, &manifest)?;
        let id = manifest.package_id();
        plugins.push(SuitePlugin {
            entry: entry.clone(),
            source,
            manifest,
            id,
            requires,
        });
    }
    validate_unique_ids(&plugins)?;
    Ok(plugins)
}

/// Narrow loaded plugins to the named entries, preserving the requested order.
/// An empty name list selects all of them.
pub fn select_plugins<'a>(
    plugins: &'a [SuitePlugin],
    names: &[String],
) -> anyhow::Result<Vec<&'a SuitePlugin>> {
    if names.is_empty() {
        return Ok(plugins.iter().collect());
    }
    let mut selected = Vec::with_capacity(names.len());
    for name in names {
        let Some(plugin) = plugins.iter().find(|plugin| &plugin.entry == name) else {
            let known = plugins
                .iter()
                .map(|plugin| plugin.entry.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            bail!("unknown plugin `{name}` (known: {known})");
        };
        selected.push(plugin);
    }
    Ok(selected)
}

/// List the regular files that make up a plugin package, sorted and relative
/// to the package root.
///
/// A checked-out plugin repository's root `.git` directory is not package
/// content. Symlinks and other special entries are refused: a package carries
/// regular files only, so what is fingerprinted is exactly what is archived.
pub fn package_files(package_dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    fn visit(base: &Path, dir: &Path, root: bool, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
        let mut entries = std::fs::read_dir(dir)
            .with_context(|| format!("read {}", dir.display()))?
            .collect::<Result<Vec<_>, _>>()
            .with_context(|| format!("read {}", dir.display()))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name();
            let metadata = std::fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?;
            if metadata.file_type().is_symlink() {
                let relative = path.strip_prefix(base).unwrap_or(&path);
                bail!(
                    "plugin package contains symlink {}; packages carry regular files only",
                    relative.display()
                );
            }
            if root && metadata.is_dir() && name == ".git" {
                continue;
            }
            if metadata.is_dir() {
                visit(base, &path, false, out)?;
            } else if metadata.is_file() {
                let relative = path
                    .strip_prefix(base)
                    .with_context(|| format!("strip {} from {}", base.display(), path.display()))?;
                out.push(relative.to_path_buf());
            } else {
                bail!(
                    "plugin package contains unsupported entry {}",
                    path.display()
                );
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    visit(package_dir, package_dir, true, &mut files)?;
    files.sort();
    Ok(files)
}

fn resolve_source(suite_root: &Path, entry: &str, pin: &PluginPin) -> anyhow::Result<PluginSource> {
    match (pin.path.as_deref(), pin.repo.as_deref()) {
        (Some(_), Some(_)) => {
            bail!("plugin `{entry}` sets both `path` and `repo`; pick one source")
        }
        (None, None) => bail!(
            "plugin `{entry}` has no source: set `path` to a package directory, or `repo` and `tag` for a pinned checkout"
        ),
        (Some(path), None) => {
            if path.trim().is_empty() {
                bail!("plugin `{entry}` has an empty `path`");
            }
            let path = PathBuf::from(path.trim());
            let path = if path.is_absolute() {
                path
            } else {
                suite_root.join(path)
            };
            Ok(PluginSource::Directory { path })
        }
        (None, Some(repo)) => {
            if repo.trim().is_empty() {
                bail!("plugin `{entry}` has an empty `repo`");
            }
            if pin.tag.trim().is_empty() {
                bail!("plugin `{entry}` sets `repo` without `tag`");
            }
            Ok(PluginSource::Repo {
                repo: repo.trim().to_string(),
                tag: pin.tag.trim().to_string(),
                dir: suite_root.join("plugins").join(entry),
            })
        }
    }
}

fn load_manifest(entry: &str, source: &PluginSource) -> anyhow::Result<PluginManifest> {
    let dir = source.dir();
    if !dir.is_dir() {
        match source {
            PluginSource::Directory { .. } => {
                bail!(
                    "plugin `{entry}` package directory is missing: {}",
                    dir.display()
                )
            }
            PluginSource::Repo { .. } => {
                bail!("plugin `{entry}` checkout is missing: {}", dir.display())
            }
        }
    }
    PluginManifest::from_package(dir)
        .with_context(|| format!("plugin `{entry}` package {}", dir.display()))
}

fn validate_pin_requires(
    entry: &str,
    pin: &PluginPin,
    manifest: &PluginManifest,
) -> anyhow::Result<Vec<PackageId>> {
    let mut seen = BTreeSet::new();
    for requirement in &pin.requires {
        if requirement.kind() == PackageKind::Plugin && requirement.name() == manifest.id {
            bail!("plugin `{entry}` requires `{requirement}`, which is itself");
        }
        if !seen.insert(requirement) {
            bail!("plugin `{entry}` requires `{requirement}` more than once in suite.toml");
        }
    }
    let declared: BTreeSet<&PackageId> = pin.requires.iter().collect();
    let manifest_requires: BTreeSet<&PackageId> = manifest.requires.iter().collect();
    if declared != manifest_requires {
        bail!(
            "plugin `{entry}` suite.toml requires do not match plugin.json: suite.toml lists {}; plugin.json lists {}",
            format_requirements(&pin.requires),
            format_requirements(&manifest.requires)
        );
    }
    Ok(manifest.requires.clone())
}

fn validate_unique_ids(plugins: &[SuitePlugin]) -> anyhow::Result<()> {
    let mut seen: BTreeMap<&PackageId, &str> = BTreeMap::new();
    for plugin in plugins {
        if let Some(first) = seen.insert(&plugin.id, &plugin.entry) {
            bail!(
                "suite lists plugin package `{}` more than once (entries `{first}` and `{}`)",
                plugin.id,
                plugin.entry
            );
        }
    }
    Ok(())
}

fn format_requirements(requires: &[PackageId]) -> String {
    if requires.is_empty() {
        return "nothing".to_string();
    }
    requires
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn platform_key() -> anyhow::Result<&'static str> {
    if cfg!(target_os = "windows") {
        Ok("windows")
    } else if cfg!(target_os = "linux") {
        Ok("linux")
    } else {
        bail!("plugins are supported on Linux and Windows only");
    }
}

fn required_text(value: Option<String>, field: &str) -> anyhow::Result<String> {
    let value = value.unwrap_or_default();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        bail!("plugin {field} is required");
    }
    Ok(trimmed.to_string())
}

fn validate_requirements(
    raw: Option<Vec<String>>,
    plugin_id: &str,
) -> anyhow::Result<Vec<PackageId>> {
    let mut requires = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in raw.unwrap_or_default() {
        let package_id =
            PackageId::parse(&entry).map_err(|err| anyhow!("plugin.json requires {err}"))?;
        if package_id.kind() == PackageKind::Plugin && package_id.name() == plugin_id {
            bail!("plugin.json requires `{package_id}` which is the plugin itself");
        }
        if !seen.insert(package_id.clone()) {
            bail!("plugin.json requires `{package_id}` more than once");
        }
        requires.push(package_id);
    }
    Ok(requires)
}

fn validate_plugin_id(id: &str) -> anyhow::Result<()> {
    if id.is_empty() {
        bail!("plugin id is required");
    }
    if id.len() > MAX_PLUGIN_ID_LEN
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || id.starts_with('-')
        || id.ends_with('-')
        || id.contains("--")
    {
        bail!(
            "plugin id must be a lowercase slug (a-z, 0-9, single hyphens), at most {MAX_PLUGIN_ID_LEN} characters"
        );
    }
    Ok(())
}

fn validate_executable_path(platform: &str, path: &str) -> anyhow::Result<()> {
    if path.trim().is_empty() {
        bail!("plugin executable for {platform} must not be empty");
    }
    if !is_safe_relative_path(path) {
        bail!("plugin executable for {platform} must stay inside the package: {path:?}");
    }
    Ok(())
}

/// A manifest executable path must be relative and must not climb out of the
/// package on either target platform. Both separators are inspected so a
/// Windows traversal cannot hide on Unix (or vice versa).
fn is_safe_relative_path(path: &str) -> bool {
    if path.starts_with('/') || path.starts_with('\\') {
        return false;
    }
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return false;
    }
    if path.split(['/', '\\']).any(|segment| segment == "..") {
        return false;
    }
    Path::new(path)
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}
