//! The Installer's read-only package catalog.
//!
//! `packages list` and the later `packages on/off` operations read installed
//! state from `~/.warp/packages.json` and merge it with what every known source
//! offers: the selected channel manifest, the package indexes of installed
//! combined suite bundles, suite-local build payloads, and the local sources
//! recorded in the registry. Reading the catalog never writes the registry,
//! the channel configuration or any other user file.

use anyhow::{Context, bail};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::channel;
use super::config::{Suite, find_suite_root};
use super::install;
use super::package;
use super::support::{canonicalize, host_platform};
use warpui_kit_platform::packages::{
    PackageId, PackageKind, PackageRegistry, PackageSource, PackagesFile, SourceKind,
};

/// Which packages a catalog request includes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogState {
    /// Installed and not-installed packages.
    #[default]
    All,
    /// Only installed packages.
    Installed,
    /// Only packages that are not installed.
    Available,
}

/// Read options for [`catalog`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CatalogOptions {
    /// Read this configured channel instead of the default channel.
    pub channel: Option<String>,
    /// Restrict the result to one package kind.
    pub kind: Option<PackageKind>,
    /// Restrict the result by install state.
    pub state: CatalogState,
}

/// One source that offers a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogSource {
    /// The source kind: channel, suite, local-build or local-plugin.
    pub kind: SourceKind,
    /// The channel name, for channel sources.
    pub channel: Option<String>,
    /// The bundle, payload root or plugin folder, for the other sources.
    pub path: Option<PathBuf>,
    /// The display name the source gives the package.
    pub name: String,
    /// The version the source offers.
    pub version: String,
    /// The platform the source offers the package for.
    pub platform: String,
    /// The canonical package ids this source requires.
    pub requires: Vec<PackageId>,
    /// Whether the source can supply the package right now.
    pub available: bool,
    /// Why the source cannot supply the package, when unavailable.
    pub unavailable_reason: Option<String>,
}

impl CatalogSource {
    /// The canonical source spelling used in listings.
    pub fn label(&self) -> String {
        match self.kind {
            SourceKind::Channel => {
                format!("channel:{}", self.channel.as_deref().unwrap_or("?"))
            }
            SourceKind::Suite => format!("suite:{}", path_label(self.path.as_deref())),
            SourceKind::LocalBuild => {
                format!("local-build:{}", path_label(self.path.as_deref()))
            }
            SourceKind::LocalPlugin => {
                format!("local-plugin:{}", path_label(self.path.as_deref()))
            }
        }
    }

    fn key(&self) -> SourceKey {
        match self.kind {
            SourceKind::Channel => SourceKey {
                kind: self.kind,
                identity: self.channel.clone().unwrap_or_default(),
            },
            _ => SourceKey::path(self.kind, self.path.as_deref().unwrap_or(Path::new(""))),
        }
    }
}

/// One package in the catalog, merged across its sources and the registry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPackage {
    /// Canonical `kind:id`.
    pub id: PackageId,
    /// The package kind.
    pub kind: PackageKind,
    /// Display name: the installed record's, or the preferred source's.
    pub name: String,
    /// Version: the installed version, or the preferred source's offer.
    pub version: String,
    /// Platform: the installed record's, or the preferred source's.
    pub platform: String,
    /// Whether the package is installed on this machine.
    pub installed: bool,
    /// Canonical ids required by the package.
    pub requires: Vec<PackageId>,
    /// Every known source that offers the package, in source-kind order.
    pub sources: Vec<CatalogSource>,
}

impl CatalogPackage {
    /// The first source of `kind`, if the package is offered from it.
    pub fn source(&self, kind: SourceKind) -> Option<&CatalogSource> {
        self.sources.iter().find(|source| source.kind == kind)
    }

    /// Every source that can supply the package right now.
    pub fn available_sources(&self) -> impl Iterator<Item = &CatalogSource> {
        self.sources.iter().filter(|source| source.available)
    }
}

/// A source the catalog could not read, or a catalog entry it rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceIssue {
    /// The source kind affected.
    pub kind: SourceKind,
    /// The channel name or path, when one was named.
    pub detail: Option<String>,
    /// What went wrong, in user-facing terms.
    pub reason: String,
}

impl SourceIssue {
    /// The canonical source spelling used in listings.
    pub fn label(&self) -> String {
        let kind = self.kind.as_str();
        match &self.detail {
            Some(detail) if !detail.is_empty() => format!("{kind}:{detail}"),
            _ => kind.to_string(),
        }
    }
}

