//! Archive creation and extraction for platform payloads.

use anyhow::{Context, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::path::{Path, PathBuf};

use super::support::{walk_files, write_text};
use warpui_kit_platform::packages::{PackageId, PackageKind};

/// The package index file at the root of an assembled combined suite bundle.
pub const INDEX_FILE: &str = "package-index.json";

/// The package-index schema this build reads and writes.
pub const INDEX_SCHEMA_VERSION: u32 = 1;

/// One package shipped by a combined suite bundle.
///
/// The index is the bundle's ownership map: `files` and `executable` are
/// bundle-relative paths using forward slashes, and every path is owned by at
/// most one package. Shared files such as the installer helper, the deploy
/// scripts and colliding payload files are not listed here.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundlePackage {
    /// Canonical `kind:id`.
    pub id: PackageId,
    /// The package kind; must agree with `id`.
    pub kind: PackageKind,
    /// Display name.
    pub name: String,
    /// Package version.
    pub version: String,
    /// Platform this bundle entry installs for, e.g. `linux-x64`.
    pub platform: String,
    /// Bundle-relative files owned by the package.
    #[serde(default)]
    pub files: Vec<String>,
    /// Canonical ids this package requires.
    #[serde(default)]
    pub requires: Vec<PackageId>,
    /// The executable's bundle-relative path, when the package has one.
    #[serde(default)]
    pub executable: Option<String>,
}

impl BundlePackage {
    /// Check that the entry's identity, fields and owned paths agree.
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
        let mut files = BTreeSet::new();
        for file in &self.files {
            validate_relative_path(file)
                .with_context(|| format!("package `{}` file `{file}`", self.id))?;
            if !files.insert(file.as_str()) {
                bail!("package `{}` lists `{file}` more than once", self.id);
            }
        }
        if let Some(executable) = &self.executable {
            validate_relative_path(executable)
                .with_context(|| format!("package `{}` executable `{executable}`", self.id))?;
            if !files.contains(executable.as_str()) {
                bail!(
                    "package `{}` executable `{executable}` is not one of its owned files",
                    self.id
                );
            }
        }
        let mut requires = BTreeSet::new();
        for requirement in &self.requires {
            if requirement == &self.id {
                bail!("package `{}` requires itself", self.id);
            }
            if !requires.insert(requirement) {
                bail!(
                    "package `{}` lists `{requirement}` more than once in requires",
                    self.id
                );
            }
        }
        Ok(())
    }
}

/// The package index at the root of an extracted combined suite bundle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundlePackageIndex {
    /// The index schema version; only [`INDEX_SCHEMA_VERSION`] is accepted.
    pub schema_version: u32,
    /// The packages the bundle ships, in canonical id order.
    #[serde(default)]
    pub packages: Vec<BundlePackage>,
}

impl BundlePackageIndex {
    /// Build a version-current index from its packages.
    pub fn new(packages: Vec<BundlePackage>) -> Self {
        Self {
            schema_version: INDEX_SCHEMA_VERSION,
            packages,
        }
    }

    /// The entry for `id`, when the index lists it.
    pub fn package(&self, id: &PackageId) -> Option<&BundlePackage> {
        self.packages.iter().find(|package| &package.id == id)
    }

    /// Check every entry and that no bundle file is claimed twice.
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.schema_version != INDEX_SCHEMA_VERSION {
            bail!(
                "package index has schema_version {}, not the current {INDEX_SCHEMA_VERSION}",
                self.schema_version
            );
        }
        let mut ids = BTreeSet::new();
        let mut owners: BTreeMap<&str, &PackageId> = BTreeMap::new();
        for package in &self.packages {
            if !ids.insert(&package.id) {
                bail!("package index lists `{}` more than once", package.id);
            }
            package.validate()?;
            for file in &package.files {
                if let Some(owner) = owners.insert(file.as_str(), &package.id) {
                    bail!(
                        "package index lists `{file}` as owned by both `{owner}` and `{}`",
                        package.id
                    );
                }
            }
        }
        Ok(())
    }
}

