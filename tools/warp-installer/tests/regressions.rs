//! Regression tests for bugs that previously required a real git checkout or
//! specific failure ordering to surface. Every test uses a scratch `HOME` and
//! temporary directories only.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use warp_installer::engine::build;
use warp_installer::engine::package;
use warp_installer::engine::suite::{self, AssembleOptions};
use warp_installer::engine::support;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_warp-installer")
}

fn host_platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else {
        "linux-x64"
    }
}

fn platform_key() -> &'static str {
    if cfg!(windows) { "windows" } else { "linux" }
}

fn run(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .output()
        .expect("run warp-installer")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_git(dir: &Path) {
    fs::create_dir_all(dir).expect("mkdir git root");
    git(dir, &["init", "--quiet", "-b", "main"]);
    git(dir, &["config", "user.email", "test@example.com"]);
    git(dir, &["config", "user.name", "Test"]);
}

fn write_file(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(path, body).expect("write file");
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("chmod");
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn process_manifest(id: &str, version: &str) -> String {
    let exe = if cfg!(windows) {
        format!("bin/{id}.exe")
    } else {
        format!("bin/{id}")
    };
    json!({
        "schema_version": 1,
        "id": id,
        "name": id,
        "description": "regression test plugin",
        "version": version,
        "executable": { platform_key(): exe },
        "requires": []
    })
    .to_string()
}

/// Stage a process plugin payload inside `<suite>/dist/...` (an ignored
/// directory inside a git work tree) and its matching source `plugin.json`.
fn stage_process_plugin(suite_root: &Path, id: &str, version: &str, extra_file: Option<&str>) {
    let manifest = process_manifest(id, version);
    write_file(
        &suite_root.join("sources").join(id).join("plugin.json"),
        &manifest,
    );
    let archive = package::archive_name(id, version, host_platform()).expect("archive name");
    let payload_name = archive
        .strip_suffix(".zip")
        .or_else(|| archive.strip_suffix(".tar.gz"))
        .unwrap_or(&archive);
    let payload = build::plugin_dist_dir(suite_root, id, host_platform()).join(payload_name);
    write_file(&payload.join("plugin.json"), &manifest);
    let exe_rel = if cfg!(windows) {
        format!("bin/{id}.exe")
    } else {
        format!("bin/{id}")
    };
    write_file(&payload.join(&exe_rel), &format!("{id}-{version} binary"));
    make_executable(&payload.join(&exe_rel));
    let source_exe = suite_root.join("sources").join(id).join(&exe_rel);
    write_file(&source_exe, &format!("{id}-{version} source binary"));
    make_executable(&source_exe);
    if let Some(extra) = extra_file {
        write_file(&payload.join(extra), "extra payload file");
    }
}

fn commit_sources(root: &Path) {
    write_file(&root.join(".gitignore"), "/dist/\n");
    git(root, &["add", ".gitignore", "suite.toml", "sources"]);
    git(
        root,
        &[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=Test",
            "commit",
            "--quiet",
            "-m",
            "track plugin sources",
        ],
    );
}

fn suite_with_plugins(root: &Path) -> PathBuf {
    fs::create_dir_all(root).expect("mkdir suite");
    write_file(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = []\n",
    );
    write_file(
        &root.join("suite.toml"),
        concat!(
            "[suite]\nversion = \"0.1.0\"\n",
            "[plugins.plug-a]\npath = \"sources/plug-a\"\nrequires = []\n",
            "[plugins.plug-b]\npath = \"sources/plug-b\"\nrequires = []\n"
        ),
    );
    root.to_path_buf()
}

#[test]
fn local_build_plugin_installs_and_updates_from_git_ignored_dist() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let root = suite_with_plugins(&tmp.path().join("suite"));
    init_git(&root);
    let root_str = root.to_str().expect("utf8 root");

    stage_process_plugin(&root, "plug-a", "1.0.0", Some("extra.txt"));
    stage_process_plugin(&root, "plug-b", "1.0.0", None);
    commit_sources(&root);

    let first = run(
        &home,
        tmp.path(),
        &[
            "install", "--local", "--plugin", "plug-a", "--plugin", "plug-b", "--root", root_str,
        ],
    );
    assert!(first.status.success(), "{}", text(&first));

    let plugin_a_dir = home.join(".warp/station/plugins/plug-a");
    assert_eq!(
        fs::read_to_string(plugin_a_dir.join("bin/plug-a")).expect("installed binary"),
        "plug-a-1.0.0 binary"
    );
    assert!(plugin_a_dir.join("extra.txt").is_file());
    let packages_path = home.join(".warp/packages.json");
    let registry: Value =
        serde_json::from_str(&fs::read_to_string(&packages_path).expect("read packages.json"))
            .expect("parse packages.json");
    for id in ["plugin:plug-a", "plugin:plug-b"] {
        let files = registry["packages"][id]["files"]
            .as_array()
            .unwrap_or_else(|| panic!("{id} must have a non-empty files list: {registry}"));
        assert!(!files.is_empty(), "{id} recorded zero files");
    }

    write_file(
        &home.join(".warp/station/plugin-data/plug-a/user.txt"),
        "user data",
    );
    // Re-stage v1.1.0 dropping extra.txt, as a real local build would.
    let plugin_a_dist = build::plugin_dist_dir(&root, "plug-a", host_platform());
    fs::remove_dir_all(&plugin_a_dist).expect("clean old staged dir");
    stage_process_plugin(&root, "plug-a", "1.1.0", None);

    let update = run(
        &home,
        tmp.path(),
        &[
            "install", "--local", "--plugin", "plug-a", "--root", root_str,
        ],
    );
    assert!(update.status.success(), "{}", text(&update));
    assert_eq!(
        fs::read_to_string(plugin_a_dir.join("bin/plug-a")).expect("updated binary"),
        "plug-a-1.1.0 binary"
    );
    assert!(
        !plugin_a_dir.join("extra.txt").exists(),
        "stale file removed"
    );
    assert_eq!(
        fs::read_to_string(home.join(".warp/station/plugin-data/plug-a/user.txt"))
            .expect("plugin data survives"),
        "user data"
    );
    let updated: Value =
        serde_json::from_str(&fs::read_to_string(&packages_path).expect("read registry"))
            .expect("parse registry");
    assert_eq!(updated["packages"]["plugin:plug-a"]["version"], "1.1.0");
    assert!(
        !updated["packages"]["plugin:plug-a"]["files"]
            .as_array()
            .expect("files")
            .iter()
            .any(|file| file.as_str().is_some_and(|f| f.ends_with("extra.txt"))),
        "registry drops stale file: {updated}"
    );
}

#[test]
fn install_local_partial_plugin_failure_records_completed_plugins() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let root = suite_with_plugins(&tmp.path().join("suite"));
    init_git(&root);
    let root_str = root.to_str().expect("utf8 root");
    stage_process_plugin(&root, "plug-a", "1.0.0", None);
    stage_process_plugin(&root, "plug-b", "1.0.0", None);
    commit_sources(&root);

    // Make plug-b's copy fail on a destination that is a directory.
    let blocked = home.join(".warp/station/plugins/plug-b/plugin.json");
    fs::create_dir_all(&blocked).expect("block plugin.json with directory");

    let failed = run(
        &home,
        tmp.path(),
        &[
            "install", "--local", "--plugin", "plug-a", "--plugin", "plug-b", "--root", root_str,
        ],
    );
    assert!(!failed.status.success(), "second plugin must fail");
    assert!(
        home.join(".warp/station/plugins/plug-a/plugin.json")
            .is_file(),
        "plug-a files were written"
    );

    let registry: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".warp/packages.json")).expect("read"))
            .expect("parse packages.json");
    assert!(
        registry["packages"]["plugin:plug-a"]["files"].is_array(),
        "completed plugin must be recorded in packages.json: {registry}"
    );

    let off = run(
        &home,
        tmp.path(),
        &["packages", "off", "plugin:plug-a", "--yes"],
    );
    assert!(off.status.success(), "{}", text(&off));
    assert!(
        !home
            .join(".warp/station/plugins/plug-a/plugin.json")
            .exists(),
        "packages off removes plug-a's recorded files"
    );
}

