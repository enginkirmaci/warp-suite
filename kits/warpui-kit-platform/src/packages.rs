//! The shared package registry, `~/.warp/packages.json`.
//!
//! Warp Installer and Warp Station both read and write installed package state
//! through this module; no other code writes the file. The document is
//! versioned JSON (`schema_version: 1`) holding:
//!
//! - `packages`: package records keyed by canonical [`PackageId`], holding
//!   installed packages and, if a caller records one, an uninstalled one;
//! - `local_sources`: reinstallable local sources keyed by canonical
//!   [`PackageId`], kept even after the installed record is removed.
//!
//! A record describes where a package came from, what it owns and what it
//! requires. It deliberately has no activation/enabled field: activation is
//! Station's setting, not installation state. A local source's recorded folder
//! lets `packages on` reinstall a local plugin after `packages off`; removing
//! an installed record never removes its known local source. Every record whose
//! source is local must have a matching `local_sources` entry with the same
//! source; `local_sources` may still hold entries without an installed record.
//!
//! # File contract
//!
//! - `~/.warp/packages.json` is the only user location ([`file()`]);
//!   [`PackageRegistry`] also accepts an explicit path for tests and tools.
//! - A missing file is the empty current registry. A corrupt, unversioned,
//!   older or newer document is an error; reads never guess and writes never
//!   overwrite an unreadable or foreign-version document.
//! - Writes take the registry's sidecar lock (`<file>.lock`, the same
//!   best-effort lock and naming the config stores use), serialize the whole
//!   document and replace the file atomically through [`crate::io::write_atomically`].
//!   [`PackageRegistry::update`] runs load, mutation, validation and write as
//!   one locked transaction, so concurrent writers cannot lose each other's
//!   records; a failed closure or validation writes nothing.
//! - Unknown fields are read safely (ignored by this build's types) and are
//!   carried through saves at `schema_version: 1`: top-level fields, record
//!   fields and fields inside a record's `source` or a `local_sources` entry
//!   survive as long as the object holding them survives. Live values always
//!   win; arrays and scalars are never merged. A removed record or local
//!   source takes its unknown fields with it and is never resurrected as an
//!   "unknown" entry. [`crate::config::Store::preserving_unknown`] is not used
//!   here because its generic merge cannot tell an unknown entry in a record
//!   map from a record the live build removed.
//! - `schema_version` is written as [`SCHEMA_VERSION`] (1) on every save. The
//!   package registry owns this fixed version independently of the other
//!   config stores; a file without it or with another version is refused.
//!
//! # Identity and sources
//!
//! [`PackageId`] is the canonical `kind:id` string: `app:<slug>` or
//! `plugin:<slug>`, where the slug follows the plugin-id rule (lowercase ASCII
//! `a-z`, `0-9`, single hyphens, no leading/trailing hyphen, at most 40
//! characters). The reserved local-manifest id `pomodoro` is a valid registry
//! reference (`plugin:pomodoro`): that rule belongs to local plugin manifests,
//! not to package identity. The first-party `plugin:pomodoro` package itself
//! uses a channel or suite source; a `local-plugin` source for that id is
//! rejected, while `requires` references to `plugin:pomodoro` stay valid.
//!
//! [`PackageSource`] records the channel name or the path the package can be
//! installed/reinstalled from. `channel`, `suite` and `local-build` install
//! both package kinds; `local-plugin` installs only `plugin` packages.
//! `suite` records the extracted bundle directory, `local-build` a staged
//! payload root under `dist/` (an app or a built plugin package), and
//! `local-plugin` the user's source folder.
//!
//! # Public API
//!
//! Read a snapshot:
//!
//! ```no_run
//! use warpui_kit_platform::packages::{PackageKind, PackageRegistry};
//!
//! let registry = PackageRegistry::open();
//! let file = registry.load().unwrap();
//! for record in file.installed_packages() {
//!     println!("{} {}", record.id, record.version);
//! }
//! let plugins = file
//!     .installed_packages()
//!     .filter(|record| record.kind == PackageKind::Plugin);
//! ```
//!
//! Mutate one document as a locked transaction:
//!
//! ```no_run
//! use warpui_kit_platform::packages::{PackageId, PackageRegistry, PackageSource};
//!
//! let registry = PackageRegistry::open();
//! let id = PackageId::parse("plugin:focus-timer").unwrap();
//! registry
//!     .update(|file| {
//!         file.set_local_source(
//!             &id,
//!             PackageSource::LocalPlugin {
//!                 folder: "/home/me/src/focus-timer".into(),
//!             },
//!         )?;
//!         Ok(())
//!     })
//!     .unwrap();
//! ```
//!
//! Installer owns app and Installer-installed plugin records; Station writes
//! only the `local-plugin` record created by its Add plugin flow, through the
//! same API. Activation (`plugins.enabled`, Suite apps switches) is never
//! stored here and Installer never touches it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::{Context, bail};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::config;

/// The package-registry schema this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;

/// The longest package-id slug, in ASCII bytes.
const MAX_ID_LEN: usize = 40;

/// The reserved first-party plugin id, which is not a local-plugin package.
const RESERVED_LOCAL_PLUGIN_ID: &str = "pomodoro";

const SLUG_RULE: &str = "id must be a lowercase slug (a-z, 0-9, single hyphens), \
    no leading or trailing hyphen, at most 40 characters";

/// The kind of a package: an application or a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageKind {
    App,
    Plugin,
}

impl PackageKind {
    /// Both kinds, in their canonical order.
    pub const ALL: [Self; 2] = [Self::App, Self::Plugin];

    /// The canonical spelling used in ids and JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::App => "app",
            Self::Plugin => "plugin",
        }
    }

    /// Parse the canonical kind spelling; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "app" => Some(Self::App),
            "plugin" => Some(Self::Plugin),
            _ => None,
        }
    }
}

/// A string that is not a canonical package id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidPackageId {
    input: String,
    reason: &'static str,
}

impl InvalidPackageId {
    fn new(input: impl Into<String>, reason: &'static str) -> Self {
        Self {
            input: input.into(),
            reason,
        }
    }

    /// The text that failed to parse.
    pub fn input(&self) -> &str {
        &self.input
    }

    /// Why the text is not a canonical package id.
    pub fn reason(&self) -> &str {
        self.reason
    }
}

impl fmt::Display for InvalidPackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid package id {:?}: {}", self.input, self.reason)
    }
}

impl std::error::Error for InvalidPackageId {}

/// A canonical package identity, `kind:id`.
///
/// The id part is a lowercase ASCII slug using the plugin-id rules. Parse
/// untrusted text with [`PackageId::parse`] (or `str::parse`); the constructors
/// validate the slug as well.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageId {
    kind: PackageKind,
    name: String,
}

impl PackageId {
    /// Build an id from a kind and an already bare slug.
    pub fn new(kind: PackageKind, name: &str) -> Result<Self, InvalidPackageId> {
        validate_slug(name)
            .map_err(|_| InvalidPackageId::new(format!("{}:{name}", kind.as_str()), SLUG_RULE))?;
        Ok(Self {
            kind,
            name: name.to_string(),
        })
    }

    /// Parse canonical `kind:id` text.
    pub fn parse(text: &str) -> Result<Self, InvalidPackageId> {
        let Some((kind_text, name)) = text.split_once(':') else {
            return Err(InvalidPackageId::new(
                text,
                "expected `app:<id>` or `plugin:<id>`",
            ));
        };
        let Some(kind) = PackageKind::parse(kind_text) else {
            return Err(InvalidPackageId::new(
                text,
                "kind must be `app` or `plugin`",
            ));
        };
        Self::new(kind, name).map_err(|_| InvalidPackageId::new(text, SLUG_RULE))
    }

    /// Build an `app:<slug>` id.
    pub fn app(name: &str) -> Result<Self, InvalidPackageId> {
        Self::new(PackageKind::App, name)
    }

    /// Build a `plugin:<slug>` id.
    pub fn plugin(name: &str) -> Result<Self, InvalidPackageId> {
        Self::new(PackageKind::Plugin, name)
    }

    /// The id's kind.
    pub fn kind(&self) -> PackageKind {
        self.kind
    }

    /// The bare slug without the kind prefix.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Display for PackageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind.as_str(), self.name)
    }
}

impl FromStr for PackageId {
    type Err = InvalidPackageId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl Serialize for PackageId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PackageId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

fn validate_slug(name: &str) -> Result<(), ()> {
    if name.is_empty()
        || name.len() > MAX_ID_LEN
        || name.starts_with('-')
        || name.ends_with('-')
        || name.contains("--")
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(());
    }
    Ok(())
}

