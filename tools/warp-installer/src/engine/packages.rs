//! The Installer's read-only package catalog.
//!
//! `packages list` and the later `packages on/off` operations read installed
//! state from `~/.warp/packages.json` and merge it with what every known source
//! offers: the selected channel manifest, the package indexes of installed
//! combined suite bundles, suite-local build payloads, and the local sources
//! recorded in the registry. Reading the catalog never writes the registry,
//! the channel configuration or any other user file.

use anyhow::{Context, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::channel;
use super::config::{App, Suite, find_suite_root};
use super::install::{
    self, BundleInstallState, ChannelState as InstalledChannelState, InstallRoots,
};
use super::package;
use super::plugins;
use super::running::{self, ClosePrompt};
use super::support::{canonicalize, host_platform};
use warpui_kit_platform::packages::{
    PackageId, PackageKind, PackageRecord, PackageRegistry, PackageSource, PackagesFile, SourceKind,
};
use warpui_kit_platform::registry;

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

/// A channel configuration and manifest a caller already read (`channel
/// update`), so package operations use that same channel without re-reading
/// `~/.warp/channels.json` or opening the remote again.
#[derive(Clone, Debug)]
pub(super) struct ChannelSnapshot {
    pub name: String,
    pub config: channel::ChannelConfig,
    pub manifest: channel::ChannelManifest,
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
    let raw = registry.load()?;
    let channel_state = install::load_state(&install::state_file())?;
    let mut registry_file = raw;
    migrate_legacy_records(&mut registry_file, &channel_state)?;
    let bundle_state = match install::load_bundle_state(&install::bundle_state_file()) {
        Ok(state) => Ok(state),
        Err(error) => Err(format!("{error:#}")),
    };
    let bundle_state = match &bundle_state {
        Ok(state) => Ok(state),
        Err(reason) => Err(reason.as_str()),
    };
    catalog_from_registry(options, &platform, &registry_file, bundle_state, None)
}

fn catalog_from_registry(
    options: &CatalogOptions,
    platform: &str,
    registry_file: &PackagesFile,
    bundle_state: Result<&BundleInstallState, &str>,
    channel_snapshot: Option<&ChannelSnapshot>,
) -> anyhow::Result<PackageCatalog> {
    let mut issues = Vec::new();
    let mut offers: Offers = BTreeMap::new();

    let channel_state = read_channel_source(
        options,
        platform,
        &mut issues,
        &mut offers,
        channel_snapshot,
    )?;
    let suite_attempts = read_suite_bundles(
        registry_file,
        platform,
        bundle_state,
        &mut issues,
        &mut offers,
    );
    read_local_builds(platform, &mut issues, &mut offers);
    read_known_local_sources(platform, registry_file, &mut offers);
    ensure_record_sources(
        registry_file,
        platform,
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
        platform: platform.to_string(),
        packages,
        issues,
    })
}

/// Options for `packages on`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnOptions {
    /// Install from this source instead of resolving the single available one.
    pub source: Option<SourceKind>,
    /// Read this configured channel instead of the default channel.
    pub channel: Option<String>,
    /// Only print the resolved plan; change nothing.
    pub dry_run: bool,
    /// Skip Windows Start Menu shortcuts for installed apps.
    pub no_shortcut: bool,
}

pub(super) fn package_source_label(source: &PackageSource) -> String {
    match source {
        PackageSource::Channel { channel } => format!("channel:{channel}"),
        PackageSource::Suite { bundle } => {
            format!("suite:{}", normalize_path(bundle).display())
        }
        PackageSource::LocalBuild { payload_root } => {
            format!("local-build:{}", normalize_path(payload_root).display())
        }
        PackageSource::LocalPlugin { folder } => {
            format!("local-plugin:{}", normalize_path(folder).display())
        }
    }
}

fn same_normalized_path(left: &Path, right: &Path) -> bool {
    normalize_path(left) == normalize_path(right)
}

fn legacy_bundle_state(state: &BundleInstallState) -> bool {
    state
        .bundle
        .as_ref()
        .is_none_or(|bundle| bundle.as_os_str().is_empty())
        && state.packages.is_empty()
        && (!state.apps.is_empty() || !state.files.is_empty())
}

fn legacy_bundle_contains(state: &BundleInstallState, id: &PackageId) -> bool {
    legacy_bundle_state(state)
        && state.apps.iter().any(|(key, executable)| {
            key == id.name()
                || executable
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == id.name() || name == format!("{}.exe", id.name()))
        })
}