/// The merged package catalog for the current machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageCatalog {
    /// The platform the catalog was read for.
    pub platform: String,
    /// The packages that survived the request's filters, in canonical id order.
    pub packages: Vec<CatalogPackage>,
    /// Sources that could not be read, in discovery order.
    pub issues: Vec<SourceIssue>,
}

impl PackageCatalog {
    /// The catalog entry for `id`, when it is listed.
    pub fn package(&self, id: &PackageId) -> Option<&CatalogPackage> {
        self.packages.iter().find(|package| &package.id == id)
    }
}

type Offers = BTreeMap<PackageId, BTreeMap<SourceKey, CatalogSource>>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SourceKey {
    kind: SourceKind,
    identity: String,
}

impl SourceKey {
    fn path(kind: SourceKind, path: &Path) -> Self {
        Self {
            kind,
            identity: normalize_path(path).to_string_lossy().into_owned(),
        }
    }

    fn for_package_source(source: &PackageSource) -> Self {
        match source {
            PackageSource::Channel { channel } => Self {
                kind: SourceKind::Channel,
                identity: channel.clone(),
            },
            PackageSource::Suite { bundle } => Self::path(SourceKind::Suite, bundle),
            PackageSource::LocalBuild { payload_root } => {
                Self::path(SourceKind::LocalBuild, payload_root)
            }
            PackageSource::LocalPlugin { folder } => Self::path(SourceKind::LocalPlugin, folder),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct ChannelState {
    selected: Option<String>,
    known: BTreeSet<String>,
    selected_result: Option<Result<(), String>>,
    config_error: Option<String>,
}

/// Read the merged package catalog for the current machine.
///
/// This is the engine API Tasks 5 and 9 build package install/remove on: it
/// returns every package with each source's availability and metadata instead
/// of only printing the CLI view. A corrupt package registry is an error; a
/// missing or unreadable channel, bundle, payload or local plugin source is
/// reported in [`PackageCatalog::issues`] and as an unavailable source on the
/// package, and never hides the packages that are still known.
pub fn catalog(options: &CatalogOptions) -> anyhow::Result<PackageCatalog> {
    let platform = host_platform().to_string();
    let registry = PackageRegistry::open();
    let registry_file = registry.load()?;

    let mut issues = Vec::new();
    let mut offers: Offers = BTreeMap::new();

    let channel_state = read_channel_source(options, &platform, &mut issues, &mut offers)?;
    let suite_attempts = read_suite_bundles(&registry_file, &platform, &mut issues, &mut offers);
    read_local_builds(&platform, &mut issues, &mut offers);
    read_known_local_sources(&platform, &registry_file, &mut offers);
    ensure_record_sources(
        &registry_file,
        &platform,
        &channel_state,
        &suite_attempts,
        &mut offers,
    );

    let mut packages = Vec::with_capacity(offers.len());
    for (id, sources_by_key) in offers {
        let sources: Vec<CatalogSource> = sources_by_key.into_values().collect();
        let installed_record = registry_file.installed(&id);
        let installed = installed_record.is_some();
        let (name, version, platform_of_package, requires) = if let Some(record) = installed_record
        {
            (
                record.name.clone(),
                record.version.clone(),
                record.platform.clone(),
                record.requires.clone(),
            )
        } else if let Some(source) = sources
            .iter()
            .find(|source| source.available)
            .or_else(|| sources.first())
        {
            (
                source.name.clone(),
                source.version.clone(),
                source.platform.clone(),
                source.requires.clone(),
            )
        } else if let Some(record) = registry_file.record(&id) {
            (
                record.name.clone(),
                record.version.clone(),
                record.platform.clone(),
                record.requires.clone(),
            )
        } else {
            continue;
        };
        let kind = id.kind();
        packages.push(CatalogPackage {
            id,
            kind,
            name,
            version,
            platform: platform_of_package,
            installed,
            requires,
            sources,
        });
    }

    if let Some(kind) = options.kind {
        packages.retain(|package| package.kind == kind);
    }
    match options.state {
        CatalogState::All => {}
        CatalogState::Installed => packages.retain(|package| package.installed),
        CatalogState::Available => packages.retain(|package| !package.installed),
    }

    Ok(PackageCatalog {
        platform,
        packages,
        issues,
    })
}

fn read_channel_source(
    options: &CatalogOptions,
    platform: &str,
    issues: &mut Vec<SourceIssue>,
    offers: &mut Offers,
) -> anyhow::Result<ChannelState> {
    let mut state = ChannelState::default();
    let path = channel::channels_file();
    let config = match channel::load_channels(&path) {
        Ok(config) => config,
        Err(error) => {
            let reason = format!("{error:#}");
            issues.push(SourceIssue {
                kind: SourceKind::Channel,
                detail: options.channel.clone(),
                reason: reason.clone(),
            });
            state.config_error = Some(format!("could not read {}: {reason}", path.display()));
            return Ok(state);
        }
    };
    state.known = config.channels.keys().cloned().collect();

    let selected = if let Some(requested) = &options.channel {
        if !config.channels.contains_key(requested) {
            let known = config.channels.keys().cloned().collect::<Vec<_>>();
            bail!(
                "unknown channel `{requested}`{}",
                if known.is_empty() {
                    "; no channels are configured".to_string()
                } else {
                    format!(" (known: {})", known.join(", "))
                }
            );
        }
        Some(requested.clone())
    } else if let Some(default) = config
        .default
        .clone()
        .filter(|name| config.channels.contains_key(name))
    {
        Some(default)
    } else if config.channels.len() == 1 {
        config.channels.keys().next().cloned()
    } else {
        None
    };

    let Some(channel_name) = selected else {
        let reason = if config.channels.is_empty() {
            "no channel configured; run `warp-installer channel set <name> <repo>` first"
                .to_string()
        } else {
            format!(
                "several channels are configured ({}); pass --channel <name> or set a default",
                config
                    .channels
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        issues.push(SourceIssue {
            kind: SourceKind::Channel,
            detail: None,
            reason,
        });
        return Ok(state);
    };
    state.selected = Some(channel_name.clone());
    let channel = config
        .channels
        .get(&channel_name)
        .expect("selected channel exists in the configuration");

    if !channel.allows_platform(platform) {
        let reason = format!(
            "channel `{channel_name}` only accepts {}; this machine is {platform}",
            channel.platforms.join(", ")
        );
        issues.push(SourceIssue {
            kind: SourceKind::Channel,
            detail: Some(channel_name),
            reason: reason.clone(),
        });
        state.selected_result = Some(Err(reason));
        return Ok(state);
    }

    match channel::read_manifest(channel) {
        Ok(None) => {
            let branch = if channel.branch.trim().is_empty() {
                "main"
            } else {
                channel.branch.trim()
            };
            let reason = format!("channel `{channel_name}` has no manifest on {branch}");
            issues.push(SourceIssue {
                kind: SourceKind::Channel,
                detail: Some(channel_name),
                reason: reason.clone(),
            });
            state.selected_result = Some(Err(reason));
        }
        Err(error) => {
            let reason = format!("{error:#}");
            issues.push(SourceIssue {
                kind: SourceKind::Channel,
                detail: Some(channel_name),
                reason: reason.clone(),
            });
            state.selected_result = Some(Err(reason));
        }
        Ok(Some(manifest)) => {
            for (app, platforms) in &manifest.apps {
                let Some(entry) = platforms.get(platform) else {
                    continue;
                };
                let id = match PackageId::app(app) {
                    Ok(id) => id,
                    Err(error) => {
                        issues.push(SourceIssue {
                            kind: SourceKind::Channel,
                            detail: Some(channel_name.clone()),
                            reason: format!(
                                "channel app `{app}` is not a valid package id: {error}"
                            ),
                        });
                        continue;
                    }
                };
                let name = if entry.display_name.trim().is_empty() {
                    app.clone()
                } else {
                    entry.display_name.clone()
                };
                let source = CatalogSource {
                    kind: SourceKind::Channel,
                    channel: Some(channel_name.clone()),
                    path: None,
                    name,
                    version: entry.version.clone(),
                    platform: platform.to_string(),
                    requires: Vec::new(),
                    available: true,
                    unavailable_reason: None,
                };
                insert_offer(offers, id, source);
            }
            state.selected_result = Some(Ok(()));
        }
    }
    Ok(state)
}

fn read_suite_bundles(
    registry: &PackagesFile,
    platform: &str,
    issues: &mut Vec<SourceIssue>,
    offers: &mut Offers,
) -> BTreeMap<PathBuf, Result<(), String>> {
    let mut attempts = BTreeMap::new();
    let bundles: BTreeSet<PathBuf> = registry
        .packages
        .values()
        .filter_map(|record| match &record.source {
            PackageSource::Suite { bundle } => Some(normalize_path(bundle)),
            _ => None,
        })
        .collect();

    if bundles.is_empty() {
        let issue = match install::load_bundle_state(&install::bundle_state_file()) {
            Ok(state)
                if state.apps.is_empty() && state.files.is_empty() && state.packages.is_empty() =>
            {
                SourceIssue {
                    kind: SourceKind::Suite,
                    detail: None,
                    reason: "no installed combined suite bundle".to_string(),
                }
            }
            Ok(state) if state.packages.is_empty() => SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason: "installed combined suite bundle has no package index (legacy bundle)"
                    .to_string(),
            },
            Ok(_) => SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason:
                    "installed combined suite bundle has package records missing from the registry"
                        .to_string(),
            },
            Err(error) => SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason: format!("could not read the bundle install state: {error:#}"),
            },
        };
        issues.push(issue);
    }

    for bundle in bundles {
        if !bundle.is_dir() {
            let reason = format!("bundle directory {} does not exist", bundle.display());
            issues.push(SourceIssue {
                kind: SourceKind::Suite,
                detail: Some(bundle.display().to_string()),
                reason: reason.clone(),
            });
            attempts.insert(bundle, Err(reason));
            continue;
        }
        match package::load_index(&bundle) {
            Ok(Some(index)) => {
                for entry in &index.packages {
                    if entry.platform != platform {
                        continue;
                    }
                    let source = CatalogSource {
                        kind: SourceKind::Suite,
                        channel: None,
                        path: Some(bundle.clone()),
                        name: entry.name.clone(),
                        version: entry.version.clone(),
                        platform: entry.platform.clone(),
                        requires: entry.requires.clone(),
                        available: true,
                        unavailable_reason: None,
                    };
                    insert_offer(offers, entry.id.clone(), source);
                }
                attempts.insert(bundle, Ok(()));
            }
            Ok(None) => {
                let reason = format!(
                    "bundle {} has no package index (legacy bundle)",
                    bundle.display()
                );
                issues.push(SourceIssue {
                    kind: SourceKind::Suite,
                    detail: Some(bundle.display().to_string()),
                    reason: reason.clone(),
                });
                attempts.insert(bundle, Err(reason));
            }
            Err(error) => {
                let reason = format!("{error:#}");
                issues.push(SourceIssue {
                    kind: SourceKind::Suite,
                    detail: Some(bundle.display().to_string()),
                    reason: reason.clone(),
                });
                attempts.insert(bundle, Err(reason));
            }
        }
    }
    attempts
}

fn read_local_builds(platform: &str, issues: &mut Vec<SourceIssue>, offers: &mut Offers) {
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            issues.push(SourceIssue {
                kind: SourceKind::LocalBuild,
                detail: None,
                reason: format!("could not read the current directory: {error}"),
            });
            return;
        }
    };
    let root = match find_suite_root(&cwd) {
        Ok(root) => root,
        Err(_) => {
            issues.push(SourceIssue {
                kind: SourceKind::LocalBuild,
                detail: None,
                reason: "not inside a warp-suite checkout; run the command from a suite checkout to list local builds"
                    .to_string(),
            });
            return;
        }
    };
    let suite = match Suite::load(&root) {
        Ok(suite) => suite,
        Err(error) => {
            issues.push(SourceIssue {
                kind: SourceKind::LocalBuild,
                detail: Some(root.display().to_string()),
                reason: format!("{error:#}"),
            });
            return;
        }
    };
    for app in &suite.apps {
        if !app.supports(platform) {
            continue;
        }
        let dist = root.join("dist").join(platform).join(&app.name);
        let version = app.version().ok();
        let payload = match &version {
            Some(version) => local_payload_dir(&root, &app.name, version, platform)
                .ok()
                .filter(|payload| payload.is_dir()),
            None => find_payload_dir(&dist),
        };
        let Some(payload) = payload else {
            continue;
        };
        let version = version
            .or_else(|| version_from_payload_dir(&payload, &app.name, platform))
            .unwrap_or_else(|| "unknown".to_string());
        let id = match PackageId::app(app.app_id()) {
            Ok(id) => id,
            Err(error) => {
                issues.push(SourceIssue {
                    kind: SourceKind::LocalBuild,
                    detail: Some(app.name.clone()),
                    reason: format!("app `{}` is not a valid package id: {error}", app.name),
                });
                continue;
            }
        };
        let source = CatalogSource {
            kind: SourceKind::LocalBuild,
            channel: None,
            path: Some(normalize_path(&payload)),
            name: app.display_name(),
            version,
            platform: platform.to_string(),
            requires: Vec::new(),
            available: true,
            unavailable_reason: None,
        };
        insert_offer(offers, id, source);
    }
}

