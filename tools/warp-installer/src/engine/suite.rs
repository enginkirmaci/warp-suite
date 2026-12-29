//! Combined-suite assembly from pinned app releases and kit packaging. Neither
//! operation rebuilds an application.

use anyhow::{Context, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use warpui_kit_platform::packages::PackageId;

use super::build::{self, BuildOptions};
use super::config::Suite;
use super::facts;
use super::git;
use super::package;
use super::plugins;
use super::support::{
    copy_file, copy_tree, digest_of_file, relative_slash, walk_files, write_text,
};

#[derive(Clone, Debug)]
pub struct AssembleOptions {
    pub version: String,
    pub artifacts: PathBuf,
    pub out: PathBuf,
    pub helper_linux: Option<PathBuf>,
    pub helper_windows: Option<PathBuf>,
}

fn find_artifact(dir: &Path, suffix: &str) -> anyhow::Result<Option<PathBuf>> {
    let mut matches: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .map(|name| name.to_string_lossy().ends_with(suffix))
                    .unwrap_or(false)
        })
        .collect();
    matches.sort();
    match matches.len() {
        0 => Ok(None),
        1 => Ok(matches.pop()),
        _ => bail!(
            "multiple artifacts matching *{suffix} in {}; keep only the pinned release artifact",
            dir.display()
        ),
    }
}

