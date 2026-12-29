//! The suite's configuration model: the pin table in warp-suite, the facts
//! each app carries in its own repository, and the app and plugin package
//! source layout.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::facts;
use super::support::{canonicalize, host_platform};
use warpui_kit_platform::packages::PackageId;

pub const SUITE_FILE: &str = "suite.toml";

#[derive(Clone, Debug, Deserialize)]
pub struct SuiteFile {
    pub suite: SuiteSection,
    #[serde(default)]
    pub kits: KitsSection,
    #[serde(default)]
    pub apps: BTreeMap<String, AppPin>,
    /// Plugin packages configured beside the apps, keyed by the suite entry
    /// name used by `build --plugin`.
    #[serde(default)]
    pub plugins: BTreeMap<String, PluginPin>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SuiteSection {
    pub version: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct KitsSection {
    #[serde(default)]
    pub tag: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AppPin {
    pub repo: String,
    #[serde(default)]
    pub tag: String,
}

/// One first-party or suite-added plugin package entry (`[plugins.<name>]`).
///
/// A plugin entry names exactly one source:
///
/// - `path` is a package directory containing `plugin.json` and the package
///   contents. A relative path resolves against the suite checkout;
///   an absolute path names a local package directory.
/// - `app` with `path` names a package directory inside an existing
///   `[apps.<app>]` checkout (`apps/<app>/<path>`). The path is relative, must
///   stay inside that checkout and is provided by `warp-installer setup` along
///   with the app; no separate plugin checkout is needed. The first-party
///   Pomodoro plugin uses `app = "warp-station"` and `path = "plugins/pomodoro"`.
/// - `repo` with `tag` pins a plugin package repository. Like an app pin, its
///   checkout lives at `plugins/<entry name>` inside the suite checkout; the
///   build reads the package from there. The tag is carried by the pin and the
///   checkout provides the bytes (no clone happens during a build).
///
/// `app` and `repo` are mutually exclusive, and an app source requires `path`.
///
/// `requires` is the entry's dependency declaration and must match the
/// canonical `requires` list in the package's `plugin.json`; build rejects a
/// missing, self-referential, duplicated or mismatched requirement.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct PluginPin {
    #[serde(default)]
    pub path: Option<String>,
    /// The `[apps.<name>]` checkout whose package directory `path` names.
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub tag: String,
    /// Canonical package ids the plugin requires, as declared for the suite.
    pub requires: Vec<PackageId>,
}

/// The per-app facts read from the app checkout's `app.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AppConfig {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub package: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub gui_bin: Option<String>,
    #[serde(default)]
    pub icon_prefix: Option<String>,
    #[serde(default)]
    pub scalable_svg: Option<String>,
    #[serde(default)]
    pub linux_extra_build: Option<String>,
    #[serde(default)]
    pub linux_skip: bool,
    #[serde(default)]
    pub windows_skip: bool,
    /// Extra Cargo arguments an app needs on Linux, when its build declares them.
    #[serde(default)]
    pub linux_build: Option<String>,
    /// Crates.io packages this app patches to a path inside its checkout.
    /// The app's own `[patch.crates-io]` covers standalone builds; the suite
    /// workspace ignores a member's patch table, so the engine passes these
    /// to cargo as `--config` arguments when building in suite mode.
    #[serde(default)]
    pub cargo_patch: BTreeMap<String, String>,
    /// Files copied beside the Windows executables (for example a readme or an
    /// icon the installer also uses). Paths are relative to the app checkout.
    #[serde(default)]
    pub windows_extra: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct AppFile {
    #[serde(default)]
    pub app: AppConfig,
}

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub pin: AppPin,
    /// The checkout reached through `apps/<name>`.
    pub dir: PathBuf,
    pub manifest: AppConfig,
    pub version: Option<String>,
}

impl App {
    pub fn package(&self) -> &str {
        self.manifest.package.as_deref().unwrap_or(&self.name)
    }

    pub fn app_id(&self) -> &str {
        self.manifest.id.as_deref().unwrap_or(&self.name)
    }

    pub fn display_name(&self) -> String {
        self.manifest
            .display_name
            .clone()
            .unwrap_or_else(|| title_case(&self.name))
    }

    pub fn icon_prefix(&self) -> String {
        self.manifest
            .icon_prefix
            .clone()
            .unwrap_or_else(|| self.name.replace('-', ""))
    }