fn read_known_local_sources(platform: &str, registry: &PackagesFile, offers: &mut Offers) {
    for (id, source) in &registry.local_sources {
        let key = SourceKey::for_package_source(source);
        if offers
            .get(id)
            .is_some_and(|sources| sources.contains_key(&key))
        {
            continue;
        }
        let record = registry.record(id);
        let offer = match source {
            PackageSource::LocalBuild { payload_root } => {
                let path = normalize_path(payload_root);
                let available = path.is_dir();
                let name = record
                    .map(|record| record.name.clone())
                    .unwrap_or_else(|| id.name().to_string());
                let version = record
                    .map(|record| record.version.clone())
                    .or_else(|| version_from_payload_dir(&path, id.name(), platform))
                    .unwrap_or_else(|| "unknown".to_string());
                let package_platform = record
                    .map(|record| record.platform.clone())
                    .unwrap_or_else(|| platform.to_string());
                let requires = record
                    .map(|record| record.requires.clone())
                    .unwrap_or_default();
                CatalogSource {
                    kind: SourceKind::LocalBuild,
                    channel: None,
                    path: Some(path.clone()),
                    name,
                    version,
                    platform: package_platform,
                    requires,
                    available,
                    unavailable_reason: (!available)
                        .then(|| format!("payload root {} does not exist", path.display())),
                }
            }
            PackageSource::LocalPlugin { folder } => {
                let path = normalize_path(folder);
                let manifest = read_local_plugin_manifest(&path);
                let available = path.is_dir() && manifest.is_ok();
                let unavailable_reason = if !path.is_dir() {
                    Some(format!("source folder {} does not exist", path.display()))
                } else {
                    manifest.as_ref().err().map(|error| format!("{error:#}"))
                };
                let manifest = manifest.ok();
                let name = manifest
                    .as_ref()
                    .and_then(|manifest| manifest.name.clone())
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| record.map(|record| record.name.clone()))
                    .unwrap_or_else(|| id.name().to_string());
                let version = manifest
                    .as_ref()
                    .and_then(|manifest| manifest.version.clone())
                    .filter(|version| !version.trim().is_empty())
                    .or_else(|| record.map(|record| record.version.clone()))
                    .unwrap_or_else(|| "unknown".to_string());
                let requires = manifest
                    .as_ref()
                    .map(|manifest| manifest.requires.clone())
                    .filter(|requires| !requires.is_empty())
                    .or_else(|| record.map(|record| record.requires.clone()))
                    .unwrap_or_default();
                let package_platform = record
                    .map(|record| record.platform.clone())
                    .unwrap_or_else(|| platform.to_string());
                CatalogSource {
                    kind: SourceKind::LocalPlugin,
                    channel: None,
                    path: Some(path),
                    name,
                    version,
                    platform: package_platform,
                    requires,
                    available,
                    unavailable_reason,
                }
            }
            _ => continue,
        };
        insert_offer(offers, id.clone(), offer);
    }
}