/// The kind of a package source, matching the CLI's `--source` names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceKind {
    Channel,
    Suite,
    LocalBuild,
    LocalPlugin,
}

impl SourceKind {
    /// All source kinds in their canonical order.
    pub const ALL: [Self; 4] = [
        Self::Channel,
        Self::Suite,
        Self::LocalBuild,
        Self::LocalPlugin,
    ];

    /// The canonical spelling used in JSON and on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Suite => "suite",
            Self::LocalBuild => "local-build",
            Self::LocalPlugin => "local-plugin",
        }
    }

    /// Parse the canonical source spelling; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "channel" => Some(Self::Channel),
            "suite" => Some(Self::Suite),
            "local-build" => Some(Self::LocalBuild),
            "local-plugin" => Some(Self::LocalPlugin),
            _ => None,
        }
    }
}

/// Where a package was installed from, and where it can be reinstalled from.
///
/// JSON is internally tagged with `kind`: `channel` carries `channel`,
/// `suite` carries `bundle`, `local-build` carries `payload_root`, and
/// `local-plugin` carries `folder`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum PackageSource {
    /// A configured channel manifest, identified by channel name.
    Channel { channel: String },
    /// An extracted combined suite bundle directory.
    Suite { bundle: PathBuf },
    /// A suite checkout's staged payload root, e.g. `dist/linux-x64/<app>` or
    /// `dist/linux-x64/plugins/<id>/<payload>` (apps or built plugins).
    LocalBuild { payload_root: PathBuf },
    /// A user's local plugin source folder.
    LocalPlugin { folder: PathBuf },
}

impl PackageSource {
    /// The source kind tag.
    pub fn kind(&self) -> SourceKind {
        match self {
            Self::Channel { .. } => SourceKind::Channel,
            Self::Suite { .. } => SourceKind::Suite,
            Self::LocalBuild { .. } => SourceKind::LocalBuild,
            Self::LocalPlugin { .. } => SourceKind::LocalPlugin,
        }
    }

    /// Whether this source records a local folder/payload that can outlive the
    /// installed record (`local-build` or `local-plugin`).
    pub fn is_local(&self) -> bool {
        matches!(self, Self::LocalBuild { .. } | Self::LocalPlugin { .. })
    }

    /// Whether this source can install a package of `kind`.
    ///
    /// `channel`, `suite` and `local-build` install both kinds; `local-plugin`
    /// installs only plugins (native library packages come from builds,
    /// channels or bundles through `local-build` or those sources).
    pub fn supports(&self, kind: PackageKind) -> bool {
        matches!(
            self,
            Self::Channel { .. } | Self::Suite { .. } | Self::LocalBuild { .. }
        ) || (kind == PackageKind::Plugin && matches!(self, Self::LocalPlugin { .. }))
    }

    /// Check that the source has the detail its kind needs (a channel name or
    /// a non-empty path).
    pub fn validate(&self) -> anyhow::Result<()> {
        match self {
            Self::Channel { channel } => {
                if channel.trim().is_empty() {
                    bail!("a channel source needs a channel name");
                }
            }
            Self::Suite { bundle } => {
                if bundle.as_os_str().is_empty() {
                    bail!("a suite source needs a bundle path");
                }
            }
            Self::LocalBuild { payload_root } => {
                if payload_root.as_os_str().is_empty() {
                    bail!("a local-build source needs a payload root");
                }
            }
            Self::LocalPlugin { folder } => {
                if folder.as_os_str().is_empty() {
                    bail!("a local-plugin source needs a plugin folder");
                }
            }
        }
        Ok(())
    }

    /// Check that the source is well formed and can install `kind`.
    pub fn validate_for(&self, kind: PackageKind) -> anyhow::Result<()> {
        if !self.supports(kind) {
            bail!(
                "source `{}` cannot install {} packages",
                self.kind().as_str(),
                kind.as_str()
            );
        }
        self.validate()
    }
}

/// One package's registry record.
///
/// The installed state is explicit; activation is not part of this record.
/// A local source's folder/payload is in `source`, and is also retained in
/// [`PackagesFile::local_sources`] so it survives removing the record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageRecord {
    /// Canonical `kind:id`.
    pub id: PackageId,
    /// The package kind; must agree with `id.kind()`.
    pub kind: PackageKind,
    /// Display name.
    pub name: String,
    /// Installed version string.
    pub version: String,
    /// Platform this record was installed for, e.g. `linux-x64`.
    pub platform: String,
    /// Where it came from and can be reinstalled from.
    pub source: PackageSource,
    /// Whether the package is installed on this machine.
    pub installed: bool,
    /// Files owned by this package (absolute paths).
    #[serde(default)]
    pub files: Vec<PathBuf>,
    /// The app executable, when the package has one.
    #[serde(default)]
    pub executable: Option<PathBuf>,
    /// The installed plugin folder, when the package is a plugin.
    #[serde(default)]
    pub install_dir: Option<PathBuf>,
    /// Canonical package ids this package requires.
    #[serde(default)]
    pub requires: Vec<PackageId>,
}

impl PackageRecord {
    /// A new installed record with no files or requirements yet.
    ///
    /// Callers record a package after its files are in place, so the record
    /// starts with `installed: true`; the public field still lets a caller
    /// represent a not-installed record.
    pub fn new(
        id: PackageId,
        name: impl Into<String>,
        version: impl Into<String>,
        platform: impl Into<String>,
        source: PackageSource,
    ) -> Self {
        Self {
            kind: id.kind(),
            id,
            name: name.into(),
            version: version.into(),
            platform: platform.into(),
            source,
            installed: true,
            files: Vec::new(),
            executable: None,
            install_dir: None,
            requires: Vec::new(),
        }
    }

    /// The reinstallable local source of this record, when it came from a
    /// local-build payload or a local plugin folder.
    pub fn local_source(&self) -> Option<&PackageSource> {
        self.source.is_local().then_some(&self.source)
    }

    /// Check that the id, kind, required fields, source and requirements agree.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.kind != self.id.kind() {
            bail!(
                "package `{}` has kind `{}` but its id names a {}",
                self.id,
                self.kind.as_str(),
                self.id.kind().as_str()
            );
        }
        if self.name.trim().is_empty() {
            bail!("package `{}` has no name", self.id);
        }
        if self.version.trim().is_empty() {
            bail!("package `{}` has no version", self.id);
        }
        if self.platform.trim().is_empty() {
            bail!("package `{}` has no platform", self.id);
        }
        self.source
            .validate_for(self.kind)
            .with_context(|| format!("package `{}` source", self.id))?;
        reject_local_plugin_source_for_first_party(&self.id, &self.source)?;
        let mut seen = BTreeSet::new();
        for requirement in &self.requires {
            if requirement == &self.id {
                bail!("package `{}` requires itself", self.id);
            }
            if !seen.insert(requirement) {
                bail!(
                    "package `{}` lists `{requirement}` more than once in requires",
                    self.id
                );
            }
        }
        Ok(())
    }
}

/// The on-disk `packages.json` body, without its `schema_version` key (the
/// registry handles the version around this type).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagesFile {
    /// Package records keyed by canonical id.
    #[serde(default)]
    pub packages: BTreeMap<PackageId, PackageRecord>,
    /// Known local sources keyed by canonical id, retained independently of
    /// the installed records.
    #[serde(default)]
    pub local_sources: BTreeMap<PackageId, PackageSource>,
}