fn validate_relative_path(relative: &str) -> anyhow::Result<()> {
    if relative.is_empty() {
        bail!("path is empty");
    }
    if relative.starts_with('/') || relative.contains('\\') {
        bail!("path must be bundle-relative with forward slashes");
    }
    for segment in relative.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            bail!("path must be a normalized relative path");
        }
        if segment.contains(':') {
            bail!("path contains a drive or stream separator");
        }
    }
    Ok(())
}

/// The package index path inside an extracted bundle.
pub fn index_path(bundle: &Path) -> PathBuf {
    bundle.join(INDEX_FILE)
}

/// Read and validate a bundle's package index; `None` for a legacy bundle
/// that carries no index.
pub fn load_index(bundle: &Path) -> anyhow::Result<Option<BundlePackageIndex>> {
    let path = index_path(bundle);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let index: BundlePackageIndex = serde_json::from_str(&text)
        .with_context(|| format!("parse package index {}", path.display()))?;
    index
        .validate()
        .with_context(|| format!("validate package index {}", path.display()))?;
    Ok(Some(index))
}

/// Validate and write a bundle's package index.
pub fn save_index(bundle: &Path, index: &BundlePackageIndex) -> anyhow::Result<()> {
    index
        .validate()
        .with_context(|| format!("package index for {}", bundle.display()))?;
    let mut text = serde_json::to_string_pretty(index).context("encode package index")?;
    text.push('\n');
    write_text(&index_path(bundle), &text)
}

pub fn archive_name(app: &str, version: &str, platform: &str) -> anyhow::Result<String> {
    match platform {
        "windows-x64" => Ok(format!("{app}-{version}-windows-x64.zip")),
        "linux-x64" => Ok(format!("{app}-{version}-linux.tar.gz")),
        other => bail!("unsupported platform `{other}`"),
    }
}

pub fn archive_format(platform: &str) -> anyhow::Result<&'static str> {
    match platform {
        "windows-x64" => Ok("zip"),
        "linux-x64" => Ok("tar.gz"),
        other => bail!("unsupported platform `{other}`"),
    }
}

/// Create a flat ZIP from the contents of `payload_dir`.
pub fn create_zip(payload_dir: &Path, archive: &Path) -> anyhow::Result<()> {
    if let Some(parent) = archive.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let _ = std::fs::remove_file(archive);
    let file = File::create(archive).with_context(|| format!("create {}", archive.display()))?;
    let mut writer = zip::ZipWriter::new(file);
    let files = walk_files(payload_dir, &[])?;
    if files.is_empty() {
        bail!(
            "{}/ is empty; refusing to write an empty archive",
            payload_dir.display()
        );
    }
    for relative in files {
        let source = payload_dir.join(&relative);
        let name = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        let mode = file_mode(&source);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(mode);
        writer
            .start_file(name, options)
            .with_context(|| format!("add {} to {}", source.display(), archive.display()))?;
        let mut input =
            File::open(&source).with_context(|| format!("open {}", source.display()))?;
        std::io::copy(&mut input, &mut writer)
            .with_context(|| format!("write {} into {}", source.display(), archive.display()))?;
    }
    writer
        .finish()
        .with_context(|| format!("finish {}", archive.display()))?;
    Ok(())
}

/// Create a gzip-compressed tarball with one top-level directory.
pub fn create_tar_gz(payload_dir: &Path, top_name: &str, archive: &Path) -> anyhow::Result<()> {
    if let Some(parent) = archive.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let _ = std::fs::remove_file(archive);
    let file = File::create(archive).with_context(|| format!("create {}", archive.display()))?;
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    builder.follow_symlinks(false);
    builder
        .append_dir_all(top_name, payload_dir)
        .with_context(|| format!("add {} to {}", payload_dir.display(), archive.display()))?;
    let encoder = builder
        .into_inner()
        .with_context(|| format!("finish {}", archive.display()))?;
    encoder
        .finish()
        .with_context(|| format!("finish {}", archive.display()))?;
    Ok(())
}