fn ensure_record_sources(
    registry: &PackagesFile,
    platform: &str,
    channel_state: &ChannelState,
    suite_attempts: &BTreeMap<PathBuf, Result<(), String>>,
    offers: &mut Offers,
) {
    for (id, record) in &registry.packages {
        let key = SourceKey::for_package_source(&record.source);
        if offers
            .get(id)
            .is_some_and(|sources| sources.contains_key(&key))
        {
            continue;
        }
        let (available, unavailable_reason) = match &record.source {
            PackageSource::Channel { channel } => {
                channel_source_availability(channel_state, channel, id, platform)
            }
            PackageSource::Suite { bundle } => {
                suite_source_availability(suite_attempts, bundle, id, platform)
            }
            PackageSource::LocalBuild { payload_root } => {
                let path = normalize_path(payload_root);
                let available = path.is_dir();
                (
                    available,
                    (!available).then(|| format!("payload root {} does not exist", path.display())),
                )
            }
            PackageSource::LocalPlugin { folder } => {
                let path = normalize_path(folder);
                let available = path.is_dir();
                (
                    available,
                    (!available)
                        .then(|| format!("source folder {} does not exist", path.display())),
                )
            }
        };
        let source = CatalogSource {
            kind: record.source.kind(),
            channel: match &record.source {
                PackageSource::Channel { channel } => Some(channel.clone()),
                _ => None,
            },
            path: match &record.source {
                PackageSource::Suite { bundle } => Some(normalize_path(bundle)),
                PackageSource::LocalBuild { payload_root } => Some(normalize_path(payload_root)),
                PackageSource::LocalPlugin { folder } => Some(normalize_path(folder)),
                PackageSource::Channel { .. } => None,
            },
            name: record.name.clone(),
            version: record.version.clone(),
            platform: record.platform.clone(),
            requires: record.requires.clone(),
            available,
            unavailable_reason,
        };
        insert_offer(offers, id.clone(), source);
    }
}