impl PackagesFile {
    /// Every installed record, in canonical id order.
    pub fn installed_packages(&self) -> impl Iterator<Item = &PackageRecord> + '_ {
        self.packages.values().filter(|record| record.installed)
    }

    /// The installed record for `id`, or `None` when absent or not installed.
    pub fn installed(&self, id: &PackageId) -> Option<&PackageRecord> {
        self.packages.get(id).filter(|record| record.installed)
    }

    /// The record for `id`, installed or not.
    pub fn record(&self, id: &PackageId) -> Option<&PackageRecord> {
        self.packages.get(id)
    }

    /// The known local source for `id`, installed or not.
    pub fn known_local_source(&self, id: &PackageId) -> Option<&PackageSource> {
        self.local_sources.get(id)
    }

    /// Every known local source, in canonical id order.
    pub fn known_local_sources(&self) -> impl Iterator<Item = (&PackageId, &PackageSource)> + '_ {
        self.local_sources.iter()
    }

    /// Insert or replace a record, returning the record it replaced.
    ///
    /// The record is validated first. A local source is also recorded in
    /// `local_sources`, so an installed local package stays reinstallable
    /// after [`remove`](Self::remove) drops its record. Existing local sources
    /// are never dropped by an insert; remove one explicitly with
    /// [`remove_local_source`](Self::remove_local_source).
    pub fn insert(&mut self, record: PackageRecord) -> anyhow::Result<Option<PackageRecord>> {
        record.validate()?;
        if record.source.is_local() {
            self.local_sources
                .insert(record.id.clone(), record.source.clone());
        }
        Ok(self.packages.insert(record.id.clone(), record))
    }

    /// Remove the installed record for `id`, leaving known local sources and
    /// the package's files alone.
    pub fn remove(&mut self, id: &PackageId) -> Option<PackageRecord> {
        self.packages.remove(id)
    }

    /// Record or replace a known local source for `id`.
    ///
    /// The source must be `local-build` or `local-plugin`, carry its path, and
    /// be compatible with the id's kind. This works without an installed
    /// record, which is how a local plugin stays known while it is off.
    pub fn set_local_source(
        &mut self,
        id: &PackageId,
        source: PackageSource,
    ) -> anyhow::Result<()> {
        if !source.is_local() {
            bail!(
                "source `{}` for `{id}` is not a local source",
                source.kind().as_str()
            );
        }
        source
            .validate_for(id.kind())
            .with_context(|| format!("known local source for `{id}`"))?;
        reject_local_plugin_source_for_first_party(id, &source)?;
        self.local_sources.insert(id.clone(), source);
        Ok(())
    }

    /// Remove a known local source without touching any installed record.
    ///
    /// A record whose source still names this local source breaks the
    /// package/local-source invariant; remove or re-source that record first,
    /// or validation will reject the next save.
    pub fn remove_local_source(&mut self, id: &PackageId) -> Option<PackageSource> {
        self.local_sources.remove(id)
    }

    /// Check every map key, record and local source in the document.
    pub fn validate(&self) -> anyhow::Result<()> {
        for (id, record) in &self.packages {
            if id != &record.id {
                bail!("package record `{}` is filed under `{id}`", record.id);
            }
            record.validate()?;
            if record.source.is_local() {
                match self.local_sources.get(id) {
                    Some(known) if known == &record.source => {}
                    Some(_) => bail!(
                        "package `{}` local source does not match its known local source entry",
                        record.id
                    ),
                    None => bail!(
                        "package `{}` uses a local source with no known local source entry",
                        record.id
                    ),
                }
            }
        }
        for (id, source) in &self.local_sources {
            if !source.is_local() {
                bail!(
                    "known source for `{id}` is `{}`, not a local source",
                    source.kind().as_str()
                );
            }
            source
                .validate_for(id.kind)
                .with_context(|| format!("known local source for `{id}`"))?;
            reject_local_plugin_source_for_first_party(id, source)?;
        }
        Ok(())
    }
}

/// Reject a local-plugin source for the first-party `plugin:pomodoro` package.
///
/// `plugin:pomodoro` is delivered by channel or suite sources; a local
/// `pomodoro` folder is reserved for local plugin manifests, not registry
/// packages of that id. References to the id (for example in `requires`) stay
/// valid.
fn reject_local_plugin_source_for_first_party(
    id: &PackageId,
    source: &PackageSource,
) -> anyhow::Result<()> {
    if id.kind() == PackageKind::Plugin
        && id.name() == RESERVED_LOCAL_PLUGIN_ID
        && matches!(source, PackageSource::LocalPlugin { .. })
    {
        bail!("`{id}` is the first-party plugin and cannot use a `local-plugin` source");
    }
    Ok(())
}

/// The user's package registry file, `~/.warp/packages.json`.
pub fn file() -> PathBuf {
    crate::paths::suite_root().join("packages.json")
}

/// A handle to one package-registry file.
///
/// Use [`PackageRegistry::open`] for `~/.warp/packages.json`, or
/// [`PackageRegistry::at`] for a specific path (tests and tools). Reads return
/// a typed [`PackagesFile`]; every write is a complete, validated document
/// replaced under the registry's sidecar lock.
#[derive(Clone, Debug)]
pub struct PackageRegistry {
    path: PathBuf,
}

impl PackageRegistry {
    /// A registry handle at an explicit path.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The user's registry, `~/.warp/packages.json`.
    pub fn open() -> Self {
        Self::at(file())
    }

    /// The file this handle reads and writes.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Load and validate the registry. A missing file is the empty document;
    /// corrupt JSON, an unsupported schema version or an invalid record is an
    /// error, and nothing is written.
    pub fn load(&self) -> anyhow::Result<PackagesFile> {
        let document = self.read_document()?;
        self.parse_document(document.as_ref())
    }

    /// Validate `file` and write it as the complete registry. Refuses to
    /// overwrite an unreadable, invalid or foreign-version document (only a
    /// missing file is replaced fresh).
    pub fn save(&self, file: &PackagesFile) -> anyhow::Result<()> {
        with_registry_lock(&self.path, || {
            file.validate()
                .with_context(|| format!("validate package registry {}", self.path.display()))?;
            let current = self.read_document()?;
            let _ = self.parse_document(current.as_ref())?;
            self.write_locked(file, current.as_ref())
        })
    }

    /// Run load, mutation, validation and save as one locked transaction.
    ///
    /// The closure receives the loaded document. If it returns an error, or
    /// the resulting document does not validate, nothing is written and the
    /// previous file is left untouched. Returns the saved document.
    pub fn update(
        &self,
        mutate: impl FnOnce(&mut PackagesFile) -> anyhow::Result<()>,
    ) -> anyhow::Result<PackagesFile> {
        with_registry_lock(&self.path, || {
            let current = self.read_document()?;
            let mut file = self.parse_document(current.as_ref())?;
            mutate(&mut file)?;
            self.write_locked(&file, current.as_ref())?;
            Ok(file)
        })
    }

    /// Read the current JSON body without its `schema_version`, after checking
    /// this registry's own [`SCHEMA_VERSION`]. `None` means the file does not
    /// exist.
    fn read_document(&self) -> anyhow::Result<Option<Map<String, Value>>> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(anyhow::Error::new(err)
                    .context(format!("read package registry {}", self.path.display())));
            }
        };
        let document = parse_versioned_document(&text, SCHEMA_VERSION)
            .with_context(|| format!("read package registry {}", self.path.display()))?;
        Ok(Some(document))
    }

    fn parse_document(
        &self,
        document: Option<&Map<String, Value>>,
    ) -> anyhow::Result<PackagesFile> {
        let Some(document) = document else {
            return Ok(PackagesFile::default());
        };
        let file: PackagesFile = serde_json::from_value(Value::Object(document.clone()))
            .with_context(|| format!("parse package registry {}", self.path.display()))?;
        file.validate()
            .with_context(|| format!("validate package registry {}", self.path.display()))?;
        Ok(file)
    }

    fn write_locked(
        &self,
        file: &PackagesFile,
        current: Option<&Map<String, Value>>,
    ) -> anyhow::Result<()> {
        file.validate()
            .with_context(|| format!("validate package registry {}", self.path.display()))?;
        let mut value = serde_json::to_value(file).context("encode package registry")?;
        let Some(object) = value.as_object_mut() else {
            bail!("a package registry document must be a JSON object");
        };
        if let Some(current) = current {
            carry_unknown_registry(current, object);
        }
        object.insert(config::VERSION_KEY.to_string(), Value::from(SCHEMA_VERSION));
        let text = serde_json::to_string_pretty(&value).context("encode package registry")?;
        crate::io::write_atomically(&self.path, &text)
            .with_context(|| format!("write package registry {}", self.path.display()))?;
        Ok(())
    }
}

/// Run `write` under the registry's sidecar lock, `<file>.lock`: the same
/// naming and best-effort file lock the config stores use. The atomic replace
/// protects readers; this lock serializes whole-document writers.
fn with_registry_lock<T>(path: &Path, write: impl FnOnce() -> T) -> T {
    let lock_path = match path.file_name() {
        Some(name) => {
            let mut name = name.to_os_string();
            name.push(".lock");
            path.with_file_name(name)
        }
        None => path.with_extension("lock"),
    };
    if let Some(parent) = lock_path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .ok();
    if let Some(lock) = &lock {
        let _ = lock.lock();
    }
    let out = write();
    if let Some(lock) = &lock {
        let _ = lock.unlock();
    }
    out
}