    pub fn supports(&self, platform: &str) -> bool {
        match platform {
            "windows-x64" => !self.manifest.windows_skip,
            "linux-x64" => !self.manifest.linux_skip,
            _ => false,
        }
    }

    pub fn supports_host(&self) -> bool {
        self.supports(host_platform())
    }

    pub fn version(&self) -> anyhow::Result<String> {
        self.version
            .clone()
            .ok_or_else(|| anyhow::anyhow!("{} has no readable version.toml", self.dir.display()))
    }
}

#[derive(Clone, Debug)]
pub struct Suite {
    pub root: PathBuf,
    pub config: SuiteFile,
    pub apps: Vec<App>,
}

impl Suite {
    /// Load the suite from a warp-suite checkout.
    pub fn load(root: &Path) -> anyhow::Result<Self> {
        let suite_path = root.join(SUITE_FILE);
        let text = std::fs::read_to_string(&suite_path)
            .with_context(|| format!("read {}", suite_path.display()))?;
        let config: SuiteFile =
            toml::from_str(&text).with_context(|| format!("parse {}", suite_path.display()))?;
        if config.suite.version.trim().is_empty() {
            bail!("{} has an empty [suite].version", suite_path.display());
        }
        let mut apps = Vec::with_capacity(config.apps.len());
        for (name, pin) in &config.apps {
            let dir = root.join("apps").join(name);
            let (manifest, version) = load_app_checkout(&dir)?;
            apps.push(App {
                name: name.clone(),
                pin: pin.clone(),
                dir,
                manifest,
                version,
            });
        }
        Ok(Self {
            root: root.to_path_buf(),
            config,
            apps,
        })
    }