fn channel_source_availability(
    state: &ChannelState,
    channel: &str,
    id: &PackageId,
    platform: &str,
) -> (bool, Option<String>) {
    if let Some(error) = &state.config_error {
        return (false, Some(error.clone()));
    }
    if state.selected.as_deref() == Some(channel) {
        match &state.selected_result {
            Some(Ok(())) => (
                false,
                Some(format!(
                    "channel `{channel}` does not list `{id}` for {platform}"
                )),
            ),
            Some(Err(reason)) => (false, Some(reason.clone())),
            None => (false, Some(format!("channel `{channel}` was not read"))),
        }
    } else if state.known.contains(channel) {
        (
            false,
            Some(format!(
                "channel `{channel}` is not the selected channel; pass --channel {channel}"
            )),
        )
    } else {
        (
            false,
            Some(format!("channel `{channel}` is not configured")),
        )
    }
}

fn suite_source_availability(
    attempts: &BTreeMap<PathBuf, Result<(), String>>,
    bundle: &Path,
    id: &PackageId,
    platform: &str,
) -> (bool, Option<String>) {
    let key = normalize_path(bundle);
    match attempts.get(&key) {
        Some(Ok(())) => (
            false,
            Some(format!(
                "bundle {} does not list `{id}` for {platform}",
                key.display()
            )),
        ),
        Some(Err(reason)) => (false, Some(reason.clone())),
        None => {
            let available = key.is_dir();
            (
                available,
                (!available).then(|| format!("bundle directory {} does not exist", key.display())),
            )
        }
    }
}