/// Parse one registry document at `supported` schema version, removing the
/// reserved version key. The package registry owns its fixed version, so it
/// checks that version here with the same corrupt, unversioned, older and
/// newer behavior as the config stores.
fn parse_versioned_document(
    text: &str,
    supported: u32,
) -> Result<Map<String, Value>, config::Error> {
    let mut value: Value = serde_json::from_str(text)?;
    let object = value.as_object_mut().ok_or(config::Error::NotAnObject)?;
    let found = match object.remove(config::VERSION_KEY) {
        Some(version) => version.as_u64().ok_or(config::Error::Unversioned)?,
        None => 0,
    };
    if found == 0 {
        return Err(config::Error::Unversioned);
    }
    if found > u64::from(supported) {
        return Err(config::Error::Newer { found, supported });
    }
    if found < u64::from(supported) {
        return Err(config::Error::Older { found, supported });
    }
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(config::Error::NotAnObject),
    }
}

/// Carry unknown fields from the current document into its replacement while
/// keeping every live value and letting a removed record stay removed.
///
/// The config store's generic merge walks the *current* document and inserts
/// every missing key, which is right for schema sections but wrong for the
/// `packages`/`local_sources` maps: a deleted record would be resurrected as
/// though it were a newer build's field. Here only entries present in the
/// replacement are merged; an entry the live build removed stays gone.
fn carry_unknown_registry(current: &Map<String, Value>, next: &mut Map<String, Value>) {
    for (key, old) in current {
        if key == config::VERSION_KEY {
            continue;
        }
        match key.as_str() {
            "packages" => {
                if let (Some(old_entries), Some(new_entries)) = (
                    old.as_object(),
                    next.get_mut("packages").and_then(Value::as_object_mut),
                ) {
                    carry_unknown_entries(old_entries, new_entries, carry_unknown_record);
                }
            }
            "local_sources" => {
                if let (Some(old_entries), Some(new_entries)) = (
                    old.as_object(),
                    next.get_mut("local_sources").and_then(Value::as_object_mut),
                ) {
                    carry_unknown_entries(old_entries, new_entries, carry_unknown_object);
                }
            }
            _ => {
                if !next.contains_key(key) {
                    next.insert(key.clone(), old.clone());
                }
            }
        }
    }
}

fn carry_unknown_entries(
    current: &Map<String, Value>,
    next: &mut Map<String, Value>,
    merge: impl Fn(&Map<String, Value>, &mut Map<String, Value>),
) {
    for (id, old) in current {
        let Some(new) = next.get_mut(id) else {
            // The live build removed this entry; do not bring it back.
            continue;
        };
        if let (Some(old), Some(new)) = (old.as_object(), new.as_object_mut()) {
            merge(old, new);
        }
    }
}

fn carry_unknown_record(current: &Map<String, Value>, next: &mut Map<String, Value>) {
    carry_unknown_object(current, next);
    if let (Some(old_source), Some(new_source)) = (
        current.get("source").and_then(Value::as_object),
        next.get_mut("source").and_then(Value::as_object_mut),
    ) {
        carry_unknown_object(old_source, new_source);
    }
}