fn installed_bundle_source(
    effective: &PackagesFile,
    bundle_state: &BundleInstallState,
) -> anyhow::Result<Option<PathBuf>> {
    if let Some(bundle) = bundle_state
        .bundle
        .as_ref()
        .filter(|bundle| !bundle.as_os_str().is_empty())
    {
        return Ok(Some(normalize_path(bundle)));
    }
    let mut bundles = BTreeSet::new();
    for id in &bundle_state.packages {
        if let Some(record) = effective.record(id)
            && let PackageSource::Suite { bundle } = &record.source
        {
            bundles.insert(normalize_path(bundle));
        }
    }
    if bundles.len() > 1 {
        bail!(
            "the installed bundle state references more than one bundle: {}",
            bundles
                .iter()
                .map(|bundle| bundle.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(bundles.into_iter().next())
}

fn ambiguity_error<'a>(
    id: &PackageId,
    sources: impl Iterator<Item = &'a CatalogSource>,
) -> anyhow::Error {
    let labels = sources
        .map(CatalogSource::label)
        .collect::<Vec<_>>()
        .join(", ");
    anyhow::anyhow!(
        "package `{id}` is available from multiple sources: {labels}; pass --source channel|suite|local-build|local-plugin"
    )
}

fn ensure_source_available(source: &CatalogSource) -> anyhow::Result<()> {
    if source.available {
        return Ok(());
    }
    let reason = source
        .unavailable_reason
        .clone()
        .unwrap_or_else(|| "source is unavailable".to_string());
    let guidance = match source.kind {
        SourceKind::Suite => {
            " (restore the installed bundle with `warp-installer install --bundle <dir>`; installed packages can still be removed with `packages off`)"
        }
        SourceKind::LocalBuild => {
            " (build the payload first with `warp-installer build --app <app>` or `warp-installer install --local --build`)"
        }
        SourceKind::LocalPlugin => {
            " (restore the source folder or re-add the plugin in Warp Station)"
        }
        SourceKind::Channel => "",
    };
    bail!(
        "source `{}` is unavailable: {reason}{guidance}",
        source.label()
    );
}

fn same_source(left: &CatalogSource, right: &CatalogSource) -> bool {
    match right.kind {
        SourceKind::Channel => left.kind == SourceKind::Channel && left.channel == right.channel,
        SourceKind::Suite => {
            left.kind == SourceKind::Suite
                && left
                    .path
                    .as_deref()
                    .zip(right.path.as_deref())
                    .is_some_and(|(left, right)| same_normalized_path(left, right))
        }
        SourceKind::LocalBuild => {
            left.kind == SourceKind::LocalBuild
                && left
                    .path
                    .as_deref()
                    .zip(right.path.as_deref())
                    .is_some_and(|(left, right)| same_normalized_path(left, right))
        }
        SourceKind::LocalPlugin => left.kind == SourceKind::LocalPlugin,
    }
}

fn resolve_source_for(
    package: &CatalogPackage,
    requested: Option<SourceKind>,
    preferred: Option<&CatalogSource>,
) -> anyhow::Result<CatalogSource> {
    if let Some(kind) = requested {
        let matching: Vec<&CatalogSource> = package
            .sources
            .iter()
            .filter(|source| source.kind == kind)
            .collect();
        if matching.is_empty() {
            let known = package
                .sources
                .iter()
                .map(CatalogSource::label)
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "package `{}` is not available from source `{}`{}",
                package.id,
                kind.as_str(),
                if known.is_empty() {
                    String::new()
                } else {
                    format!(" (known sources: {known})")
                }
            );
        }
        if matching.len() > 1 {
            let available: Vec<&CatalogSource> = matching
                .iter()
                .copied()
                .filter(|source| source.available)
                .collect();
            if available.is_empty() {
                ensure_source_available(matching[0])?;
            }
            if available.len() != 1 {
                return Err(ambiguity_error(&package.id, available.into_iter()));
            }
            return Ok(available[0].clone());
        }
        let selected = matching[0].clone();
        ensure_source_available(&selected)?;
        return Ok(selected);
    }
    if let Some(preferred) = preferred {
        let same: Vec<&CatalogSource> = package
            .sources
            .iter()
            .filter(|source| source.available && same_source(source, preferred))
            .collect();
        if same.len() == 1 {
            return Ok(same[0].clone());
        }
        if same.len() > 1 {
            return Err(ambiguity_error(&package.id, same.into_iter()));
        }
    }
    let available: Vec<&CatalogSource> = package
        .sources
        .iter()
        .filter(|source| source.available)
        .collect();
    if available.len() == 1 {
        return Ok(available[0].clone());
    }
    if available.len() > 1 {
        return Err(ambiguity_error(&package.id, available.into_iter()));
    }
    if package.sources.is_empty() {
        bail!(
            "package `{}` is not available from any known source",
            package.id
        );
    }
    let details = package
        .sources
        .iter()
        .map(|source| {
            format!(
                "{}: {}",
                source.label(),
                source
                    .unavailable_reason
                    .as_deref()
                    .unwrap_or("unavailable")
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    bail!(
        "package `{}` is not available from any known source ({details})",
        package.id
    )
}

fn ensure_target_mode(
    id: &PackageId,
    selected: &CatalogSource,
    effective: &PackagesFile,
    bundle_state: &BundleInstallState,
) -> anyhow::Result<()> {
    match selected.kind {
        SourceKind::Channel | SourceKind::LocalBuild => {
            if bundle_mode_active(effective, bundle_state) {
                bail!(
                    "a combined suite bundle is installed; run `warp-installer uninstall --bundle` before installing `{id}` from {} sources",
                    selected.kind.as_str()
                );
            }
        }
        SourceKind::Suite => {
            let blocking: Vec<String> = effective
                .installed_packages()
                .filter(|record| {
                    record.kind == PackageKind::App
                        && !matches!(record.source, PackageSource::Suite { .. })
                })
                .map(|record| record.id.to_string())
                .collect();
            if !blocking.is_empty() {
                bail!(
                    "cannot install `{id}` from the combined suite bundle while channel/local app packages are installed ({}); switch modes by removing them first with `warp-installer uninstall --app <name>` or `warp-installer packages off <id>`",
                    blocking.join(", ")
                );
            }
            match installed_bundle_source(effective, bundle_state)? {
                Some(installed) => {
                    if let Some(selected_bundle) = selected.path.as_deref()
                        && !same_normalized_path(&installed, selected_bundle)
                    {
                        bail!(
                            "suite source {} does not match the installed bundle {}",
                            selected.label(),
                            normalize_path(&installed).display()
                        );
                    }
                }
                None => {
                    if legacy_bundle_state(bundle_state) {
                        bail!(
                            "the installed combined suite bundle has no package index (legacy bundle); per-package installs are unavailable. Run `warp-installer install --bundle <dir>` with a package-indexed bundle, or `warp-installer uninstall --bundle` first"
                        );
                    }
                    bail!(
                        "no combined suite bundle is installed; run `warp-installer install --bundle <dir>` first"
                    );
                }
            }
        }
        SourceKind::LocalPlugin => bail!("source `local-plugin` cannot install app packages"),
    }
    Ok(())
}

/// A suite-sourced plugin only needs the recorded bundle to be the installed
/// bundle; plugin packages do not participate in the app channel/local mode
/// split.
fn ensure_suite_source_matches(
    id: &PackageId,
    selected: &CatalogSource,
    effective: &PackagesFile,
    bundle_state: &BundleInstallState,
) -> anyhow::Result<()> {
    if selected.kind != SourceKind::Suite {
        return Ok(());
    }
    match installed_bundle_source(effective, bundle_state)? {
        Some(installed) => {
            if let Some(selected_bundle) = selected.path.as_deref()
                && !same_normalized_path(&installed, selected_bundle)
            {
                bail!(
                    "suite source {} for `{id}` does not match the installed bundle {}",
                    selected.label(),
                    normalize_path(&installed).display()
                );
            }
        }
        None => {
            if legacy_bundle_state(bundle_state) {
                bail!(
                    "the installed combined suite bundle has no package index (legacy bundle); per-package installs are unavailable. Run `warp-installer install --bundle <dir>` with a package-indexed bundle, or `warp-installer uninstall --bundle` first"
                );
            }
            bail!(
                "no combined suite bundle is installed; run `warp-installer install --bundle <dir>` first"
            );
        }
    }
    Ok(())
}

#[derive(Clone)]
struct ResolvedNode {
    id: PackageId,
    source: CatalogSource,
    dependency_of: Option<PackageId>,
}

struct PlanBuilder<'a> {
    catalog: &'a PackageCatalog,
    effective: &'a PackagesFile,
    bundle_state: &'a BundleInstallState,
    target_mode: SourceKind,
    target_bundle: Option<PathBuf>,
    target_kind: PackageKind,
    update_root: Option<&'a PackageId>,
    nodes: BTreeMap<PackageId, ResolvedNode>,
    order: Vec<PackageId>,
    stack: Vec<PackageId>,
}

impl PlanBuilder<'_> {
    fn add(
        &mut self,
        id: PackageId,
        source: CatalogSource,
        dependency_of: Option<PackageId>,
    ) -> anyhow::Result<()> {
        let is_update_root = self.update_root == Some(&id) && dependency_of.is_none();
        if !is_update_root && self.effective.installed(&id).is_some() {
            return Ok(());
        }
        if self.nodes.contains_key(&id) {
            return Ok(());
        }
        if let Some(index) = self.stack.iter().position(|entry| entry == &id) {
            let mut chain: Vec<String> = self.stack[index..]
                .iter()
                .map(ToString::to_string)
                .collect();
            chain.push(id.to_string());
            bail!("dependency cycle: {}", chain.join(" -> "));
        }
        let requires = source.requires.clone();
        self.stack.push(id.clone());
        for requirement in requires {
            if self.effective.installed(&requirement).is_some() {
                continue;
            }
            let package = self.catalog.package(&requirement).ok_or_else(|| {
                anyhow::anyhow!(
                    "package `{id}` requires `{requirement}`, which is not available from any known source"
                )
            })?;
            let dependency_source =
                resolve_source_for(package, None, Some(&source)).with_context(|| {
                    format!("resolve dependency `{requirement}` required by `{id}`")
                })?;
            match self.target_kind {
                PackageKind::App => {
                    let target_suite = self.target_mode == SourceKind::Suite;
                    let dependency_suite = dependency_source.kind == SourceKind::Suite;
                    if target_suite != dependency_suite {
                        bail!(
                            "`{id}` requires `{requirement}` from {} but this install cannot mix the combined suite bundle with channel/local app packages",
                            dependency_source.label()
                        );
                    }
                    if target_suite {
                        let matches_target_bundle = self
                            .target_bundle
                            .as_deref()
                            .zip(dependency_source.path.as_deref())
                            .is_some_and(|(target, dependency)| {
                                same_normalized_path(target, dependency)
                            });
                        if !matches_target_bundle {
                            bail!(
                                "`{id}` requires `{requirement}` from suite {}, which is not the installed bundle {}",
                                dependency_source.label(),
                                self.target_bundle
                                    .as_deref()
                                    .map(|bundle| normalize_path(bundle).display().to_string())
                                    .unwrap_or_else(|| "?".to_string())
                            );
                        }
                    }
                }
                PackageKind::Plugin => match requirement.kind() {
                    PackageKind::App => ensure_target_mode(
                        &requirement,
                        &dependency_source,
                        self.effective,
                        self.bundle_state,
                    )
                    .with_context(|| format!("dependency `{requirement}` required by `{id}`"))?,
                    PackageKind::Plugin => ensure_suite_source_matches(
                        &requirement,
                        &dependency_source,
                        self.effective,
                        self.bundle_state,
                    )
                    .with_context(|| format!("dependency `{requirement}` required by `{id}`"))?,
                },
            }
            self.add(requirement, dependency_source, Some(id.clone()))?;
        }
        self.stack.pop();
        self.nodes.insert(
            id.clone(),
            ResolvedNode {
                id: id.clone(),
                source,
                dependency_of,
            },
        );
        self.order.push(id);
        Ok(())
    }

    fn finish(mut self) -> Vec<ResolvedNode> {
        self.order
            .into_iter()
            .filter_map(|id| self.nodes.remove(&id))
            .collect()
    }
}

struct LocalInstallSpec {
    channel_key: String,
    display_name: String,
    version: String,
    platform: String,
    payload_root: PathBuf,
    bins: Vec<String>,
    gui_bin: String,
    digest: String,
    commit: String,
    requires: Vec<PackageId>,
}

fn prepare_local_install(
    id: &PackageId,
    source: &CatalogSource,
) -> anyhow::Result<LocalInstallSpec> {
    let platform = host_platform();
    let payload_root = source
        .path
        .clone()
        .ok_or_else(|| anyhow::anyhow!("local-build source for `{id}` has no payload root"))?;
    let payload_root = normalize_path(&payload_root);
    if !payload_root.is_dir() {
        bail!(
            "no local build for `{id}` at {}; run `warp-installer build --app {}` or `warp-installer install --local --build --app {}` first",
            payload_root.display(),
            id.name(),
            id.name()
        );
    }
    let suite = current_suite();
    let app = find_suite_app(suite.as_ref(), id.name());
    let (channel_key, display_name) = match app {
        Some(app) => (
            app.name.clone(),
            if source.name.trim().is_empty() {
                app.display_name()
            } else {
                source.name.clone()
            },
        ),
        None => (
            id.name().to_string(),
            if source.name.trim().is_empty() {
                id.name().to_string()
            } else {
                source.name.clone()
            },
        ),
    };
    let rebuild = format!(
        "run `warp-installer build --app {key}` or `warp-installer install --local --build --app {key}` first",
        key = channel_key
    );
    let bins = install::payload_bins(&payload_root, platform).with_context(|| {
        format!(
            "invalid local build for `{id}` at {}; {rebuild}",
            payload_root.display()
        )
    })?;
    let gui_bin = match app {
        Some(app) => install::payload_gui_bin(app, &bins, platform).with_context(|| {
            format!(
                "invalid local build for `{id}` at {}; {rebuild}",
                payload_root.display()
            )
        })?,
        None => {
            let suffix = if platform == "windows-x64" {
                ".exe"
            } else {
                ""
            };
            let candidate = format!("{}{suffix}", channel_key);
            if bins.iter().any(|bin| bin == &candidate) {
                candidate
            } else {
                bins.first().cloned().ok_or_else(|| {
                    anyhow::anyhow!("{} built payload has no binaries", payload_root.display())
                })?
            }
        }
    };
    let gui_path = if platform == "windows-x64" {
        payload_root.join(&gui_bin)
    } else {
        payload_root.join("bin").join(&gui_bin)
    };
    if !gui_path.is_file() {
        bail!(
            "local build for `{id}` at {} is missing {}; {rebuild}",
            payload_root.display(),
            gui_path.display()
        );
    }
    let version = if source.version.trim().is_empty() || source.version == "unknown" {
        app.and_then(|app| app.version().ok())
            .unwrap_or_else(|| "unknown".to_string())
    } else {
        source.version.clone()
    };
    let digest = install::digest_of_payload(&payload_root)?;
    let commit = app
        .and_then(|app| super::git::short_head(&app.dir))
        .unwrap_or_else(|| "unknown".to_string());
    Ok(LocalInstallSpec {
        channel_key,
        display_name,
        version,
        platform: platform.to_string(),
        payload_root,
        bins,
        gui_bin,
        digest,
        commit,
        requires: source.requires.clone(),
    })
}

fn prepare_suite_install(
    id: &PackageId,
    source: &CatalogSource,
    effective: &PackagesFile,
    roots: &InstallRoots,
) -> anyhow::Result<install::PlannedBundlePackage> {
    let bundle = source
        .path
        .clone()
        .ok_or_else(|| anyhow::anyhow!("suite source for `{id}` has no bundle path"))?;
    let bundle = normalize_path(&bundle);
    if !bundle.is_dir() {
        bail!(
            "suite source {} does not exist; run `warp-installer install --bundle <dir>` to restore it",
            bundle.display()
        );
    }
    let index = package::load_index(&bundle)
        .with_context(|| format!("read package index in {}", bundle.display()))?;
    let Some(index) = index else {
        bail!(
            "bundle {} has no package index (legacy bundle); per-package installs are unavailable; run `warp-installer install --bundle <dir>` with a package-indexed bundle or `warp-installer uninstall --bundle`",
            bundle.display()
        );
    };
    let entry = index.package(id).ok_or_else(|| {
        anyhow::anyhow!(
            "package `{id}` is not in the installed bundle's package index at {}",
            bundle.display()
        )
    })?;
    if entry.kind != id.kind() {
        bail!(
            "`{id}` is a {} package, but the suite index lists it as {}",
            id.kind().as_str(),
            entry.kind.as_str()
        );
    }
    let plan = install::plan_bundle_package(&bundle, host_platform(), entry, roots)
        .with_context(|| format!("validate package `{id}` in {}", bundle.display()))?;
    let protected = protected_resolved_files(effective, id);
    for file in &plan.files {
        if resolve_path(file).is_some_and(|resolved| protected.contains(&resolved)) {
            bail!(
                "installing `{id}` from {} would overwrite {} owned by another installed package",
                bundle.display(),
                file.display()
            );
        }
    }
    Ok(plan)
}

fn suite_source_error(
    id: &PackageId,
    effective: &PackagesFile,
    bundle_state: &BundleInstallState,
) -> anyhow::Result<()> {
    if legacy_bundle_state(bundle_state) {
        bail!(
            "the installed combined suite bundle has no package index (legacy bundle); per-package installs are unavailable. Run `warp-installer install --bundle <dir>` with a package-indexed bundle, or `warp-installer uninstall --bundle` first"
        );
    }
    match installed_bundle_source(effective, bundle_state)? {
        Some(bundle) => {
            let bundle = normalize_path(&bundle);
            if !bundle.is_dir() {
                bail!(
                    "suite source {} does not exist; run `warp-installer install --bundle <dir>` to restore the installed bundle (installed packages can still be removed with `packages off`)",
                    bundle.display()
                );
            }
            match package::load_index(&bundle)
                .with_context(|| format!("read package index in {}", bundle.display()))?
            {
                Some(index) => {
                    if index.package(id).is_none() {
                        bail!(
                            "package `{id}` is not in the installed bundle's package index at {}",
                            bundle.display()
                        );
                    }
                }
                None => {
                    bail!(
                        "bundle {} has no package index (legacy bundle); per-package installs are unavailable; run `warp-installer install --bundle <dir>` with a package-indexed bundle or `warp-installer uninstall --bundle`",
                        bundle.display()
                    );
                }
            }
            bail!(
                "package `{id}` is not available from the installed bundle {}",
                bundle.display()
            );
        }
        None => bail!(
            "no combined suite bundle is installed; run `warp-installer install --bundle <dir>` first"
        ),
    }
}

fn local_source_error(id: &PackageId) -> Option<anyhow::Error> {
    let platform = host_platform();
    if id.kind() == PackageKind::Plugin {
        let Some(suite) = current_suite() else {
            return Some(anyhow::anyhow!(
                "no local-build source for `{id}` and the current directory is not a warp-suite checkout; run from a suite checkout or build with `warp-installer install --local --build`"
            ));
        };
        let names = vec![id.name().to_string()];
        let plugins = plugins::suite_plugins_for(&suite, &names).ok()?;
        let plugin = plugins.first()?;
        let payload = install::local_plugin_payload_dir(
            &suite.root,
            plugin.id.name(),
            &plugin.manifest.version,
            platform,
        )
        .ok();
        if payload.as_ref().is_some_and(|path| path.is_dir()) {
            return None;
        }
        let dist = super::build::plugin_dist_dir(&suite.root, plugin.id.name(), platform);
        let location = payload.unwrap_or(dist);
        return Some(anyhow::anyhow!(
            "no local build for `{}` at {}; run `warp-installer build --plugin {}` or `warp-installer install --local --build --plugin {}` first",
            id,
            location.display(),
            plugin.entry,
            plugin.entry
        ));
    }
    let suite = current_suite()?;
    let app = find_suite_app(Some(&suite), id.name())?;
    let version = app.version().ok();
    let dist = suite.root.join("dist").join(platform).join(&app.name);
    let payload = version
        .as_ref()
        .and_then(|version| local_payload_dir(&suite.root, &app.name, version, platform).ok());
    if payload.as_ref().is_some_and(|payload| payload.is_dir()) {
        return None;
    }
    let location = payload.unwrap_or(dist);
    Some(anyhow::anyhow!(
        "no local build for `{id}` at {}; run `warp-installer build --app {}` or `warp-installer install --local --build --app {}` first",
        location.display(),
        app.name,
        app.name
    ))
}

/// One validated plugin package payload ready to copy into Station's plugin
/// folder.
struct PluginPayload {
    manifest: plugins::PluginManifest,
    source_dir: PathBuf,
    copies: Vec<(PathBuf, PathBuf)>,
    install_dir: PathBuf,
    files: Vec<PathBuf>,
    executable: Option<PathBuf>,
}

fn plugin_platform_key(platform: &str) -> &'static str {
    if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    }
}

/// Validate a plugin package and resolve every owned file to its installed
/// destination under `~/.warp/station/plugins/<id>/`.
fn prepare_plugin_payload(
    id: &PackageId,
    manifest: plugins::PluginManifest,
    source_dir: &Path,
    roots: &InstallRoots,
) -> anyhow::Result<PluginPayload> {
    if id.kind() != PackageKind::Plugin {
        bail!("`{id}` is not a plugin package");
    }
    if manifest.id != id.name() {
        bail!(
            "plugin package `{id}` contains a manifest for `plugin:{}`, not `{id}`",
            manifest.id
        );
    }
    plugins::validate_package_members(source_dir, &manifest)
        .with_context(|| format!("validate plugin package `{id}` at {}", source_dir.display()))?;
    let relative_files = plugins::package_files(source_dir)
        .with_context(|| format!("list plugin package `{id}` at {}", source_dir.display()))?;
    let install_dir = roots.station_plugins.join(id.name());
    let source_path = normalize_path(source_dir);
    let install_path = normalize_path(&install_dir);
    if source_path.starts_with(&install_path) || install_path.starts_with(&source_path) {
        bail!(
            "plugin source directory {} overlaps its install directory {}",
            source_path.display(),
            install_path.display()
        );
    }
    let mut copies = Vec::with_capacity(relative_files.len());
    let mut files = Vec::with_capacity(relative_files.len());
    for relative in relative_files {
        let destination = install_dir.join(&relative);
        files.push(destination.clone());
        copies.push((relative, destination));
    }
    files.sort();
    let platform = host_platform();
    let executable = match manifest.executable_for(plugin_platform_key(platform)) {
        Some(relative) => {
            let normalized = PathBuf::from(plugins::normalize_manifest_path(relative));
            if !copies.iter().any(|(path, _)| path == &normalized) {
                bail!(
                    "plugin package `{id}` declared executable {relative:?} is not one of its package files"
                );
            }
            Some(install_dir.join(normalized))
        }
        None => None,
    };
    Ok(PluginPayload {
        manifest,
        source_dir: source_dir.to_path_buf(),
        copies,
        install_dir,
        files,
        executable,
    })
}

/// Extract a verified channel plugin archive by its declared format, validate
/// its manifest with the Task 7 rules and against the channel entry, and build
/// the install payload.
fn extract_channel_plugin_payload(
    id: &PackageId,
    entry: &channel::ChannelEntry,
    archive: &Path,
    platform: &str,
    scratch: &Path,
    roots: &InstallRoots,
) -> anyhow::Result<PluginPayload> {
    let extracted = scratch.join(format!("{}-channel-plugin", id.name()));
    let _ = fs::remove_dir_all(&extracted);
    match entry.format.as_str() {
        "zip" => package::extract_zip(archive, &extracted)?,
        "tar.gz" => package::extract_tar_gz(archive, &extracted)?,
        other => bail!("unsupported plugin payload format `{other}`"),
    }
    let payload_root = package::payload_root(&extracted)?;
    let manifest = plugins::PluginManifest::from_package(&payload_root).with_context(|| {
        format!(
            "validate plugin package `{id}` from channel `{}`",
            channel::plugin_entry_name(id.name(), entry)
        )
    })?;
    validate_channel_plugin_manifest(id, entry, &manifest, platform)?;
    prepare_plugin_payload(id, manifest, &payload_root, roots)
}