/// Extract a ZIP, refusing entries that escape `dest`.
pub fn extract_zip(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    let file = File::open(archive).with_context(|| format!("open {}", archive.display()))?;
    let mut zip =
        zip::ZipArchive::new(file).with_context(|| format!("read zip {}", archive.display()))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .with_context(|| format!("read entry {index} of {}", archive.display()))?;
        let Some(relative) = entry.enclosed_name() else {
            bail!(
                "{} contains an unsafe entry {}",
                archive.display(),
                entry.name()
            );
        };
        if entry.is_dir() {
            continue;
        }
        let target = dest.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        let mut output =
            File::create(&target).with_context(|| format!("create {}", target.display()))?;
        std::io::copy(&mut entry, &mut output)
            .with_context(|| format!("extract {} to {}", entry.name(), target.display()))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                .with_context(|| format!("set mode on {}", target.display()))?;
        }
    }
    Ok(())
}

/// Extract a gzip-compressed tarball. The tar crate refuses members that
/// escape the destination during unpack.
pub fn extract_tar_gz(archive_path: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    let file =
        File::open(archive_path).with_context(|| format!("open {}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(decoder);
    tar_archive
        .unpack(dest)
        .with_context(|| format!("extract {}", archive_path.display()))
}

/// The single top-level directory of an extracted Linux payload, or `dest`
/// itself for a flat Windows payload.
pub fn payload_root(extracted: &Path) -> anyhow::Result<PathBuf> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in
        std::fs::read_dir(extracted).with_context(|| format!("read {}", extracted.display()))?
    {
        let entry = entry.with_context(|| format!("read {}", extracted.display()))?;
        if entry.path().is_dir() {
            dirs.push(entry.path());
        } else {
            files.push(entry.path());
        }
    }
    if dirs.len() == 1 && files.is_empty() {
        Ok(dirs.remove(0))
    } else {
        Ok(extracted.to_path_buf())
    }
}

fn file_mode(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o777)
            .unwrap_or(0o644)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0o644
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use std::io::Read;

    fn index_app() -> BundlePackage {
        BundlePackage {
            id: "app:warp-notes".parse().expect("app id"),
            kind: PackageKind::App,
            name: "Warp Notes".into(),
            version: "0.1.71".into(),
            platform: "linux-x64".into(),
            files: vec![
                "applications/warp-notes.desktop".into(),
                "bin/warp-notes".into(),
            ],
            requires: Vec::new(),
            executable: Some("bin/warp-notes".into()),
        }
    }

    fn index_plugin() -> BundlePackage {
        BundlePackage {
            id: "plugin:pomodoro".parse().expect("plugin id"),
            kind: PackageKind::Plugin,
            name: "Pomodoro".into(),
            version: "1.0.0".into(),
            platform: "linux-x64".into(),
            files: vec!["plugins/pomodoro/plugin.json".into()],
            requires: vec!["app:warp-pomodoro".parse().expect("requirement")],
            executable: None,
        }
    }

    #[test]
    fn package_index_round_trips_app_and_plugin_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index = BundlePackageIndex::new(vec![index_app(), index_plugin()]);
        save_index(dir.path(), &index).expect("save index");
        assert_eq!(load_index(dir.path()).expect("load index"), Some(index));

        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(index_path(dir.path())).expect("read index"))
                .expect("index json");
        assert_eq!(saved["schema_version"], 1);
        let app = &saved["packages"][0];
        assert_eq!(app["id"], "app:warp-notes");
        assert_eq!(app["kind"], "app");
        assert_eq!(app["platform"], "linux-x64");
        assert_eq!(app["executable"], "bin/warp-notes");
        assert_eq!(app["requires"], json!([]));
        let plugin = &saved["packages"][1];
        assert_eq!(plugin["id"], "plugin:pomodoro");
        assert_eq!(plugin["kind"], "plugin");
        assert_eq!(plugin["requires"], json!(["app:warp-pomodoro"]));
        assert_eq!(plugin["executable"], serde_json::Value::Null);

        assert_eq!(
            load_index(&dir.path().join("legacy")).expect("legacy"),
            None
        );
    }

    #[test]
    fn package_index_rejects_bad_schema_paths_and_double_ownership() {
        let dir = tempfile::tempdir().expect("tempdir");

        let mut wrong_version = BundlePackageIndex::new(vec![index_app()]);
        wrong_version.schema_version = 2;
        let error = save_index(dir.path(), &wrong_version).expect_err("version");
        assert!(format!("{error:#}").contains("schema_version"), "{error:#}");

        let mut unsafe_file = index_app();
        unsafe_file.files = vec!["../escape".into()];
        unsafe_file.executable = None;
        let error = BundlePackageIndex::new(vec![unsafe_file])
            .validate()
            .expect_err("unsafe path");
        assert!(
            format!("{error:#}").contains("normalized relative"),
            "{error:#}"
        );

        let mut foreign_executable = index_app();
        foreign_executable.executable = Some("bin/other".into());
        let error = BundlePackageIndex::new(vec![foreign_executable])
            .validate()
            .expect_err("unowned executable");
        assert!(
            format!("{error:#}").contains("not one of its owned files"),
            "{error:#}"
        );

        let mut double = index_plugin();
        double.files = vec![
            "bin/warp-notes".into(),
            "plugins/pomodoro/plugin.json".into(),
        ];
        let error = BundlePackageIndex::new(vec![index_app(), double])
            .validate()
            .expect_err("double ownership");
        assert!(format!("{error:#}").contains("owned by both"), "{error:#}");

        let mut requires_self = index_plugin();
        requires_self.requires = vec!["plugin:pomodoro".parse().expect("self")];
        let error = BundlePackageIndex::new(vec![requires_self])
            .validate()
            .expect_err("self requirement");
        assert!(
            format!("{error:#}").contains("requires itself"),
            "{error:#}"
        );

        fs::write(index_path(dir.path()), "{}").expect("write unversioned index");
        let error = load_index(dir.path()).expect_err("unversioned index");
        assert!(format!("{error:#}").contains("schema_version"), "{error:#}");
    }

    #[test]
    fn zip_and_tar_round_trip_flat_and_nested_payloads() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let payload = tmp.path().join("payload");
        fs::create_dir_all(payload.join("bin")).expect("mkdir");
        fs::write(payload.join("bin/tool"), "tool").expect("write");
        fs::write(payload.join("README.txt"), "readme").expect("write");

        let zip_path = tmp.path().join("flat.zip");
        create_zip(&payload, &zip_path).expect("zip");
        let unpacked = tmp.path().join("unpacked-zip");
        extract_zip(&zip_path, &unpacked).expect("unzip");
        assert_eq!(
            fs::read_to_string(unpacked.join("bin/tool")).expect("read"),
            "tool"
        );
        assert_eq!(payload_root(&unpacked).expect("root"), unpacked);

        let tar_path = tmp.path().join("nested.tar.gz");
        create_tar_gz(&payload, "app-1-linux", &tar_path).expect("tar");
        let unpacked_tar = tmp.path().join("unpacked-tar");
        extract_tar_gz(&tar_path, &unpacked_tar).expect("untar");
        let root = payload_root(&unpacked_tar).expect("root");
        assert_eq!(root.file_name().expect("name"), "app-1-linux");
        assert_eq!(
            fs::read_to_string(root.join("bin/tool")).expect("read"),
            "tool"
        );
        let mut bytes = Vec::new();
        File::open(&tar_path)
            .expect("open")
            .read_to_end(&mut bytes)
            .expect("read");
        assert!(!bytes.is_empty());
    }

    #[test]
    fn zip_rejects_traversal_names() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let archive = tmp.path().join("evil.zip");
        {
            let file = File::create(&archive).expect("create");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file(
                    "../escape.txt",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .expect("start");
            std::io::Write::write_all(&mut writer, b"evil").expect("write");
            writer.finish().expect("finish");
        }
        let dest = tmp.path().join("dest");
        let error = extract_zip(&archive, &dest).expect_err("unsafe entry");
        assert!(error.to_string().contains("unsafe entry"), "{error}");
        assert!(!tmp.path().join("escape.txt").exists());
    }
}