    pub fn select(&self, names: &[String]) -> anyhow::Result<Vec<&App>> {
        if names.is_empty() {
            return Ok(self.apps.iter().collect());
        }
        let mut selected = Vec::new();
        for name in names {
            let Some(app) = self.apps.iter().find(|app| &app.name == name) else {
                bail!(
                    "unknown app `{name}` (known: {})",
                    self.apps
                        .iter()
                        .map(|app| app.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            };
            selected.push(app);
        }
        Ok(selected)
    }

    pub fn app(&self, name: &str) -> Option<&App> {
        self.apps.iter().find(|app| app.name == name)
    }

    pub fn kits_tag(&self) -> &str {
        &self.config.kits.tag
    }
}

/// A build of one app repository on its own, used by the app release
/// workflows which cannot rely on a sibling warp-suite checkout.
#[derive(Clone, Debug)]
pub struct Standalone {
    pub root: PathBuf,
    pub app_id: String,
    pub manifest: AppConfig,
    pub version: String,
}

impl Standalone {
    pub fn load(root: &Path) -> anyhow::Result<Self> {
        let (manifest, version) = load_app_checkout(root)?;
        let version = version.ok_or_else(|| {
            anyhow::anyhow!(
                "{} is not an app checkout with app.toml and version.toml",
                root.display()
            )
        })?;
        let app_id = manifest
            .id
            .clone()
            .or_else(|| manifest.package.clone())
            .or_else(|| {
                root.file_name()
                    .map(|name| name.to_string_lossy().to_string())
            })
            .ok_or_else(|| anyhow::anyhow!("cannot determine the app id for {}", root.display()))?;
        Ok(Self {
            root: root.to_path_buf(),
            app_id,
            manifest,
            version,
        })
    }

    pub fn package(&self) -> &str {
        self.manifest.package.as_deref().unwrap_or(&self.app_id)
    }

    pub fn display_name(&self) -> String {
        self.manifest
            .display_name
            .clone()
            .unwrap_or_else(|| title_case(&self.app_id))
    }

    pub fn icon_prefix(&self) -> String {
        self.manifest
            .icon_prefix
            .clone()
            .unwrap_or_else(|| self.app_id.replace('-', ""))
    }

    pub fn supports(&self, platform: &str) -> bool {
        match platform {
            "windows-x64" => !self.manifest.windows_skip,
            "linux-x64" => !self.manifest.linux_skip,
            _ => false,
        }
    }
}

fn load_app_checkout(dir: &Path) -> anyhow::Result<(AppConfig, Option<String>)> {
    let app_toml = dir.join("app.toml");
    let manifest = match std::fs::read_to_string(&app_toml) {
        Ok(text) => {
            toml::from_str::<AppFile>(&text)
                .with_context(|| format!("parse {}", app_toml.display()))?
                .app
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppConfig::default(),
        Err(error) => {
            return Err(error).with_context(|| format!("read {}", app_toml.display()));
        }
    };
    let version = facts::read_version(dir).ok();
    Ok((manifest, version))
}

fn title_case(value: &str) -> String {
    value
        .split('-')
        .filter(|word| !word.is_empty())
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

/// Find the warp-suite checkout that owns the current directory.
pub fn find_suite_root(start: &Path) -> anyhow::Result<PathBuf> {
    let start = canonicalize(start).with_context(|| format!("resolve {}", start.display()))?;
    for ancestor in start.ancestors() {
        if ancestor.join(SUITE_FILE).is_file() && ancestor.join("Cargo.toml").is_file() {
            return Ok(ancestor.to_path_buf());
        }
    }
    bail!(
        "not inside a warp-suite checkout (no {SUITE_FILE} in {} or its parents); run from the suite or pass --root",
        start.display()
    )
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
    fn loads_pins_app_facts_and_versions_in_table_order() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            &dir.path().join("suite.toml"),
            concat!(
                "[suite]\nversion = \"0.2.1\"\n",
                "[kits]\ntag = \"kits-v0.2.1\"\n",
                "[apps.warp-notes]\nrepo = \"enginkirmaci/warp-notes\"\ntag = \"v0.1.2\"\n",
                "[apps.warp-station]\nrepo = \"enginkirmaci/warp-station\"\ntag = \"v0.1.2\"\n",
            ),
        );
        write(
            &dir.path().join("apps/warp-notes/app.toml"),
            "[app]\npackage = \"warp-notes\"\ndisplay_name = \"Warp Notes\"\n",
        );
        write(
            &dir.path().join("apps/warp-notes/version.toml"),
            "version = \"0.1.2\"\n",
        );

        let suite = Suite::load(dir.path()).expect("load");
        assert_eq!(suite.config.suite.version, "0.2.1");
        assert_eq!(suite.kits_tag(), "kits-v0.2.1");
        assert_eq!(suite.apps.len(), 2);
        let notes = suite.app("warp-notes").expect("notes");
        assert_eq!(notes.package(), "warp-notes");
        assert_eq!(notes.display_name(), "Warp Notes");
        assert_eq!(notes.version().expect("version"), "0.1.2");
        let station = suite.app("warp-station").expect("station");
        assert!(!station.dir.exists());
        assert!(station.version().is_err());
        assert_eq!(station.display_name(), "Warp Station");
    }

    #[test]
    fn select_rejects_unknown_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            &dir.path().join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n[apps.demo]\nrepo = \"x/demo\"\ntag = \"v0.1.0\"\n",
        );
        let suite = Suite::load(dir.path()).expect("load");
        let error = suite.select(&["missing".into()]).expect_err("unknown");
        assert!(
            error.to_string().contains("unknown app `missing`"),
            "{error}"
        );
        assert_eq!(suite.select(&[]).expect("all").len(), 1);
    }

    #[test]
    fn malformed_app_toml_is_reported_instead_of_defaulting() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            &dir.path().join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n[apps.demo]\nrepo = \"x/demo\"\ntag = \"v0.1.0\"\n",
        );
        write(
            &dir.path().join("apps/demo/app.toml"),
            "[app]\nlinux_skip = \"yes\"\nwindows_skip = true\n",
        );
        let error = Suite::load(dir.path()).expect_err("type error must fail");
        assert!(error.to_string().contains("app.toml"), "{error:#}");

        // A missing app.toml still means defaults.
        fs::remove_file(dir.path().join("apps/demo/app.toml")).expect("remove app.toml");
        assert!(Suite::load(dir.path()).is_ok());
    }

    #[test]
    fn standalone_needs_manifest_and_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        write(
            &dir.path().join("app.toml"),
            "[app]\nid = \"warp-notes\"\npackage = \"warp-notes\"\n",
        );
        write(&dir.path().join("version.toml"), "version = \"0.1.2\"\n");
        let app = Standalone::load(dir.path()).expect("standalone");
        assert_eq!(app.app_id, "warp-notes");
        assert_eq!(app.version, "0.1.2");
        assert_eq!(app.package(), "warp-notes");
    }
}