#[test]
fn local_plugin_source_overlapping_install_dir_is_refused_and_copy_self_is_safe() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let install_dir = home.join(".warp/station/plugins/self-plug");
    let manifest = process_manifest("self-plug", "1.0.0");
    write_file(&install_dir.join("plugin.json"), &manifest);
    let exe = if cfg!(windows) {
        "bin/self-plug.exe"
    } else {
        "bin/self-plug"
    };
    write_file(&install_dir.join(exe), "original binary bytes");
    make_executable(&install_dir.join(exe));

    let source_file = install_dir.join("plugin.json");
    support::copy_file(&source_file, &source_file).expect("self copy is a no-op");
    assert_eq!(
        fs::read_to_string(&source_file).expect("read after self copy"),
        manifest
    );

    write_local_source(&home, "plugin:self-plug", &install_dir);
    let on_self = run(
        &home,
        tmp.path(),
        &[
            "packages",
            "on",
            "plugin:self-plug",
            "--source",
            "local-plugin",
        ],
    );
    assert!(!on_self.status.success(), "{}", text(&on_self));
    assert_eq!(
        fs::read_to_string(&source_file).expect("source untouched"),
        manifest
    );

    #[cfg(unix)]
    {
        let alias = home.join("alias-source");
        std::os::unix::fs::symlink(&install_dir, &alias).expect("symlink alias");
        write_local_source(&home, "plugin:self-plug", &alias);
        let on_alias = run(
            &home,
            tmp.path(),
            &[
                "packages",
                "on",
                "plugin:self-plug",
                "--source",
                "local-plugin",
            ],
        );
        assert!(!on_alias.status.success(), "{}", text(&on_alias));
        assert_eq!(
            fs::read_to_string(&source_file).expect("source untouched via symlink"),
            manifest
        );
    }
}