fn carry_unknown_object(current: &Map<String, Value>, next: &mut Map<String, Value>) {
    for (key, value) in current {
        if !next.contains_key(key) {
            next.insert(key.clone(), value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn id(text: &str) -> PackageId {
        PackageId::parse(text).expect("canonical package id")
    }

    fn app(id_text: &str) -> PackageRecord {
        let id = id(id_text);
        let mut record = PackageRecord::new(
            id.clone(),
            "Warp Notes",
            "1.2.0",
            "linux-x64",
            PackageSource::Channel {
                channel: "stable".into(),
            },
        );
        record.files = vec![PathBuf::from("/tmp/owned").join(id.name())];
        record.executable = Some(PathBuf::from("/tmp/owned").join(id.name()).join(id.name()));
        record
    }

    fn local_plugin(id_text: &str, folder: &Path) -> PackageRecord {
        let id = id(id_text);
        let mut record = PackageRecord::new(
            id,
            "Focus Timer",
            "0.1.0",
            "linux-x64",
            PackageSource::LocalPlugin {
                folder: folder.to_path_buf(),
            },
        );
        record.install_dir = Some(folder.join("installed"));
        record.files = vec![folder.join("installed").join("plugin.json")];
        record
    }

    fn registry(dir: &tempfile::TempDir) -> PackageRegistry {
        PackageRegistry::at(dir.path().join("packages.json"))
    }

    fn registry_file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("packages.json")
    }

    fn saved_json(path: &Path) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(path).expect("read registry")).expect("json")
    }

    fn write_value(path: &Path, value: &serde_json::Value) {
        fs::write(
            path,
            serde_json::to_string_pretty(value).expect("encode json"),
        )
        .expect("write registry");
    }

    fn tmp_leftovers(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                name.ends_with(".tmp").then_some(name)
            })
            .collect()
    }

    #[test]
    fn canonical_ids_parse_and_format_as_kind_colon_slug() {
        let app = id("app:warp-notes");
        assert_eq!(app.kind(), PackageKind::App);
        assert_eq!(app.name(), "warp-notes");
        assert_eq!(app.to_string(), "app:warp-notes");
        assert_eq!("app:warp-notes".parse::<PackageId>().unwrap(), app);
        assert_eq!(PackageId::app("demo").unwrap(), id("app:demo"));

        // The reserved `pomodoro` rule belongs to local plugin manifests, not
        // to registry references, so the first-party plugin id stays valid.
        let pomodoro = PackageId::plugin("pomodoro").unwrap();
        assert_eq!(pomodoro, id("plugin:pomodoro"));
        assert_eq!(pomodoro.kind(), PackageKind::Plugin);
        assert_eq!(
            serde_json::to_string(&pomodoro).unwrap(),
            "\"plugin:pomodoro\""
        );
        assert_eq!(
            serde_json::from_str::<PackageId>("\"plugin:pomodoro\"").unwrap(),
            pomodoro
        );
    }

    #[test]
    fn ids_accept_lowercase_slugs_up_to_forty_characters() {
        for text in [
            "app:a",
            "app:warp-notes",
            "app:warp-notes-2",
            "plugin:focus-timer-2",
        ] {
            assert!(PackageId::parse(text).is_ok(), "{text}");
        }

        let longest = format!("app:{}", "a".repeat(40));
        assert!(PackageId::parse(&longest).is_ok());
        let too_long = format!("app:{}", "a".repeat(41));
        let err = PackageId::parse(&too_long).unwrap_err();
        assert!(err.to_string().contains("40"), "{err}");
    }

    #[test]
    fn ids_reject_missing_kinds_and_malformed_shapes() {
        for text in [
            "",
            "warp-notes",
            "app",
            "app:",
            ":warp-notes",
            "other:warp-notes",
            "app:a:b",
            "App:warp-notes",
        ] {
            let err = PackageId::parse(text).unwrap_err();
            assert!(err.to_string().contains("package id"), "{text}: {err}");
            assert_eq!(err.input(), text);
        }
    }

    #[test]
    fn ids_reject_slugs_that_break_the_plugin_id_rules() {
        for text in [
            "app:Warp-Notes",
            "app:warp_notes",
            "app:warp.notes",
            "app:-warp",
            "app:warp-",
            "app:warp--notes",
            "app:warp notes",
            "app:warp/notes",
        ] {
            assert!(PackageId::parse(text).is_err(), "{text}");
        }

        let err = PackageId::parse("app:Warp").unwrap_err();
        assert!(err.to_string().contains("lowercase slug"), "{err}");
    }

    #[test]
    fn package_kinds_name_and_parse_their_canonical_spellings() {
        assert_eq!(PackageKind::ALL, [PackageKind::App, PackageKind::Plugin]);
        assert_eq!(PackageKind::App.as_str(), "app");
        assert_eq!(PackageKind::Plugin.as_str(), "plugin");
        assert_eq!(PackageKind::parse("app"), Some(PackageKind::App));
        assert_eq!(PackageKind::parse("plugin"), Some(PackageKind::Plugin));
        assert_eq!(PackageKind::parse("APP"), None);
        assert_eq!(PackageKind::parse("other"), None);
        assert_eq!(
            serde_json::to_string(&PackageKind::Plugin).unwrap(),
            "\"plugin\""
        );
        assert_eq!(
            serde_json::from_str::<PackageKind>("\"app\"").unwrap(),
            PackageKind::App
        );
        assert!(serde_json::from_str::<PackageKind>("\"other\"").is_err());
    }

    #[test]
    fn source_kinds_name_and_parse_their_canonical_spellings() {
        assert_eq!(
            SourceKind::ALL,
            [
                SourceKind::Channel,
                SourceKind::Suite,
                SourceKind::LocalBuild,
                SourceKind::LocalPlugin,
            ]
        );
        assert_eq!(SourceKind::Channel.as_str(), "channel");
        assert_eq!(SourceKind::Suite.as_str(), "suite");
        assert_eq!(SourceKind::LocalBuild.as_str(), "local-build");
        assert_eq!(SourceKind::LocalPlugin.as_str(), "local-plugin");
        for kind in SourceKind::ALL {
            assert_eq!(SourceKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(SourceKind::parse("local"), None);
        assert_eq!(SourceKind::parse("market"), None);
        assert_eq!(
            serde_json::to_string(&SourceKind::LocalBuild).unwrap(),
            "\"local-build\""
        );
    }

    #[test]
    fn sources_round_trip_with_their_kind_tag_and_details() {
        let cases = [
            (
                PackageSource::Channel {
                    channel: "stable".into(),
                },
                json!({"kind": "channel", "channel": "stable"}),
            ),
            (
                PackageSource::Suite {
                    bundle: PathBuf::from("bundle"),
                },
                json!({"kind": "suite", "bundle": "bundle"}),
            ),
            (
                PackageSource::LocalBuild {
                    payload_root: PathBuf::from("payload"),
                },
                json!({"kind": "local-build", "payload_root": "payload"}),
            ),
            (
                PackageSource::LocalPlugin {
                    folder: PathBuf::from("plugin-folder"),
                },
                json!({"kind": "local-plugin", "folder": "plugin-folder"}),
            ),
        ];
        for (source, expected) in cases {
            let value = serde_json::to_value(&source).unwrap();
            assert_eq!(value, expected);
            assert_eq!(
                serde_json::from_value::<PackageSource>(value).unwrap(),
                source
            );
        }

        let err =
            serde_json::from_value::<PackageSource>(json!({"kind": "market", "channel": "stable"}))
                .unwrap_err();
        assert!(err.to_string().contains("market"), "{err}");
    }

    #[test]
    fn sources_only_install_their_allowed_package_kinds() {
        let channel = PackageSource::Channel {
            channel: "stable".into(),
        };
        assert!(channel.supports(PackageKind::App));
        assert!(channel.supports(PackageKind::Plugin));
        assert!(channel.validate_for(PackageKind::Plugin).is_ok());
        assert_eq!(channel.kind(), SourceKind::Channel);
        assert!(!channel.is_local());

        let suite = PackageSource::Suite {
            bundle: "bundle".into(),
        };
        assert!(suite.supports(PackageKind::App));
        assert!(suite.supports(PackageKind::Plugin));
        assert_eq!(suite.kind(), SourceKind::Suite);
        assert!(!suite.is_local());

        let local_build = PackageSource::LocalBuild {
            payload_root: "payload".into(),
        };
        assert!(local_build.supports(PackageKind::App));
        assert!(local_build.supports(PackageKind::Plugin));
        assert!(local_build.validate_for(PackageKind::App).is_ok());
        assert!(local_build.validate_for(PackageKind::Plugin).is_ok());
        assert!(local_build.is_local());
        assert_eq!(local_build.kind(), SourceKind::LocalBuild);

        let local_plugin = PackageSource::LocalPlugin {
            folder: "folder".into(),
        };
        assert!(local_plugin.supports(PackageKind::Plugin));
        assert!(!local_plugin.supports(PackageKind::App));
        assert!(local_plugin.validate_for(PackageKind::Plugin).is_ok());
        assert!(local_plugin.validate_for(PackageKind::App).is_err());
        assert!(local_plugin.is_local());
        assert_eq!(local_plugin.kind(), SourceKind::LocalPlugin);
    }

    #[test]
    fn empty_source_details_are_rejected() {
        assert!(
            PackageSource::Channel {
                channel: String::new()
            }
            .validate()
            .is_err()
        );
        assert!(
            PackageSource::Channel {
                channel: "  ".into()
            }
            .validate()
            .is_err()
        );
        assert!(
            PackageSource::Suite {
                bundle: PathBuf::new()
            }
            .validate()
            .is_err()
        );
        assert!(
            PackageSource::LocalBuild {
                payload_root: PathBuf::new()
            }
            .validate()
            .is_err()
        );
        assert!(
            PackageSource::LocalPlugin {
                folder: PathBuf::new()
            }
            .validate()
            .is_err()
        );
        assert!(
            PackageSource::Channel {
                channel: "stable".into()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn a_missing_registry_is_the_empty_current_registry() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let loaded = registry.load().unwrap();
        assert_eq!(loaded, PackagesFile::default());
        assert!(loaded.installed_packages().next().is_none());
        assert!(loaded.known_local_sources().next().is_none());
        assert!(
            !registry_file(&dir).exists(),
            "loading must not create the registry"
        );
    }

    #[test]
    fn records_round_trip_through_the_registry_file() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let folder = dir.path().join("plugins").join("focus-timer");
        let notes = app("app:warp-notes");
        let mut plugin = local_plugin("plugin:focus-timer", &folder);
        plugin.requires = vec![id("app:warp-notes")];

        let mut file = PackagesFile::default();
        file.insert(notes.clone()).unwrap();
        file.insert(plugin.clone()).unwrap();
        registry.save(&file).unwrap();

        let loaded = registry.load().unwrap();
        assert_eq!(loaded, file);
        assert_eq!(loaded.installed(&id("app:warp-notes")), Some(&notes));
        assert_eq!(loaded.installed(&id("plugin:focus-timer")), Some(&plugin));
        assert_eq!(
            loaded.known_local_source(&id("plugin:focus-timer")),
            Some(&plugin.source)
        );

        let saved = saved_json(&registry_file(&dir));
        assert_eq!(saved["schema_version"].as_u64(), Some(1));
        let plugin_json = &saved["packages"]["plugin:focus-timer"];
        assert_eq!(plugin_json["id"].as_str(), Some("plugin:focus-timer"));
        assert_eq!(plugin_json["kind"].as_str(), Some("plugin"));
        assert_eq!(plugin_json["name"].as_str(), Some("Focus Timer"));
        assert_eq!(plugin_json["version"].as_str(), Some("0.1.0"));
        assert_eq!(plugin_json["platform"].as_str(), Some("linux-x64"));
        assert_eq!(plugin_json["installed"].as_bool(), Some(true));
        assert_eq!(plugin_json["source"]["kind"].as_str(), Some("local-plugin"));
        let folder_text = folder.to_string_lossy().into_owned();
        assert_eq!(
            plugin_json["source"]["folder"].as_str(),
            Some(folder_text.as_str())
        );
        let install_dir = plugin
            .install_dir
            .as_ref()
            .expect("plugin install dir")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            plugin_json["install_dir"].as_str(),
            Some(install_dir.as_str())
        );
        assert_eq!(plugin_json["requires"][0].as_str(), Some("app:warp-notes"));
        assert_eq!(
            saved["local_sources"]["plugin:focus-timer"]["kind"].as_str(),
            Some("local-plugin")
        );
        assert!(saved["local_sources"].get("app:warp-notes").is_none());
    }

    #[test]
    fn saved_records_have_exactly_the_contract_fields_and_no_activation() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let folder = dir.path().join("local-plugin");
        let mut file = PackagesFile::default();
        file.insert(local_plugin("plugin:focus-timer", &folder))
            .unwrap();
        registry.save(&file).unwrap();

        let saved = saved_json(&registry_file(&dir));
        let record = saved["packages"]["plugin:focus-timer"]
            .as_object()
            .expect("record object");
        let mut keys: Vec<&str> = record.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "executable",
                "files",
                "id",
                "install_dir",
                "installed",
                "kind",
                "name",
                "platform",
                "requires",
                "source",
                "version",
            ]
        );
        for forbidden in ["enabled", "active", "activation", "disabled"] {
            assert!(
                !record.contains_key(forbidden),
                "a package record must not carry `{forbidden}`: {saved}"
            );
        }
    }

    #[test]
    fn installed_queries_only_return_installed_records() {
        let mut file = PackagesFile::default();
        let mut pending = app("app:warp-notes");
        pending.installed = false;
        file.insert(pending.clone()).unwrap();
        assert_eq!(file.record(&id("app:warp-notes")), Some(&pending));
        assert!(file.installed(&id("app:warp-notes")).is_none());
        assert_eq!(file.installed_packages().count(), 0);

        let installed = app("app:demo");
        file.insert(installed.clone()).unwrap();
        assert_eq!(file.installed(&id("app:demo")), Some(&installed));
        assert_eq!(
            file.installed_packages().collect::<Vec<_>>(),
            vec![&installed]
        );
    }

    #[test]
    fn insert_replaces_an_existing_record() {
        let mut file = PackagesFile::default();
        let first = app("app:warp-notes");
        file.insert(first.clone()).unwrap();
        let mut second = first.clone();
        second.version = "1.3.0".into();
        let previous = file.insert(second.clone()).unwrap();
        assert_eq!(previous, Some(first));
        assert_eq!(file.installed(&id("app:warp-notes")), Some(&second));
        assert_eq!(file.packages.len(), 1);
    }

    #[test]
    fn insert_rejects_invalid_records() {
        let mut file = PackagesFile::default();

        let mut wrong_kind = app("app:warp-notes");
        wrong_kind.kind = PackageKind::Plugin;
        let err = file.insert(wrong_kind).unwrap_err();
        assert!(err.to_string().contains("kind"), "{err}");

        let mut wrong_source = app("app:warp-notes");
        wrong_source.source = PackageSource::LocalPlugin {
            folder: "folder".into(),
        };
        let err = file.insert(wrong_source).unwrap_err();
        assert!(format!("{err:#}").contains("cannot install"), "{err:#}");

        let mut self_required = app("app:warp-notes");
        self_required.requires = vec![id("app:warp-notes")];
        let err = file.insert(self_required).unwrap_err();
        assert!(err.to_string().contains("itself"), "{err}");

        let mut twice = app("app:warp-notes");
        twice.requires = vec![id("app:demo"), id("app:demo")];
        let err = file.insert(twice).unwrap_err();
        assert!(err.to_string().contains("more than once"), "{err}");

        let mut nameless = app("app:warp-notes");
        nameless.name = "  ".into();
        assert!(file.insert(nameless).is_err());

        assert!(file.packages.is_empty());
        assert!(file.local_sources.is_empty());
    }

    #[test]
    fn loading_rejects_records_whose_id_kind_or_source_disagrees() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut base = PackagesFile::default();
        base.insert(app("app:warp-notes")).unwrap();
        registry.save(&base).unwrap();
        let base = saved_json(&path);

        let mut wrong_kind = base.clone();
        wrong_kind["packages"]["app:warp-notes"]["kind"] = json!("plugin");
        write_value(&path, &wrong_kind);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("kind"), "{err}");

        let mut misfiled = base.clone();
        misfiled["packages"]["app:warp-notes"]["id"] = json!("plugin:pomodoro");
        misfiled["packages"]["app:warp-notes"]["kind"] = json!("plugin");
        write_value(&path, &misfiled);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("filed under"), "{err}");

        let mut wrong_source = base.clone();
        wrong_source["packages"]["app:warp-notes"]["source"] =
            json!({"kind": "local-plugin", "folder": "folder"});
        write_value(&path, &wrong_source);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("cannot install"), "{err}");

        let mut nonlocal_source = base.clone();
        nonlocal_source["local_sources"] =
            json!({"plugin:focus-timer": {"kind": "channel", "channel": "stable"}});
        write_value(&path, &nonlocal_source);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("not a local source"), "{err}");

        let mut source_for_wrong_kind = base.clone();
        source_for_wrong_kind["local_sources"] =
            json!({"app:warp-notes": {"kind": "local-plugin", "folder": "folder"}});
        write_value(&path, &source_for_wrong_kind);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("cannot install"), "{err}");
    }

    #[test]
    fn loading_rejects_noncanonical_requires() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut base = PackagesFile::default();
        base.insert(app("app:warp-notes")).unwrap();
        registry.save(&base).unwrap();

        let mut saved = saved_json(&path);
        saved["packages"]["app:warp-notes"]["requires"] = json!(["pomodoro"]);
        write_value(&path, &saved);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("invalid package id"), "{err}");
    }

    #[test]
    fn a_local_record_must_have_a_matching_known_local_source() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let folder = dir.path().join("my-plugin");
        let plugin_id = id("plugin:focus-timer");
        let plugin = local_plugin("plugin:focus-timer", &folder);

        let mut valid = PackagesFile::default();
        valid.insert(plugin).unwrap();
        valid.validate().unwrap();
        let mut document = serde_json::to_value(&valid).unwrap();
        document
            .as_object_mut()
            .unwrap()
            .insert("schema_version".into(), json!(1));

        // A record naming a local source without a known source entry is invalid.
        let mut missing = document.clone();
        missing["local_sources"] = json!({});
        write_value(&path, &missing);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("local source"), "{err}");

        // A known source with a different folder does not match either.
        let mut mismatched = document;
        mismatched["local_sources"]["plugin:focus-timer"]["folder"] = json!("plugins/elsewhere");
        write_value(&path, &mismatched);
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("local source"), "{err}");

        // A known source may still exist without an installed record.
        let mut source_only = PackagesFile::default();
        source_only
            .set_local_source(
                &id("plugin:off-plugin"),
                PackageSource::LocalPlugin {
                    folder: "plugins/off".into(),
                },
            )
            .unwrap();
        source_only.validate().unwrap();
        assert!(source_only.installed_packages().next().is_none());

        // Dropping a source a record still needs is rejected by validation and
        // by a write transaction.
        let mut document = serde_json::to_value(&valid).unwrap();
        document
            .as_object_mut()
            .unwrap()
            .insert("schema_version".into(), json!(1));
        write_value(&path, &document);
        let before = fs::read_to_string(&path).unwrap();
        let result = registry.update(|file| {
            file.remove_local_source(&plugin_id);
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn first_party_pomodoro_plugin_rejects_a_local_plugin_source() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let pomodoro = id("plugin:pomodoro");
        let folder = PathBuf::from("plugins/pomodoro");

        let mut local = PackageRecord::new(
            pomodoro.clone(),
            "Pomodoro",
            "1.0.0",
            "linux-x64",
            PackageSource::LocalPlugin {
                folder: folder.clone(),
            },
        );
        let mut file = PackagesFile::default();
        let err = file.insert(local.clone()).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("first-party"), "{text}");
        assert!(text.contains("local-plugin"), "{text}");
        assert!(file.packages.is_empty());
        assert!(file.local_sources.is_empty());

        let err = file
            .set_local_source(&pomodoro, PackageSource::LocalPlugin { folder })
            .unwrap_err();
        assert!(format!("{err:#}").contains("first-party"), "{err:#}");
        assert!(file.local_sources.is_empty());

        // Channel and suite sources stay valid for the first-party plugin.
        local.source = PackageSource::Channel {
            channel: "stable".into(),
        };
        file.insert(local.clone()).unwrap();
        assert_eq!(file.installed(&pomodoro), Some(&local));
        let mut suite = local.clone();
        suite.source = PackageSource::Suite {
            bundle: "bundle".into(),
        };
        let mut suite_file = PackagesFile::default();
        suite_file.insert(suite.clone()).unwrap();
        assert_eq!(suite_file.installed(&pomodoro), Some(&suite));

        // A requires reference to plugin:pomodoro stays a valid canonical id.
        let mut dependent =
            local_plugin("plugin:focus-timer", &PathBuf::from("plugins/focus-timer"));
        dependent.requires = vec![pomodoro.clone()];
        let mut dependent_file = PackagesFile::default();
        dependent_file.insert(dependent.clone()).unwrap();
        assert_eq!(
            dependent_file.installed(&id("plugin:focus-timer")),
            Some(&dependent)
        );

        // A raw version-1 local_sources entry for plugin:pomodoro is rejected.
        write_value(
            &path,
            &json!({
                "schema_version": 1,
                "packages": {},
                "local_sources": {
                    "plugin:pomodoro": {"kind": "local-plugin", "folder": "plugins/pomodoro"}
                }
            }),
        );
        let err = format!("{:#}", registry.load().unwrap_err());
        assert!(err.contains("first-party"), "{err}");
    }

    #[test]
    fn local_sources_can_be_added_removed_and_are_validated() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let app_id = id("app:warp-notes");
        let plugin_id = id("plugin:focus-timer");
        let local_build = PackageSource::LocalBuild {
            payload_root: "payload".into(),
        };
        let local_plugin = PackageSource::LocalPlugin {
            folder: "plugins/focus-timer".into(),
        };

        let mut file = PackagesFile::default();
        assert!(
            file.set_local_source(
                &app_id,
                PackageSource::Channel {
                    channel: "stable".into()
                }
            )
            .is_err()
        );
        assert!(
            file.set_local_source(&app_id, local_plugin.clone())
                .is_err()
        );
        assert!(file.set_local_source(&app_id, local_build.clone()).is_ok());
        assert!(
            file.set_local_source(&plugin_id, local_plugin.clone())
                .is_ok()
        );
        assert!(
            file.set_local_source(&plugin_id, local_build.clone())
                .is_ok()
        );
        assert!(
            file.set_local_source(&plugin_id, local_plugin.clone())
                .is_ok()
        );
        assert!(
            file.set_local_source(
                &plugin_id,
                PackageSource::LocalPlugin {
                    folder: PathBuf::new()
                }
            )
            .is_err()
        );
        assert!(file.installed_packages().next().is_none());
        assert_eq!(file.known_local_sources().count(), 2);
        assert_eq!(file.known_local_source(&app_id), Some(&local_build));
        assert_eq!(file.known_local_source(&plugin_id), Some(&local_plugin));

        registry.save(&file).unwrap();
        let loaded = registry.load().unwrap();
        assert_eq!(loaded, file);
        assert!(loaded.installed_packages().next().is_none());

        let mut loaded = loaded;
        assert_eq!(loaded.remove_local_source(&app_id), Some(local_build));
        assert!(loaded.known_local_source(&app_id).is_none());
        assert_eq!(loaded.known_local_sources().count(), 1);
        assert_eq!(loaded.known_local_source(&plugin_id), Some(&local_plugin));
    }

    #[test]
    fn inserting_a_local_plugin_registers_its_source() {
        let folder = PathBuf::from("plugins/focus-timer");
        let plugin = local_plugin("plugin:focus-timer", &folder);
        assert_eq!(plugin.local_source(), Some(&plugin.source));

        let mut file = PackagesFile::default();
        file.insert(plugin.clone()).unwrap();
        assert_eq!(
            file.known_local_source(&id("plugin:focus-timer")),
            Some(&plugin.source)
        );
        assert_eq!(file.packages.len(), 1);
    }

    #[test]
    fn removing_an_installed_plugin_keeps_the_known_local_source() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let folder = dir.path().join("my-plugin");
        let plugin_id = id("plugin:focus-timer");
        let plugin = local_plugin("plugin:focus-timer", &folder);

        let mut file = PackagesFile::default();
        file.insert(plugin.clone()).unwrap();
        registry.save(&file).unwrap();

        let removed = registry
            .update(|file| {
                file.remove(&plugin_id);
                Ok(())
            })
            .unwrap();
        assert!(removed.installed(&plugin_id).is_none());
        assert_eq!(removed.known_local_source(&plugin_id), Some(&plugin.source));

        let loaded = registry.load().unwrap();
        assert!(loaded.installed(&plugin_id).is_none());
        assert_eq!(loaded.known_local_source(&plugin_id), Some(&plugin.source));

        // Reinstall from the recorded folder the way the Installer will.
        let recorded = loaded
            .known_local_source(&plugin_id)
            .expect("recorded source")
            .clone();
        let mut reinstalled = PackageRecord::new(
            plugin_id.clone(),
            "Focus Timer",
            "0.1.0",
            "linux-x64",
            recorded,
        );
        reinstalled.install_dir = Some(dir.path().join("installed"));
        reinstalled.files = vec![
            reinstalled
                .install_dir
                .as_ref()
                .expect("install dir")
                .join("plugin.json"),
        ];
        registry
            .update(|file| {
                file.insert(reinstalled.clone())?;
                Ok(())
            })
            .unwrap();
        let loaded = registry.load().unwrap();
        assert_eq!(loaded.installed(&plugin_id), Some(&reinstalled));
        assert_eq!(
            loaded.known_local_source(&plugin_id),
            Some(&reinstalled.source)
        );
    }

    #[test]
    fn removing_a_record_with_unknown_fields_does_not_resurrect_it() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut file = PackagesFile::default();
        file.insert(app("app:warp-notes")).unwrap();
        file.insert(app("app:demo")).unwrap();
        registry.save(&file).unwrap();

        let mut saved = saved_json(&path);
        saved["future_registry_field"] = json!(true);
        saved["packages"]["app:warp-notes"]["future_record_field"] = json!("kept");
        write_value(&path, &saved);

        let updated = registry
            .update(|file| {
                file.remove(&id("app:warp-notes"));
                Ok(())
            })
            .unwrap();
        assert!(updated.installed(&id("app:warp-notes")).is_none());
        assert!(updated.installed(&id("app:demo")).is_some());

        let saved = saved_json(&path);
        assert!(
            saved["packages"].get("app:warp-notes").is_none(),
            "a removed record must not return as an unknown field: {saved}"
        );
        assert!(saved["packages"].get("app:demo").is_some());
        assert_eq!(
            saved["future_registry_field"].as_bool(),
            Some(true),
            "top-level unknown fields still survive"
        );
    }

    #[test]
    fn unknown_fields_are_read_safely_and_carried_through_updates() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut file = PackagesFile::default();
        file.insert(app("app:warp-notes")).unwrap();
        registry.save(&file).unwrap();

        let mut saved = saved_json(&path);
        saved["future_registry_field"] = json!({"keep": true});
        saved["packages"]["app:warp-notes"]["future_record_field"] = json!("kept");
        saved["packages"]["app:warp-notes"]["source"]["future_source_field"] = json!(7);
        write_value(&path, &saved);

        let loaded = registry.load().unwrap();
        assert_eq!(
            loaded
                .installed(&id("app:warp-notes"))
                .expect("record")
                .version,
            "1.2.0",
            "known fields still read past unknown ones"
        );

        let updated = registry
            .update(|file| {
                let notes_id = id("app:warp-notes");
                let mut record = file.installed(&notes_id).expect("record").clone();
                record.version = "1.3.0".into();
                file.insert(record)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            updated
                .installed(&id("app:warp-notes"))
                .expect("record")
                .version,
            "1.3.0"
        );

        let saved = saved_json(&path);
        assert_eq!(saved["future_registry_field"]["keep"].as_bool(), Some(true));
        assert_eq!(
            saved["packages"]["app:warp-notes"]["future_record_field"].as_str(),
            Some("kept")
        );
        assert_eq!(
            saved["packages"]["app:warp-notes"]["source"]["future_source_field"].as_u64(),
            Some(7)
        );
        assert_eq!(
            saved["packages"]["app:warp-notes"]["version"].as_str(),
            Some("1.3.0")
        );
        assert_eq!(saved["schema_version"].as_u64(), Some(1));

        // A whole-document save carries them too.
        registry.save(&updated).unwrap();
        let saved = saved_json(&path);
        assert_eq!(saved["future_registry_field"]["keep"].as_bool(), Some(true));
        assert_eq!(
            saved["packages"]["app:warp-notes"]["future_record_field"].as_str(),
            Some("kept")
        );
    }

    #[test]
    fn unknown_fields_inside_local_sources_are_carried_through_updates() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let folder = dir.path().join("my-plugin");
        let plugin_id = id("plugin:focus-timer");
        let mut file = PackagesFile::default();
        file.insert(local_plugin("plugin:focus-timer", &folder))
            .unwrap();
        registry.save(&file).unwrap();

        let mut saved = saved_json(&path);
        saved["local_sources"]["plugin:focus-timer"]["future_local_field"] = json!({"keep": true});
        saved["packages"]["plugin:focus-timer"]["source"]["future_record_source_field"] = json!(9);
        write_value(&path, &saved);

        let updated = registry
            .update(|file| {
                let mut record = file.installed(&plugin_id).expect("record").clone();
                record.version = "0.2.0".into();
                file.insert(record)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            updated.installed(&plugin_id).expect("record").version,
            "0.2.0"
        );

        let saved = saved_json(&path);
        assert_eq!(
            saved["local_sources"]["plugin:focus-timer"]["future_local_field"]["keep"].as_bool(),
            Some(true)
        );
        assert_eq!(
            saved["local_sources"]["plugin:focus-timer"]["kind"].as_str(),
            Some("local-plugin")
        );
        assert_eq!(
            saved["packages"]["plugin:focus-timer"]["source"]["future_record_source_field"]
                .as_u64(),
            Some(9)
        );
    }

    #[test]
    fn removing_a_local_source_with_unknown_fields_does_not_resurrect_it() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let plugin_id = id("plugin:focus-timer");
        let mut file = PackagesFile::default();
        file.set_local_source(
            &plugin_id,
            PackageSource::LocalPlugin {
                folder: "plugins/focus-timer".into(),
            },
        )
        .unwrap();
        registry.save(&file).unwrap();

        let mut saved = saved_json(&path);
        saved["local_sources"]["plugin:focus-timer"]["future_local_field"] = json!("kept");
        write_value(&path, &saved);

        let updated = registry
            .update(|file| {
                file.remove_local_source(&plugin_id);
                Ok(())
            })
            .unwrap();
        assert!(updated.known_local_source(&plugin_id).is_none());
        assert!(updated.known_local_sources().next().is_none());

        let saved = saved_json(&path);
        assert!(
            saved["local_sources"].get("plugin:focus-timer").is_none(),
            "a removed local source must not return as an unknown field: {saved}"
        );
        assert_eq!(saved["local_sources"], json!({}));
    }

    #[test]
    fn save_refuses_to_overwrite_a_version_one_document_with_an_invalid_record() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut valid = PackagesFile::default();
        valid.insert(app("app:warp-notes")).unwrap();
        registry.save(&valid).unwrap();

        let mut invalid = saved_json(&path);
        invalid["packages"]["app:warp-notes"]["kind"] = json!("plugin");
        write_value(&path, &invalid);
        let original = fs::read_to_string(&path).unwrap();

        let err = registry.save(&valid).unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("validate package registry"), "{text}");
        assert!(text.contains("kind"), "{text}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original,
            "an invalid existing registry is never overwritten"
        );
    }

    #[test]
    fn the_package_registry_owns_its_fixed_schema_version() {
        assert_eq!(SCHEMA_VERSION, 1);

        let parsed =
            parse_versioned_document(r#"{"schema_version": 1, "packages": {}}"#, SCHEMA_VERSION)
                .expect("current document");
        assert!(parsed.contains_key("packages"));
        assert!(
            !parsed.contains_key(config::VERSION_KEY),
            "the version key is removed from the body"
        );

        let newer =
            parse_versioned_document(r#"{"schema_version": 2, "packages": {}}"#, SCHEMA_VERSION)
                .expect_err("newer schema");
        assert!(
            matches!(
                newer,
                config::Error::Newer {
                    found: 2,
                    supported: 1
                }
            ),
            "{newer}"
        );

        // Version 1 is the only current version, so older is exercised against
        // a later supported version to keep the same older behavior covered.
        let older = parse_versioned_document(r#"{"schema_version": 1, "packages": {}}"#, 2)
            .expect_err("older schema");
        assert!(
            matches!(
                older,
                config::Error::Older {
                    found: 1,
                    supported: 2
                }
            ),
            "{older}"
        );

        let unversioned = parse_versioned_document(r#"{"packages": {}}"#, SCHEMA_VERSION)
            .expect_err("no version");
        assert!(
            matches!(unversioned, config::Error::Unversioned),
            "{unversioned}"
        );

        let zero =
            parse_versioned_document(r#"{"schema_version": 0, "packages": {}}"#, SCHEMA_VERSION)
                .expect_err("zero version");
        assert!(matches!(zero, config::Error::Unversioned), "{zero}");

        let text_version =
            parse_versioned_document(r#"{"schema_version": "1", "packages": {}}"#, SCHEMA_VERSION)
                .expect_err("non-numeric version");
        assert!(
            matches!(text_version, config::Error::Unversioned),
            "{text_version}"
        );

        let corrupt = parse_versioned_document("{", SCHEMA_VERSION).expect_err("corrupt json");
        assert!(matches!(corrupt, config::Error::Json(_)), "{corrupt}");

        let not_an_object =
            parse_versioned_document("[]", SCHEMA_VERSION).expect_err("not an object");
        assert!(
            matches!(not_an_object, config::Error::NotAnObject),
            "{not_an_object}"
        );
    }

    #[test]
    fn a_corrupt_registry_is_reported_and_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let original = "{ this is not json";
        fs::write(&path, original).unwrap();

        let err = registry.load().unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("read package registry"), "{text}");
        assert!(text.contains("packages.json"), "{text}");
        assert!(text.contains("line 1"), "{text}");

        let result = registry.update(|file| {
            file.insert(app("app:warp-notes"))?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        assert!(tmp_leftovers(dir.path()).is_empty());
    }

    #[test]
    fn a_newer_schema_is_refused_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let original = r#"{"schema_version": 2, "packages": {}, "local_sources": {}}"#;
        fs::write(&path, original).unwrap();

        let err = registry.load().unwrap_err();
        let text = format!("{err:#}");
        assert!(text.contains("schema_version 2"), "{text}");
        assert!(text.contains("newer"), "{text}");

        assert!(registry.save(&PackagesFile::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);

        let result = registry.update(|file| {
            file.insert(app("app:warp-notes"))?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn an_unversioned_registry_is_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        for original in [
            r#"{"packages": {}}"#,
            r#"{"schema_version": 0, "packages": {}}"#,
        ] {
            fs::write(&path, original).unwrap();
            let err = registry.load().unwrap_err();
            let text = format!("{err:#}");
            assert!(text.contains("schema_version"), "{text}");
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
        }
    }

    #[test]
    fn saving_is_atomic_and_uses_the_shared_sidecar_lock() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut file = PackagesFile::default();
        file.insert(app("app:warp-notes")).unwrap();
        registry.save(&file).unwrap();

        assert!(path.is_file());
        assert!(
            dir.path().join("packages.json.lock").is_file(),
            "the shared sidecar lock names the file it guards"
        );
        assert!(
            tmp_leftovers(dir.path()).is_empty(),
            "no temp file survives a save"
        );
        assert_eq!(saved_json(&path)["schema_version"].as_u64(), Some(1));

        let other = tempfile::tempdir().unwrap();
        let other_path = other.path().join("nested").join("packages.json");
        PackageRegistry::at(other_path.clone())
            .update(|file| {
                file.insert(app("app:warp-notes"))?;
                Ok(())
            })
            .unwrap();
        assert!(other_path.is_file());
        assert!(
            other
                .path()
                .join("nested")
                .join("packages.json.lock")
                .is_file()
        );
    }

    #[test]
    fn updates_are_serialized_under_the_registry_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = registry_file(&dir);
        let mut initial = PackagesFile::default();
        initial.insert(app("app:warp-notes")).unwrap();
        PackageRegistry::at(path.clone()).save(&initial).unwrap();

        let mut workers = Vec::new();
        for worker in 0..4u32 {
            let path = path.clone();
            workers.push(std::thread::spawn(move || {
                for turn in 0..5u32 {
                    let id_text = format!("app:worker-{worker}-{turn}");
                    PackageRegistry::at(path.clone())
                        .update(|file| {
                            let record = PackageRecord::new(
                                id(&id_text),
                                "Worker",
                                "1.0.0",
                                "linux-x64",
                                PackageSource::Channel {
                                    channel: "stable".into(),
                                },
                            );
                            file.insert(record)?;
                            Ok(())
                        })
                        .expect("locked update");
                }
            }));
        }
        for worker in workers {
            worker.join().expect("worker thread");
        }

        let loaded = PackageRegistry::at(path).load().unwrap();
        assert_eq!(loaded.installed_packages().count(), 1 + 4 * 5);
        assert!(loaded.installed(&id("app:warp-notes")).is_some());
        for worker in 0..4u32 {
            for turn in 0..5u32 {
                let worker_id = format!("app:worker-{worker}-{turn}");
                assert!(
                    loaded.installed(&id(&worker_id)).is_some(),
                    "lost update for {worker_id}"
                );
            }
        }
    }

    #[test]
    fn a_failed_update_leaves_the_registry_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let registry = registry(&dir);
        let path = registry_file(&dir);
        let mut initial = PackagesFile::default();
        initial.insert(app("app:warp-notes")).unwrap();
        registry.save(&initial).unwrap();
        let before = fs::read_to_string(&path).unwrap();

        let result = registry.update(|file| {
            file.insert(app("app:demo"))?;
            anyhow::bail!("simulated install failure");
        });
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before,
            "a failed transaction writes nothing"
        );
        assert_eq!(registry.load().unwrap(), initial);
    }
}
