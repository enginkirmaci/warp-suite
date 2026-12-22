//! Combined-suite assembly from pinned app releases and kit packaging. Neither
//! operation rebuilds an application.

use anyhow::{Context, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::config::Suite;
use super::facts;
use super::git;
use super::package;
use super::support::{copy_file, copy_tree, digest_of_file, write_text};

#[derive(Clone, Debug)]
pub struct AssembleOptions {
    pub version: String,
    pub artifacts: PathBuf,
    pub out: PathBuf,
    pub helper_linux: Option<PathBuf>,
    pub helper_windows: Option<PathBuf>,
}

fn find_artifact(dir: &Path, suffix: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.is_file()
                && path
                    .file_name()
                    .map(|name| name.to_string_lossy().ends_with(suffix))
                    .unwrap_or(false)
        })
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
    let _ = fs::remove_dir_all(&linux_bundle);
    let _ = fs::remove_file(linux_root.join(format!("{bundle_name_linux}.tar.gz")));
    let _ = fs::remove_dir_all(&windows_root);
    let _ = fs::remove_dir_all(&helper_root);
    fs::create_dir_all(linux_bundle.join("bin"))?;
    fs::create_dir_all(linux_bundle.join("applications"))?;
    fs::create_dir_all(linux_bundle.join("icons"))?;
    fs::create_dir_all(windows_bundle.join("apps"))?;

    let mut linux_seen = false;
    let mut windows_seen = false;
    let tmp = tempfile::tempdir().context("create suite assembly temp directory")?;
    for app in &suite.apps {
        let artifact_dir = options.artifacts.join(&app.name);
        if !artifact_dir.is_dir() {
            bail!("missing downloaded release: {}", artifact_dir.display());
        }
        let linux_tar = find_artifact(&artifact_dir, "-linux.tar.gz");
        if let Some(tarball) = linux_tar {
            linux_seen = true;
            let unpack = tmp.path().join(format!("{}-linux", app.name));
            let _ = fs::remove_dir_all(&unpack);
            package::extract_tar_gz(&tarball, &unpack)?;
            let payload = package::payload_root(&unpack)?;
            for directory in ["bin", "applications", "icons", "share"] {
                let source = payload.join(directory);
                if source.is_dir() {
                    copy_tree(&source, &linux_bundle.join(directory))?;
                }
            }
        }
        let windows_zip = find_artifact(&artifact_dir, "-windows-x64.zip");
        if let Some(zip) = windows_zip {
            windows_seen = true;
            let destination = windows_bundle.join("apps").join(&app.name);
            let _ = fs::remove_dir_all(&destination);
            package::extract_zip(&zip, &destination)?;
        }
        println!("assembled {} {}", app.name, app.pin.tag);
    }
    if !linux_seen {
        bail!("no Linux bundle in any pinned app release");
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
    write_text(&linux_bundle.join("REVISIONS.txt"), &revisions)?;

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