fn validate_channel_plugin_manifest(
    id: &PackageId,
    entry: &channel::ChannelEntry,
    manifest: &plugins::PluginManifest,
    platform: &str,
) -> anyhow::Result<()> {
    if manifest.id != id.name() {
        bail!(
            "channel artifact for `{id}` contains a manifest for `plugin:{}`",
            manifest.id
        );
    }
    let expected_name = channel::plugin_entry_name(id.name(), entry);
    if manifest.name != expected_name {
        bail!(
            "channel artifact for `{id}` manifest name {:?} does not match the channel entry name {:?}",
            manifest.name,
            expected_name
        );
    }
    if manifest.version != entry.version {
        bail!(
            "channel artifact for `{id}` manifest version {} does not match the channel entry version {}",
            manifest.version,
            entry.version
        );
    }
    if !manifest.supports(platform) {
        bail!(
            "channel artifact for `{id}` does not support {platform} (platforms: {})",
            manifest.platforms.join(", ")
        );
    }
    if manifest.requires != entry.requires {
        bail!("channel artifact for `{id}` manifest requirements do not match the channel entry");
    }
    let declared = manifest
        .executable_for(plugin_platform_key(platform))
        .map(plugins::normalize_manifest_path);
    let expected = entry
        .executable
        .as_deref()
        .map(plugins::normalize_manifest_path);
    if declared != expected {
        bail!("channel artifact for `{id}` executable does not match the channel entry");
    }
    Ok(())
}

enum PreparedInstall {
    Channel {
        entry: channel::ChannelEntry,
        archive: PathBuf,
    },
    ChannelDeferred,
    ChannelPlugin {
        entry: Box<channel::ChannelEntry>,
        payload: Box<PluginPayload>,
    },
    ChannelPluginDeferred,
    Suite {
        plan: install::PlannedBundlePackage,
    },
    Local(LocalInstallSpec),
    LocalPluginBuild {
        spec: Box<install::LocalPluginInstallSpec>,
    },
    LocalPlugin {
        payload: Box<PluginPayload>,
    },
}

struct PreparedNode {
    node: ResolvedNode,
    install: PreparedInstall,
}

fn plan_line(node: &ResolvedNode, action: &str) -> String {
    let dependency = match &node.dependency_of {
        Some(parent) => format!(" (dependency of {parent})"),
        None => String::new(),
    };
    format!(
        "{action:<13} {}: {} [{}]{dependency}",
        node.id,
        node.source.version,
        node.source.label()
    )
}

fn channel_target_paths(
    platform: &str,
    app: &str,
    bins: &[String],
    roots: &InstallRoots,
) -> Vec<PathBuf> {
    let target_dir = if platform == "windows-x64" {
        roots.windows_prefix.join(app)
    } else {
        roots.bin_root.clone()
    };
    bins.iter().map(|bin| target_dir.join(bin)).collect()
}

pub(super) struct ToggleEnv {
    package_registry: PackageRegistry,
    channel_state_path: PathBuf,
    bundle_state_path: PathBuf,
    apps_registry_path: PathBuf,
    roots: InstallRoots,
}

impl ToggleEnv {
    fn from_env(apps_registry_path: &Path) -> Self {
        Self {
            package_registry: PackageRegistry::open(),
            channel_state_path: install::state_file(),
            bundle_state_path: install::bundle_state_file(),
            apps_registry_path: apps_registry_path.to_path_buf(),
            roots: InstallRoots::from_env(),
        }
    }

    pub(super) fn for_update(
        apps_registry_path: &Path,
        channel_state_path: &Path,
        roots: &InstallRoots,
    ) -> Self {
        Self {
            package_registry: install::package_registry_for(channel_state_path),
            channel_state_path: channel_state_path.to_path_buf(),
            bundle_state_path: install::bundle_state_for(channel_state_path),
            apps_registry_path: apps_registry_path.to_path_buf(),
            roots: roots.clone(),
        }
    }
}

struct RollbackInstall {
    app_id: String,
    platform: String,
    executable: Option<PathBuf>,
    /// The installed plugin folder this node wrote, when it is a plugin.
    plugin_dir: Option<PathBuf>,
    /// Snapshots of every destination this node could touch, captured before
    /// the installer writes. Restoring an untouched existing file is a no-op;
    /// a newly written file is removed; an overwritten file gets its previous
    /// contents back.
    files: Vec<install::FileSnapshot>,
}

/// A reversible package-registry transition. The undo only touches ids whose
/// live value still equals what this run wrote, so concurrent writers (for
/// example Station registering a local plugin) are preserved.
#[derive(Clone, Debug, Default)]
pub(super) struct RegistryUndo {
    packages: Vec<(PackageId, Option<PackageRecord>, Option<PackageRecord>)>,
    local_sources: Vec<(PackageId, Option<PackageSource>, Option<PackageSource>)>,
}

impl RegistryUndo {
    fn diff(before: &PackagesFile, after: &PackagesFile) -> Self {
        let package_ids: BTreeSet<PackageId> = before
            .packages
            .keys()
            .chain(after.packages.keys())
            .cloned()
            .collect();
        let mut packages = Vec::new();
        for id in package_ids {
            let old = before.packages.get(&id).cloned();
            let new = after.packages.get(&id).cloned();
            if old != new {
                packages.push((id, old, new));
            }
        }
        let source_ids: BTreeSet<PackageId> = before
            .local_sources
            .keys()
            .chain(after.local_sources.keys())
            .cloned()
            .collect();
        let mut local_sources = Vec::new();
        for id in source_ids {
            let old = before.local_sources.get(&id).cloned();
            let new = after.local_sources.get(&id).cloned();
            if old != new {
                local_sources.push((id, old, new));
            }
        }
        Self {
            packages,
            local_sources,
        }
    }

    fn is_empty(&self) -> bool {
        self.packages.is_empty() && self.local_sources.is_empty()
    }
}

/// Run a registry mutation as one locked transaction and return its inverse.
pub(super) fn update_registry_recording(
    registry: &PackageRegistry,
    mutate: impl FnOnce(&mut PackagesFile) -> anyhow::Result<()>,
) -> anyhow::Result<RegistryUndo> {
    let mut undo = RegistryUndo::default();
    registry
        .update(|file| {
            let before = file.clone();
            mutate(file)?;
            undo = RegistryUndo::diff(&before, file);
            Ok(())
        })
        .with_context(|| format!("update package registry {}", registry.path().display()))?;
    Ok(undo)
}

/// Undo only the registry records/local sources this run actually changed,
/// leaving any concurrent writer's records untouched.
pub(super) fn undo_registry_change(
    registry: &PackageRegistry,
    undo: &RegistryUndo,
) -> anyhow::Result<()> {
    if undo.is_empty() {
        return Ok(());
    }
    registry
        .update(|file| {
            for (id, before, after) in &undo.packages {
                if file.record(id) == after.as_ref() {
                    match before {
                        Some(record) => {
                            file.insert(record.clone())?;
                        }
                        None => {
                            file.remove(id);
                        }
                    }
                }
            }
            for (id, before, after) in &undo.local_sources {
                if file.known_local_source(id) == after.as_ref() {
                    match before {
                        Some(source) => {
                            file.set_local_source(id, source.clone())?;
                        }
                        None => {
                            file.remove_local_source(id);
                        }
                    }
                }
            }
            Ok(())
        })
        .with_context(|| {
            format!(
                "undo package registry change in {}",
                registry.path().display()
            )
        })?;
    Ok(())
}

#[derive(Clone, Debug)]
struct AppRegistryEdit {
    key: String,
    before: Option<PathBuf>,
    after: Option<PathBuf>,
}

fn app_registry_value(registry_path: &Path, key: &str) -> anyhow::Result<Option<PathBuf>> {
    Ok(registry::read_at(registry_path)?.apps.get(key).cloned())
}

fn record_app_registry_install(
    edits: &mut Vec<AppRegistryEdit>,
    registry_path: &Path,
    key: &str,
    after: &Path,
) -> anyhow::Result<()> {
    let before = app_registry_value(registry_path, key)?;
    if before.as_deref() == Some(after) {
        return Ok(());
    }
    edits.push(AppRegistryEdit {
        key: key.to_string(),
        before,
        after: Some(after.to_path_buf()),
    });
    Ok(())
}

fn remove_app_registry_entry_recording(
    registry_path: &Path,
    key: &str,
    executable: &Path,
    edits: &mut Vec<AppRegistryEdit>,
) -> anyhow::Result<()> {
    let _lock = crate::lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    if file.apps.get(key).is_some_and(|path| path == executable) {
        let previous = file.apps.remove(key);
        registry::write_at(registry_path, &file)?;
        edits.push(AppRegistryEdit {
            key: key.to_string(),
            before: previous,
            after: None,
        });
    }
    Ok(())
}

fn undo_app_registry_edits(registry_path: &Path, edits: &[AppRegistryEdit]) -> anyhow::Result<()> {
    if edits.is_empty() || !registry_path.exists() {
        return Ok(());
    }
    let _lock = crate::lock_registry(registry_path)?;
    let mut file = registry::read_at(registry_path)?;
    let mut changed = false;
    for edit in edits.iter().rev() {
        if file.apps.get(&edit.key).cloned() == edit.after {
            match &edit.before {
                Some(previous) => {
                    file.set(&edit.key, previous.clone());
                    changed = true;
                }
                None => {
                    changed |= file.remove(&edit.key);
                }
            }
        }
    }
    if changed {
        registry::write_at(registry_path, &file)?;
    }
    Ok(())
}

fn capture_state_snapshots(env: &ToggleEnv) -> anyhow::Result<Vec<install::FileSnapshot>> {
    [
        env.channel_state_path.as_path(),
        env.bundle_state_path.as_path(),
    ]
    .into_iter()
    .map(install::FileSnapshot::capture)
    .collect()
}

fn restore_state_snapshots(snapshots: &[install::FileSnapshot]) -> anyhow::Result<()> {
    let mut failures = Vec::new();
    for snapshot in snapshots {
        if let Err(error) = snapshot.restore() {
            failures.push(format!("{}: {error:#}", snapshot.path().display()));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        bail!("restore failed: {}", failures.join("; "))
    }
}

fn capture_planned_snapshots(paths: &[PathBuf]) -> anyhow::Result<Vec<install::FileSnapshot>> {
    let mut seen = BTreeSet::new();
    let mut snapshots = Vec::new();
    for path in paths {
        if seen.insert(path.clone()) {
            snapshots.push(install::FileSnapshot::capture(path)?);
        }
    }
    Ok(snapshots)
}

fn extend_rollback_files(entry: &mut RollbackInstall, paths: &[PathBuf]) {
    let mut seen: BTreeSet<PathBuf> = entry
        .files
        .iter()
        .map(|snapshot| snapshot.path().to_path_buf())
        .collect();
    for path in paths {
        if seen.insert(path.clone()) {
            entry.files.push(install::FileSnapshot::missing(path));
        }
    }
}

fn rollback_on(
    committed: &[RollbackInstall],
    state_snapshots: &[install::FileSnapshot],
    registry: &PackageRegistry,
    registry_undo: Option<&RegistryUndo>,
    apps_registry_path: &Path,
    app_edits: &[AppRegistryEdit],
) -> anyhow::Result<()> {
    let mut failures = Vec::new();
    for item in committed.iter().rev() {
        for snapshot in item.files.iter().rev() {
            if let Err(error) = snapshot.restore() {
                failures.push(format!(
                    "{}: {}: {error:#}",
                    item.app_id,
                    snapshot.path().display()
                ));
            }
        }
        if item.platform == "windows-x64"
            && item.plugin_dir.is_none()
            && let Some(executable) = item
                .executable
                .as_deref()
                .filter(|path| !path.as_os_str().is_empty())
        {
            install::prune_empty_app_dir(executable, &item.app_id);
        }
        if let Some(plugin_dir) = &item.plugin_dir {
            install::prune_empty_plugin_dir(plugin_dir);
        }
    }
    if let Err(error) = restore_state_snapshots(state_snapshots) {
        failures.push(format!("installer state: {error:#}"));
    }
    if let Some(undo) = registry_undo
        && let Err(error) = undo_registry_change(registry, undo)
    {
        failures.push(format!("package registry: {error:#}"));
    }
    if let Err(error) = undo_app_registry_edits(apps_registry_path, app_edits) {
        failures.push(format!("app registry: {error:#}"));
    }
    if failures.is_empty() {
        Ok(())
    } else {
        bail!("rollback failed: {}", failures.join("; "))
    }
}

fn rollback_error(error: anyhow::Error, rollback: anyhow::Result<()>) -> anyhow::Error {
    match rollback {
        Ok(()) => error,
        Err(rollback) => error.context(format!("rollback also failed: {rollback:#}")),
    }
}

fn app_target_executable(
    platform: &str,
    roots: &InstallRoots,
    app_key: &str,
    gui_bin: &str,
) -> PathBuf {
    if platform == "windows-x64" {
        roots.windows_prefix.join(app_key).join(gui_bin)
    } else {
        roots.bin_root.join(gui_bin)
    }
}

fn suite_app_registry_target(
    plan: &install::PlannedBundlePackage,
    platform: &str,
) -> Option<(String, PathBuf)> {
    if plan.package.id.kind() != PackageKind::App {
        return None;
    }
    let executable = plan.executable.as_ref()?;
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
    }?;
    registry::is_suite_app(&key).then(|| (key, executable.clone()))
}