/// Merge the pinned app release payloads into one Linux tarball and one
/// Windows ZIP, recording the pins in REVISIONS.txt. Apps are not rebuilt.
pub fn assemble(root: &Path, options: &AssembleOptions) -> anyhow::Result<()> {
    let suite = Suite::load(root)?;
    if options.version != suite.config.suite.version {
        bail!(
            "version mismatch: --version {}, suite.toml says {}",
            options.version,
            suite.config.suite.version
        );
    }
    let configured_plugins = plugins::suite_plugins(&suite)?;
    let helper_linux = options
        .helper_linux
        .clone()
        .unwrap_or_else(|| options.artifacts.join("helper").join("warp-installer"));
    if !helper_linux.is_file() {
        bail!(
            "missing Linux helper: {} (pass --helper-linux or stage it in <artifacts>/helper)",
            helper_linux.display()
        );
    }
    let helper_windows = options
        .helper_windows
        .clone()
        .unwrap_or_else(|| options.artifacts.join("helper").join("warp-installer.exe"));

    let bundle_name_linux = format!("warp-suite-{}-linux", options.version);
    let bundle_name_windows = format!("warp-suite-{}-windows-x64", options.version);
    let linux_root = options.out.join("linux");
    let linux_bundle = linux_root.join(&bundle_name_linux);
    let windows_root = options.out.join("windows");
    let windows_bundle = windows_root.join(&bundle_name_windows);
    let helper_root = options.out.join("helper");
    // Check every required download directory before removing any earlier output.
    for app in &suite.apps {
        let artifact_dir = options.artifacts.join(&app.name);
        if !artifact_dir.is_dir() {
            bail!("missing downloaded release: {}", artifact_dir.display());
        }
    }
    let _ = fs::remove_dir_all(&linux_bundle);
    let _ = fs::remove_file(linux_root.join(format!("{bundle_name_linux}.tar.gz")));
    let _ = fs::remove_dir_all(&windows_bundle);
    let _ = fs::remove_file(windows_root.join(format!("{bundle_name_windows}.zip")));
    fs::create_dir_all(linux_bundle.join("bin"))?;
    fs::create_dir_all(linux_bundle.join("applications"))?;
    fs::create_dir_all(linux_bundle.join("icons"))?;
    fs::create_dir_all(windows_bundle.join("apps"))?;

    let mut linux_seen = false;
    let mut windows_seen = false;
    let mut linux_packages = Vec::new();
    let mut windows_packages = Vec::new();
    let tmp = tempfile::tempdir().context("create suite assembly temp directory")?;
    for app in &suite.apps {
        let artifact_dir = options.artifacts.join(&app.name);
        if !artifact_dir.is_dir() {
            bail!("missing downloaded release: {}", artifact_dir.display());
        }
        let linux_tar = find_artifact(&artifact_dir, "-linux.tar.gz")?;
        if let Some(tarball) = linux_tar {
            linux_seen = true;
            let unpack = tmp.path().join(format!("{}-linux", app.name));
            let _ = fs::remove_dir_all(&unpack);
            package::extract_tar_gz(&tarball, &unpack)?;
            let payload = package::payload_root(&unpack)?;
            let files = linux_payload_files(&payload)?;
            let executable = linux_executable(app, &files);
            linux_packages.push(bundle_package(
                app,
                "linux-x64",
                files,
                executable,
                &options.version,
            )?);
            for directory in ["bin", "applications", "icons", "share"] {
                let source = payload.join(directory);
                if source.is_dir() {
                    copy_tree(&source, &linux_bundle.join(directory))?;
                }
            }
        }
        let windows_zip = find_artifact(&artifact_dir, "-windows-x64.zip")?;
        if let Some(zip) = windows_zip {
            windows_seen = true;
            let destination = windows_bundle.join("apps").join(&app.name);
            let _ = fs::remove_dir_all(&destination);
            package::extract_zip(&zip, &destination)?;
            let files = windows_payload_files(&destination, &app.name)?;
            let executable = windows_executable(&destination, app);
            windows_packages.push(bundle_package(
                app,
                "windows-x64",
                files,
                executable,
                &options.version,
            )?);
        }
        println!("assembled {} {}", app.name, app.pin.tag);
    }
    if !linux_seen {
        bail!("no Linux bundle in any pinned app release");
    }

    // Plugin packages come from their suite-configured sources: the payload is
    // copied into each platform bundle that the plugin supports, and the
    // package index owns exactly the files under `plugins/<id>/`.
    for plugin in &configured_plugins {
        if let Some(entry) = stage_bundle_plugin(&suite, plugin, "linux-x64", &linux_bundle)? {
            linux_packages.push(entry);
        }
        if windows_seen
            && let Some(entry) =
                stage_bundle_plugin(&suite, plugin, "windows-x64", &windows_bundle)?
        {
            windows_packages.push(entry);
        }
    }

    // New app builds look for warp-installer; releases built against the
    // previous kit still look for warp-suite in the same directory, so the
    // bundle carries both names until every published app has moved over.
    for name in ["warp-installer", "warp-suite"] {
        let bundled_helper = linux_bundle.join("bin").join(name);
        copy_file(&helper_linux, &bundled_helper)?;
        make_executable(&bundled_helper)?;
    }
    let deploy = root.join("scripts").join("deploy");
    let linux_installer = linux_bundle.join("bundle-install.sh");
    copy_file(&deploy.join("bundle-install.sh"), &linux_installer)?;
    make_executable(&linux_installer)?;

    let commit = git::short_head(root).unwrap_or_else(|| "unknown".to_string());
    let mut revisions = format!(
        "suite {} commit {} channel dev\nkits {}\n",
        options.version,
        commit,
        suite.kits_tag()
    );
    for app in &suite.apps {
        revisions.push_str(&format!("app {} {}\n", app.name, app.pin.tag));
    }
    for plugin in &configured_plugins {
        let pin = match &plugin.source {
            plugins::PluginSource::Repo { tag, .. } => tag.clone(),
            plugins::PluginSource::Directory { .. } | plugins::PluginSource::App { .. } => {
                plugin.manifest.version.clone()
            }
        };
        revisions.push_str(&format!("plugin {} {}\n", plugin.entry, pin));
    }
    write_text(&linux_bundle.join("REVISIONS.txt"), &revisions)?;

    let linux_index = finish_index(linux_packages, &["bin/warp-installer", "bin/warp-suite"])?;
    package::save_index(&linux_bundle, &linux_index)?;
    let linux_tar = linux_root.join(format!("{bundle_name_linux}.tar.gz"));
    package::create_tar_gz(&linux_bundle, &bundle_name_linux, &linux_tar)?;

    let mut windows_zip = None;
    if windows_seen {
        if !helper_windows.is_file() {
            bail!(
                "missing Windows helper: {} (pass --helper-windows or stage it in <artifacts>/helper)",
                helper_windows.display()
            );
        }
        for name in ["warp-installer.exe", "warp-suite.exe"] {
            copy_file(&helper_windows, &windows_bundle.join(name))?;
        }
        copy_file(
            &deploy.join("install.cmd"),
            &windows_bundle.join("install.cmd"),
        )?;
        copy_file(
            &deploy.join("uninstall.cmd"),
            &windows_bundle.join("uninstall.cmd"),
        )?;
        copy_file(
            &deploy.join("README-windows.txt"),
            &windows_bundle.join("README.txt"),
        )?;
        write_text(&windows_bundle.join("REVISIONS.txt"), &revisions)?;
        let windows_index = finish_index(windows_packages, &[])?;
        package::save_index(&windows_bundle, &windows_index)?;
        let zip = windows_root.join(format!("{bundle_name_windows}.zip"));
        let temporary_zip = tmp.path().join("windows-suite.zip");
        // The Windows bundle carries its top-level directory, matching the
        // shape the suite installer and existing consumers unpack.
        package::create_zip(&windows_root, &temporary_zip)?;
        let _ = fs::remove_dir_all(&windows_bundle);
        fs::rename(&temporary_zip, &zip)
            .with_context(|| format!("move {} to {}", temporary_zip.display(), zip.display()))?;
        windows_zip = Some(zip);
    }

    let mut sums = String::new();
    sums.push_str(&format!(
        "{}  linux/{}\n",
        digest_of_file(&linux_tar)?.trim_start_matches("sha256:"),
        linux_tar
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    ));
    if let Some(zip) = &windows_zip {
        sums.push_str(&format!(
            "{}  windows/{}\n",
            digest_of_file(zip)?.trim_start_matches("sha256:"),
            zip.file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default()
        ));
    }
    // Standalone, versioned helpers are the bootstrap for clean team machines
    // that have Git but no Rust toolchain. They are the same binaries that the
    // combined bundles carry, so the checksum file covers both forms.
    fs::create_dir_all(&helper_root)?;
    let helper_linux_name = format!("warp-installer-{}-linux-x64", options.version);
    let helper_linux_asset = helper_root.join(&helper_linux_name);
    copy_file(&helper_linux, &helper_linux_asset)?;
    make_executable(&helper_linux_asset)?;
    sums.push_str(&format!(
        "{}  helper/{helper_linux_name}\n",
        digest_of_file(&helper_linux_asset)?.trim_start_matches("sha256:")
    ));
    if helper_windows.is_file() {
        let helper_windows_name = format!("warp-installer-{}-windows-x64.exe", options.version);
        let helper_windows_asset = helper_root.join(&helper_windows_name);
        copy_file(&helper_windows, &helper_windows_asset)?;
        sums.push_str(&format!(
            "{}  helper/{helper_windows_name}\n",
            digest_of_file(&helper_windows_asset)?.trim_start_matches("sha256:")
        ));
    }
    write_text(&options.out.join("SHA256SUMS"), &sums)?;
    println!(
        "suite {} assembled under {}",
        options.version,
        options.out.display()
    );
    Ok(())
}