fn write_local_source(home: &Path, package_id: &str, folder: &Path) {
    write_file(
        &home.join(".warp/packages.json"),
        &serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "packages": {},
            "local_sources": {
                package_id: { "kind": "local-plugin", "folder": folder }
            }
        }))
        .expect("serialize packages.json"),
    );
}

#[test]
fn local_plugin_platform_mismatch_is_rejected() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let other_key = if platform_key() == "linux" {
        "windows"
    } else {
        "linux"
    };
    let folder = tmp.path().join("foreign-src");
    let rel_exe = if other_key == "windows" {
        "bin/foreign.exe"
    } else {
        "bin/foreign"
    };
    write_file(
        &folder.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "foreign",
            "name": "Foreign",
            "description": "other platform only",
            "version": "1.0.0",
            "platforms": [other_key],
            "executable": { other_key: rel_exe }
        })
        .to_string(),
    );
    write_file(&folder.join(rel_exe), "foreign binary");
    make_executable(&folder.join(rel_exe));
    write_local_source(&home, "plugin:foreign", &folder);

    let on = run(
        &home,
        tmp.path(),
        &[
            "packages",
            "on",
            "plugin:foreign",
            "--source",
            "local-plugin",
        ],
    );
    let rendered = text(&on);
    assert!(!on.status.success(), "{rendered}");
    assert!(rendered.contains("not available on"), "{rendered}");
    assert!(
        !home.join(".warp/station/plugins/foreign").exists(),
        "unsupported plugin must not install"
    );
}

#[test]
fn explicit_unsupported_app_is_an_error_in_build() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let root = tmp.path().join("suite");
    fs::create_dir_all(&root).expect("mkdir suite");
    let skip_key = if cfg!(windows) {
        "windows_skip"
    } else {
        "linux_skip"
    };
    write_file(
        &root.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n[apps.winonly]\nrepo = \"example/winonly\"\ntag = \"v0.1.0\"\n",
    );
    write_file(
        &root.join("apps/winonly/app.toml"),
        &format!("[app]\n{skip_key} = true\n"),
    );
    let root_str = root.to_str().expect("utf8 root");

    let explicit = run(
        &home,
        tmp.path(),
        &[
            "build",
            "--app",
            "winonly",
            "--changed",
            "--dry-run",
            "--root",
            root_str,
        ],
    );
    assert!(!explicit.status.success(), "{}", text(&explicit));

    let implicit = run(
        &home,
        tmp.path(),
        &["build", "--changed", "--dry-run", "--root", root_str],
    );
    assert!(implicit.status.success(), "{}", text(&implicit));
    assert!(
        String::from_utf8_lossy(&implicit.stdout).contains("skip"),
        "selector-less build skips unsupported apps: {}",
        String::from_utf8_lossy(&implicit.stdout)
    );
}