/// Install an app package and its missing dependencies, then record them in the
/// shared registry. Does not touch Station activation.
pub fn on(
    id: &PackageId,
    options: &OnOptions,
    registry_path: &Path,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<()> {
    on_with(id, options, &ToggleEnv::from_env(registry_path), close)
}

fn on_with(
    id: &PackageId,
    options: &OnOptions,
    env: &ToggleEnv,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<()> {
    install_with(id, options, env, close, false, None).map(|_| ())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallOutcome {
    AlreadyInstalled,
    Installed,
    Updated,
}

/// Install or update one package and its missing dependencies. `update_installed`
/// allows replacing an installed channel-sourced plugin root (channel `update`);
/// `channel_snapshot` supplies the channel manifest the caller already read.
fn install_with(
    id: &PackageId,
    options: &OnOptions,
    env: &ToggleEnv,
    close: &mut ClosePrompt<'_>,
    update_installed: bool,
    channel_snapshot: Option<&ChannelSnapshot>,
) -> anyhow::Result<InstallOutcome> {
    let source_supported = match options.source {
        None | Some(SourceKind::Channel | SourceKind::Suite | SourceKind::LocalBuild) => true,
        Some(SourceKind::LocalPlugin) => id.kind() == PackageKind::Plugin,
    };
    if !source_supported {
        let kind = options.source.expect("a source was requested");
        bail!(
            "source `{}` cannot install {} packages",
            kind.as_str(),
            id.kind().as_str()
        );
    }
    if id.kind() == PackageKind::Plugin
        && id.name() == "pomodoro"
        && options.source == Some(SourceKind::LocalPlugin)
    {
        bail!("`plugin:pomodoro` is the first-party plugin and cannot use a `local-plugin` source");
    }
    if let Some(kind) = options.source
        && kind != SourceKind::Channel
        && options.channel.is_some()
    {
        bail!("`--channel` only applies to the `channel` source");
    }
    let package_registry = &env.package_registry;
    let install_options = install::InstallOptions {
        no_shortcut: options.no_shortcut,
    };
    let raw = package_registry.load()?;
    let mut channel_state = install::load_state(&env.channel_state_path)?;
    let before_channel_state = channel_state.clone();
    let mut effective = raw.clone();
    migrate_legacy_records(&mut effective, &channel_state)?;
    let mut bundle_state = install::load_bundle_state(&env.bundle_state_path)?;
    let previous_root = effective.installed(id).cloned();
    if let Some(record) = &previous_root
        && !update_installed
    {
        if !options.dry_run {
            write_registry_transition(package_registry, &raw, &before_channel_state, &[], &[])?;
        }
        println!(
            "already installed  {id}: {} [{}]",
            record.version,
            package_source_label(&record.source)
        );
        return Ok(InstallOutcome::AlreadyInstalled);
    }
    if update_installed
        && let Some(record) = &previous_root
        && !matches!(record.source, PackageSource::Channel { .. })
    {
        bail!(
            "`{id}` is installed from {} and is not updated from the channel; turn it off first with `warp-installer packages off {id}`",
            package_source_label(&record.source)
        );
    }
    let platform = host_platform().to_string();
    let catalog = catalog_from_registry(
        &CatalogOptions {
            channel: options.channel.clone(),
            kind: None,
            state: CatalogState::All,
        },
        &platform,
        &effective,
        Ok(&bundle_state),
        channel_snapshot,
    )?;
    let Some(package) = catalog.package(id) else {
        if options.source == Some(SourceKind::Suite) {
            suite_source_error(id, &effective, &bundle_state)?;
            return Ok(InstallOutcome::Installed);
        }
        if options.source == Some(SourceKind::LocalPlugin) {
            bail!(
                "package `{id}` has no registered local-plugin source; add the plugin in Warp Station or install it from a channel or suite bundle"
            );
        }
        if legacy_bundle_state(&bundle_state) && legacy_bundle_contains(&bundle_state, id) {
            bail!(
                "`{id}` is part of the installed combined suite bundle, which has no package index (legacy bundle); per-package installs and removals are unavailable. Run `warp-installer uninstall --bundle` or install a package-indexed bundle"
            );
        }
        if (matches!(options.source, Some(SourceKind::LocalBuild))
            || (id.kind() == PackageKind::App && options.source.is_none()))
            && let Some(error) = local_source_error(id)
        {
            return Err(error);
        }
        if options.source == Some(SourceKind::Channel) {
            if let Some(issue) = catalog
                .issues
                .iter()
                .find(|issue| issue.kind == SourceKind::Channel)
            {
                bail!(
                    "package `{id}` is not available from the channel source: {}",
                    issue.reason
                );
            }
            let config = channel::load_channels(&channel::channels_file())?;
            let selected = options
                .channel
                .clone()
                .or_else(|| {
                    config
                        .default
                        .clone()
                        .filter(|name| config.channels.contains_key(name))
                })
                .or_else(|| {
                    if config.channels.len() == 1 {
                        config.channels.keys().next().cloned()
                    } else {
                        None
                    }
                });
            if let Some(name) = selected {
                if id.kind() == PackageKind::Plugin {
                    bail!("channel `{name}` has no {platform} plugin artifact for `{id}`");
                }
                bail!(
                    "channel `{name}` has no {platform} artifact for `{}`",
                    id.name()
                );
            }
        }
        bail!(
            "package `{id}` is not available from any known source; run `warp-installer packages list` to see available packages"
        );
    };
    let target_source = resolve_source_for(package, options.source, None)?;
    if id.kind() == PackageKind::App {
        ensure_target_mode(id, &target_source, &effective, &bundle_state)?;
    } else {
        ensure_suite_source_matches(id, &target_source, &effective, &bundle_state)?;
    }
    let target_bundle = if target_source.kind == SourceKind::Suite {
        target_source.path.clone()
    } else {
        None
    };
    let mut builder = PlanBuilder {
        catalog: &catalog,
        effective: &effective,
        bundle_state: &bundle_state,
        target_mode: target_source.kind,
        target_bundle,
        target_kind: id.kind(),
        update_root: update_installed.then_some(id),
        nodes: BTreeMap::new(),
        order: Vec::new(),
        stack: Vec::new(),
    };
    builder.add(id.clone(), target_source, None)?;
    let resolved = builder.finish();

    let roots = env.roots.clone();
    let registry_path = env.apps_registry_path.as_path();
    let scratch = if options.dry_run {
        None
    } else {
        Some(tempfile::tempdir().context("create package scratch directory")?)
    };
    let mut prepared = Vec::with_capacity(resolved.len());
    for node in resolved {
        let install = match node.source.kind {
            SourceKind::Channel => {
                if options.dry_run {
                    match node.id.kind() {
                        PackageKind::App => PreparedInstall::ChannelDeferred,
                        PackageKind::Plugin => PreparedInstall::ChannelPluginDeferred,
                    }
                } else {
                    let channel_name = node.source.channel.clone().ok_or_else(|| {
                        anyhow::anyhow!("channel source for `{}` has no channel name", node.id)
                    })?;
                    let scratch_path = scratch
                        .as_ref()
                        .expect("a scratch directory exists outside dry-run")
                        .path();
                    let (entry, archive) = (|| -> anyhow::Result<(channel::ChannelEntry, PathBuf)> {
                        match (channel_snapshot, node.id.kind()) {
                            (Some(snapshot), _) if snapshot.name != channel_name => bail!(
                                "channel source `{channel_name}` does not match the channel being updated"
                            ),
                            (Some(snapshot), PackageKind::App) => {
                                let artifact = channel::prepare_channel_install_with(
                                    &snapshot.config,
                                    &snapshot.name,
                                    node.id.name(),
                                    &platform,
                                    scratch_path,
                                )?;
                                Ok((artifact.entry, artifact.archive))
                            }
                            (Some(snapshot), PackageKind::Plugin) => {
                                let artifact = channel::prepare_channel_plugin_install_with(
                                    &snapshot.config,
                                    &snapshot.name,
                                    node.id.name(),
                                    &platform,
                                    scratch_path,
                                )?;
                                Ok((artifact.entry, artifact.archive))
                            }
                            (None, PackageKind::App) => {
                                let artifact = channel::prepare_channel_install(
                                    &channel_name,
                                    node.id.name(),
                                    &platform,
                                    scratch_path,
                                )?;
                                Ok((artifact.entry, artifact.archive))
                            }
                            (None, PackageKind::Plugin) => {
                                let artifact = channel::prepare_channel_plugin_install(
                                    &channel_name,
                                    node.id.name(),
                                    &platform,
                                    scratch_path,
                                )?;
                                Ok((artifact.entry, artifact.archive))
                            }
                        }
                    })()
                    .with_context(|| {
                        format!("prepare `{}` from channel `{channel_name}`", node.id)
                    })?;
                    if node.id.kind() == PackageKind::Plugin {
                        let payload = extract_channel_plugin_payload(
                            &node.id,
                            &entry,
                            &archive,
                            &platform,
                            scratch_path,
                            &roots,
                        )?;
                        PreparedInstall::ChannelPlugin {
                            entry: Box::new(entry),
                            payload: Box::new(payload),
                        }
                    } else {
                        PreparedInstall::Channel { entry, archive }
                    }
                }
            }
            SourceKind::Suite => {
                let plan = prepare_suite_install(&node.id, &node.source, &effective, &roots)?;
                PreparedInstall::Suite { plan }
            }
            SourceKind::LocalBuild => {
                if node.id.kind() == PackageKind::Plugin {
                    let payload_root = node.source.path.clone().ok_or_else(|| {
                        anyhow::anyhow!("local-build source for `{}` has no payload root", node.id)
                    })?;
                    if !payload_root.is_dir() {
                        return Err(local_source_error(&node.id).unwrap_or_else(|| {
                            anyhow::anyhow!(
                                "no local build for `{}` at {}",
                                node.id,
                                payload_root.display()
                            )
                        }));
                    }
                    let payload_root = normalize_path(&payload_root);
                    let spec =
                        install::prepare_local_plugin_payload(&node.id, &payload_root, &roots)?;
                    PreparedInstall::LocalPluginBuild {
                        spec: Box::new(spec),
                    }
                } else {
                    let spec = prepare_local_install(&node.id, &node.source)?;
                    PreparedInstall::Local(spec)
                }
            }
            SourceKind::LocalPlugin => {
                let folder = node.source.path.clone().ok_or_else(|| {
                    anyhow::anyhow!("local-plugin source for `{}` has no source folder", node.id)
                })?;
                let folder = normalize_path(&folder);
                let manifest = read_local_plugin_package(&node.id, &folder)?;
                let payload = prepare_plugin_payload(&node.id, manifest, &folder, &roots)?;
                PreparedInstall::LocalPlugin {
                    payload: Box::new(payload),
                }
            }
        };
        prepared.push(PreparedNode { node, install });
    }

    if options.dry_run {
        for node in &prepared {
            let action = if update_installed
                && previous_root.is_some()
                && node.node.id == *id
                && node.node.dependency_of.is_none()
            {
                "would update"
            } else {
                "would install"
            };
            println!("{}", plan_line(&node.node, action));
        }
        println!("dry run: no files or settings were changed");
        return Ok(if update_installed && previous_root.is_some() {
            InstallOutcome::Updated
        } else {
            InstallOutcome::Installed
        });
    }

    let mut targets = Vec::new();
    for node in &prepared {
        match &node.install {
            PreparedInstall::Channel { entry, .. } => {
                targets.extend(channel_target_paths(
                    &platform,
                    node.node.id.name(),
                    &entry.bins,
                    &roots,
                ));
                if let Some(previous) = channel_state.apps.get(node.node.id.name()) {
                    targets.extend(previous.files.iter().cloned());
                }
            }
            PreparedInstall::Suite { plan } => {
                targets.extend(plan.files.iter().cloned());
                if let Some(executable) = &plan.executable {
                    targets.push(executable.clone());
                }
            }
            PreparedInstall::Local(spec) => {
                let target_dir = if spec.platform == "windows-x64" {
                    roots.windows_prefix.join(&spec.channel_key)
                } else {
                    roots.bin_root.clone()
                };
                for bin in &spec.bins {
                    targets.push(target_dir.join(bin));
                }
                if let Some(previous) = channel_state.apps.get(&spec.channel_key) {
                    targets.extend(previous.files.iter().cloned());
                }
            }
            PreparedInstall::ChannelPlugin { payload, .. } => {
                targets.extend(payload.files.iter().cloned());
            }
            PreparedInstall::LocalPlugin { payload } => {
                targets.extend(payload.files.iter().cloned());
            }
            PreparedInstall::LocalPluginBuild { spec } => {
                targets.extend(spec.files.iter().cloned());
            }
            PreparedInstall::ChannelDeferred | PreparedInstall::ChannelPluginDeferred => {}
        }
        if update_installed
            && node.node.id == *id
            && let Some(previous) = &previous_root
        {
            targets.extend(previous.files.iter().cloned());
            if let Some(executable) = &previous.executable {
                targets.push(executable.clone());
            }
        }
    }
    let state_snapshots = capture_state_snapshots(env)?;
    running::close_running(&targets, close)?;

    let planned_lines: Vec<String> = prepared
        .iter()
        .map(|node| {
            let action = if update_installed
                && previous_root.is_some()
                && node.node.id == *id
                && node.node.dependency_of.is_none()
            {
                "updated"
            } else {
                "installed"
            };
            plan_line(&node.node, action)
        })
        .collect();
    let mut committed: Vec<RollbackInstall> = Vec::new();
    let mut app_edits: Vec<AppRegistryEdit> = Vec::new();
    let mut registry_undo: Option<RegistryUndo> = None;
    let root_id = id;
    let outcome = (|| -> anyhow::Result<()> {
        let mut new_records = Vec::new();
        let mut channel_state_changed = false;
        let mut bundle_state_changed = false;
        for prepared_node in prepared {
            let PreparedNode { node, install } = prepared_node;
            let id = node.id.clone();
            let source = node.source;
            match install {
                PreparedInstall::Channel { entry, archive } => {
                    let app = id.name().to_string();
                    let channel_name = source.channel.clone().ok_or_else(|| {
                        anyhow::anyhow!("channel source for `{id}` has no channel name")
                    })?;
                    let previous = channel_state.apps.get(&app).cloned();
                    // Journal the planned destinations before the installer
                    // writes any file, so a mid-node failure is cleaned up.
                    let planned_files = channel_target_paths(&platform, &app, &entry.bins, &roots);
                    committed.push(RollbackInstall {
                        app_id: app.clone(),
                        platform: platform.clone(),
                        executable: None,
                        plugin_dir: None,
                        files: capture_planned_snapshots(&planned_files)?,
                    });
                    let after_executable =
                        app_target_executable(&platform, &roots, &app, &entry.gui_bin);
                    record_app_registry_install(
                        &mut app_edits,
                        registry_path,
                        &app,
                        &after_executable,
                    )?;
                    let payload = install::PayloadInfo {
                        app_id: &app,
                        platform: &platform,
                        version: &entry.version,
                        commit: &entry.commit,
                        digest: &entry.digest,
                        format: &entry.format,
                        bins: &entry.bins,
                        gui_bin: &entry.gui_bin,
                        display_name: &entry.display_name,
                        channel: &channel_name,
                    };
                    let installed = install::install_archive_fresh(
                        &archive,
                        &payload,
                        previous.as_ref(),
                        registry_path,
                        &roots,
                        &install_options,
                    )
                    .with_context(|| format!("install `{id}` from channel `{channel_name}`"))?;
                    if let Some(last) = committed.last_mut() {
                        extend_rollback_files(last, &installed.files);
                        last.executable = Some(installed.executable.clone());
                    }
                    let name = if entry.display_name.trim().is_empty() {
                        app.clone()
                    } else {
                        entry.display_name.clone()
                    };
                    let mut record = PackageRecord::new(
                        id.clone(),
                        name,
                        entry.version.clone(),
                        platform.clone(),
                        PackageSource::Channel {
                            channel: channel_name,
                        },
                    );
                    record.files = installed.files.clone();
                    record.executable = Some(installed.executable.clone());
                    record.requires = entry.requires.clone();
                    record
                        .validate()
                        .with_context(|| format!("package record `{id}`"))?;
                    new_records.push(record);
                    channel_state.apps.insert(app, installed);
                    channel_state_changed = true;
                }
                PreparedInstall::Local(spec) => {
                    let previous = channel_state.apps.get(&spec.channel_key).cloned();
                    let target_dir = if spec.platform == "windows-x64" {
                        roots.windows_prefix.join(&spec.channel_key)
                    } else {
                        roots.bin_root.clone()
                    };
                    let planned_files: Vec<PathBuf> =
                        spec.bins.iter().map(|bin| target_dir.join(bin)).collect();
                    committed.push(RollbackInstall {
                        app_id: spec.channel_key.clone(),
                        platform: spec.platform.clone(),
                        executable: None,
                        plugin_dir: None,
                        files: capture_planned_snapshots(&planned_files)?,
                    });
                    let after_executable = app_target_executable(
                        &spec.platform,
                        &roots,
                        &spec.channel_key,
                        &spec.gui_bin,
                    );
                    record_app_registry_install(
                        &mut app_edits,
                        registry_path,
                        &spec.channel_key,
                        &after_executable,
                    )?;
                    let payload = install::PayloadInfo {
                        app_id: &spec.channel_key,
                        platform: &spec.platform,
                        version: &spec.version,
                        commit: &spec.commit,
                        digest: &spec.digest,
                        format: "dir",
                        bins: &spec.bins,
                        gui_bin: &spec.gui_bin,
                        display_name: &spec.display_name,
                        channel: "local",
                    };
                    let mut installed = install::install_payload_dir_fresh(
                        &spec.payload_root,
                        &payload,
                        previous.as_ref(),
                        registry_path,
                        &roots,
                        &install_options,
                    )
                    .with_context(|| {
                        format!("install `{id}` from {}", spec.payload_root.display())
                    })?;
                    installed.mode = "local".to_string();
                    if let Some(last) = committed.last_mut() {
                        extend_rollback_files(last, &installed.files);
                        last.executable = Some(installed.executable.clone());
                    }
                    let mut record = PackageRecord::new(
                        id.clone(),
                        spec.display_name.clone(),
                        installed.version.clone(),
                        spec.platform.clone(),
                        PackageSource::LocalBuild {
                            payload_root: spec.payload_root.clone(),
                        },
                    );
                    record.files = installed.files.clone();
                    record.executable = Some(installed.executable.clone());
                    record.requires = spec.requires;
                    record
                        .validate()
                        .with_context(|| format!("package record `{id}`"))?;
                    new_records.push(record);
                    channel_state
                        .apps
                        .insert(spec.channel_key.clone(), installed);
                    channel_state_changed = true;
                }
                PreparedInstall::Suite { plan } => {
                    let bundle = source.path.clone().ok_or_else(|| {
                        anyhow::anyhow!("suite source for `{id}` has no bundle path")
                    })?;
                    let bundle = normalize_path(&bundle);
                    if bundle_state.bundle.is_none() {
                        bundle_state.bundle =
                            Some(canonicalize(&bundle).unwrap_or_else(|_| bundle.clone()));
                    }
                    let mut planned_files = plan.files.clone();
                    if let Some(executable) = &plan.executable {
                        planned_files.push(executable.clone());
                    }
                    committed.push(RollbackInstall {
                        app_id: id.name().to_string(),
                        platform: source.platform.clone(),
                        executable: None,
                        plugin_dir: (id.kind() == PackageKind::Plugin)
                            .then(|| roots.station_plugins.join(id.name())),
                        files: capture_planned_snapshots(&planned_files)?,
                    });
                    if let Some((key, after_executable)) =
                        suite_app_registry_target(&plan, &source.platform)
                    {
                        record_app_registry_install(
                            &mut app_edits,
                            registry_path,
                            &key,
                            &after_executable,
                        )?;
                    }
                    let record = install::install_bundle_package(
                        &bundle,
                        &source.platform,
                        &plan,
                        &mut bundle_state,
                        registry_path,
                        &roots,
                        &install_options,
                    )?;
                    if let Some(last) = committed.last_mut() {
                        extend_rollback_files(last, &record.files);
                        last.executable = record.executable.clone();
                    }
                    install::refresh_desktop_caches(&roots.data_root);
                    new_records.push(record);
                    bundle_state_changed = true;
                }
                PreparedInstall::ChannelPlugin { entry, payload } => {
                    let channel_name = source.channel.clone().ok_or_else(|| {
                        anyhow::anyhow!("channel source for `{id}` has no channel name")
                    })?;
                    let updating_this =
                        update_installed && &id == root_id && previous_root.is_some();
                    let mut planned_files = payload.files.clone();
                    if updating_this && let Some(previous) = &previous_root {
                        planned_files.extend(previous.files.iter().cloned());
                    }
                    committed.push(RollbackInstall {
                        app_id: id.name().to_string(),
                        platform: platform.clone(),
                        executable: None,
                        plugin_dir: Some(payload.install_dir.clone()),
                        files: capture_planned_snapshots(&planned_files)?,
                    });
                    for (relative, destination) in &payload.copies {
                        let source_file = payload.source_dir.join(relative);
                        super::support::copy_file(&source_file, destination).with_context(
                            || {
                                format!(
                                    "install `{id}` file {} -> {}",
                                    source_file.display(),
                                    destination.display()
                                )
                            },
                        )?;
                    }
                    if updating_this && let Some(previous) = &previous_root {
                        for old in &previous.files {
                            if !payload.files.contains(old) {
                                let _ = super::git::remove_file_if_exists(old);
                            }
                        }
                        install::prune_empty_plugin_dir(&payload.install_dir);
                    }
                    let mut record = PackageRecord::new(
                        id.clone(),
                        payload.manifest.name.clone(),
                        payload.manifest.version.clone(),
                        platform.clone(),
                        PackageSource::Channel {
                            channel: channel_name.clone(),
                        },
                    );
                    record.files = payload.files.clone();
                    record.executable = payload.executable.clone();
                    record.install_dir = Some(payload.install_dir.clone());
                    record.requires = entry.requires.clone();
                    record
                        .validate()
                        .with_context(|| format!("package record `{id}`"))?;
                    new_records.push(record);
                    channel_state.plugins.insert(
                        id.name().to_string(),
                        install::InstalledChannelPlugin {
                            channel: channel_name,
                            platform: platform.clone(),
                            version: entry.version.clone(),
                            commit: entry.commit.clone(),
                            digest: entry.digest.clone(),
                            format: entry.format.clone(),
                            executable: payload.executable.clone(),
                            files: payload.files.clone(),
                        },
                    );
                    channel_state_changed = true;
                }
                PreparedInstall::LocalPlugin { payload } => {
                    let folder = source.path.clone().ok_or_else(|| {
                        anyhow::anyhow!("local-plugin source for `{id}` has no source folder")
                    })?;
                    let folder = normalize_path(&folder);
                    committed.push(RollbackInstall {
                        app_id: id.name().to_string(),
                        platform: platform.clone(),
                        executable: None,
                        plugin_dir: Some(payload.install_dir.clone()),
                        files: capture_planned_snapshots(&payload.files)?,
                    });
                    for (relative, destination) in &payload.copies {
                        super::support::copy_file(&payload.source_dir.join(relative), destination)
                            .with_context(|| {
                                format!("install `{id}` file {}", destination.display())
                            })?;
                    }
                    let mut record = PackageRecord::new(
                        id.clone(),
                        payload.manifest.name.clone(),
                        payload.manifest.version.clone(),
                        platform.clone(),
                        PackageSource::LocalPlugin { folder },
                    );
                    record.files = payload.files.clone();
                    record.executable = payload.executable.clone();
                    record.install_dir = Some(payload.install_dir.clone());
                    record.requires = payload.manifest.requires.clone();
                    record
                        .validate()
                        .with_context(|| format!("package record `{id}`"))?;
                    new_records.push(record);
                }
                PreparedInstall::LocalPluginBuild { spec } => {
                    let updating_this =
                        update_installed && &id == root_id && previous_root.is_some();
                    let mut planned_files = spec.files.clone();
                    if updating_this && let Some(previous) = &previous_root {
                        planned_files.extend(previous.files.iter().cloned());
                    }
                    committed.push(RollbackInstall {
                        app_id: id.name().to_string(),
                        platform: platform.clone(),
                        executable: None,
                        plugin_dir: Some(spec.install_dir.clone()),
                        files: capture_planned_snapshots(&planned_files)?,
                    });
                    let previous_files = if updating_this {
                        previous_root
                            .as_ref()
                            .map(|record| record.files.clone())
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    let files = install::write_local_plugin_payload(&spec, &previous_files)
                        .with_context(|| {
                            format!("install `{id}` from {}", spec.payload_root.display())
                        })?;
                    if let Some(last) = committed.last_mut() {
                        extend_rollback_files(last, &files);
                    }
                    let record = install::local_plugin_record(&id, &spec, &files)?;
                    new_records.push(record);
                }
                PreparedInstall::ChannelDeferred => {
                    bail!("internal error: channel install was not prepared");
                }
                PreparedInstall::ChannelPluginDeferred => {
                    bail!("internal error: channel plugin install was not prepared");
                }
            }
        }
        let undo = update_registry_recording(package_registry, |file| {
            merged_registry(file, &before_channel_state, &new_records, &[])
        })?;
        registry_undo = Some(undo);
        if channel_state_changed {
            install::save_state(&env.channel_state_path, &channel_state)?;
        }
        if bundle_state_changed {
            install::save_bundle_state(&env.bundle_state_path, &bundle_state)?;
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        let rollback = rollback_on(
            &committed,
            &state_snapshots,
            package_registry,
            registry_undo.as_ref(),
            registry_path,
            &app_edits,
        );
        install::refresh_desktop_caches(&roots.data_root);
        return Err(rollback_error(error, rollback));
    }
    for line in planned_lines {
        println!("{line}");
    }
    Ok(if update_installed && previous_root.is_some() {
        InstallOutcome::Updated
    } else {
        InstallOutcome::Installed
    })
}

/// What a channel plugin update did to the plugin package itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChannelPluginOutcome {
    Installed,
    Updated,
}

/// Install or update one channel plugin package and its missing dependencies
/// as part of channel `update`, using the channel manifest the caller already
/// read. Does not touch Station activation.
pub(super) fn update_channel_plugin(
    id: &PackageId,
    snapshot: &ChannelSnapshot,
    options: &OnOptions,
    state_path: &Path,
    apps_registry_path: &Path,
    roots: &InstallRoots,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<ChannelPluginOutcome> {
    let env = ToggleEnv {
        package_registry: install::package_registry_for(state_path),
        channel_state_path: state_path.to_path_buf(),
        bundle_state_path: install::bundle_state_for(state_path),
        apps_registry_path: apps_registry_path.to_path_buf(),
        roots: roots.clone(),
    };
    let outcome = install_with(id, options, &env, close, true, Some(snapshot))?;
    Ok(match outcome {
        InstallOutcome::Updated => ChannelPluginOutcome::Updated,
        InstallOutcome::Installed | InstallOutcome::AlreadyInstalled => {
            ChannelPluginOutcome::Installed
        }
    })
}

struct RemovalPlan {
    delete_files: Vec<PathBuf>,
    app_registry_keys: Vec<String>,
    channel_state_keys: Vec<String>,
    channel_plugin_keys: Vec<String>,
    bundle_membership: bool,
    bundle_app_keys: Vec<String>,
}

fn resolve_path(path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return None;
    }
    if let Ok(canonical) = canonicalize(path) {
        return Some(canonical);
    }
    let mut tail = Vec::new();
    let mut current = path;
    loop {
        if current.exists() {
            let mut base = canonicalize(current).unwrap_or_else(|_| current.to_path_buf());
            for part in tail.iter().rev() {
                base.push(part);
            }
            return Some(base);
        }
        let parent = current.parent()?;
        tail.push(current.file_name()?.to_os_string());
        current = parent;
    }
}

fn confined_path(id: &PackageId, path: &Path, roots: &InstallRoots) -> anyhow::Result<PathBuf> {
    let Some(resolved) = resolve_path(path) else {
        bail!(
            "refusing to remove `{id}`: recorded file {} is not an absolute path inside the installer roots",
            path.display()
        );
    };
    let allowed = [
        &roots.windows_prefix,
        &roots.bin_root,
        &roots.data_root,
        &roots.appdata,
        &roots.station_plugins,
    ]
    .into_iter()
    .filter_map(|root| resolve_path(root))
    .any(|root| resolved.starts_with(&root) && resolved != root);
    if !allowed {
        bail!(
            "refusing to remove `{id}`: recorded file {} is outside the installer roots",
            path.display()
        );
    }
    Ok(resolved)
}

/// The installed plugin folder to prune after removing a plugin package, only
/// when it resolves to a directory below the Station plugin root.
fn plugin_install_dir_to_prune(record: &PackageRecord, roots: &InstallRoots) -> Option<PathBuf> {
    let directory = record
        .install_dir
        .clone()
        .unwrap_or_else(|| roots.station_plugins.join(record.id.name()));
    let resolved = resolve_path(&directory)?;
    let root = resolve_path(&roots.station_plugins)?;
    (resolved.starts_with(&root) && resolved != root).then_some(directory)
}

fn owned_files(record: &PackageRecord) -> Vec<PathBuf> {
    let mut files: BTreeSet<PathBuf> = record.files.iter().cloned().collect();
    if let Some(executable) = &record.executable {
        files.insert(executable.clone());
    }
    files.into_iter().collect()
}

fn protected_resolved_files(effective: &PackagesFile, id: &PackageId) -> BTreeSet<PathBuf> {
    let mut protected = BTreeSet::new();
    for record in effective
        .installed_packages()
        .filter(|record| &record.id != id)
    {
        for file in owned_files(record) {
            if let Some(resolved) = resolve_path(&file) {
                protected.insert(resolved);
            }
        }
    }
    protected
}

fn resolved_set(files: &[PathBuf]) -> BTreeSet<PathBuf> {
    files.iter().filter_map(|file| resolve_path(file)).collect()
}

/// A bundle package record may or may not carry its Windows Start Menu
/// shortcut: `--no-shortcut` installs omit it, while older installs recorded it.
fn expected_bundle_files_match(
    record_files: &[PathBuf],
    plan: &install::PlannedBundlePackage,
    bundle_state: &BundleInstallState,
    roots: &InstallRoots,
) -> bool {
    let actual = resolved_set(record_files);
    let without_shortcuts = resolved_set(&install::expected_bundle_record_files(
        plan,
        bundle_state,
        roots,
        false,
    ));
    let with_shortcuts = resolved_set(&install::expected_bundle_record_files(
        plan,
        bundle_state,
        roots,
        true,
    ));
    actual == without_shortcuts || actual == with_shortcuts
}

/// Whether a Suite record validates against its own source bundle and package
/// index (files, executable and platform), independent of the bundle install
/// state. Used to recover records whose recorded state is missing or stale.
pub(super) fn suite_record_validates_own_source(
    record: &PackageRecord,
    bundle_state: &BundleInstallState,
    roots: &InstallRoots,
) -> bool {
    let PackageSource::Suite { bundle } = &record.source else {
        return false;
    };
    let bundle = normalize_path(bundle);
    if !bundle.is_dir() {
        return false;
    }
    let Ok(Some(index)) = package::load_index(&bundle) else {
        return false;
    };
    let Some(entry) = index.package(&record.id) else {
        return false;
    };
    if entry.kind != record.kind {
        return false;
    }
    let platform = if record.platform.trim().is_empty() {
        host_platform()
    } else {
        record.platform.as_str()
    };
    let Ok(plan) = install::plan_bundle_package(&bundle, platform, entry, roots) else {
        return false;
    };
    if record
        .executable
        .as_ref()
        .and_then(|path| resolve_path(path))
        != plan.executable.as_ref().and_then(|path| resolve_path(path))
    {
        return false;
    }
    expected_bundle_files_match(&record.files, &plan, bundle_state, roots)
}

fn validate_removal(
    id: &PackageId,
    record: &PackageRecord,
    effective: &PackagesFile,
    bundle_state: &BundleInstallState,
    channel_state: &InstalledChannelState,
    roots: &InstallRoots,
) -> anyhow::Result<RemovalPlan> {
    let owned = owned_files(record);
    let mut owned_resolved = Vec::with_capacity(owned.len());
    for file in &owned {
        owned_resolved.push((file.clone(), confined_path(id, file, roots)?));
    }
    let protected = protected_resolved_files(effective, id);
    let mut delete_files = owned_resolved
        .into_iter()
        .filter(|(_, resolved)| !protected.contains(resolved))
        .map(|(file, _)| file)
        .collect::<Vec<_>>();
    match &record.source {
        PackageSource::Channel { .. } if record.kind == PackageKind::Plugin => {
            if bundle_state.packages.contains(id) {
                bail!(
                    "package `{id}` is also registered in the installed suite bundle; run `warp-installer uninstall --bundle` before removing a channel install"
                );
            }
            let channel_plugin_keys = if channel_state.plugins.contains_key(id.name()) {
                vec![id.name().to_string()]
            } else {
                Vec::new()
            };
            Ok(RemovalPlan {
                delete_files,
                app_registry_keys: Vec::new(),
                channel_state_keys: Vec::new(),
                channel_plugin_keys,
                bundle_membership: false,
                bundle_app_keys: Vec::new(),
            })
        }
        PackageSource::LocalPlugin { .. } => {
            if record.kind != PackageKind::Plugin {
                bail!("`{id}` is not a plugin package but its record uses a local-plugin source");
            }
            Ok(RemovalPlan {
                delete_files,
                app_registry_keys: Vec::new(),
                channel_state_keys: Vec::new(),
                channel_plugin_keys: Vec::new(),
                bundle_membership: false,
                bundle_app_keys: Vec::new(),
            })
        }
        PackageSource::LocalBuild { .. } if record.kind == PackageKind::Plugin => {
            if bundle_state.packages.contains(id) {
                bail!(
                    "package `{id}` is also registered in the installed suite bundle; run `warp-installer uninstall --bundle` before removing a local build"
                );
            }
            Ok(RemovalPlan {
                delete_files,
                app_registry_keys: Vec::new(),
                channel_state_keys: Vec::new(),
                channel_plugin_keys: Vec::new(),
                bundle_membership: false,
                bundle_app_keys: Vec::new(),
            })
        }
        PackageSource::Channel { .. } | PackageSource::LocalBuild { .. } => {
            if record.kind != PackageKind::App {
                bail!(
                    "`{id}` is a plugin package but its record uses a {} source; refusing to remove it",
                    record.source.kind().as_str()
                );
            }
            if bundle_state.packages.contains(id) {
                bail!(
                    "package `{id}` is also registered in the installed suite bundle; run `warp-installer uninstall --bundle` before removing a channel or local install"
                );
            }
            let mut matched_keys = BTreeSet::new();
            for (key, installed) in &channel_state.apps {
                let name_matches = key == id.name();
                let executable_matches = record
                    .executable
                    .as_ref()
                    .is_some_and(|executable| executable == &installed.executable);
                if !name_matches && !executable_matches {
                    continue;
                }
                let files_match = resolved_set(&installed.files) == resolved_set(&record.files);
                let executable_match = record.executable.as_ref().is_none_or(|executable| {
                    same_normalized_path(executable, &installed.executable)
                });
                let version_match =
                    installed.version == record.version && installed.platform == record.platform;
                let source_match = match &record.source {
                    PackageSource::LocalBuild { .. } => installed.channel == "local",
                    PackageSource::Channel { .. } => installed.channel != "local",
                    _ => false,
                };
                if !(files_match && executable_match && version_match && source_match) {
                    bail!(
                        "the installed state for `{id}` ({key}) does not match the package record; run `warp-installer uninstall --app {key}` to repair the state"
                    );
                }
                matched_keys.insert(key.clone());
            }
            let mut app_registry_keys: Vec<String> = matched_keys.iter().cloned().collect();
            if !app_registry_keys.iter().any(|key| key == id.name()) {
                app_registry_keys.push(id.name().to_string());
            }
            Ok(RemovalPlan {
                delete_files,
                app_registry_keys,
                channel_state_keys: matched_keys.into_iter().collect(),
                channel_plugin_keys: Vec::new(),
                bundle_membership: false,
                bundle_app_keys: Vec::new(),
            })
        }
        PackageSource::Suite { bundle } => {
            if record.kind == PackageKind::App
                && let Some((key, _)) = channel_state.apps.iter().find(|(key, installed)| {
                    *key == id.name()
                        || record
                            .executable
                            .as_ref()
                            .is_some_and(|executable| executable == &installed.executable)
                })
            {
                bail!(
                    "the installed state for `{id}` ({key}) belongs to a channel or local install and does not match the suite package record; run `warp-installer uninstall --app {key}` first"
                );
            }
            let recorded_bundle = normalize_path(bundle);
            let state_bundle = bundle_state
                .bundle
                .as_ref()
                .filter(|bundle| !bundle.as_os_str().is_empty());
            let mismatched_installed_bundle = state_bundle
                .is_some_and(|state_bundle| !same_normalized_path(state_bundle, &recorded_bundle));
            let belongs_to_recorded_bundle =
                state_bundle.is_some_and(|bundle| same_normalized_path(bundle, &recorded_bundle));
            let mut index_validated = false;
            if recorded_bundle.is_dir() {
                let index = package::load_index(&recorded_bundle).with_context(|| {
                    format!("read package index in {}", recorded_bundle.display())
                })?;
                let Some(index) = index else {
                    bail!(
                        "the installed bundle {} has no package index (legacy bundle); run `warp-installer uninstall --bundle` instead",
                        recorded_bundle.display()
                    );
                };
                let entry = index.package(id).ok_or_else(|| {
                    anyhow::anyhow!(
                        "package `{id}` is not listed in the installed bundle's package index at {}",
                        recorded_bundle.display()
                    )
                })?;
                let platform = if record.platform.trim().is_empty() {
                    host_platform()
                } else {
                    record.platform.as_str()
                };
                let plan = install::plan_bundle_package(&recorded_bundle, platform, entry, roots)
                    .with_context(|| {
                    format!("validate `{id}` against {}", recorded_bundle.display())
                })?;
                if record
                    .executable
                    .as_ref()
                    .and_then(|path| resolve_path(path))
                    != plan.executable.as_ref().and_then(|path| resolve_path(path))
                {
                    bail!(
                        "package `{id}` record executable does not match the installed bundle's package index at {}; reinstall the bundle or run `warp-installer uninstall --bundle`",
                        recorded_bundle.display()
                    );
                }
                if !expected_bundle_files_match(&record.files, &plan, bundle_state, roots) {
                    bail!(
                        "package `{id}` record files do not match the installed bundle's package index at {}; reinstall the bundle or run `warp-installer uninstall --bundle`",
                        recorded_bundle.display()
                    );
                }
                // A package destination may collide with a shared, unowned
                // bundle file (for example `icons/x` and `share/icons/x`).
                // Keep such a file: it is not solely owned by this package.
                let mut package_files = BTreeSet::new();
                for package in &index.packages {
                    for file in &package.files {
                        package_files.insert(PathBuf::from(file));
                    }
                }
                let folders: &[&str] = if platform == "windows-x64" {
                    &["apps", "plugins"]
                } else {
                    &["bin", "applications", "icons", "share", "plugins"]
                };
                let mut shared_destinations = BTreeSet::new();
                for folder in folders {
                    let directory = recorded_bundle.join(folder);
                    if !directory.is_dir() {
                        continue;
                    }
                    for relative in super::support::walk_files(&directory, &[])? {
                        let relative = relative.to_string_lossy().replace('\\', "/");
                        let bundle_relative = format!("{folder}/{relative}");
                        if package_files.contains(Path::new(&bundle_relative)) {
                            continue;
                        }
                        if let Ok(destination) =
                            install::bundle_destination(platform, &bundle_relative, roots)
                            && let Some(resolved) = resolve_path(&destination)
                        {
                            shared_destinations.insert(resolved);
                        }
                    }
                }
                if !shared_destinations.is_empty() {
                    delete_files.retain(|file| {
                        resolve_path(file)
                            .is_none_or(|resolved| !shared_destinations.contains(&resolved))
                    });
                }
                index_validated = true;
            }
            if mismatched_installed_bundle && !index_validated {
                bail!(
                    "package `{id}` record source {} does not match the installed bundle {} and its own bundle/index could not be validated; refusing to remove it",
                    recorded_bundle.display(),
                    state_bundle
                        .map(|bundle| normalize_path(bundle).display().to_string())
                        .unwrap_or_default()
                );
            }
            if !bundle_state.packages.contains(id)
                && !belongs_to_recorded_bundle
                && !index_validated
            {
                bail!(
                    "package `{id}` is not registered in the installed suite bundle and the bundle state has no recorded source; refusing to remove it"
                );
            }
            let bundle_app_keys = if record.kind == PackageKind::App {
                record
                    .executable
                    .as_ref()
                    .map(|executable| {
                        bundle_state
                            .apps
                            .iter()
                            .filter(|(_, installed)| *installed == executable)
                            .map(|(key, _)| key.clone())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let mut app_registry_keys = bundle_app_keys.clone();
            if record.kind == PackageKind::App
                && !app_registry_keys.iter().any(|key| key == id.name())
            {
                app_registry_keys.push(id.name().to_string());
            }
            Ok(RemovalPlan {
                delete_files,
                app_registry_keys,
                channel_state_keys: Vec::new(),
                channel_plugin_keys: Vec::new(),
                bundle_membership: true,
                bundle_app_keys,
            })
        }
    }
}

/// Remove an app package and only the files and registrations it owns. Does not
/// touch Station activation, user data or dependencies.
pub fn off(
    id: &PackageId,
    dry_run: bool,
    registry_path: &Path,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<()> {
    off_with(id, dry_run, &ToggleEnv::from_env(registry_path), close)
}

fn off_with(
    id: &PackageId,
    dry_run: bool,
    env: &ToggleEnv,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<()> {
    let package_registry = &env.package_registry;
    let raw = package_registry.load()?;
    let mut channel_state = install::load_state(&env.channel_state_path)?;
    let before_channel_state = channel_state.clone();
    let mut effective = raw.clone();
    migrate_legacy_records(&mut effective, &channel_state)?;
    let mut bundle_state = install::load_bundle_state(&env.bundle_state_path)?;
    let Some(record) = effective.installed(id).cloned() else {
        if legacy_bundle_contains(&bundle_state, id) {
            bail!(
                "`{id}` is part of the installed combined suite bundle, which has no package index (legacy bundle); remove the whole bundle with `warp-installer uninstall --bundle`"
            );
        }
        println!("already off  {id}");
        return Ok(());
    };
    let dependents: Vec<&PackageRecord> = effective
        .installed_packages()
        .filter(|dependent| {
            dependent.id != *id
                && dependent
                    .requires
                    .iter()
                    .any(|requirement| requirement == id)
        })
        .collect();
    if !dependents.is_empty() {
        let list = dependents
            .iter()
            .map(|dependent| dependent.id.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        bail!(
            "cannot remove `{id}`: required by {list}; turn them off first with `warp-installer packages off <id>`"
        );
    }
    let roots = env.roots.clone();
    let registry_path = env.apps_registry_path.as_path();
    let source_label = package_source_label(&record.source);
    let removal = validate_removal(
        id,
        &record,
        &effective,
        &bundle_state,
        &channel_state,
        &roots,
    )?;
    if dry_run {
        println!(
            "would remove {id}: {} [{}] ({} file(s))",
            record.version,
            source_label,
            removal.delete_files.len()
        );
        println!("dry run: no files or settings were changed");
        return Ok(());
    }
    let state_snapshots = capture_state_snapshots(env)?;
    running::close_running(&removal.delete_files, close)?;
    let mut app_edits: Vec<AppRegistryEdit> = Vec::new();
    let outcome = (|| -> anyhow::Result<usize> {
        let executable = record
            .executable
            .as_deref()
            .filter(|path| !path.as_os_str().is_empty());
        let removed = if record.kind == PackageKind::Plugin {
            install::remove_files_only(&removal.delete_files, id.name())?
        } else {
            match executable {
                Some(executable) => install::uninstall_files(
                    executable,
                    &record.platform,
                    &removal.delete_files,
                    id.name(),
                )?,
                None => install::remove_files_only(&removal.delete_files, id.name())?,
            }
        };
        if record.kind == PackageKind::App {
            install::refresh_desktop_caches(&roots.data_root);
            if let Some(executable) = &record.executable {
                for key in &removal.app_registry_keys {
                    remove_app_registry_entry_recording(
                        registry_path,
                        key,
                        executable,
                        &mut app_edits,
                    )?;
                }
            }
        }
        let mut channel_state_changed = false;
        for key in &removal.channel_state_keys {
            channel_state_changed |= channel_state.apps.remove(key).is_some();
        }
        for key in &removal.channel_plugin_keys {
            channel_state_changed |= channel_state.plugins.remove(key).is_some();
        }
        if channel_state_changed {
            install::save_state(&env.channel_state_path, &channel_state)?;
        }
        if removal.bundle_membership {
            bundle_state.packages.retain(|package| package != id);
            let deleted: std::collections::BTreeSet<&PathBuf> =
                removal.delete_files.iter().collect();
            bundle_state.files.retain(|file| !deleted.contains(file));
            for key in &removal.bundle_app_keys {
                bundle_state.apps.remove(key);
            }
            if bundle_state.bundle.is_none()
                && let PackageSource::Suite { bundle } = &record.source
            {
                bundle_state.bundle = Some(normalize_path(bundle));
            }
            install::save_bundle_state(&env.bundle_state_path, &bundle_state)?;
        }
        write_registry_transition(
            package_registry,
            &raw,
            &before_channel_state,
            &[],
            std::slice::from_ref(id),
        )?;
        if record.kind == PackageKind::Plugin
            && let Some(install_dir) = plugin_install_dir_to_prune(&record, &roots)
        {
            install::prune_empty_plugin_dir(&install_dir);
        }
        Ok(removed)
    })();
    let removed = match outcome {
        Ok(removed) => removed,
        Err(error) => {
            let rollback = rollback_on(
                &[],
                &state_snapshots,
                package_registry,
                None,
                registry_path,
                &app_edits,
            );
            if record.kind == PackageKind::App {
                install::refresh_desktop_caches(&roots.data_root);
            }
            let error = error.context(format!(
                "removing `{id}` did not complete; files may already be removed and the package state was restored; retry `warp-installer packages off {id}` to finish removing it"
            ));
            return Err(rollback_error(error, rollback));
        }
    };
    println!("uninstalled  {id} ({removed} files removed) [{source_label}]");
    Ok(())
}

/// What applying a channel's retirement tombstones did on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ChannelRetirements {
    /// Packages removed, or that would be removed in a dry run.
    pub retired: Vec<PackageId>,
    /// Installed packages left alone because another source installed them.
    pub skipped: Vec<PackageId>,
}

/// Remove the installed channel-sourced packages a channel has retired.
///
/// A package installed from another channel, a suite bundle or a local source
/// is left alone and reported; only copies this channel installed are removed.
/// Every candidate is checked before anything changes, dependents are removed
/// before the packages they require, and a dry run only prints the plan.
pub(super) fn retire_channel_packages(
    channel_name: &str,
    ids: &[PackageId],
    dry_run: bool,
    env: &ToggleEnv,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<ChannelRetirements> {
    let package_registry = &env.package_registry;
    let raw = package_registry.load()?;
    let channel_state = install::load_state(&env.channel_state_path)?;
    let mut effective = raw.clone();
    migrate_legacy_records(&mut effective, &channel_state)?;
    let bundle_state = install::load_bundle_state(&env.bundle_state_path)?;
    let mut outcome = ChannelRetirements::default();
    let mut candidates = BTreeSet::new();
    for id in ids {
        let Some(record) = effective.installed(id) else {
            continue;
        };
        if matches!(
            &record.source,
            PackageSource::Channel { channel } if channel == channel_name
        ) {
            candidates.insert(id.clone());
        } else {
            println!(
                "skip         {id}: retired on channel {channel_name}, but installed from [{}]",
                package_source_label(&record.source)
            );
            outcome.skipped.push(id.clone());
        }
    }
    for candidate in &candidates {
        let dependents: Vec<String> = effective
            .installed_packages()
            .filter(|record| {
                record.id != *candidate
                    && !candidates.contains(&record.id)
                    && record
                        .requires
                        .iter()
                        .any(|requirement| requirement == candidate)
            })
            .map(|record| record.id.to_string())
            .collect();
        if !dependents.is_empty() {
            bail!(
                "cannot retire `{candidate}`: required by {}; retire the dependent package too or \
                 remove it first with `warp-installer packages off <id>`",
                dependents.join(", ")
            );
        }
        let record = effective
            .installed(candidate)
            .expect("a candidate is installed in the effective registry");
        validate_removal(
            candidate,
            record,
            &effective,
            &bundle_state,
            &channel_state,
            &env.roots,
        )
        .with_context(|| format!("validate retirement of `{candidate}`"))?;
    }

    // `off` refuses while a dependent is installed, so remove dependents before
    // the packages they require even though every candidate is retiring too.
    let mut order = Vec::new();
    let mut remaining = candidates;
    while !remaining.is_empty() {
        let next = remaining
            .iter()
            .find(|candidate| {
                !remaining.iter().any(|other| {
                    other != *candidate
                        && effective.installed(other).is_some_and(|record| {
                            record
                                .requires
                                .iter()
                                .any(|requirement| requirement == *candidate)
                        })
                })
            })
            .cloned();
        let Some(next) = next else {
            bail!(
                "cannot retire packages {}: dependency cycle among installed packages",
                remaining
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        };
        remaining.remove(&next);
        order.push(next);
    }

    for id in order {
        if dry_run {
            println!("would retire {id}: withdrawn from channel {channel_name}");
            outcome.retired.push(id);
            continue;
        }
        off_with(&id, false, env, close)
            .with_context(|| format!("retiring `{id}` from channel {channel_name}"))?;
        println!("retired      {id}: withdrawn from channel {channel_name}");
        outcome.retired.push(id);
    }
    Ok(outcome)
}

/// Resolve the package id of a legacy channel-state app key. Channel installs
/// are keyed by the manifest's app name; local installs use the app checkout's
/// package id when the suite is available.
pub(super) fn legacy_package_id(key: &str, local: bool) -> anyhow::Result<PackageId> {
    if !local {
        return PackageId::app(key)
            .with_context(|| format!("legacy installed app `{key}` is not a valid package id"));
    }
    let suite = current_suite();
    let app = suite.as_ref().and_then(|suite| {
        suite
            .apps
            .iter()
            .find(|app| app.name == key || app.app_id() == key)
    });
    match app {
        Some(app) => PackageId::app(app.app_id())
            .with_context(|| format!("legacy installed app `{key}` is not a valid package id")),
        None => PackageId::app(key)
            .with_context(|| format!("legacy installed app `{key}` is not a valid package id")),
    }
}

fn current_suite() -> Option<Suite> {
    let cwd = std::env::current_dir().ok()?;
    let root = find_suite_root(&cwd).ok()?;
    Suite::load(&root).ok()
}

fn find_suite_app<'a>(suite: Option<&'a Suite>, key: &str) -> Option<&'a App> {
    suite.and_then(|suite| {
        suite
            .apps
            .iter()
            .find(|app| app.name == key || app.app_id() == key)
    })
}

fn legacy_local_payload_root(
    file: &PackagesFile,
    id: &PackageId,
    key: &str,
    version: &str,
    platform: &str,
    suite: Option<&Suite>,
) -> PathBuf {
    if let Some(record) = file.record(id)
        && let PackageSource::LocalBuild { payload_root } = &record.source
    {
        return normalize_path(payload_root);
    }
    if let Some(PackageSource::LocalBuild { payload_root }) = file.known_local_source(id) {
        return normalize_path(payload_root);
    }
    if let Some(app) = find_suite_app(suite, key) {
        let suite = suite.expect("an app came from a loaded suite");
        let candidate_version = if version.trim().is_empty() || version == "unknown" {
            app.version().ok()
        } else {
            Some(version.to_string())
        };
        if let Some(candidate_version) = &candidate_version
            && let Ok(payload) =
                local_payload_dir(&suite.root, &app.name, candidate_version, platform)
            && payload.is_dir()
        {
            return normalize_path(&payload);
        }
        let app_dist = suite.root.join("dist").join(platform).join(&app.name);
        if let Some(found) = find_payload_dir(&app_dist) {
            return normalize_path(&found);
        }
        if let Some(candidate_version) = &candidate_version
            && let Ok(payload) =
                local_payload_dir(&suite.root, &app.name, candidate_version, platform)
        {
            return normalize_path(&payload);
        }
    }
    PathBuf::from(format!("<unknown local payload for {key}>"))
}

/// Bring pre-existing channel-state installs into the package registry. Records
/// that are already installed in the registry win; the migration only fills in
/// missing (or non-installed) records and is idempotent.
pub(super) fn migrate_legacy_records(
    file: &mut PackagesFile,
    state: &InstalledChannelState,
) -> anyhow::Result<bool> {
    let suite = current_suite();
    let mut changed = false;
    for (key, installed) in &state.apps {
        let app = find_suite_app(suite.as_ref(), key);
        let local = installed.mode == "local" || installed.channel == "local";
        let id = if local {
            match app {
                Some(app) => PackageId::app(app.app_id()),
                None => PackageId::app(key),
            }
        } else {
            PackageId::app(key)
        }
        .with_context(|| format!("legacy installed app `{key}` is not a valid package id"))?;
        if file.installed(&id).is_some() {
            continue;
        }
        let existing = file.record(&id).cloned();
        let source = if local {
            PackageSource::LocalBuild {
                payload_root: legacy_local_payload_root(
                    file,
                    &id,
                    key,
                    &installed.version,
                    &installed.platform,
                    suite.as_ref(),
                ),
            }
        } else {
            if installed.channel.trim().is_empty() {
                bail!("legacy installed app `{key}` has no channel name");
            }
            PackageSource::Channel {
                channel: installed.channel.clone(),
            }
        };
        let name = app.map(App::display_name).unwrap_or_else(|| key.clone());
        let mut record = PackageRecord::new(
            id,
            name,
            installed.version.clone(),
            installed.platform.clone(),
            source,
        );
        record.files = installed.files.clone();
        record.executable = Some(installed.executable.clone());
        record.requires = existing
            .as_ref()
            .map(|record| record.requires.clone())
            .unwrap_or_default();
        if existing.as_ref() == Some(&record) {
            continue;
        }
        file.insert(record)?;
        changed = true;
    }
    Ok(changed)
}

/// Apply a legacy migration, removals and insertions to one registry document.
pub(super) fn merged_registry(
    file: &mut PackagesFile,
    legacy: &InstalledChannelState,
    records: &[PackageRecord],
    remove: &[PackageId],
) -> anyhow::Result<()> {
    migrate_legacy_records(file, legacy)?;
    for id in remove {
        if let Some(record) = file.record(id).cloned()
            && let Some(source) = record.local_source()
        {
            file.set_local_source(id, source.clone())?;
        }
        file.remove(id);
    }
    for record in records {
        file.insert(record.clone())?;
    }
    Ok(())
}

/// Write a registry transition only when it would change the file. The caller
/// passes the raw document it loaded so an idempotent no-op writes nothing.
pub(super) fn write_registry_transition(
    registry: &PackageRegistry,
    raw: &PackagesFile,
    legacy: &InstalledChannelState,
    records: &[PackageRecord],
    remove: &[PackageId],
) -> anyhow::Result<()> {
    let mut desired = raw.clone();
    merged_registry(&mut desired, legacy, records, remove)?;
    if desired != *raw {
        registry
            .update(|file| merged_registry(file, legacy, records, remove))
            .with_context(|| format!("update package registry {}", registry.path().display()))?;
    }
    Ok(())
}

/// Whether app packages are currently in combined-bundle mode.
pub(super) fn bundle_mode_active(
    registry: &PackagesFile,
    bundle_state: &BundleInstallState,
) -> bool {
    install::bundle_state_installed(bundle_state)
        || registry.installed_packages().any(|record| {
            record.kind == PackageKind::App && matches!(record.source, PackageSource::Suite { .. })
        })
}

fn read_channel_source(
    options: &CatalogOptions,
    platform: &str,
    issues: &mut Vec<SourceIssue>,
    offers: &mut Offers,
    snapshot: Option<&ChannelSnapshot>,
) -> anyhow::Result<ChannelState> {
    let mut state = ChannelState::default();
    if let Some(snapshot) = snapshot {
        state.known.insert(snapshot.name.clone());
        state.selected = Some(snapshot.name.clone());
        state.selected_result = Some(Ok(()));
        insert_channel_offers(&snapshot.manifest, &snapshot.name, platform, issues, offers);
        return Ok(state);
    }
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
            insert_channel_offers(&manifest, &channel_name, platform, issues, offers);
            state.selected_result = Some(Ok(()));
        }
    }
    Ok(state)
}

/// Add the app and plugin packages a channel manifest offers for `platform`.
fn insert_channel_offers(
    manifest: &channel::ChannelManifest,
    channel_name: &str,
    platform: &str,
    issues: &mut Vec<SourceIssue>,
    offers: &mut Offers,
) {
    for (app, platforms) in &manifest.apps {
        let Some(entry) = platforms.get(platform) else {
            continue;
        };
        let id = match PackageId::app(app) {
            Ok(id) => id,
            Err(error) => {
                issues.push(SourceIssue {
                    kind: SourceKind::Channel,
                    detail: Some(channel_name.to_string()),
                    reason: format!("channel app `{app}` is not a valid package id: {error}"),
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
            channel: Some(channel_name.to_string()),
            path: None,
            name,
            version: entry.version.clone(),
            platform: platform.to_string(),
            requires: entry.requires.clone(),
            available: true,
            unavailable_reason: None,
        };
        insert_offer(offers, id, source);
    }
    for (plugin, platforms) in &manifest.plugins {
        let Some(entry) = platforms.get(platform) else {
            continue;
        };
        let id = match PackageId::plugin(plugin) {
            Ok(id) => id,
            Err(error) => {
                issues.push(SourceIssue {
                    kind: SourceKind::Channel,
                    detail: Some(channel_name.to_string()),
                    reason: format!("channel plugin `{plugin}` is not a valid package id: {error}"),
                });
                continue;
            }
        };
        if let Err(error) = channel::validate_plugin_entry(plugin, entry) {
            issues.push(SourceIssue {
                kind: SourceKind::Channel,
                detail: Some(channel_name.to_string()),
                reason: format!("channel plugin `{plugin}` is invalid: {error:#}"),
            });
            continue;
        }
        let source = CatalogSource {
            kind: SourceKind::Channel,
            channel: Some(channel_name.to_string()),
            path: None,
            name: channel::plugin_entry_name(plugin, entry),
            version: entry.version.clone(),
            platform: platform.to_string(),
            requires: entry.requires.clone(),
            available: true,
            unavailable_reason: None,
        };
        insert_offer(offers, id, source);
    }
    for (id_text, platforms) in &manifest.retired {
        let Some(entry) = platforms.get(platform) else {
            continue;
        };
        let id = match PackageId::parse(id_text) {
            Ok(id) => id,
            Err(error) => {
                issues.push(SourceIssue {
                    kind: SourceKind::Channel,
                    detail: Some(channel_name.to_string()),
                    reason: format!("channel retired key `{id_text}` is not a package id: {error}"),
                });
                continue;
            }
        };
        let source = CatalogSource {
            kind: SourceKind::Channel,
            channel: Some(channel_name.to_string()),
            path: None,
            name: match id.kind() {
                PackageKind::App => {
                    if entry.display_name.trim().is_empty() {
                        id.name().to_string()
                    } else {
                        entry.display_name.clone()
                    }
                }
                PackageKind::Plugin => channel::plugin_entry_name(id.name(), entry),
            },
            version: entry.version.clone(),
            platform: platform.to_string(),
            requires: entry.requires.clone(),
            available: false,
            unavailable_reason: Some(format!("retired from channel `{channel_name}`")),
        };
        insert_offer(offers, id, source);
    }
}

fn read_suite_bundles(
    registry: &PackagesFile,
    platform: &str,
    bundle_state: Result<&BundleInstallState, &str>,
    issues: &mut Vec<SourceIssue>,
    offers: &mut Offers,
) -> BTreeMap<PathBuf, Result<(), String>> {
    let mut attempts = BTreeMap::new();
    let bundle_state = match bundle_state {
        Ok(state) => Some(state),
        Err(reason) => {
            issues.push(SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason: format!("could not read the bundle install state: {reason}"),
            });
            None
        }
    };
    let mut bundles: BTreeSet<PathBuf> = registry
        .packages
        .values()
        .filter_map(|record| match &record.source {
            PackageSource::Suite { bundle } => Some(normalize_path(bundle)),
            _ => None,
        })
        .collect();
    if let Some(bundle) = bundle_state
        .and_then(|state| state.bundle.as_ref())
        .filter(|bundle| !bundle.as_os_str().is_empty())
    {
        bundles.insert(normalize_path(bundle));
    }

    if bundles.is_empty() {
        let issue = match bundle_state {
            Some(state)
                if state.apps.is_empty() && state.files.is_empty() && state.packages.is_empty() =>
            {
                Some(SourceIssue {
                    kind: SourceKind::Suite,
                    detail: None,
                    reason: "no installed combined suite bundle".to_string(),
                })
            }
            Some(state) if state.packages.is_empty() => Some(SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason: "installed combined suite bundle has no package index (legacy bundle)"
                    .to_string(),
            }),
            Some(_) => Some(SourceIssue {
                kind: SourceKind::Suite,
                detail: None,
                reason:
                    "installed combined suite bundle has package records missing from the registry"
                        .to_string(),
            }),
            None => None,
        };
        if let Some(issue) = issue {
            issues.push(issue);
        }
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
    // Built configured plugin packages staged under dist/<platform>/plugins/<id>/.
    for entry in suite.config.plugins.keys() {
        let names = [entry.clone()];
        let Ok(loaded) = plugins::suite_plugins_for(&suite, &names) else {
            // An unprovisioned or invalid plugin source must not hide other
            // local builds from this read-only listing.
            continue;
        };
        let Some(plugin) = loaded.into_iter().next() else {
            continue;
        };
        if !plugin.manifest.supports(platform) {
            continue;
        }
        let out_dir = super::build::plugin_dist_dir(&root, plugin.id.name(), platform);
        let payload = install::local_plugin_payload_dir(
            &root,
            plugin.id.name(),
            &plugin.manifest.version,
            platform,
        )
        .ok()
        .filter(|path| path.is_dir())
        .or_else(|| find_payload_dir(&out_dir));
        let Some(payload) = payload else {
            continue;
        };
        let Ok(manifest) = plugins::PluginManifest::from_package(&payload) else {
            continue;
        };
        if manifest.id != plugin.id.name() || !manifest.supports(platform) {
            continue;
        }
        insert_offer(
            offers,
            plugin.id.clone(),
            CatalogSource {
                kind: SourceKind::LocalBuild,
                channel: None,
                path: Some(normalize_path(&payload)),
                name: manifest.name,
                version: manifest.version,
                platform: platform.to_string(),
                requires: manifest.requires,
                available: true,
                unavailable_reason: None,
            },
        );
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
                let requires = (id.kind() == PackageKind::Plugin)
                    .then(|| plugins::PluginManifest::from_package(&path).ok())
                    .flatten()
                    .map(|manifest| manifest.requires)
                    .filter(|requires| !requires.is_empty())
                    .or_else(|| record.map(|record| record.requires.clone()))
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
                let validation = read_local_plugin_package(id, &path);
                let available = path.is_dir() && validation.is_ok();
                let unavailable_reason = if !path.is_dir() {
                    Some(format!("source folder {} does not exist", path.display()))
                } else {
                    validation.as_ref().err().map(|error| format!("{error:#}"))
                };
                let manifest = validation.ok();
                let name = manifest
                    .as_ref()
                    .map(|manifest| manifest.name.clone())
                    .filter(|name| !name.trim().is_empty())
                    .or_else(|| record.map(|record| record.name.clone()))
                    .unwrap_or_else(|| id.name().to_string());
                let version = manifest
                    .as_ref()
                    .map(|manifest| manifest.version.clone())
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
        let requires = match &record.source {
            PackageSource::LocalBuild { payload_root } if record.kind == PackageKind::Plugin => {
                let payload = normalize_path(payload_root);
                plugins::PluginManifest::from_package(&payload)
                    .map(|manifest| manifest.requires)
                    .unwrap_or_else(|_| record.requires.clone())
            }
            _ => record.requires.clone(),
        };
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
                if !path.is_dir() {
                    (
                        false,
                        Some(format!("source folder {} does not exist", path.display())),
                    )
                } else {
                    match read_local_plugin_package(id, &path) {
                        Ok(_) => (true, None),
                        Err(error) => (false, Some(format!("{error:#}"))),
                    }
                }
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
            requires,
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

/// Validate a local-plugin source folder with the real plugin manifest
/// contract and the reserved local-id policy. The folder must be a plugin
/// package whose manifest id matches the package id and whose package files
/// include its manifest and declared executable.
fn read_local_plugin_package(
    id: &PackageId,
    folder: &Path,
) -> anyhow::Result<plugins::PluginManifest> {
    if id.kind() != PackageKind::Plugin {
        bail!("a `local-plugin` source can only install plugin packages, not `{id}`");
    }
    let manifest = plugins::PluginManifest::from_source_package(folder)
        .with_context(|| format!("validate local plugin package {}", folder.display()))?;
    if manifest.is_native() {
        bail!(
            "local plugin package {} declares a native library; native plugins install only from a channel or suite bundle, not a `local-plugin` source",
            folder.display()
        );
    }
    if manifest.id == "pomodoro" {
        bail!("`plugin:pomodoro` is the first-party plugin and cannot use a `local-plugin` source");
    }
    if manifest.id != id.name() {
        bail!(
            "local plugin package {} contains a manifest for `plugin:{}`, not `{id}`",
            folder.display(),
            manifest.id
        );
    }
    let platform = host_platform();
    if !manifest.supports(platform) {
        bail!(
            "plugin `{}` is not available on {platform} (platforms: {})",
            manifest.id,
            manifest.platforms.join(", ")
        );
    }
    plugins::validate_package_members(folder, &manifest)
        .with_context(|| format!("validate local plugin package {}", folder.display()))?;
    Ok(manifest)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use warpui_kit_platform::registry;

    fn write(path: &Path, body: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, body).expect("write");
    }

    #[test]
    fn off_rolls_back_membership_on_registry_failure_and_retry_succeeds() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let base = tmp.path();
        let platform = host_platform();
        let bundle = base.join("bundle");
        let bin_relative = "bin/warp-notes";
        let desktop_relative = "applications/warp-notes.desktop";
        write(&bundle.join(bin_relative), "app");
        write(
            &bundle.join(desktop_relative),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
        );
        let id = PackageId::app("warp-notes").expect("app id");
        let index = package::BundlePackageIndex::new(vec![package::BundlePackage {
            id: id.clone(),
            kind: PackageKind::App,
            name: "Warp Notes".to_string(),
            version: "0.1.71".to_string(),
            platform: platform.to_string(),
            files: vec![desktop_relative.to_string(), bin_relative.to_string()],
            requires: Vec::new(),
            executable: Some(bin_relative.to_string()),
        }]);
        package::save_index(&bundle, &index).expect("save index");
        let canonical_bundle = canonicalize(&bundle).expect("canonical bundle");

        let roots = InstallRoots {
            windows_prefix: base.join("prefix"),
            bin_root: base.join("bin"),
            data_root: base.join("share"),
            appdata: base.join("appdata"),
            station_plugins: base.join("station-plugins"),
        };
        let installed_bin = roots.bin_root.join("warp-notes");
        let installed_desktop = roots.data_root.join("applications/warp-notes.desktop");
        write(&installed_bin, "app");
        write(
            &installed_desktop,
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
        );

        let bundle_state_path = base.join("bundle-install.json");
        let state = BundleInstallState {
            platform: platform.to_string(),
            files: vec![installed_bin.clone(), installed_desktop.clone()],
            apps: BTreeMap::from([("warp-notes".to_string(), installed_bin.clone())]),
            packages: vec![id.clone()],
            bundle: Some(canonical_bundle.clone()),
            ..BundleInstallState::default()
        };
        install::save_bundle_state(&bundle_state_path, &state).expect("save bundle state");

        let apps_registry_path = base.join("apps.json");
        let mut apps = registry::AppsFile::default();
        apps.set("warp-notes", installed_bin.clone());
        registry::write_at(&apps_registry_path, &apps).expect("write app registry");

        let registry_dir = base.join("readonly");
        fs::create_dir_all(&registry_dir).expect("mkdir registry dir");
        let registry_path = registry_dir.join("packages.json");
        let package_registry = PackageRegistry::at(&registry_path);
        let mut record = PackageRecord::new(
            id.clone(),
            "Warp Notes",
            "0.1.71",
            platform,
            PackageSource::Suite {
                bundle: canonical_bundle.clone(),
            },
        );
        record.files = vec![installed_desktop.clone(), installed_bin.clone()];
        record.executable = Some(installed_bin.clone());
        package_registry
            .update(|file| {
                file.insert(record.clone())?;
                Ok(())
            })
            .expect("seed package registry");

        let registry_before = fs::read(&registry_path).expect("registry before");
        let state_before = fs::read(&bundle_state_path).expect("state before");
        let apps_before = fs::read(&apps_registry_path).expect("apps before");

        fs::set_permissions(&registry_dir, fs::Permissions::from_mode(0o555))
            .expect("make registry read-only");
        let env = ToggleEnv {
            package_registry: package_registry.clone(),
            channel_state_path: base.join("channel-state.json"),
            bundle_state_path: bundle_state_path.clone(),
            apps_registry_path: apps_registry_path.clone(),
            roots: roots.clone(),
        };
        let first = off_with(&id, false, &env, &mut ClosePrompt::Yes);
        fs::set_permissions(&registry_dir, fs::Permissions::from_mode(0o755))
            .expect("restore registry permissions");

        let error = first.expect_err("the registry write must fail");
        let error_text = format!("{error:#}");
        assert!(error_text.contains("package registry"), "{error_text}");
        assert!(
            error_text.contains("retry `warp-installer packages off app:warp-notes`"),
            "the failure must explain how to finish the removal: {error_text}"
        );
        assert_eq!(
            fs::read(&registry_path).expect("registry after failure"),
            registry_before,
            "the registry write failure must leave the registry record intact"
        );
        assert_eq!(
            fs::read(&bundle_state_path).expect("state after failure"),
            state_before,
            "the bundle membership must be restored when the registry write fails"
        );
        assert_eq!(
            fs::read(&apps_registry_path).expect("apps after failure"),
            apps_before,
            "the app registry must be restored when the registry write fails"
        );
        assert!(
            !installed_bin.exists() && !installed_desktop.exists(),
            "files removed before the failed registry write stay removed; retry must tolerate them"
        );

        off_with(&id, false, &env, &mut ClosePrompt::Yes).expect("retry off after failure");
        let file = package_registry.load().expect("registry after retry");
        assert!(file.installed(&id).is_none(), "{file:?}");
        let state = install::load_bundle_state(&bundle_state_path).expect("state after retry");
        assert!(!state.packages.contains(&id), "{state:?}");
        assert_eq!(state.bundle, Some(canonical_bundle));
        let apps = registry::read_at(&apps_registry_path).expect("apps after retry");
        assert!(!apps.apps.contains_key("warp-notes"), "{apps:?}");
        assert!(!installed_bin.exists() && !installed_desktop.exists());
    }
    #[test]
    fn registry_undo_preserves_concurrent_changes_written_after_capture() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let registry = PackageRegistry::at(tmp.path().join("packages.json"));
        let platform = host_platform();
        let id = PackageId::app("mine").expect("app id");
        let record = PackageRecord::new(
            id.clone(),
            "Mine",
            "1.0.0",
            platform,
            PackageSource::Suite {
                bundle: tmp.path().join("bundle"),
            },
        );
        let undo = update_registry_recording(&registry, |file| {
            file.insert(record.clone())?;
            Ok(())
        })
        .expect("recorded insert");

        let plugin_id = PackageId::plugin("focus-timer").expect("plugin id");
        let plugin = PackageRecord::new(
            plugin_id.clone(),
            "Focus Timer",
            "1.0.0",
            platform,
            PackageSource::LocalPlugin {
                folder: tmp.path().join("plugin-src"),
            },
        );
        registry
            .update(|file| {
                file.insert(plugin.clone())?;
                Ok(())
            })
            .expect("concurrent local-plugin write");

        undo_registry_change(&registry, &undo).expect("undo our change");
        let file = registry.load().expect("load registry");
        assert!(file.installed(&id).is_none(), "{file:?}");
        assert_eq!(
            file.installed(&plugin_id),
            Some(&plugin),
            "a concurrent registry change must survive the rollback: {file:?}"
        );

        // A concurrent writer that replaced the very record we inserted also
        // keeps its newer value.
        let id2 = PackageId::app("replaced").expect("app id");
        let original = PackageRecord::new(
            id2.clone(),
            "Replaced",
            "1.0.0",
            platform,
            PackageSource::Suite {
                bundle: tmp.path().join("bundle"),
            },
        );
        let undo2 = update_registry_recording(&registry, |file| {
            file.insert(original.clone())?;
            Ok(())
        })
        .expect("recorded second insert");
        let mut newer = original.clone();
        newer.version = "2.0.0".to_string();
        registry
            .update(|file| {
                file.insert(newer.clone())?;
                Ok(())
            })
            .expect("concurrent replacement");
        undo_registry_change(&registry, &undo2).expect("undo second change");
        let file = registry.load().expect("load registry");
        assert_eq!(
            file.installed(&id2).map(|record| record.version.as_str()),
            Some("2.0.0"),
            "a concurrent replacement must not be overwritten: {file:?}"
        );
    }

    #[test]
    fn app_registry_undo_preserves_a_concurrent_key() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("apps.json");
        let old = tmp.path().join("old-notes");
        let new = tmp.path().join("new-notes");
        let mut initial = registry::AppsFile::default();
        initial.set("warp-notes", old.clone());
        registry::write_at(&path, &initial).expect("seed app registry");

        let mut edits = Vec::new();
        record_app_registry_install(&mut edits, &path, "warp-notes", &new)
            .expect("record app install");
        let mut apps = registry::read_at(&path).expect("read app registry");
        apps.set("warp-notes", new.clone());
        registry::write_at(&path, &apps).expect("simulate our app registry write");
        let mut apps = registry::read_at(&path).expect("read app registry");
        apps.set("concurrent-app", tmp.path().join("concurrent"));
        registry::write_at(&path, &apps).expect("concurrent app registry write");

        undo_app_registry_edits(&path, &edits).expect("undo app registry edits");
        let apps = registry::read_at(&path).expect("read app registry");
        assert_eq!(
            apps.apps.get("warp-notes"),
            Some(&old),
            "the previous key value must be restored: {apps:?}"
        );
        assert_eq!(
            apps.apps.get("concurrent-app"),
            Some(&tmp.path().join("concurrent")),
            "a concurrent app registry key must survive: {apps:?}"
        );
    }
}