fn linux_payload_files(payload: &Path) -> anyhow::Result<Vec<String>> {
    let mut files = Vec::new();
    let bin = payload.join("bin");
    if bin.is_dir() {
        for entry in fs::read_dir(&bin).with_context(|| format!("read {}", bin.display()))? {
            let entry = entry?;
            if entry.path().is_file() {
                files.push(format!("bin/{}", entry.file_name().to_string_lossy()));
            }
        }
    }
    for directory in ["applications", "icons", "share"] {
        let source = payload.join(directory);
        if source.is_dir() {
            for relative in walk_files(&source, &[])? {
                let inner = relative_slash(&source, &source.join(relative))?;
                files.push(format!("{directory}/{inner}"));
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn linux_executable(app: &super::config::App, files: &[String]) -> Option<String> {
    let bins = files
        .iter()
        .filter_map(|file| file.strip_prefix("bin/"))
        .collect::<BTreeSet<_>>();
    let candidates = [
        app.manifest.gui_bin.as_deref(),
        Some(app.package()),
        Some(app.name.as_str()),
    ];
    for candidate in candidates.into_iter().flatten() {
        if bins.contains(candidate) {
            return Some(format!("bin/{candidate}"));
        }
    }
    // The build picks the first sorted binary when neither gui_bin nor the
    // package name names one.
    bins.into_iter().next().map(|bin| format!("bin/{bin}"))
}

fn windows_payload_files(destination: &Path, app_name: &str) -> anyhow::Result<Vec<String>> {
    let mut files = Vec::new();
    for relative in walk_files(destination, &[])? {
        let inner = relative_slash(destination, &destination.join(relative))?;
        files.push(format!("apps/{app_name}/{inner}"));
    }
    files.sort();
    Ok(files)
}

fn windows_executable(destination: &Path, app: &super::config::App) -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(gui) = app.manifest.gui_bin.as_deref() {
        candidates.push(format!("{gui}.exe"));
    }
    candidates.push(format!("{}.exe", app.package()));
    candidates.push(format!("{}.exe", app.name));
    for candidate in candidates {
        if destination.join(&candidate).is_file() {
            return Some(format!("apps/{}/{candidate}", app.name));
        }
    }
    let mut exes = fs::read_dir(destination)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.to_ascii_lowercase().ends_with(".exe").then_some(name)
        })
        .collect::<Vec<_>>();
    exes.sort();
    let executable = exes.into_iter().next()?;
    Some(format!("apps/{}/{executable}", app.name))
}

fn bundle_package(
    app: &super::config::App,
    platform: &str,
    files: Vec<String>,
    executable: Option<String>,
    suite_version: &str,
) -> anyhow::Result<package::BundlePackage> {
    let id = PackageId::app(app.app_id())
        .with_context(|| format!("package id for app `{}`", app.name))?;
    // The release is pinned by tag; a linked checkout may be ahead of it.
    let tag = app.pin.tag.trim();
    let tag_version = tag.strip_prefix('v').unwrap_or(tag);
    let version = if !tag_version.is_empty() {
        tag_version.to_string()
    } else if let Some(version) = app
        .version
        .as_deref()
        .map(str::trim)
        .filter(|version| !version.is_empty())
    {
        version.to_string()
    } else {
        suite_version.to_string()
    };
    Ok(package::BundlePackage {
        kind: id.kind(),
        id,
        name: app.display_name(),
        version,
        platform: platform.to_string(),
        files,
        requires: Vec::new(),
        executable,
    })
}

fn slash_relative_path(relative: &Path) -> String {
    relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Stage one configured plugin package into a platform bundle and build its
/// package-index entry. A plugin whose manifest declares executables for other
/// platforms only is left out of this bundle; a declared executable that is
/// missing from the package is an error.
fn stage_bundle_plugin(
    suite: &Suite,
    plugin: &plugins::SuitePlugin,
    platform: &str,
    bundle: &Path,
) -> anyhow::Result<Option<package::BundlePackage>> {
    let platform_key = if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    };
    if !plugin.manifest.supports(platform) {
        return Ok(None);
    }
    if plugin.manifest.is_native() {
        return stage_native_bundle_plugin(suite, plugin, platform, platform_key, bundle);
    }
    let executable = match plugin.manifest.executable_for(platform_key) {
        Some(executable) => Some(executable.to_string()),
        None if plugin.manifest.executable.is_empty() => None,
        None => return Ok(None),
    };
    let files = plugins::package_files(plugin.dir())?;
    let listed: BTreeSet<String> = files.iter().map(|file| slash_relative_path(file)).collect();
    if !listed.contains(plugins::PLUGIN_MANIFEST_FILE) {
        bail!(
            "plugin `{}` package is missing {}",
            plugin.id,
            plugins::PLUGIN_MANIFEST_FILE
        );
    }
    let executable_relative = match &executable {
        Some(executable) => {
            let normalized = plugins::normalize_manifest_path(executable);
            if !listed.contains(&normalized) {
                bail!(
                    "plugin `{}` is missing its declared {platform_key} executable {executable:?}",
                    plugin.id
                );
            }
            Some(normalized)
        }
        None => None,
    };
    let id = plugin.id.name();
    let destination_root = bundle.join("plugins").join(id);
    let mut owned = Vec::with_capacity(files.len());
    for relative in &files {
        let relative = slash_relative_path(relative);
        let source = plugin.dir().join(&relative);
        let destination = destination_root.join(&relative);
        copy_file(&source, &destination)?;
        if platform == "linux-x64" && executable_relative.as_deref() == Some(relative.as_str()) {
            make_executable(&destination)?;
        }
        owned.push(format!("plugins/{id}/{relative}"));
    }
    owned.sort();
    let executable = executable_relative.map(|relative| format!("plugins/{id}/{relative}"));
    Ok(Some(package::BundlePackage {
        id: plugin.id.clone(),
        kind: plugin.id.kind(),
        name: plugin.manifest.name.clone(),
        version: plugin.manifest.version.clone(),
        platform: platform.to_string(),
        files: owned,
        requires: plugin.requires.clone(),
        executable,
    }))
}

/// Stage a native plugin into a platform bundle from its built payload under
/// `dist/<platform>/plugins/<id>/`. The host platform is built on demand when
/// no payload exists; another platform's payload must already have been built
/// on that platform (or copied into its dist directory).
fn stage_native_bundle_plugin(
    suite: &Suite,
    plugin: &plugins::SuitePlugin,
    platform: &str,
    platform_key: &str,
    bundle: &Path,
) -> anyhow::Result<Option<package::BundlePackage>> {
    let Some(declared_library) = plugin.manifest.library_for(platform_key) else {
        return Ok(None);
    };
    let archive_name = package::archive_name(plugin.id.name(), &plugin.manifest.version, platform)?;
    let payload_name = archive_name
        .strip_suffix(".zip")
        .or_else(|| archive_name.strip_suffix(".tar.gz"))
        .unwrap_or(&archive_name);
    let payload_dir =
        build::plugin_dist_dir(&suite.root, plugin.id.name(), platform).join(payload_name);
    if !payload_dir.is_dir() {
        if platform == super::support::host_platform() {
            build::build_suite_plugin(
                suite,
                plugin,
                &BuildOptions {
                    require_clean: false,
                },
            )
            .with_context(|| format!("build native plugin `{}` for suite assembly", plugin.id))?;
        } else {
            bail!(
                "native plugin `{}` has no built {platform} payload at {}; build it on a {platform} host with `warp-installer build --plugin {}` before assembling this bundle",
                plugin.id,
                payload_dir.display(),
                plugin.entry
            );
        }
    }
    verify_native_plugin_payload(plugin, platform_key, &payload_dir)?;

    let id = plugin.id.name();
    let destination_root = bundle.join("plugins").join(id);
    let files = plugins::staged_package_files(&payload_dir)?;
    let mut owned = Vec::with_capacity(files.len());
    for relative in &files {
        let relative = slash_relative_path(relative);
        copy_file(
            &payload_dir.join(&relative),
            &destination_root.join(&relative),
        )?;
        owned.push(format!("plugins/{id}/{relative}"));
    }
    owned.sort();
    let library_relative = plugins::normalize_manifest_path(declared_library);
    if !owned
        .iter()
        .any(|file| file == &format!("plugins/{id}/{library_relative}"))
    {
        bail!(
            "native plugin `{}` payload is missing its declared {platform_key} library {declared_library:?}",
            plugin.id
        );
    }
    Ok(Some(package::BundlePackage {
        id: plugin.id.clone(),
        kind: plugin.id.kind(),
        name: plugin.manifest.name.clone(),
        version: plugin.manifest.version.clone(),
        platform: platform.to_string(),
        files: owned,
        requires: plugin.requires.clone(),
        executable: None,
    }))
}

/// Verify a staged native plugin payload for one platform before it enters a
/// bundle: the manifest matches the configured source exactly and the payload
/// contains only `plugin.json` plus the declared platform library.
fn verify_native_plugin_payload(
    plugin: &plugins::SuitePlugin,
    platform_key: &str,
    payload_dir: &Path,
) -> anyhow::Result<()> {
    let packaged =
        plugins::PluginManifest::from_source_package(payload_dir).with_context(|| {
            format!(
                "validate native plugin `{}` payload at {}",
                plugin.id,
                payload_dir.display()
            )
        })?;
    if packaged != plugin.manifest {
        bail!(
            "native plugin `{}` staged payload manifest does not match the configured source; rebuild it with `warp-installer build --plugin {}`",
            plugin.id,
            plugin.entry
        );
    }
    let library = packaged.library_for(platform_key).ok_or_else(|| {
        anyhow::anyhow!(
            "native plugin `{}` has no {platform_key} library",
            plugin.id
        )
    })?;
    packaged.library_path_for(platform_key, payload_dir)?;
    let mut expected = vec![
        plugins::PLUGIN_MANIFEST_FILE.to_string(),
        plugins::normalize_manifest_path(library),
    ];
    expected.sort();
    let mut actual = plugins::staged_package_files(payload_dir)?
        .iter()
        .map(|file| slash_relative_path(file))
        .collect::<Vec<_>>();
    actual.sort();
    if actual != expected {
        bail!(
            "native plugin `{}` staged payload must contain only plugin.json and {library:?}",
            plugin.id
        );
    }
    Ok(())
}

fn finish_index(
    packages: Vec<package::BundlePackage>,
    shared: &[&str],
) -> anyhow::Result<package::BundlePackageIndex> {
    let mut claims: BTreeMap<String, usize> = BTreeMap::new();
    for package in &packages {
        for file in &package.files {
            *claims.entry(file.clone()).or_default() += 1;
        }
    }
    let mut finalized = Vec::with_capacity(packages.len());
    for mut package in packages {
        // A file two packages ship, or a bundle file the installer owns, is
        // shared and stays unowned so no package can remove it on its own.
        package.files.retain(|file| {
            !shared.contains(&file.as_str()) && claims.get(file.as_str()).copied() == Some(1)
        });
        package.files.sort();
        if let Some(executable) = &package.executable
            && !package.files.iter().any(|file| file == executable)
        {
            package.executable = None;
        }
        finalized.push(package);
    }
    finalized.sort_by(|left, right| left.id.cmp(&right.id));
    let index = package::BundlePackageIndex::new(finalized);
    index.validate()?;
    Ok(index)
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

/// Build the kit source snapshot, its fact file and checksums under
/// `dist/kits/`. The snapshot is named by the kit line's version, not by the
/// suite version: the two lines move independently.
pub fn kit_build(root: &Path) -> anyhow::Result<PathBuf> {
    if !git::is_repo(root) {
        bail!(
            "{} is not a git checkout; kit packaging uses git archive",
            root.display()
        );
    }
    let facts = facts::facts_for(root)?;
    let kit = facts::read_kit_facts(root)?;
    let out = root.join("dist").join("kits");
    fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
    let archive_name = format!("warp-suite-kits-{}.tar.gz", kit.version);
    let archive = out.join(&archive_name);
    let prefix = format!("warp-suite-kits-{}/", kit.version);
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .args(["archive", "--format=tar.gz"])
        .arg(format!("--prefix={prefix}"))
        .arg(format!("--output={}", archive.display()))
        .arg("HEAD")
        .args([
            "kits",
            "Cargo.toml",
            "Cargo.lock",
            "version.toml",
            "rust-toolchain.toml",
            ".cargo",
        ]);
    let output = super::support::output_of(command, "git archive")?;
    super::support::require_success(output, "git archive")?;
    let kit_file = out.join("kits.toml");
    let mut kit_text = format!(
        "# Generated by warp-installer kit build. App repos pin the tag, not this file.\n\
         [kit]\nversion = \"{}\"\ncommit = \"{}\"\ntag = \"kits-v{}\"\n",
        kit.version, facts.commit, kit.version
    );
    kit_text.push_str("\n[kit.crates]\n");
    for (name, version) in &kit.crates {
        kit_text.push_str(&format!("{name} = \"{version}\"\n"));
    }
    write_text(&kit_file, &kit_text)?;
    let sums = format!(
        "{}  {archive_name}\n{}  kits.toml\n",
        digest_of_file(&archive)?.trim_start_matches("sha256:"),
        digest_of_file(&kit_file)?.trim_start_matches("sha256:")
    );
    write_text(&out.join("SHA256SUMS"), &sums)?;
    Ok(archive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, text).expect("write");
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn assembles_one_linux_and_one_windows_suite_without_rebuilding() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        fs::create_dir_all(root.join("scripts/deploy")).expect("mkdir");
        write(
            &root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n[kits]\ntag = \"kits-v0.1.0\"\n\
             [apps.app1]\nrepo = \"example/app1\"\ntag = \"v0.1.0\"\n",
        );
        for name in [
            "bundle-install.sh",
            "install.cmd",
            "uninstall.cmd",
            "README-windows.txt",
        ] {
            write(&root.join("scripts/deploy").join(name), name);
        }
        let artifacts = tmp.path().join("artifacts");
        let linux_payload = tmp.path().join("linux-payload");
        write(&linux_payload.join("bin/app1"), "binary");
        write(
            &linux_payload.join("applications/app1.desktop"),
            "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/app1\n",
        );
        write(
            &linux_payload.join("icons/hicolor/16x16/apps/app1.png"),
            "png",
        );
        write(&linux_payload.join("share/app1/data"), "data");
        let app_dir = artifacts.join("app1");
        fs::create_dir_all(&app_dir).expect("mkdir");
        package::create_tar_gz(
            &linux_payload,
            "app1-0.1.0-linux",
            &app_dir.join("app1-0.1.0-linux.tar.gz"),
        )
        .expect("linux tar");
        let windows_payload = tmp.path().join("windows-payload");
        write(&windows_payload.join("app1.exe"), "windows binary");
        package::create_zip(
            &windows_payload,
            &app_dir.join("app1-0.1.0-windows-x64.zip"),
        )
        .expect("windows zip");
        write(&artifacts.join("helper/warp-installer"), "linux helper");
        write(
            &artifacts.join("helper/warp-installer.exe"),
            "windows helper",
        );
        let out = tmp.path().join("dist");
        assemble(
            &root,
            &AssembleOptions {
                version: "0.1.0".to_string(),
                artifacts: artifacts.clone(),
                out: out.clone(),
                helper_linux: None,
                helper_windows: None,
            },
        )
        .expect("assemble");

        let linux_tar = out.join("linux/warp-suite-0.1.0-linux.tar.gz");
        assert!(linux_tar.is_file());
        let unpacked = tmp.path().join("linux-unpacked");
        package::extract_tar_gz(&linux_tar, &unpacked).expect("extract");
        let bundle = package::payload_root(&unpacked).expect("root");
        assert!(bundle.join("bin/app1").is_file());
        assert!(bundle.join("bin/warp-installer").is_file());
        // Existing app builds still look for the old helper name.
        assert!(bundle.join("bin/warp-suite").is_file());
        assert!(bundle.join("applications/app1.desktop").is_file());
        assert!(bundle.join("icons/hicolor/16x16/apps/app1.png").is_file());
        assert!(bundle.join("share/app1/data").is_file());
        assert!(bundle.join("bundle-install.sh").is_file());
        let index: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(bundle.join("package-index.json")).expect("linux package index"),
        )
        .expect("linux package index json");
        assert_eq!(index["schema_version"], 1);
        let packages = index["packages"].as_array().expect("linux packages");
        assert_eq!(packages.len(), 1, "{index}");
        assert_eq!(packages[0]["id"], "app:app1");
        assert_eq!(packages[0]["kind"], "app");
        assert_eq!(packages[0]["name"], "App1");
        assert_eq!(packages[0]["version"], "0.1.0");
        assert_eq!(packages[0]["platform"], "linux-x64");
        assert_eq!(packages[0]["executable"], "bin/app1");
        assert_eq!(packages[0]["requires"], serde_json::json!([]));
        let files = packages[0]["files"].as_array().expect("linux files");
        let mut files: Vec<&str> = files
            .iter()
            .map(|file| file.as_str().expect("file string"))
            .collect();
        files.sort_unstable();
        assert_eq!(
            files,
            [
                "applications/app1.desktop",
                "bin/app1",
                "icons/hicolor/16x16/apps/app1.png",
                "share/app1/data",
            ],
            "{index}"
        );
        let revisions = fs::read_to_string(bundle.join("REVISIONS.txt")).expect("revisions");
        assert!(
            revisions.contains("suite 0.1.0 commit unknown channel dev"),
            "{revisions}"
        );
        assert!(revisions.contains("kits kits-v0.1.0"), "{revisions}");
        assert!(revisions.contains("app app1 v0.1.0"), "{revisions}");

        let windows_zip = out.join("windows/warp-suite-0.1.0-windows-x64.zip");
        assert!(windows_zip.is_file());
        let unpacked_win = tmp.path().join("windows-unpacked");
        package::extract_zip(&windows_zip, &unpacked_win).expect("unzip");
        let win_bundle = unpacked_win.join("warp-suite-0.1.0-windows-x64");
        assert!(win_bundle.join("warp-installer.exe").is_file());
        // Existing app builds still look for the old helper name.
        assert!(win_bundle.join("warp-suite.exe").is_file());
        assert!(win_bundle.join("apps/app1/app1.exe").is_file());
        assert!(win_bundle.join("install.cmd").is_file());
        assert!(win_bundle.join("README.txt").is_file());
        let windows_index: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(win_bundle.join("package-index.json"))
                .expect("windows package index"),
        )
        .expect("windows package index json");
        assert_eq!(windows_index["schema_version"], 1);
        let packages = windows_index["packages"]
            .as_array()
            .expect("windows packages");
        assert_eq!(packages.len(), 1, "{windows_index}");
        assert_eq!(packages[0]["id"], "app:app1");
        assert_eq!(packages[0]["kind"], "app");
        assert_eq!(packages[0]["name"], "App1");
        assert_eq!(packages[0]["version"], "0.1.0");
        assert_eq!(packages[0]["platform"], "windows-x64");
        assert_eq!(packages[0]["executable"], "apps/app1/app1.exe");
        assert_eq!(packages[0]["requires"], serde_json::json!([]));
        assert_eq!(
            packages[0]["files"],
            serde_json::json!(["apps/app1/app1.exe"])
        );
        assert!(
            !unpacked_win
                .join("warp-suite-0.1.0-windows-x64.zip")
                .exists(),
            "the archive must not contain itself"
        );
        assert!(
            !out.join("windows/warp-suite-0.1.0-windows-x64").exists(),
            "the Windows staging directory is removed after zipping"
        );
        let sums = fs::read_to_string(out.join("SHA256SUMS")).expect("sums");
        assert!(
            sums.contains("linux/warp-suite-0.1.0-linux.tar.gz"),
            "{sums}"
        );
        assert!(
            sums.contains("windows/warp-suite-0.1.0-windows-x64.zip"),
            "{sums}"
        );
        let helper_linux = out.join("helper/warp-installer-0.1.0-linux-x64");
        let helper_windows = out.join("helper/warp-installer-0.1.0-windows-x64.exe");
        assert!(helper_linux.is_file());
        assert!(helper_windows.is_file());
        assert!(
            sums.contains("helper/warp-installer-0.1.0-linux-x64"),
            "{sums}"
        );
        assert!(
            sums.contains("helper/warp-installer-0.1.0-windows-x64.exe"),
            "{sums}"
        );
    }

    #[test]
    fn assemble_leaves_files_claimed_by_two_apps_unowned() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("suite");
        fs::create_dir_all(root.join("scripts/deploy")).expect("mkdir");
        write(
            &root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n[kits]\ntag = \"kits-v0.1.0\"\n\
             [apps.app1]\nrepo = \"example/app1\"\ntag = \"v0.1.0\"\n\
             [apps.app2]\nrepo = \"example/app2\"\ntag = \"v0.2.0\"\n",
        );
        write(&root.join("scripts/deploy/bundle-install.sh"), "install");
        let artifacts = tmp.path().join("artifacts");
        for (app, version) in [("app1", "0.1.0"), ("app2", "0.2.0")] {
            let payload = tmp.path().join(format!("{app}-payload"));
            write(&payload.join(format!("bin/{app}")), "binary");
            write(&payload.join("share/common/shared.txt"), "shared");
            let app_dir = artifacts.join(app);
            fs::create_dir_all(&app_dir).expect("mkdir");
            package::create_tar_gz(
                &payload,
                &format!("{app}-{version}-linux"),
                &app_dir.join(format!("{app}-{version}-linux.tar.gz")),
            )
            .expect("linux tar");
        }
        write(&artifacts.join("helper/warp-installer"), "linux helper");
        let out = tmp.path().join("dist");
        assemble(
            &root,
            &AssembleOptions {
                version: "0.1.0".to_string(),
                artifacts,
                out: out.clone(),
                helper_linux: None,
                helper_windows: None,
            },
        )
        .expect("assemble");
        let unpacked = tmp.path().join("linux-unpacked");
        package::extract_tar_gz(&out.join("linux/warp-suite-0.1.0-linux.tar.gz"), &unpacked)
            .expect("extract");
        let bundle = package::payload_root(&unpacked).expect("root");
        assert!(bundle.join("share/common/shared.txt").is_file());
        let index: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(bundle.join("package-index.json")).expect("package index"),
        )
        .expect("package index json");
        let packages = index["packages"].as_array().expect("packages");
        assert_eq!(packages.len(), 2, "{index}");
        for package in packages {
            let id = package["id"].as_str().expect("id");
            let files = package["files"]
                .as_array()
                .expect("files")
                .iter()
                .map(|file| file.as_str().expect("file"))
                .collect::<Vec<_>>();
            let binary = format!("bin/{}", id.trim_start_matches("app:"));
            assert!(files.contains(&binary.as_str()), "{id}: {files:?}");
            assert!(
                !files.contains(&"share/common/shared.txt"),
                "{id}: {files:?}"
            );
            assert!(
                !files.iter().any(|file| file.starts_with("bin/warp-")),
                "{id}: {files:?}"
            );
        }
        assert_eq!(packages[0]["version"], "0.1.0", "{index}");
        assert_eq!(packages[1]["version"], "0.2.0", "{index}");
    }

    #[test]
    fn kit_build_writes_an_archive_facts_and_checksums() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("kit");
        write(
            &root.join("version.toml"),
            "version = \"0.5.0\"\n\n[kit]\nversion = \"0.4.0\"\n\n\
             [kit.crates]\nwarpui-kit-core = \"0.4.0\"\n\n[engine]\nversion = \"0.1.0\"\n",
        );
        write(&root.join("Cargo.toml"), "[workspace]\n");
        write(&root.join("Cargo.lock"), "lock");
        write(
            &root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.100\"\n",
        );
        write(&root.join(".cargo/config.toml"), "[build]\n");
        write(
            &root.join("kits/k1/Cargo.toml"),
            "[package]\nname = \"k1\"\n",
        );
        write(&root.join("kits/k1/src/lib.rs"), "pub fn kit() {}\n");
        git(&root, &["init", "--quiet", "-b", "main"]);
        git(&root, &["config", "user.email", "test@example.com"]);
        git(&root, &["config", "user.name", "Test"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "--quiet", "-m", "init"]);
        let archive = kit_build(&root).expect("kit build");
        assert!(archive.is_file());
        assert!(archive.ends_with("dist/kits/warp-suite-kits-0.4.0.tar.gz"));
        let unpacked = tmp.path().join("unpacked");
        package::extract_tar_gz(&archive, &unpacked).expect("extract");
        let bundle = package::payload_root(&unpacked).expect("root");
        assert!(bundle.join("kits/k1/Cargo.toml").is_file());
        assert!(bundle.join(".cargo/config.toml").is_file());
        assert!(bundle.join("version.toml").is_file());
        let facts = fs::read_to_string(root.join("dist/kits/kits.toml")).expect("facts");
        assert!(facts.contains("version = \"0.4.0\""), "{facts}");
        assert!(facts.contains("tag = \"kits-v0.4.0\""), "{facts}");
        assert!(facts.contains("[kit.crates]"), "{facts}");
        assert!(facts.contains("warpui-kit-core = \"0.4.0\""), "{facts}");
        let sums = fs::read_to_string(root.join("dist/kits/SHA256SUMS")).expect("sums");
        assert!(sums.contains("  warp-suite-kits-0.4.0.tar.gz"), "{sums}");
        assert!(sums.contains("  kits.toml"), "{sums}");
    }
}