fn insert_offer(offers: &mut Offers, id: PackageId, source: CatalogSource) {
    let key = source.key();
    offers.entry(id).or_default().insert(key, source);
}

/// The staged payload directory of a suite-local build for `app`.
pub fn local_payload_dir(
    root: &Path,
    app: &str,
    version: &str,
    platform: &str,
) -> anyhow::Result<PathBuf> {
    let archive_name = package::archive_name(app, version, platform)?;
    let payload_name = archive_name
        .strip_suffix(".zip")
        .or_else(|| archive_name.strip_suffix(".tar.gz"))
        .unwrap_or(&archive_name);
    Ok(root
        .join("dist")
        .join(platform)
        .join(app)
        .join(payload_name))
}

fn find_payload_dir(app_dist: &Path) -> Option<PathBuf> {
    let mut directories: Vec<PathBuf> = fs::read_dir(app_dist)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();
    directories.into_iter().next()
}

fn version_from_payload_dir(payload: &Path, app: &str, platform: &str) -> Option<String> {
    let name = payload.file_name()?.to_str()?;
    let rest = name.strip_prefix(&format!("{app}-"))?;
    let suffix = match platform {
        "windows-x64" => "-windows-x64",
        "linux-x64" => "-linux",
        _ => return None,
    };
    rest.strip_suffix(suffix)
        .filter(|version| !version.is_empty())
        .map(str::to_string)
}

fn normalize_path(path: &Path) -> PathBuf {
    canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn path_label(path: Option<&Path>) -> String {
    path.map(|path| path.display().to_string())
        .unwrap_or_else(|| "?".to_string())
}

#[derive(Debug, Deserialize)]
struct LocalPluginManifest {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    requires: Vec<PackageId>,
}

fn read_local_plugin_manifest(folder: &Path) -> anyhow::Result<LocalPluginManifest> {
    let path = folder.join("plugin.json");
    let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}