#[test]
fn suite_assemble_inside_git_checkout_handles_staged_native_plugins_and_keeps_other_versions() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    init_git(&root);
    write_file(
        &root.join("suite.toml"),
        concat!(
            "[suite]\nversion = \"0.1.0\"\n",
            "[kits]\ntag = \"kits-v0.1.0\"\n",
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\npath = \"native-src\"\nrequires = []\n"
        ),
    );
    write_file(
        &root.join("scripts/deploy/bundle-install.sh"),
        "#!/bin/sh\n",
    );
    let native_manifest = json!({
        "schema_version": 1,
        "id": "native-demo",
        "name": "Native Demo",
        "description": "native plugin",
        "version": "0.1.0",
        "library": {
            "linux": "lib/libnative_demo.so",
            "windows": "lib/native_demo.dll"
        },
        "abi_version": 1
    })
    .to_string();
    write_file(&root.join("native-src/plugin.json"), &native_manifest);
    git(&root, &["add", "suite.toml", "native-src"]);
    git(
        &root,
        &[
            "-c",
            "user.email=test@example.com",
            "-c",
            "user.name=Test",
            "commit",
            "--quiet",
            "-m",
            "track native source",
        ],
    );

    // Pre-stage the host native payload inside git-ignored dist/.
    let lib_rel = if platform_key() == "linux" {
        "lib/libnative_demo.so"
    } else {
        "lib/native_demo.dll"
    };
    let archive = package::archive_name("native-demo", "0.1.0", host_platform()).expect("name");
    let payload_name = archive
        .strip_suffix(".zip")
        .or_else(|| archive.strip_suffix(".tar.gz"))
        .unwrap_or(&archive);
    let staged = build::plugin_dist_dir(&root, "native-demo", host_platform()).join(payload_name);
    write_file(&staged.join("plugin.json"), &native_manifest);
    write_file(&staged.join(lib_rel), "staged library bytes");

    let artifacts = tmp.path().join("artifacts");
    let app_payload = tmp.path().join("app-payload");
    write_file(&app_payload.join("bin/base"), "base binary");
    make_executable(&app_payload.join("bin/base"));
    let app_dir = artifacts.join("base");
    fs::create_dir_all(&app_dir).expect("mkdir app artifact dir");
    package::create_tar_gz(
        &app_payload,
        "base-0.1.0-linux",
        &app_dir.join("base-0.1.0-linux.tar.gz"),
    )
    .expect("app tar");
    write_file(&artifacts.join("helper/warp-installer"), "helper binary");

    let out = tmp.path().join("out");
    write_file(
        &out.join("windows/warp-suite-0.0.9-windows-x64.zip"),
        "old zip",
    );

    suite::assemble(
        &root,
        &AssembleOptions {
            version: "0.1.0".to_string(),
            artifacts: artifacts.clone(),
            out: out.clone(),
            helper_linux: None,
            helper_windows: None,
        },
    )
    .expect("native suite assemble succeeds inside a git checkout");

    assert!(
        out.join("windows/warp-suite-0.0.9-windows-x64.zip")
            .is_file(),
        "other version's Windows archive survives assemble"
    );
    assert!(
        out.join("helper/warp-installer-0.1.0-linux-x64").is_file(),
        "versioned helper asset written"
    );

    // A failed assemble (missing input) must not destroy previous outputs.
    fs::remove_dir_all(artifacts.join("base")).expect("remove app artifacts");
    let before_sums = fs::read_to_string(out.join("SHA256SUMS")).expect("read SHA256SUMS");
    assert!(
        suite::assemble(
            &root,
            &AssembleOptions {
                version: "0.1.0".to_string(),
                artifacts: artifacts.clone(),
                out: out.clone(),
                helper_linux: None,
                helper_windows: None,
            },
        )
        .is_err(),
        "missing app release fails assemble"
    );
    assert!(out.join("linux/warp-suite-0.1.0-linux.tar.gz").is_file());
    assert_eq!(
        fs::read_to_string(out.join("SHA256SUMS")).expect("read SHA256SUMS"),
        before_sums
    );

    // Ambiguous duplicate app archives are refused instead of picked at random.
    fs::create_dir_all(&app_dir).expect("recreate app artifact dir");
    package::create_tar_gz(
        &app_payload,
        "base-0.0.9-linux",
        &app_dir.join("base-0.0.9-linux.tar.gz"),
    )
    .expect("old tar");
    package::create_tar_gz(
        &app_payload,
        "base-0.1.0-linux",
        &app_dir.join("base-0.1.0-linux.tar.gz"),
    )
    .expect("new tar");
    assert!(
        suite::assemble(
            &root,
            &AssembleOptions {
                version: "0.1.0".to_string(),
                artifacts,
                out,
                helper_linux: None,
                helper_windows: None,
            },
        )
        .is_err(),
        "ambiguous release archives must fail"
    );
}
