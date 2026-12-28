//! Plugin package sources, validation, fingerprinting and packaging.
//!
//! Every fixture is a temporary directory or an offline local file tree: no
//! test needs the network, a real channel, npm or git remotes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};
use warp_installer::engine::build::{self, BuildOptions};
use warp_installer::engine::config::Suite;
use warp_installer::engine::package;
use warp_installer::engine::plugins::{self, PluginManifest, PluginSource};
use warp_installer::engine::support;
use warpui_kit_platform::packages::PackageId;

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

fn package_id(text: &str) -> PackageId {
    PackageId::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

fn write(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, body).expect("write file");
}

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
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
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn git_head(dir: &Path) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .expect("run git");
    assert!(output.status.success(), "{}", text(&output));
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn repo_spec(path: &Path) -> String {
    if cfg!(windows) {
        format!("file:///{}", path.to_string_lossy().replace('\\', "/"))
    } else {
        path.to_string_lossy().into_owned()
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = fs::metadata(path).expect("stat executable").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).expect("chmod executable");
}

fn app_backed_manifest(id: &str, requires: &[&str]) -> Value {
    json!({
        "schema_version": 1,
        "id": id,
        "name": "Pomodoro",
        "description": "Focus timer",
        "version": "1.0.0",
        "requires": requires,
        "window": true
    })
}

fn fixture_crate_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_plugin")
}

fn native_library_path(platform: &str) -> &'static str {
    if platform == "windows" {
        "lib/fixture_native_plugin.dll"
    } else {
        "lib/libfixture_native_plugin.so"
    }
}

fn current_library_path() -> &'static str {
    native_library_path(platform_key())
}

fn other_platform() -> &'static str {
    if cfg!(windows) {
        "linux-x64"
    } else {
        "windows-x64"
    }
}

fn other_platform_key() -> &'static str {
    if cfg!(windows) { "linux" } else { "windows" }
}

fn native_library_json() -> Value {
    json!({
        "linux": native_library_path("linux"),
        "windows": native_library_path("windows"),
    })
}

fn native_manifest(id: &str, version: &str) -> Value {
    json!({
        "schema_version": 1,
        "id": id,
        "name": "Native Demo",
        "description": "Native plugin test fixture",
        "version": version,
        "requires": [],
        "library": native_library_json(),
        "abi_version": 1,
    })
}

fn write_native_crate(dir: &Path) {
    for relative in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
        let source = fixture_crate_dir().join(relative);
        let body = fs::read_to_string(&source)
            .unwrap_or_else(|error| panic!("read {}: {error}", source.display()));
        write(&dir.join(relative), &body);
    }
}

fn write_native_plugin_source(dir: &Path, id: &str, version: &str) {
    write_native_crate(dir);
    write(
        &dir.join("plugin.json"),
        &native_manifest(id, version).to_string(),
    );
}

fn executable_json(platform: &str, path: &str) -> Value {
    let mut executable = serde_json::Map::new();
    executable.insert(platform.to_string(), json!(path));
    Value::Object(executable)
}

fn without(mut value: Value, field: &str) -> Value {
    value
        .as_object_mut()
        .expect("manifest object")
        .remove(field);
    value
}

fn write_suite(root: &Path, plugins: &str) {
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = []\n",
    );
    write(
        &root.join("suite.toml"),
        &format!("[suite]\nversion = \"0.1.0\"\n{plugins}"),
    );
}

fn extract_plugin_archive(archive: &Path, dest: &Path) -> PathBuf {
    if cfg!(windows) {
        package::extract_zip(archive, dest).expect("extract zip");
        dest.to_path_buf()
    } else {
        package::extract_tar_gz(archive, dest).expect("extract tar");
        package::payload_root(dest).expect("payload root")
    }
}

fn archive_name(plugin: &str, version: &str) -> String {
    if cfg!(windows) {
        format!("{plugin}-{version}-windows-x64.zip")
    } else {
        format!("{plugin}-{version}-linux.tar.gz")
    }
}

fn invalid_manifest(value: Value, expected: &str) {
    let error = PluginManifest::parse(&value.to_string()).expect_err("invalid manifest");
    let message = format!("{error:#}");
    assert!(
        message.contains(expected),
        "expected `{expected}` in error: {message}"
    );
}

#[test]
fn suite_config_accepts_plugins_beside_apps_and_keeps_app_only_files_compatible() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = []\n",
    );
    write(
        &root.join("suite.toml"),
        concat!(
            "[suite]\nversion = \"0.2.0\"\n",
            "[apps.base]\nrepo = \"enginkirmaci/base\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write(
        &root.join("apps/base/app.toml"),
        "[app]\npackage = \"base\"\n",
    );
    write(
        &root.join("apps/base/version.toml"),
        "version = \"0.2.50\"\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );

    let suite = Suite::load(&root).expect("load suite");
    assert_eq!(suite.apps.len(), 1);
    let pin = suite.config.plugins.get("pomodoro").expect("plugin entry");
    assert_eq!(pin.path.as_deref(), Some("plugins/pomodoro"));
    assert_eq!(pin.requires, vec![package_id("app:base")]);
    let loaded = plugins::suite_plugins(&suite).expect("load plugins");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].entry, "pomodoro");
    assert_eq!(loaded[0].id, package_id("plugin:pomodoro"));
    assert_eq!(loaded[0].requires, vec![package_id("app:base")]);

    let app_only = tmp.path().join("app-only");
    write(&app_only.join("Cargo.toml"), "[workspace]\n");
    write(
        &app_only.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
    );
    let app_only = Suite::load(&app_only).expect("load app-only suite");
    assert!(app_only.config.plugins.is_empty());
}

#[test]
fn first_party_pomodoro_is_an_app_sourced_native_plugin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let suite = Suite::load(&root).expect("load warp-suite");
    assert!(
        !suite.config.apps.contains_key("warp-pomodoro"),
        "the retired warp-pomodoro app pin must be gone"
    );
    let pin = suite
        .config
        .plugins
        .get("pomodoro")
        .expect("pomodoro plugin entry in suite.toml");
    assert_eq!(pin.app.as_deref(), Some("warp-station"));
    assert_eq!(pin.path.as_deref(), Some("plugins/pomodoro"));
    assert!(pin.repo.is_none());
    assert!(pin.requires.is_empty());
}

#[test]
fn manifest_accepts_app_backed_standalone_and_first_party_pomodoro() {
    let app_backed = PluginManifest::parse(&app_backed_manifest("demo", &["app:base"]).to_string())
        .expect("app-backed manifest");
    assert_eq!(app_backed.schema_version, 1);
    assert_eq!(app_backed.id, "demo");
    assert_eq!(app_backed.name, "Pomodoro");
    assert_eq!(app_backed.description, "Focus timer");
    assert_eq!(app_backed.version, "1.0.0");
    assert!(app_backed.executable.is_empty());
    assert_eq!(app_backed.requires, vec![package_id("app:base")]);
    assert!(app_backed.window);
    assert_eq!(app_backed.package_id(), package_id("plugin:demo"));

    let pomodoro =
        PluginManifest::parse(&app_backed_manifest("pomodoro", &["app:base"]).to_string())
            .expect("first-party pomodoro manifest");
    assert_eq!(pomodoro.package_id(), package_id("plugin:pomodoro"));

    let mut standalone = app_backed_manifest("demo", &[]);
    standalone["window"] = json!(false);
    standalone["description"] = json!("");
    standalone["executable"] = json!({"linux": "bin/demo", "windows": "demo.exe"});
    let standalone = PluginManifest::parse(&standalone.to_string()).expect("standalone manifest");
    assert!(standalone.requires.is_empty());
    assert_eq!(standalone.executable_for("linux"), Some("bin/demo"));
    assert_eq!(standalone.executable_for("windows"), Some("demo.exe"));
    assert_eq!(standalone.executable.len(), 2);
    assert!(!standalone.window);
    assert_eq!(standalone.description, "");

    let mut both = app_backed_manifest("demo", &["app:base"]);
    both["executable"] = json!({"linux": "bin/demo", "windows": "demo.exe"});
    let both = PluginManifest::parse(&both.to_string()).expect("executable and requires");
    assert_eq!(both.requires, vec![package_id("app:base")]);
    assert!(!both.executable.is_empty());

    let mut extra = app_backed_manifest("demo", &["plugin:pomodoro"]);
    extra["requires"] = json!(["app:base", "plugin:pomodoro"]);
    extra["future_field"] = json!({"anything": [1, 2, 3]});
    extra["window"] = json!(false);
    let extra = PluginManifest::parse(&extra.to_string()).expect("unknown fields ignored");
    assert_eq!(
        extra.requires,
        vec![package_id("app:base"), package_id("plugin:pomodoro")]
    );
    assert!(!extra.window);
}

#[test]
fn manifest_matches_the_task_6_validation_rules() {
    let current = platform_key();
    let other = if cfg!(windows) { "linux" } else { "windows" };

    let mut schema = app_backed_manifest("demo", &["app:base"]);
    schema["schema_version"] = json!(2);
    invalid_manifest(schema, "schema_version 2 is not supported");

    invalid_manifest(
        without(app_backed_manifest("demo", &["app:base"]), "schema_version"),
        "missing schema_version",
    );

    let long_id = "a".repeat(41);
    for id in [
        "Demo",
        "bad_id",
        "-bad",
        "bad-",
        "bad--id",
        long_id.as_str(),
    ] {
        let mut value = app_backed_manifest("demo", &["app:base"]);
        value["id"] = json!(id);
        invalid_manifest(value, "plugin id must be a lowercase slug");
    }
    for id in ["", "   "] {
        let mut value = app_backed_manifest("demo", &["app:base"]);
        value["id"] = json!(id);
        invalid_manifest(value, "plugin id");
    }

    invalid_manifest(
        without(app_backed_manifest("demo", &["app:base"]), "name"),
        "plugin name is required",
    );
    let mut blank_name = app_backed_manifest("demo", &["app:base"]);
    blank_name["name"] = json!("  ");
    invalid_manifest(blank_name, "plugin name is required");
    invalid_manifest(
        without(app_backed_manifest("demo", &["app:base"]), "version"),
        "plugin version is required",
    );
    let mut blank_version = app_backed_manifest("demo", &["app:base"]);
    blank_version["version"] = json!("");
    invalid_manifest(blank_version, "plugin version is required");

    let mut wrong_kind = app_backed_manifest("demo", &["other:base"]);
    wrong_kind["requires"] = json!(["other:base"]);
    invalid_manifest(wrong_kind, "invalid package id");

    let mut malformed = app_backed_manifest("demo", &["app:base"]);
    malformed["requires"] = json!(["base"]);
    invalid_manifest(malformed, "invalid package id");

    let mut duplicate = app_backed_manifest("demo", &["app:base"]);
    duplicate["requires"] = json!(["app:base", "app:base"]);
    invalid_manifest(duplicate, "more than once");

    let mut self_plugin = app_backed_manifest("pomodoro", &["plugin:pomodoro"]);
    self_plugin["requires"] = json!(["plugin:pomodoro"]);
    invalid_manifest(self_plugin, "which is the plugin itself");

    let mut no_executable = app_backed_manifest("demo", &[]);
    no_executable["requires"] = json!([]);
    invalid_manifest(
        no_executable,
        "must declare an executable or a non-empty requires list",
    );

    let mut no_current = app_backed_manifest("demo", &[]);
    no_current["executable"] = executable_json(other, "demo.exe");
    invalid_manifest(no_current, &format!("has no executable for {current}"));

    for path in [
        "/bin/demo",
        "../demo",
        "a/../../demo",
        "C:\\demo.exe",
        "\\\\server\\share",
    ] {
        let mut unsafe_path = app_backed_manifest("demo", &[]);
        unsafe_path["executable"] = executable_json(current, path);
        invalid_manifest(unsafe_path, "must stay inside the package");
    }
    let mut empty_path = app_backed_manifest("demo", &[]);
    empty_path["executable"] = executable_json(current, "  ");
    invalid_manifest(empty_path, "must not be empty");

    let mut wrong_type = app_backed_manifest("demo", &["app:base"]);
    wrong_type["requires"] = json!("app:base");
    invalid_manifest(wrong_type, "invalid plugin.json");
    let mut wrong_window = app_backed_manifest("demo", &["app:base"]);
    wrong_window["window"] = json!("yes");
    invalid_manifest(wrong_window, "invalid plugin.json");
    let mut wrong_executable = app_backed_manifest("demo", &["app:base"]);
    wrong_executable["executable"] = json!(["bin/demo"]);
    invalid_manifest(wrong_executable, "invalid plugin.json");
}

#[test]
fn manifest_accepts_pomodoro_as_a_requirement_but_rejects_self_reference() {
    let requirement =
        PluginManifest::parse(&app_backed_manifest("demo", &["plugin:pomodoro"]).to_string())
            .expect("plugin:pomodoro requirement");
    assert_eq!(requirement.requires, vec![package_id("plugin:pomodoro")]);

    let mut reserved = app_backed_manifest("pomodoro", &["app:base"]);
    reserved["requires"] = json!(["app:base", "plugin:pomodoro"]);
    invalid_manifest(reserved, "which is the plugin itself");
}

#[test]
fn package_validation_checks_the_current_platform_executable_on_disk() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("demo");
    write(
        &dir.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo",
            "version": "0.1.0",
            "requires": [],
            "executable": executable_json(platform_key(), "bin/demo")
        })
        .to_string(),
    );

    let error = PluginManifest::from_package(&dir).expect_err("executable is missing");
    assert!(format!("{error:#}").contains("is missing"), "{error:#}");

    write(&dir.join("bin/demo"), "#!/bin/sh\necho demo\n");
    #[cfg(unix)]
    {
        let error = PluginManifest::from_package(&dir).expect_err("executable bit is missing");
        assert!(
            format!("{error:#}").contains("is not executable"),
            "{error:#}"
        );
        make_executable(&dir.join("bin/demo"));
    }

    let manifest = PluginManifest::from_package(&dir).expect("valid package");
    assert_eq!(manifest.executable_for(platform_key()), Some("bin/demo"));
    let resolved = manifest.executable_path(&dir).expect("resolve executable");
    assert_eq!(
        resolved,
        dir.join("bin/demo")
            .canonicalize()
            .expect("canonical executable")
    );

    let missing = tmp.path().join("missing");
    fs::create_dir_all(&missing).expect("mkdir");
    let error = PluginManifest::from_package(&missing).expect_err("missing plugin.json");
    assert!(format!("{error:#}").contains("plugin.json"), "{error:#}");
}

#[cfg(unix)]
#[test]
fn package_validation_rejects_an_executable_symlink_outside_the_package() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("demo");
    let outside = tmp.path().join("outside-demo");
    write(&outside, "#!/bin/sh\necho outside\n");
    make_executable(&outside);
    fs::create_dir_all(dir.join("bin")).expect("mkdir");
    std::os::unix::fs::symlink(&outside, dir.join("bin/demo")).expect("symlink");
    write(
        &dir.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo",
            "version": "0.1.0",
            "requires": [],
            "executable": executable_json(platform_key(), "bin/demo")
        })
        .to_string(),
    );
    let error = PluginManifest::from_package(&dir).expect_err("escaping symlink");
    assert!(
        format!("{error:#}").contains("resolves outside the package"),
        "{error:#}"
    );
}

#[test]
fn manifest_accepts_native_library_with_abi_version_and_unknown_fields() {
    let mut value = native_manifest("native-demo", "2.0.0");
    value["future_field"] = json!({"anything": [1, 2, 3]});
    value["requires"] = json!(["app:base", "plugin:pomodoro"]);
    let manifest = PluginManifest::parse(&value.to_string()).expect("native manifest");
    assert!(manifest.is_native());
    assert_eq!(manifest.abi_version, Some(1));
    assert_eq!(
        manifest.library_for("linux"),
        Some(native_library_path("linux"))
    );
    assert_eq!(
        manifest.library_for("windows"),
        Some(native_library_path("windows"))
    );
    assert!(manifest.executable.is_empty());
    assert!(!manifest.window);
    assert_eq!(
        manifest.requires,
        vec![package_id("app:base"), package_id("plugin:pomodoro")]
    );

    // A library-only manifest with empty requires is self-contained.
    let standalone = PluginManifest::parse(&native_manifest("native-demo", "2.0.0").to_string())
        .expect("self-contained native manifest");
    assert!(standalone.requires.is_empty());
    assert_eq!(standalone.package_id(), package_id("plugin:native-demo"));
}

#[test]
fn manifest_rejects_invalid_native_runtime_combinations() {
    let current = platform_key();
    let other = if cfg!(windows) { "linux" } else { "windows" };

    let mut both = native_manifest("native-demo", "1.0.0");
    both["executable"] = executable_json(current, "bin/demo");
    invalid_manifest(both, "both executable and library");

    invalid_manifest(
        without(native_manifest("native-demo", "1.0.0"), "abi_version"),
        "library without abi_version",
    );

    let mut wrong_abi = native_manifest("native-demo", "1.0.0");
    wrong_abi["abi_version"] = json!(2);
    invalid_manifest(wrong_abi, "abi_version 2 is not supported");

    let mut abi_with_executable = app_backed_manifest("demo", &[]);
    abi_with_executable["executable"] = executable_json(current, "bin/demo");
    abi_with_executable["abi_version"] = json!(1);
    invalid_manifest(abi_with_executable, "abi_version without library");

    let mut abi_without_runtime = app_backed_manifest("demo", &["app:base"]);
    abi_without_runtime["abi_version"] = json!(1);
    invalid_manifest(abi_without_runtime, "abi_version without library");

    let mut window = native_manifest("native-demo", "1.0.0");
    window["window"] = json!(true);
    invalid_manifest(window, "window: true is not allowed");

    let mut missing_current = native_manifest("native-demo", "1.0.0");
    missing_current["library"] = json!({other: native_library_path(other)});
    invalid_manifest(missing_current, &format!("has no library for {current}"));

    let mut empty = native_manifest("native-demo", "1.0.0");
    empty["library"] = json!({});
    invalid_manifest(empty, &format!("has no library for {current}"));

    for path in [
        "/lib/libdemo.so",
        "../libdemo.so",
        "lib/../../libdemo.so",
        "C:\\libdemo.dll",
        "\\\\server\\share\\libdemo.dll",
    ] {
        let mut unsafe_path = native_manifest("native-demo", "1.0.0");
        unsafe_path["library"] = executable_json(current, path);
        invalid_manifest(unsafe_path, "must stay inside the package");
    }

    let mut empty_path = native_manifest("native-demo", "1.0.0");
    empty_path["library"] = executable_json(current, "  ");
    invalid_manifest(empty_path, "must not be empty");

    let mut wrong_type = native_manifest("native-demo", "1.0.0");
    wrong_type["library"] = json!(["lib/libdemo.so"]);
    invalid_manifest(wrong_type, "invalid plugin.json");

    let mut wrong_abi_type = native_manifest("native-demo", "1.0.0");
    wrong_abi_type["abi_version"] = json!("1");
    invalid_manifest(wrong_abi_type, "invalid plugin.json");
}

#[test]
fn package_validation_checks_the_current_platform_library_on_disk() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("native-demo");
    write(
        &dir.join("plugin.json"),
        &native_manifest("native-demo", "1.0.0").to_string(),
    );

    // A build source may omit the library until the native build produces it.
    let source = PluginManifest::from_source_package(&dir).expect("native source manifest");
    assert!(source.is_native());
    let error = PluginManifest::from_package(&dir).expect_err("library is missing");
    assert!(format!("{error:#}").contains("is missing"), "{error:#}");
    let error = source
        .library_path(&dir)
        .expect_err("library resolution is missing");
    assert!(format!("{error:#}").contains("is missing"), "{error:#}");

    write(&dir.join(current_library_path()), "compiled library");
    let manifest = PluginManifest::from_package(&dir).expect("valid installed native package");
    let resolved = manifest.library_path(&dir).expect("resolve library");
    assert_eq!(
        resolved,
        dir.join(current_library_path())
            .canonicalize()
            .expect("canonical library")
    );
    assert_eq!(
        manifest.library_path(&dir).expect("resolve library"),
        resolved
    );

    // The library must stay a regular file; Unix execute bits are not needed.
    fs::remove_file(dir.join(current_library_path())).expect("remove library");
    fs::create_dir_all(dir.join(current_library_path())).expect("directory at library path");
    let error = PluginManifest::from_package(&dir).expect_err("library is a directory");
    assert!(format!("{error:#}").contains("is not a file"), "{error:#}");
}

#[cfg(unix)]
#[test]
fn package_validation_rejects_a_library_symlink_outside_the_package() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("native-demo");
    let outside = tmp.path().join("outside.so");
    write(&outside, "outside library");
    write(
        &dir.join("plugin.json"),
        &native_manifest("native-demo", "1.0.0").to_string(),
    );
    let library = dir.join(current_library_path());
    fs::create_dir_all(library.parent().expect("library parent")).expect("mkdir");
    std::os::unix::fs::symlink(&outside, &library).expect("symlink");
    let error = PluginManifest::from_package(&dir).expect_err("escaping library symlink");
    assert!(
        format!("{error:#}").contains("resolves outside the package"),
        "{error:#}"
    );
}

#[test]
fn suite_resolves_an_app_sourced_plugin_without_a_separate_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    let app = root.join("apps/base");
    write(&app.join("app.toml"), "[app]\npackage = \"base\"\n");
    write(&app.join("version.toml"), "version = \"0.1.0\"\n");
    let package = app.join("plugins/native-demo");
    write_native_plugin_source(&package, "native-demo", "0.1.0");
    assert!(
        !package.join(current_library_path()).exists(),
        "the source tree does not need a prebuilt library"
    );

    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load app-sourced plugin");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id, package_id("plugin:native-demo"));
    assert_eq!(loaded[0].manifest.version, "0.1.0");
    assert!(loaded[0].manifest.is_native());
    assert_eq!(loaded[0].manifest.abi_version, Some(1));
    match &loaded[0].source {
        PluginSource::App {
            app,
            checkout,
            path,
        } => {
            assert_eq!(app, "base");
            assert_eq!(checkout, &root.join("apps/base"));
            assert_eq!(path, &package);
        }
        other => panic!("expected app source, got {other:?}"),
    }
    assert!(
        plugins::repo_pins(&suite).expect("repo pins").is_empty(),
        "an app-sourced plugin has no separate plugin checkout"
    );
    assert!(!root.join("plugins/native-demo").exists());
}

#[test]
fn suite_rejects_invalid_app_plugin_sources() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let missing_checkout = tmp.path().join("missing-checkout");
    write_suite(
        &missing_checkout,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    let error = plugins::suite_plugins(&Suite::load(&missing_checkout).expect("load"))
        .expect_err("missing app checkout");
    let message = format!("{error:#}");
    assert!(message.contains("app checkout"), "{message}");
    assert!(message.contains("warp-installer setup"), "{message}");

    let missing_package = tmp.path().join("missing-package");
    write_suite(
        &missing_package,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    write(
        &missing_package.join("apps/base/app.toml"),
        "[app]\npackage = \"base\"\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&missing_package).expect("load"))
        .expect_err("missing package directory");
    let message = format!("{error:#}");
    assert!(
        message.contains("package directory is missing"),
        "{message}"
    );
    assert!(message.contains("warp-installer setup"), "{message}");

    let unknown_app = tmp.path().join("unknown-app");
    write_suite(
        &unknown_app,
        "[plugins.native-demo]\napp = \"missing\"\npath = \"plugins/native-demo\"\nrequires = []\n",
    );
    let error =
        plugins::suite_plugins(&Suite::load(&unknown_app).expect("load")).expect_err("unknown app");
    assert!(
        format!("{error:#}").contains("names unknown app `missing`"),
        "{error:#}"
    );

    let missing_path = tmp.path().join("missing-path");
    write_suite(
        &missing_path,
        "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n\
         [plugins.native-demo]\napp = \"base\"\nrequires = []\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&missing_path).expect("load"))
        .expect_err("app without path");
    assert!(format!("{error:#}").contains("without `path`"), "{error:#}");

    let both = tmp.path().join("both");
    write_suite(
        &both,
        "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n\
         [plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\n\
         repo = \"example/native-demo\"\ntag = \"v0.1.0\"\nrequires = []\n",
    );
    let error =
        plugins::suite_plugins(&Suite::load(&both).expect("load")).expect_err("app and repo");
    assert!(
        format!("{error:#}").contains("both `app` and `repo`"),
        "{error:#}"
    );

    let tag = tmp.path().join("tag");
    write_suite(
        &tag,
        "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n\
         [plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\n\
         tag = \"v0.1.0\"\nrequires = []\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&tag).expect("load")).expect_err("app tag");
    assert!(
        format!("{error:#}").contains("sets `tag` without `repo`"),
        "{error:#}"
    );

    for path in [
        "../escape",
        "/outside",
        "C:\\outside",
        "plugins/../../escape",
    ] {
        let escape = tmp.path().join(format!("escape-{}", path.len()));
        write_suite(
            &escape,
            &format!(
                "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n\
                 [plugins.native-demo]\napp = \"base\"\npath = {path:?}\nrequires = []\n"
            ),
        );
        let error = plugins::suite_plugins(&Suite::load(&escape).expect("load"))
            .expect_err("escaping app path");
        assert!(
            format!("{error:#}").contains("must stay inside the app `base` checkout"),
            "{error:#}"
        );
    }
}

#[cfg(unix)]
#[test]
fn suite_rejects_an_app_plugin_symlink_that_escapes_the_app_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/linked\"\nrequires = []\n",
        ),
    );
    write(
        &root.join("apps/base/app.toml"),
        "[app]\npackage = \"base\"\n",
    );
    let outside = tmp.path().join("outside-plugin");
    write_native_plugin_source(&outside, "native-demo", "0.1.0");
    fs::create_dir_all(root.join("apps/base/plugins")).expect("mkdir");
    std::os::unix::fs::symlink(&outside, root.join("apps/base/plugins/linked")).expect("symlink");
    let error =
        plugins::suite_plugins(&Suite::load(&root).expect("load")).expect_err("escaping symlink");
    assert!(
        format!("{error:#}").contains("escapes the app `base` checkout"),
        "{error:#}"
    );
}

#[test]
fn setup_links_the_app_checkout_without_a_separate_plugin_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let source = tmp.path().join("Developments");
    let root = source.join("warp-suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    let checkout = source.join("base");
    write(&checkout.join("Cargo.toml"), "[workspace]\n");
    write(&checkout.join("app.toml"), "[app]\npackage = \"base\"\n");
    write_native_plugin_source(
        &checkout.join("plugins/native-demo"),
        "native-demo",
        "0.1.0",
    );

    let output = run(
        &home,
        &[
            "setup",
            "--root",
            root.to_str().expect("utf8 root"),
            "--source",
            source.to_str().expect("utf8 source"),
        ],
    );
    let rendered = text(&output);
    assert!(output.status.success(), "{rendered}");
    assert!(rendered.contains("linked base"), "{rendered}");
    assert!(root.join("apps/base").exists());
    assert!(
        !root.join("plugins").exists(),
        "app-sourced plugins need no plugins/ checkout or link: {rendered}"
    );

    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load app-sourced plugin");
    assert_eq!(loaded[0].id, package_id("plugin:native-demo"));
}

#[cfg(unix)]
#[test]
fn native_build_resolves_a_linked_app_checkout_outside_the_suite_workspace() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let source = tmp.path().join("Developments");
    let root = source.join("warp-suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    let checkout = source.join("base");
    write(&checkout.join("app.toml"), "[app]\npackage = \"base\"\n");
    let package = checkout.join("plugins/native-demo");
    write_native_plugin_source(&package, "native-demo", "0.1.0");
    // The real Station plugin crate is a plain Cargo package (no `[workspace]`)
    // nested inside an app checkout. Linked at `apps/<app>`, its lexical path
    // lies under the suite workspace; the Installer must resolve the checkout
    // before invoking Cargo or Cargo rejects the package as a non-member.
    let cargo_toml = package.join("Cargo.toml");
    let text = fs::read_to_string(&cargo_toml).expect("read fixture Cargo.toml");
    fs::write(
        &cargo_toml,
        text.replace(
            "\n# The fixture lives inside the warp-suite workspace tree; an empty [workspace]\n\
             # makes it the independent package it stands in for.\n[workspace]\n",
            "",
        ),
    )
    .expect("write standalone Cargo.toml");
    fs::create_dir_all(root.join("apps")).expect("mkdir apps");
    std::os::unix::fs::symlink(&checkout, root.join("apps/base")).expect("app link");

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("load").remove(0);
    let built = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build through the linked app checkout");
    assert_eq!(built.id, package_id("plugin:native-demo"));
    assert!(built.archive.is_file());
    assert_eq!(built.library.as_deref(), Some(current_library_path()));
}

fn write_app_native_suite(root: &Path) {
    write_suite(
        root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.1.0\"\n",
            "[plugins.native-demo]\napp = \"base\"\npath = \"plugins/native-demo\"\nrequires = []\n",
        ),
    );
    let app = root.join("apps/base");
    write(&app.join("app.toml"), "[app]\npackage = \"base\"\n");
    write(&app.join("version.toml"), "version = \"0.1.0\"\n");
    write_native_plugin_source(&app.join("plugins/native-demo"), "native-demo", "0.1.0");
}

#[test]
fn native_plugin_build_packages_only_manifest_and_library() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_app_native_suite(&root);
    let app = root.join("apps/base");
    git(&app, &["init", "--quiet", "-b", "main"]);
    git(&app, &["config", "user.email", "test@example.com"]);
    git(&app, &["config", "user.name", "Test"]);
    git(&app, &["config", "commit.gpgsign", "false"]);
    git(&app, &["add", "-A"]);
    git(&app, &["commit", "--quiet", "-m", "initial"]);
    let package_dir = app.join("plugins/native-demo");
    assert!(
        !package_dir.join(current_library_path()).exists(),
        "the source manifest does not need a prebuilt library"
    );

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite)
        .expect("load app-sourced plugin")
        .remove(0);
    let built = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: true,
        },
    )
    .expect("build native plugin");
    assert_eq!(built.id, package_id("plugin:native-demo"));
    assert_eq!(built.entry, "native-demo");
    assert_eq!(built.name, "Native Demo");
    assert_eq!(built.version, "0.1.0");
    assert_eq!(built.platform, host_platform());
    assert!(built.requires.is_empty());
    assert_eq!(built.executable, None);
    assert_eq!(built.library.as_deref(), Some(current_library_path()));
    assert!(!built.window);
    assert_eq!(built.archive_name, archive_name("native-demo", "0.1.0"));
    assert!(built.archive.is_file());
    assert!(built.digest.starts_with("sha256:"));
    assert!(built.size > 0);
    assert_eq!(
        built.archive,
        build::plugin_archive_path(&root, &plugin, host_platform()).expect("archive path")
    );
    assert!(
        root.join(".build/target/release")
            .join(
                Path::new(current_library_path())
                    .file_name()
                    .expect("file name")
            )
            .is_file(),
        "the native build uses the suite's shared target directory"
    );

    let unpacked = tmp.path().join("unpacked-native");
    let payload = extract_plugin_archive(&built.archive, &unpacked);
    let mut files = support::walk_files(&payload, &[])
        .expect("walk payload")
        .iter()
        .map(|file| file.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>();
    files.sort();
    let mut expected = vec![
        current_library_path().to_string(),
        "plugin.json".to_string(),
    ];
    expected.sort();
    assert_eq!(files, expected);
    for source_file in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
        assert!(
            !payload.join(source_file).exists(),
            "source file {source_file} must not be packaged"
        );
    }
    let packaged = PluginManifest::from_package(&payload).expect("packaged manifest");
    assert_eq!(packaged.id, "native-demo");
    assert_eq!(packaged.abi_version, Some(1));
    assert_eq!(
        packaged.library_for(platform_key()),
        Some(current_library_path())
    );
    assert_eq!(packaged, plugin.manifest);

    // The native fingerprint covers the manifest, Cargo files and sources.
    let source_file = package_dir.join("src/lib.rs");
    let original_source = fs::read_to_string(&source_file).expect("read source");
    let fingerprint = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(!fingerprint.dirty);
    fs::write(&source_file, "pub fn fixture_marker() -> u32 { 2 }\n").expect("write source");
    let source_changed = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(source_changed.dirty);
    assert_ne!(source_changed.value, fingerprint.value);
    fs::write(&source_file, &original_source).expect("restore source");

    let cargo_toml = package_dir.join("Cargo.toml");
    let original_cargo = fs::read_to_string(&cargo_toml).expect("read Cargo.toml");
    fs::write(
        &cargo_toml,
        format!("{original_cargo}\n# fingerprint input\n"),
    )
    .expect("write Cargo.toml");
    let cargo_changed = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert_ne!(cargo_changed.value, fingerprint.value);
    fs::write(&cargo_toml, &original_cargo).expect("restore Cargo.toml");

    let cargo_lock = package_dir.join("Cargo.lock");
    let original_lock = fs::read_to_string(&cargo_lock).expect("read Cargo.lock");
    fs::write(
        &cargo_lock,
        format!("{original_lock}\n# fingerprint input\n"),
    )
    .expect("write Cargo.lock");
    let lock_changed = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert_ne!(lock_changed.value, fingerprint.value);
    fs::write(&cargo_lock, &original_lock).expect("restore Cargo.lock");

    let manifest_path = package_dir.join("plugin.json");
    let mut manifest = native_manifest("native-demo", "0.1.0");
    manifest["description"] = json!("changed description");
    fs::write(&manifest_path, manifest.to_string()).expect("write manifest");
    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load");
    let manifest_changed =
        build::fingerprint_plugin(loaded.first().expect("plugin")).expect("fingerprint");
    assert_ne!(manifest_changed.value, fingerprint.value);
    fs::write(
        &manifest_path,
        native_manifest("native-demo", "0.1.0").to_string(),
    )
    .expect("restore manifest");

    // A dirty source blocks a reference build, matching process plugins.
    let source_file = package_dir.join("src/lib.rs");
    fs::write(&source_file, "pub fn fixture_marker() -> u32 { 3 }\n").expect("dirty source");
    let suite = Suite::load(&root).expect("load suite");
    let dirty = plugins::suite_plugins(&suite).expect("load").remove(0);
    let dirty_fingerprint = build::fingerprint_plugin(&dirty).expect("fingerprint");
    assert!(dirty_fingerprint.dirty);
    let error = build::build_suite_plugin(
        &suite,
        &dirty,
        &BuildOptions {
            require_clean: true,
        },
    )
    .expect_err("dirty reference build");
    let message = format!("{error:#}");
    assert!(
        message.contains("uncommitted or untracked files"),
        "{message}"
    );
    assert!(message.contains("plugin:native-demo"), "{message}");
}

#[test]
fn native_plugin_build_rejects_bad_cargo_packages_and_library_names() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let wrong_name_root = tmp.path().join("wrong-name");
    write_app_native_suite(&wrong_name_root);
    let manifest = native_manifest("native-demo", "0.1.0");
    let mut wrong_library = manifest;
    wrong_library["library"] = json!({
        "linux": "lib/wrong_name.so",
        "windows": "lib/wrong_name.dll",
    });
    write(
        &wrong_name_root.join("apps/base/plugins/native-demo/plugin.json"),
        &wrong_library.to_string(),
    );
    let suite = Suite::load(&wrong_name_root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("load").remove(0);
    let error = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect_err("library basename mismatch");
    let message = format!("{error:#}");
    assert!(message.contains("declares"), "{message}");
    assert!(message.contains("builds"), "{message}");
    assert!(message.contains("libfixture_native_plugin"), "{message}");

    let no_cdylib_root = tmp.path().join("no-cdylib");
    write_app_native_suite(&no_cdylib_root);
    let cargo_toml = no_cdylib_root.join("apps/base/plugins/native-demo/Cargo.toml");
    let text = fs::read_to_string(&cargo_toml).expect("read Cargo.toml");
    fs::write(
        &cargo_toml,
        text.replace(
            "crate-type = [\"cdylib\", \"rlib\"]",
            "crate-type = [\"rlib\"]",
        ),
    )
    .expect("write rlib Cargo.toml");
    let suite = Suite::load(&no_cdylib_root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("load").remove(0);
    let error = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect_err("missing cdylib target");
    assert!(
        format!("{error:#}").contains("exactly one cdylib target"),
        "{error:#}"
    );

    let no_cargo_root = tmp.path().join("no-cargo");
    write_app_native_suite(&no_cargo_root);
    let package = no_cargo_root.join("apps/base/plugins/native-demo");
    fs::remove_file(package.join("Cargo.toml")).expect("remove Cargo.toml");
    let suite = Suite::load(&no_cargo_root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("load").remove(0);
    let error = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect_err("missing Cargo.toml");
    assert!(
        format!("{error:#}").contains("has no Cargo.toml"),
        "{error:#}"
    );
}

#[test]
fn suite_rejects_invalid_plugin_sources() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let both = tmp.path().join("both");
    write_suite(
        &both,
        "[plugins.demo]\npath = \"plugins/demo\"\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\nrequires = []\n",
    );
    let error =
        plugins::suite_plugins(&Suite::load(&both).expect("load")).expect_err("path and repo");
    assert!(
        format!("{error:#}").contains("both `path` and `repo`"),
        "{error:#}"
    );

    let neither = tmp.path().join("neither");
    write_suite(&neither, "[plugins.demo]\nrequires = []\n");
    let error =
        plugins::suite_plugins(&Suite::load(&neither).expect("load")).expect_err("no source");
    assert!(format!("{error:#}").contains("has no source"), "{error:#}");

    let no_tag = tmp.path().join("no-tag");
    write_suite(
        &no_tag,
        "[plugins.demo]\nrepo = \"example/demo\"\nrequires = []\n",
    );
    let error =
        plugins::suite_plugins(&Suite::load(&no_tag).expect("load")).expect_err("repo without tag");
    assert!(format!("{error:#}").contains("without `tag`"), "{error:#}");

    let missing_path = tmp.path().join("missing-path");
    write_suite(
        &missing_path,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = []\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&missing_path).expect("load"))
        .expect_err("missing package directory");
    assert!(
        format!("{error:#}").contains("package directory is missing"),
        "{error:#}"
    );

    let missing_checkout = tmp.path().join("missing-checkout");
    write_suite(
        &missing_checkout,
        "[plugins.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\nrequires = []\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&missing_checkout).expect("load"))
        .expect_err("missing checkout");
    let message = format!("{error:#}");
    assert!(message.contains("checkout is missing"), "{message}");
    assert!(message.contains("warp-installer setup"), "{message}");

    let no_requires = tmp.path().join("no-requires");
    write_suite(&no_requires, "[plugins.demo]\npath = \"plugins/demo\"\n");
    let error = Suite::load(&no_requires).expect_err("missing requires field");
    assert!(format!("{error:#}").contains("requires"), "{error:#}");

    let bad_id = tmp.path().join("bad-id");
    write_suite(
        &bad_id,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"wrong:demo\"]\n",
    );
    let error = Suite::load(&bad_id).expect_err("invalid requirement id");
    assert!(
        format!("{error:#}").contains("invalid package id"),
        "{error:#}"
    );

    let tag_on_path = tmp.path().join("tag-on-path");
    write_suite(
        &tag_on_path,
        "[plugins.demo]\npath = \"plugins/demo\"\ntag = \"v0.1.0\"\nrequires = []\n",
    );
    let error = plugins::suite_plugins(&Suite::load(&tag_on_path).expect("load"))
        .expect_err("tag on a path source");
    assert!(
        format!("{error:#}").contains("sets `tag` without `repo`"),
        "{error:#}"
    );

    for (name, key) in [
        ("bad-slash", "../escape"),
        ("bad-dot", "nested/entry"),
        ("bad-upper", "Demo"),
        ("bad-leading", "-demo"),
    ] {
        let bad_entry = tmp.path().join(name);
        write_suite(
            &bad_entry,
            &format!("[plugins.\"{key}\"]\npath = \"plugins/demo\"\nrequires = []\n"),
        );
        let error = plugins::suite_plugins(&Suite::load(&bad_entry).expect("load"))
            .expect_err("unsafe plugin entry name");
        let message = format!("{error:#}");
        assert!(message.contains("plugin entry"), "{message}");
        assert!(message.contains("lowercase slug"), "{message}");
    }
}

#[test]
fn suite_rejects_self_duplicate_and_mismatched_requires_and_duplicate_plugin_ids() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let duplicate_pin = tmp.path().join("duplicate-pin");
    write_suite(
        &duplicate_pin,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\", \"app:base\"]\n",
    );
    write(
        &duplicate_pin.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let error = plugins::suite_plugins(&Suite::load(&duplicate_pin).expect("load"))
        .expect_err("duplicate pin requirement");
    assert!(format!("{error:#}").contains("more than once"), "{error:#}");

    let self_pin = tmp.path().join("self-pin");
    write_suite(
        &self_pin,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"plugin:pomodoro\"]\n",
    );
    write(
        &self_pin.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let error = plugins::suite_plugins(&Suite::load(&self_pin).expect("load"))
        .expect_err("self pin requirement");
    assert!(
        format!("{error:#}").contains("which is itself"),
        "{error:#}"
    );

    let mismatch = tmp.path().join("mismatch");
    write_suite(
        &mismatch,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-notes\"]\n",
    );
    write(
        &mismatch.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let error = plugins::suite_plugins(&Suite::load(&mismatch).expect("load"))
        .expect_err("requires mismatch");
    let message = format!("{error:#}");
    assert!(message.contains("do not match plugin.json"), "{message}");
    assert!(message.contains("app:warp-notes"), "{message}");
    assert!(message.contains("app:base"), "{message}");

    let duplicate_ids = tmp.path().join("duplicate-ids");
    write_suite(
        &duplicate_ids,
        concat!(
            "[plugins.first]\npath = \"plugins/first\"\nrequires = [\"app:base\"]\n",
            "[plugins.second]\npath = \"plugins/second\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write(
        &duplicate_ids.join("plugins/first/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    write(
        &duplicate_ids.join("plugins/second/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let error = plugins::suite_plugins(&Suite::load(&duplicate_ids).expect("load"))
        .expect_err("duplicate package id");
    let message = format!("{error:#}");
    assert!(message.contains("more than once"), "{message}");
    assert!(message.contains("first"), "{message}");
    assert!(message.contains("second"), "{message}");
}

#[test]
fn plugin_selection_rejects_unknown_entries() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load plugins");
    let selected =
        plugins::select_plugins(&loaded, &["pomodoro".to_string()]).expect("select plugin");
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].id, package_id("plugin:pomodoro"));

    let error =
        plugins::select_plugins(&loaded, &["missing".to_string()]).expect_err("unknown plugin");
    let message = format!("{error:#}");
    assert!(message.contains("unknown plugin `missing`"), "{message}");
    assert!(message.contains("pomodoro"), "{message}");
}

#[test]
fn build_packages_an_app_backed_manifest_only_plugin() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load plugins");
    let plugin = &loaded[0];
    let built = build::build_suite_plugin(
        &suite,
        plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build plugin");

    let expected_name = archive_name("pomodoro", "1.0.0");
    let expected_archive = root
        .join("dist")
        .join(host_platform())
        .join("plugins")
        .join("pomodoro")
        .join(&expected_name);
    assert_eq!(built.id, package_id("plugin:pomodoro"));
    assert_eq!(built.entry, "pomodoro");
    assert_eq!(built.name, "Pomodoro");
    assert_eq!(built.version, "1.0.0");
    assert_eq!(built.platform, host_platform());
    assert_eq!(built.requires, vec![package_id("app:base")]);
    assert_eq!(built.executable, None);
    assert!(built.window);
    assert_eq!(built.archive_name, expected_name);
    assert_eq!(built.archive, expected_archive);
    assert_eq!(
        built.format,
        package::archive_format(host_platform()).expect("format")
    );
    assert!(!built.fingerprint.is_empty());
    assert!(built.digest.starts_with("sha256:"));
    assert!(built.size > 0);
    assert!(built.archive.is_file());
    assert!(built.payload_dir.is_dir());
    assert_eq!(
        built.archive,
        build::plugin_archive_path(&root, plugin, host_platform()).expect("archive path")
    );

    let unpacked = tmp.path().join("unpacked");
    let payload = extract_plugin_archive(&built.archive, &unpacked);
    let files = support::walk_files(&payload, &[]).expect("walk payload");
    assert_eq!(files, vec![PathBuf::from("plugin.json")]);
    assert!(payload.join("plugin.json").is_file());
    let packaged = PluginManifest::from_package(&payload).expect("packaged manifest");
    assert_eq!(packaged.id, "pomodoro");
    assert_eq!(packaged.name, "Pomodoro");
    assert_eq!(packaged.version, "1.0.0");
    assert_eq!(packaged.requires, vec![package_id("app:base")]);
    assert!(packaged.executable.is_empty());
    assert!(packaged.window);
}

#[test]
fn build_packages_a_standalone_plugin_with_its_executable_and_assets() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = []\n",
    );
    let executable = if cfg!(windows) {
        "demo.exe"
    } else {
        "bin/demo"
    };
    write(
        &root.join("plugins/demo/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo",
            "version": "0.4.0",
            "requires": [],
            "executable": executable_json(platform_key(), executable),
            "window": false
        })
        .to_string(),
    );
    write(&root.join("plugins/demo").join(executable), "binary");
    #[cfg(unix)]
    make_executable(&root.join("plugins/demo").join(executable));
    write(&root.join("plugins/demo/share/data.txt"), "asset");

    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load plugins");
    let built = build::build_suite_plugin(
        &suite,
        &loaded[0],
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build plugin");
    assert_eq!(built.id, package_id("plugin:demo"));
    assert_eq!(built.version, "0.4.0");
    assert!(built.requires.is_empty());
    assert_eq!(built.executable.as_deref(), Some(executable));
    assert!(!built.window);
    assert!(built.archive.is_file());

    let unpacked = tmp.path().join("unpacked");
    let payload = extract_plugin_archive(&built.archive, &unpacked);
    assert!(payload.join("plugin.json").is_file());
    assert!(payload.join(executable).is_file());
    assert_eq!(
        fs::read_to_string(payload.join("share/data.txt")).expect("asset"),
        "asset"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(payload.join(executable))
            .expect("stat executable")
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "executable bit must survive packaging");
    }
}

#[test]
fn repo_pins_and_local_directories_resolve_to_their_package() {
    let tmp = tempfile::tempdir().expect("tempdir");

    let repo_root = tmp.path().join("repo-suite");
    write_suite(
        &repo_root,
        "[plugins.pomodoro]\nrepo = \"example/plugin-pomodoro\"\ntag = \"v0.1.0\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &repo_root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let suite = Suite::load(&repo_root).expect("load repo suite");
    let loaded = plugins::suite_plugins(&suite).expect("load repo plugin");
    match &loaded[0].source {
        PluginSource::Repo { repo, tag, dir } => {
            assert_eq!(repo, "example/plugin-pomodoro");
            assert_eq!(tag, "v0.1.0");
            assert_eq!(dir, &repo_root.join("plugins/pomodoro"));
        }
        other => panic!("expected repo source, got {other:?}"),
    }
    let built = build::build_suite_plugin(
        &suite,
        &loaded[0],
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build repo plugin");
    assert_eq!(built.id, package_id("plugin:pomodoro"));
    assert!(built.archive.is_file());

    let local_root = tmp.path().join("local-suite");
    let local_package = tmp.path().join("local-plugin");
    write(
        &local_package.join("plugin.json"),
        &app_backed_manifest("local", &["app:base"]).to_string(),
    );
    write_suite(
        &local_root,
        &format!(
            "[plugins.local]\npath = {:?}\nrequires = [\"app:base\"]\n",
            local_package.display().to_string()
        ),
    );
    let suite = Suite::load(&local_root).expect("load local suite");
    let loaded = plugins::suite_plugins(&suite).expect("load local plugin");
    match &loaded[0].source {
        PluginSource::Directory { path } => assert_eq!(path, &local_package),
        other => panic!("expected directory source, got {other:?}"),
    }
    let built = build::build_suite_plugin(
        &suite,
        &loaded[0],
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build local plugin");
    assert_eq!(built.id, package_id("plugin:local"));
    assert!(built.archive.is_file());
}

#[test]
fn plugin_fingerprint_is_content_based_and_only_covers_the_package() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    write(&root.join("plugins/pomodoro/extra.txt"), "one");

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("plugins").remove(0);
    let first = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(!first.dirty);
    assert_eq!(
        first.value,
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint")
            .value
    );

    // A file outside the package does not invalidate it.
    write(&root.join("README.md"), "unrelated");
    assert_eq!(
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint")
            .value,
        first.value
    );

    // A package asset change does.
    write(&root.join("plugins/pomodoro/extra.txt"), "two");
    let asset_changed =
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint");
    assert_ne!(asset_changed.value, first.value);

    // A manifest change does.
    let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
    manifest["description"] = json!("changed description");
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &manifest.to_string(),
    );
    let manifest_changed =
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint");
    assert_ne!(manifest_changed.value, asset_changed.value);

    // A suite requirement change does, once manifest and pin agree.
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\", \"app:warp-notes\"]\n",
    );
    manifest["requires"] = json!(["app:base", "app:warp-notes"]);
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &manifest.to_string(),
    );
    let suite = Suite::load(&root).expect("load suite");
    let requires_changed =
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint");
    assert_ne!(requires_changed.value, manifest_changed.value);
}

#[test]
fn build_refuses_a_dirty_plugin_checkout_for_reference_artifacts() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    let dir = root.join("plugins/pomodoro");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    git(&dir, &["init", "--quiet", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "--quiet", "-m", "initial"]);

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("plugins").remove(0);
    let clean = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(!clean.dirty);
    build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: true,
        },
    )
    .expect("clean reference build");

    let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
    manifest["description"] = json!("uncommitted");
    write(&dir.join("plugin.json"), &manifest.to_string());
    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite).expect("plugins").remove(0);
    let dirty = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(dirty.dirty);
    assert_ne!(dirty.value, clean.value);
    let error = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: true,
        },
    )
    .expect_err("dirty reference build");
    let message = format!("{error:#}");
    assert!(
        message.contains("uncommitted or untracked files"),
        "{message}"
    );
    assert!(message.contains("plugin:pomodoro"), "{message}");
    build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("dirty local build is allowed");
}

#[test]
fn cli_build_changed_packages_plugins_and_reuses_unchanged_fingerprints() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");

    let dry = run(
        &home,
        &["build", "--changed", "--dry-run", "--root", root_text],
    );
    let rendered = text(&dry);
    assert!(dry.status.success(), "{rendered}");
    assert!(
        rendered.contains("would build  plugin:pomodoro:"),
        "{rendered}"
    );
    assert!(
        !root.join("dist").exists(),
        "dry run must not write artifacts"
    );
    assert!(
        !root.join(".build/warp-suite-build.json").exists(),
        "dry run must not write a build record"
    );

    let first = run(
        &home,
        &["build", "--changed", "--allow-dirty", "--root", root_text],
    );
    let rendered = text(&first);
    assert!(first.status.success(), "{rendered}");
    assert!(
        rendered.contains(&format!(
            "built        plugin:pomodoro: 1.0.0 [{}]",
            host_platform()
        )),
        "{rendered}"
    );
    assert!(rendered.contains("requires   app:base"), "{rendered}");
    assert!(rendered.contains("archive"), "{rendered}");
    let archive = root
        .join("dist")
        .join(host_platform())
        .join("plugins")
        .join("pomodoro")
        .join(archive_name("pomodoro", "1.0.0"));
    assert!(archive.is_file(), "missing {}", archive.display());
    let record_path = root.join(".build/warp-suite-build.json");
    let record: Value =
        serde_json::from_str(&fs::read_to_string(&record_path).expect("read record"))
            .expect("record json");
    assert_eq!(record["schema_version"], 1);
    assert_eq!(record["apps"], json!({}));
    let first_fingerprint = record["plugins"]["pomodoro"]
        .as_str()
        .expect("plugin fingerprint")
        .to_string();
    assert!(!first_fingerprint.is_empty());

    let unchanged = run(
        &home,
        &["build", "--changed", "--dry-run", "--root", root_text],
    );
    let rendered = text(&unchanged);
    assert!(unchanged.status.success(), "{rendered}");
    assert!(
        rendered.contains("unchanged    plugin:pomodoro"),
        "{rendered}"
    );
    assert!(!rendered.contains("would build"), "{rendered}");

    let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
    manifest["description"] = json!("changed description");
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &manifest.to_string(),
    );

    let would_rebuild = run(
        &home,
        &["build", "--changed", "--dry-run", "--root", root_text],
    );
    let rendered = text(&would_rebuild);
    assert!(would_rebuild.status.success(), "{rendered}");
    assert!(
        rendered.contains("would build  plugin:pomodoro:"),
        "{rendered}"
    );

    let rebuild = run(
        &home,
        &["build", "--changed", "--allow-dirty", "--root", root_text],
    );
    let rendered = text(&rebuild);
    assert!(rebuild.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:pomodoro:"),
        "{rendered}"
    );
    let record: Value =
        serde_json::from_str(&fs::read_to_string(&record_path).expect("read record"))
            .expect("record json");
    let second_fingerprint = record["plugins"]["pomodoro"]
        .as_str()
        .expect("plugin fingerprint");
    assert_ne!(first_fingerprint, second_fingerprint);
}

#[test]
fn cli_build_plugin_selector_leaves_apps_alone_and_reports_unknown_plugins() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");

    let built = run(
        &home,
        &[
            "build",
            "--plugin",
            "pomodoro",
            "--changed",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&built);
    assert!(built.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:pomodoro:"),
        "{rendered}"
    );
    assert!(
        !rendered.contains("built        base"),
        "an app selector was not requested: {rendered}"
    );
    let record: Value = serde_json::from_str(
        &fs::read_to_string(root.join(".build/warp-suite-build.json")).expect("read record"),
    )
    .expect("record json");
    assert_eq!(record["apps"], json!({}));
    assert!(record["plugins"]["pomodoro"].is_string());

    let unknown = run(&home, &["build", "--plugin", "nope", "--root", root_text]);
    let rendered = text(&unknown);
    assert!(!unknown.status.success(), "{rendered}");
    assert!(rendered.contains("unknown plugin `nope`"), "{rendered}");
    assert!(rendered.contains("pomodoro"), "{rendered}");

    let app_only = run(
        &home,
        &[
            "build",
            "--app",
            "base",
            "--dry-run",
            "--changed",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&app_only);
    assert!(
        !rendered.contains("plugin:pomodoro"),
        "--app must keep the existing app-only build scope: {rendered}"
    );
}

#[test]
fn cli_build_rejects_invalid_plugin_packages_and_requirements() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");

    let bad_package = tmp.path().join("bad-package");
    write_suite(
        &bad_package,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = []\n",
    );
    write(
        &bad_package.join("plugins/demo/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo",
            "version": "0.1.0",
            "requires": [],
            "executable": executable_json(platform_key(), "bin/missing")
        })
        .to_string(),
    );
    let bad_package_text = bad_package.to_str().expect("utf8 root");
    let output = run(
        &home,
        &[
            "build",
            "--plugin",
            "demo",
            "--allow-dirty",
            "--root",
            bad_package_text,
        ],
    );
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(rendered.contains("plugin executable"), "{rendered}");
    assert!(rendered.contains("is missing"), "{rendered}");
    assert!(rendered.contains("demo"), "{rendered}");

    let bad_requirements = tmp.path().join("bad-requirements");
    write_suite(
        &bad_requirements,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\", \"app:base\"]\n",
    );
    write(
        &bad_requirements.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let bad_requirements_text = bad_requirements.to_str().expect("utf8 root");
    let output = run(
        &home,
        &[
            "build",
            "--plugin",
            "pomodoro",
            "--allow-dirty",
            "--root",
            bad_requirements_text,
        ],
    );
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(rendered.contains("more than once"), "{rendered}");
    assert!(rendered.contains("app:base"), "{rendered}");
}

#[test]
fn plugin_selector_only_validates_selected_entries_and_missing_checkout_points_to_setup() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[plugins.missing]\nrepo = \"example/missing\"\ntag = \"v0.1.0\"\nrequires = [\"app:base\"]\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");

    let selected = run(
        &home,
        &[
            "build",
            "--plugin",
            "pomodoro",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&selected);
    assert!(selected.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:pomodoro:"),
        "{rendered}"
    );
    assert!(!rendered.contains("missing"), "{rendered}");

    let missing = run(
        &home,
        &[
            "build",
            "--plugin",
            "missing",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&missing);
    assert!(!missing.status.success(), "{rendered}");
    assert!(rendered.contains("checkout is missing"), "{rendered}");
    assert!(rendered.contains("warp-installer setup"), "{rendered}");

    // A full build still validates every configured plugin.
    let full = run(
        &home,
        &["build", "--changed", "--dry-run", "--root", root_text],
    );
    let rendered = text(&full);
    assert!(!full.status.success(), "{rendered}");
    assert!(rendered.contains("checkout is missing"), "{rendered}");
    assert!(rendered.contains("warp-installer setup"), "{rendered}");
}

#[test]
fn setup_clones_links_and_syncs_a_repo_pinned_plugin_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let origin = tmp.path().join("plugin-origin");
    write(
        &origin.join("plugin.json"),
        &app_backed_manifest("demo", &["app:base"]).to_string(),
    );
    git(&origin, &["init", "--quiet", "-b", "main"]);
    git(&origin, &["config", "user.email", "test@example.com"]);
    git(&origin, &["config", "user.name", "Test"]);
    git(&origin, &["config", "commit.gpgsign", "false"]);
    git(&origin, &["add", "-A"]);
    git(&origin, &["commit", "--quiet", "-m", "initial"]);

    let source = tmp.path().join("Developments");
    let root = source.join("warp-suite");
    write_suite(
        &root,
        &format!(
            "[plugins.demo]\nrepo = {:?}\ntag = \"v0.1.0\"\nrequires = [\"app:base\"]\n",
            repo_spec(&origin)
        ),
    );
    let root_text = root.to_str().expect("utf8 root");
    let source_text = source.to_str().expect("utf8 source");
    let checkout = source.join("demo");
    let link = root.join("plugins/demo");

    let dry = run(
        tmp.path(),
        &[
            "setup",
            "--root",
            root_text,
            "--source",
            source_text,
            "--dry-run",
        ],
    );
    let rendered = text(&dry);
    assert!(dry.status.success(), "{rendered}");
    assert!(rendered.contains("plan"), "{rendered}");
    assert!(rendered.contains("plugin:demo"), "{rendered}");
    assert!(rendered.contains("checkout missing"), "{rendered}");
    assert!(!checkout.exists(), "dry run must not clone");
    assert!(!link.exists(), "dry run must not link");

    let no_clone = run(
        tmp.path(),
        &[
            "setup",
            "--root",
            root_text,
            "--source",
            source_text,
            "--no-clone",
        ],
    );
    let rendered = text(&no_clone);
    assert!(no_clone.status.success(), "{rendered}");
    assert!(rendered.contains("missing plugin:demo"), "{rendered}");
    assert!(!checkout.exists(), "--no-clone must not clone");
    assert!(!link.exists(), "--no-clone must not link");

    let setup = run(
        tmp.path(),
        &["setup", "--root", root_text, "--source", source_text],
    );
    let rendered = text(&setup);
    assert!(setup.status.success(), "{rendered}");
    assert!(rendered.contains("clone  plugin:demo"), "{rendered}");
    assert!(rendered.contains("linked plugin:demo"), "{rendered}");
    assert!(checkout.join("plugin.json").is_file());
    assert!(checkout.join(".git").is_dir());
    assert!(link.is_symlink(), "plugins/demo must be a link");
    assert_eq!(
        fs::canonicalize(&link).expect("link target"),
        fs::canonicalize(&checkout).expect("checkout")
    );

    let again = run(
        tmp.path(),
        &["setup", "--root", root_text, "--source", source_text],
    );
    let rendered = text(&again);
    assert!(again.status.success(), "{rendered}");
    assert!(rendered.contains("ok plugin:demo"), "{rendered}");

    let built = run(
        tmp.path(),
        &[
            "build",
            "--plugin",
            "demo",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&built);
    assert!(built.status.success(), "{rendered}");
    assert!(rendered.contains("built        plugin:demo:"), "{rendered}");

    let mut updated = app_backed_manifest("demo", &["app:base"]);
    updated["description"] = json!("updated plugin");
    write(&origin.join("plugin.json"), &updated.to_string());
    git(&origin, &["add", "-A"]);
    git(&origin, &["commit", "--quiet", "-m", "update"]);
    let before = git_head(&checkout);
    assert_ne!(before, git_head(&origin));

    let check = run(
        tmp.path(),
        &["sync", "--root", root_text, "--plugin", "demo", "--check"],
    );
    let rendered = text(&check);
    assert!(!check.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:demo"), "{rendered}");
    assert!(rendered.contains("behind"), "{rendered}");
    assert_eq!(git_head(&checkout), before);

    let sync_dry = run(
        tmp.path(),
        &["sync", "--root", root_text, "--plugin", "demo", "--dry-run"],
    );
    let rendered = text(&sync_dry);
    assert!(sync_dry.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:demo"), "{rendered}");
    assert!(rendered.contains("plan"), "{rendered}");
    assert_eq!(git_head(&checkout), before);

    let synced = run(
        tmp.path(),
        &["sync", "--root", root_text, "--plugin", "demo"],
    );
    let rendered = text(&synced);
    assert!(synced.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:demo"), "{rendered}");
    assert!(rendered.contains("updated"), "{rendered}");
    assert_eq!(git_head(&checkout), git_head(&origin));
    let synced_manifest = PluginManifest::from_package(&checkout).expect("synced plugin manifest");
    assert_eq!(synced_manifest.description, "updated plugin");

    // A path-sourced entry has nothing to fast-forward.
    let local_root = tmp.path().join("local-suite");
    write_suite(
        &local_root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    write(
        &local_root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let skipped = run(
        tmp.path(),
        &[
            "sync",
            "--root",
            local_root.to_str().expect("utf8 root"),
            "--plugin",
            "pomodoro",
        ],
    );
    let rendered = text(&skipped);
    assert!(skipped.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:pomodoro"), "{rendered}");
    assert!(rendered.contains("skipped"), "{rendered}");
    assert!(rendered.contains("local package directory"), "{rendered}");
}

#[test]
fn git_checkout_packages_only_tracked_files_and_requires_a_tracked_executable() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:base\"]\n",
    );
    let dir = root.join("plugins/demo");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("demo", &["app:base"]).to_string(),
    );
    write(&dir.join("templates/kept.txt"), "kept");
    git(&dir, &["init", "--quiet", "-b", "main"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    write(&dir.join(".git/info/exclude"), "ignored.txt\n");
    git(&dir, &["add", "plugin.json", "templates/kept.txt"]);
    git(&dir, &["commit", "--quiet", "-m", "initial"]);
    write(&dir.join("ignored.txt"), "not package content");

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite)
        .expect("ignored files do not invalidate a tracked package")
        .remove(0);
    let clean = build::fingerprint_plugin(&plugin).expect("fingerprint");
    assert!(!clean.dirty, "ignored file must not mark the package dirty");
    let built = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: true,
        },
    )
    .expect("reference build with an ignored file");
    let unpacked = tmp.path().join("unpacked");
    let payload = extract_plugin_archive(&built.archive, &unpacked);
    assert_eq!(
        support::walk_files(&payload, &[]).expect("walk payload"),
        vec![
            PathBuf::from("plugin.json"),
            PathBuf::from("templates/kept.txt")
        ]
    );
    assert!(!payload.join("ignored.txt").exists());

    write(&dir.join("ignored.txt"), "changed ignored content");
    let unchanged =
        build::fingerprint_plugin(&plugins::suite_plugins(&suite).expect("plugins").remove(0))
            .expect("fingerprint");
    assert_eq!(unchanged.value, clean.value);

    let exe_root = tmp.path().join("exe-suite");
    write_suite(
        &exe_root,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = []\n",
    );
    let exe_dir = exe_root.join("plugins/demo");
    let executable = if cfg!(windows) {
        "demo.exe"
    } else {
        "bin/demo"
    };
    write(
        &exe_dir.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo",
            "version": "0.1.0",
            "requires": [],
            "executable": executable_json(platform_key(), executable)
        })
        .to_string(),
    );
    write(&exe_dir.join(executable), "binary");
    #[cfg(unix)]
    make_executable(&exe_dir.join(executable));
    git(&exe_dir, &["init", "--quiet", "-b", "main"]);
    git(&exe_dir, &["config", "user.email", "test@example.com"]);
    git(&exe_dir, &["config", "user.name", "Test"]);
    git(&exe_dir, &["config", "commit.gpgsign", "false"]);
    write(&exe_dir.join(".git/info/exclude"), "bin/\n");
    git(&exe_dir, &["add", "--", "plugin.json"]);
    git(&exe_dir, &["commit", "--quiet", "-m", "initial"]);
    let suite = Suite::load(&exe_root).expect("load suite");
    let error = plugins::suite_plugins(&suite).expect_err("ignored executable");
    let message = format!("{error:#}");
    assert!(message.contains("not tracked"), "{message}");
    assert!(message.contains(executable), "{message}");
}

#[test]
fn local_plugin_directory_skips_git_metadata_files_and_directories() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:base\"]\n",
    );
    let dir = root.join("plugins/demo");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("demo", &["app:base"]).to_string(),
    );
    write(&dir.join(".git"), "gitdir: /nonexistent\n");
    write(&dir.join("nested/.git/config"), "[core]\n");
    write(&dir.join("assets/keep.txt"), "keep");
    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite)
        .expect("local package")
        .remove(0);
    let built = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect("build local package");
    let unpacked = tmp.path().join("unpacked");
    let payload = extract_plugin_archive(&built.archive, &unpacked);
    assert_eq!(
        support::walk_files(&payload, &[]).expect("walk payload"),
        vec![
            PathBuf::from("assets/keep.txt"),
            PathBuf::from("plugin.json")
        ]
    );
}

#[test]
fn artifact_versions_reject_windows_hostile_names_in_dry_run_and_build() {
    let id = package_id("plugin:demo");
    for version in [
        "1.0.0.", "1.0.0 ", "1.0.0?", "1.0.0*", "1.0.0:", "1.0.0/1", "1.0.0\\1", "1.0.0|1",
        "1.0.0<1", "1.0.0>1", "1.0.0\"1", "1.0.0\n1",
    ] {
        let error = plugins::validate_artifact_version(&id, version).expect_err(version);
        assert!(
            format!("{error:#}").contains("cannot be used in an artifact name"),
            "{version:?}: {error:#}"
        );
    }
    plugins::validate_artifact_version(&id, "1.0.0-beta.1").expect("normal version");

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:base\"]\n",
    );
    let mut manifest = app_backed_manifest("demo", &["app:base"]);
    manifest["version"] = json!("1.0.0.");
    write(
        &root.join("plugins/demo/plugin.json"),
        &manifest.to_string(),
    );
    let suite = Suite::load(&root).expect("load suite");
    let error = plugins::suite_plugins(&suite).expect_err("bad artifact version");
    assert!(
        format!("{error:#}").contains("cannot be used in an artifact name"),
        "{error:#}"
    );
    let root_text = root.to_str().expect("utf8 root");
    for args in [
        ["build", "--changed", "--dry-run", "--root", root_text],
        ["build", "--changed", "--allow-dirty", "--root", root_text],
    ] {
        let output = run(&home, &args);
        let rendered = text(&output);
        assert!(!output.status.success(), "{rendered}");
        assert!(
            rendered.contains("cannot be used in an artifact name"),
            "{rendered}"
        );
    }
}

#[test]
fn cli_build_without_selectors_builds_apps_and_plugins_together() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"apps/demo\"]\n",
    );
    write(
        &root.join("suite.toml"),
        concat!(
            "[suite]\nversion = \"0.1.0\"\n",
            "[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    let app = root.join("apps/demo");
    write(
        &app.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&app.join("src/main.rs"), "fn main() {}\n");
    write(
        &app.join("app.toml"),
        "[app]\npackage = \"demo\"\ndisplay_name = \"Demo\"\n",
    );
    write(&app.join("version.toml"), "version = \"0.1.0\"\n");
    write(
        &app.join("packaging/linux/demo.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/demo\n",
    );
    write(&app.join("packaging/linux/icons/demo-16.png"), "png");
    git(&app, &["init", "--quiet", "-b", "main"]);
    git(&app, &["config", "user.email", "test@example.com"]);
    git(&app, &["config", "user.name", "Test"]);
    git(&app, &["add", "-A"]);
    git(&app, &["commit", "--quiet", "-m", "initial"]);
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");

    let built = run(
        &home,
        &["build", "--changed", "--allow-dirty", "--root", root_text],
    );
    let rendered = text(&built);
    assert!(built.status.success(), "{rendered}");
    assert!(
        rendered.contains(&format!("built        demo: 0.1.0 [{}]", host_platform())),
        "{rendered}"
    );
    assert!(
        rendered.contains(&format!(
            "built        plugin:pomodoro: 1.0.0 [{}]",
            host_platform()
        )),
        "{rendered}"
    );
    let app_archive = if cfg!(windows) {
        root.join("dist")
            .join(host_platform())
            .join("demo")
            .join("demo-0.1.0-windows-x64.zip")
    } else {
        root.join("dist")
            .join(host_platform())
            .join("demo")
            .join("demo-0.1.0-linux.tar.gz")
    };
    let plugin_archive = root
        .join("dist")
        .join(host_platform())
        .join("plugins")
        .join("pomodoro")
        .join(archive_name("pomodoro", "1.0.0"));
    assert!(app_archive.is_file(), "missing {}", app_archive.display());
    assert!(
        plugin_archive.is_file(),
        "missing {}",
        plugin_archive.display()
    );
    let record: Value = serde_json::from_str(
        &fs::read_to_string(root.join(".build/warp-suite-build.json")).expect("read record"),
    )
    .expect("record json");
    assert!(record["apps"]["demo"].is_string(), "{record}");
    assert!(record["plugins"]["pomodoro"].is_string(), "{record}");
}

// --- Task 8: channel publication, suite assembly and bundle registration ---

fn git_text(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        text(&output)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn remote_tags(remote: &Path) -> Vec<String> {
    git_text(remote, &["tag", "--list"])
        .lines()
        .map(str::to_string)
        .collect()
}

fn remote_artifact(remote: &Path, tag: &str, archive: &str) -> Vec<u8> {
    let output = Command::new("git")
        .arg("-C")
        .arg(remote)
        .args(["cat-file", "blob", &format!("refs/tags/{tag}:{archive}")])
        .output()
        .expect("run git cat-file");
    assert!(
        output.status.success(),
        "git cat-file for {tag}:{archive} failed: {}",
        text(&output)
    );
    output.stdout
}

fn manifest_json(remote: &Path) -> Value {
    serde_json::from_str(&git_text(remote, &["show", "main:manifest.json"]))
        .expect("channel manifest json")
}

fn write_channels_channel(home: &Path, remote: &Path, platform: &str) {
    let output = run(
        home,
        &[
            "channel",
            "set",
            "team",
            remote.to_str().expect("utf8 remote"),
            "--default",
            "--platform",
            platform,
        ],
    );
    assert!(output.status.success(), "{}", text(&output));
}

fn init_bare_remote(path: &Path) {
    fs::create_dir_all(path).expect("mkdir remote");
    git(path, &["init", "--quiet", "--bare", "-b", "main"]);
}

fn write_local_app_payload(root: &Path, app: &str, version: &str) -> PathBuf {
    let platform = host_platform();
    let payload_name = if cfg!(windows) {
        format!("{app}-{version}-windows-x64")
    } else {
        format!("{app}-{version}-linux")
    };
    let payload = root
        .join("dist")
        .join(platform)
        .join(app)
        .join(payload_name);
    if cfg!(windows) {
        write(&payload.join(format!("{app}.exe")), "app");
    } else {
        write(&payload.join("bin").join(app), "app");
        #[cfg(unix)]
        make_executable(&payload.join("bin").join(app));
    }
    payload
}

fn write_app_checkout_metadata(root: &Path, app: &str, version: &str) {
    let checkout = root.join("apps").join(app);
    write(
        &checkout.join("app.toml"),
        &format!("[app]\npackage = \"{app}\"\ndisplay_name = \"Demo\"\n"),
    );
    write(
        &checkout.join("version.toml"),
        &format!("version = \"{version}\"\n"),
    );
    git(&checkout, &["init", "--quiet", "-b", "main"]);
    git(&checkout, &["config", "user.email", "test@example.com"]);
    git(&checkout, &["config", "user.name", "Test"]);
    git(&checkout, &["add", "-A"]);
    git(&checkout, &["commit", "--quiet", "-m", "initial"]);
}

#[test]
fn channel_publish_local_publishes_plugins_with_tags_retention_and_apps_still_work() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write_app_checkout_metadata(&root, "demo", "0.1.0");
    write_local_app_payload(&root, "demo", "0.1.0");
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");

    let built = run(
        &home,
        &["build", "--plugin", "pomodoro", "--root", root_text],
    );
    assert!(built.status.success(), "{}", text(&built));

    let remote = tmp.path().join("channel.git");
    init_bare_remote(&remote);
    write_channels_channel(&home, &remote, host_platform());

    let publish = run(
        &home,
        &["channel", "publish", "team", "--local", "--root", root_text],
    );
    let rendered = text(&publish);
    assert!(publish.status.success(), "{rendered}");
    assert!(rendered.contains("packaged"), "{rendered}");
    assert!(rendered.contains("plugin:pomodoro"), "{rendered}");

    let platform = host_platform();
    let manifest = manifest_json(&remote);
    assert_eq!(manifest["schema_version"], 1, "{manifest}");
    let app_entry = &manifest["apps"]["demo"][platform];
    assert_eq!(app_entry["version"], "0.1.0", "{manifest}");
    assert!(
        app_entry["digest"]
            .as_str()
            .expect("app digest")
            .starts_with("sha256:")
    );

    let plugin_archive = archive_name("pomodoro", "1.0.0");
    let plugin_entry = &manifest["plugins"]["pomodoro"][platform];
    assert_eq!(plugin_entry["version"], "1.0.0", "{manifest}");
    assert_eq!(plugin_entry["name"], "Pomodoro", "{manifest}");
    assert_eq!(
        plugin_entry["format"],
        package::archive_format(platform).unwrap()
    );
    assert_eq!(plugin_entry["archive"], plugin_archive, "{manifest}");
    assert_eq!(plugin_entry["requires"], json!(["app:base"]), "{manifest}");
    assert_eq!(plugin_entry["display_name"], "Pomodoro", "{manifest}");
    assert!(
        plugin_entry.get("executable").is_none() || plugin_entry["executable"].is_null(),
        "app-backed plugin has no executable: {plugin_entry}"
    );
    let digest = plugin_entry["digest"].as_str().expect("plugin digest");
    assert!(digest.starts_with("sha256:"), "{digest}");
    let tag = plugin_entry["tag"].as_str().expect("plugin tag");
    assert!(
        tag.starts_with(&format!("artifacts/plugins/pomodoro/{platform}/")),
        "plugin artifacts use their own namespace: {tag}"
    );
    assert!(
        !tag.starts_with("artifacts/demo/"),
        "plugin tags must not collide with app tags: {tag}"
    );
    let bytes = remote_artifact(&remote, tag, &plugin_archive);
    assert_eq!(bytes.len() as u64, plugin_entry["size"].as_u64().unwrap());
    assert_eq!(format!("sha256:{}", support::sha256_hex(&bytes)), digest);
    let local_archive = root
        .join("dist")
        .join(platform)
        .join("plugins/pomodoro")
        .join(&plugin_archive);
    assert_eq!(
        bytes,
        fs::read(&local_archive).expect("local plugin archive")
    );
    let first_tag = tag.to_string();

    // A no-op publish reuses both the app and the plugin without pushing tags.
    let reuse = run(
        &home,
        &["channel", "publish", "team", "--local", "--root", root_text],
    );
    let rendered = text(&reuse);
    assert!(reuse.status.success(), "{rendered}");
    assert!(
        rendered.contains("reuse        plugin:pomodoro"),
        "{rendered}"
    );
    assert!(rendered.contains("reuse        demo"), "{rendered}");
    assert_eq!(
        remote_tags(&remote)
            .iter()
            .filter(|tag| tag.starts_with("artifacts/plugins/pomodoro/"))
            .count(),
        1
    );
    assert_eq!(
        remote_tags(&remote)
            .iter()
            .filter(|tag| tag.starts_with("artifacts/demo/"))
            .count(),
        1
    );

    // Three changed publishes retain the newest three tags and prune the rest.
    let mut tags = vec![first_tag];
    for change in 1..=3 {
        let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
        manifest["description"] = json!(format!("Focus timer change {change}"));
        write(
            &root.join("plugins/pomodoro/plugin.json"),
            &manifest.to_string(),
        );
        let rebuilt = run(
            &home,
            &["build", "--plugin", "pomodoro", "--root", root_text],
        );
        assert!(rebuilt.status.success(), "{}", text(&rebuilt));
        let publish = run(
            &home,
            &["channel", "publish", "team", "--local", "--root", root_text],
        );
        let rendered = text(&publish);
        assert!(publish.status.success(), "{rendered}");
        let manifest = manifest_json(&remote);
        let entry = &manifest["plugins"]["pomodoro"][platform];
        let new_tag = entry["tag"].as_str().expect("new plugin tag").to_string();
        assert!(
            !tags.contains(&new_tag),
            "a changed package needs a new tag"
        );
        let retained: Vec<&str> = entry["retained_tags"]
            .as_array()
            .expect("retained tags")
            .iter()
            .map(|tag| tag.as_str().expect("tag"))
            .collect();
        let expected_retained = (change + 1).min(3);
        assert_eq!(retained.len(), expected_retained, "{entry}");
        assert!(retained.contains(&new_tag.as_str()), "{entry}");
        let plugin_tags: Vec<String> = remote_tags(&remote)
            .into_iter()
            .filter(|tag| tag.starts_with("artifacts/plugins/pomodoro/"))
            .collect();
        assert_eq!(
            plugin_tags.len(),
            expected_retained,
            "old plugin tags are pruned: {plugin_tags:?}"
        );
        for retained_tag in retained {
            assert!(
                plugin_tags.iter().any(|tag| tag == retained_tag),
                "retained tag {retained_tag} must still exist: {plugin_tags:?}"
            );
        }
        if change + 1 > 3 {
            assert!(
                !plugin_tags.contains(&tags[0]),
                "the oldest tag is pruned after four artifacts: {plugin_tags:?}"
            );
        }
        tags.push(new_tag);
    }
    assert_eq!(
        remote_tags(&remote)
            .iter()
            .filter(|tag| tag.starts_with("artifacts/demo/"))
            .count(),
        1,
        "the unchanged app keeps its single artifact tag"
    );

    // An old client that only knows `apps` ignores the new `plugins` section.
    #[derive(serde::Deserialize)]
    struct LegacyManifest {
        schema_version: u32,
        #[serde(default)]
        apps: Value,
    }
    let manifest_text = git_text(&remote, &["show", "main:manifest.json"]);
    let legacy: LegacyManifest =
        serde_json::from_str(&manifest_text).expect("an old client parses the new manifest");
    assert_eq!(legacy.schema_version, 1);
    assert!(legacy.apps.get("demo").is_some(), "{manifest_text}");

    // A tampered local plugin archive is rejected instead of published.
    let local_archive = root
        .join("dist")
        .join(platform)
        .join("plugins/pomodoro")
        .join(&plugin_archive);
    fs::write(&local_archive, "not an archive").expect("corrupt local archive");
    let corrupt = run(
        &home,
        &[
            "channel", "publish", "team", "--plugin", "pomodoro", "--local", "--root", root_text,
        ],
    );
    let rendered = text(&corrupt);
    assert!(!corrupt.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:pomodoro"), "{rendered}");
    assert!(
        rendered.contains("error") || rendered.contains("build(s) failed"),
        "{rendered}"
    );
}

#[test]
fn channel_publish_builds_plugins_from_their_sources_and_skips_dirty_checkouts() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
    );
    let plugin_dir = root.join("plugins/pomodoro");
    write(
        &plugin_dir.join("plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    git(&plugin_dir, &["init", "--quiet", "-b", "main"]);
    git(&plugin_dir, &["config", "user.email", "test@example.com"]);
    git(&plugin_dir, &["config", "user.name", "Test"]);
    git(&plugin_dir, &["add", "-A"]);
    git(&plugin_dir, &["commit", "--quiet", "-m", "initial"]);
    let root_text = root.to_str().expect("utf8 root");

    let remote = tmp.path().join("channel.git");
    init_bare_remote(&remote);
    write_channels_channel(&home, &remote, host_platform());
    let platform = host_platform();

    let publish = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "pomodoro",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&publish);
    assert!(publish.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:pomodoro"),
        "{rendered}"
    );
    let manifest = manifest_json(&remote);
    assert!(
        manifest["apps"]
            .as_object()
            .is_some_and(|apps| apps.is_empty())
    );
    let entry = &manifest["plugins"]["pomodoro"][platform];
    assert_eq!(entry["version"], "1.0.0", "{manifest}");
    assert_eq!(entry["requires"], json!(["app:base"]), "{manifest}");
    assert_eq!(entry["source_available"], true, "{manifest}");
    let archive = entry["archive"].as_str().expect("archive");
    let tag = entry["tag"].as_str().expect("tag");
    assert!(
        tag.starts_with(&format!("artifacts/plugins/pomodoro/{platform}/")),
        "{tag}"
    );
    let bytes = remote_artifact(&remote, tag, archive);
    assert_eq!(
        format!("sha256:{}", support::sha256_hex(&bytes)),
        entry["digest"].as_str().unwrap()
    );
    assert_eq!(bytes.len() as u64, entry["size"].as_u64().unwrap());
    let first_digest = entry["digest"].as_str().unwrap().to_string();
    let first_tag = tag.to_string();
    let first_commit = git_text(&remote, &["rev-parse", "main"]);

    let reuse = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "pomodoro",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&reuse);
    assert!(reuse.status.success(), "{rendered}");
    assert!(
        rendered.contains("reuse        plugin:pomodoro"),
        "{rendered}"
    );
    assert_eq!(
        git_text(&remote, &["rev-parse", "main"]),
        first_commit,
        "an unchanged publish must not commit the manifest"
    );

    let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
    manifest["description"] = json!("Focus timer revised");
    write(&plugin_dir.join("plugin.json"), &manifest.to_string());
    git(&plugin_dir, &["add", "-A"]);
    git(&plugin_dir, &["commit", "--quiet", "-m", "revise"]);
    let changed = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "pomodoro",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&changed);
    assert!(changed.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:pomodoro"),
        "{rendered}"
    );
    let manifest = manifest_json(&remote);
    let entry = &manifest["plugins"]["pomodoro"][platform];
    let second_tag = entry["tag"].as_str().unwrap().to_string();
    assert_ne!(second_tag, first_tag);
    assert_ne!(entry["digest"].as_str().unwrap(), first_digest);
    let retained: Vec<&str> = entry["retained_tags"]
        .as_array()
        .expect("retained")
        .iter()
        .map(|tag| tag.as_str().unwrap())
        .collect();
    assert!(retained.contains(&first_tag.as_str()), "{entry}");
    assert!(retained.contains(&second_tag.as_str()), "{entry}");

    // A dirty plugin checkout keeps the previous artifact and marks the source
    // unavailable until the change is committed.
    let mut dirty_manifest = app_backed_manifest("pomodoro", &["app:base"]);
    dirty_manifest["description"] = json!("uncommitted change");
    write(&plugin_dir.join("plugin.json"), &dirty_manifest.to_string());
    let dirty = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "pomodoro",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&dirty);
    assert!(dirty.status.success(), "{rendered}");
    assert!(
        rendered.contains("unavailable  plugin:pomodoro"),
        "{rendered}"
    );
    let manifest = manifest_json(&remote);
    let entry = &manifest["plugins"]["pomodoro"][platform];
    assert_eq!(entry["tag"].as_str().unwrap(), second_tag);
    assert_eq!(entry["source_available"], false, "{entry}");

    let unknown = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "nope",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&unknown);
    assert!(!unknown.status.success(), "{rendered}");
    assert!(rendered.contains("unknown plugin `nope`"), "{rendered}");
}

fn write_deploy_scripts(root: &Path) {
    for name in [
        "bundle-install.sh",
        "install.cmd",
        "uninstall.cmd",
        "README-windows.txt",
    ] {
        write(&root.join("scripts/deploy").join(name), name);
    }
}

#[test]
fn suite_assemble_includes_plugins_in_both_bundles_with_index_entries() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = []\n",
    );
    write(
        &root.join("suite.toml"),
        concat!(
            "[suite]\nversion = \"0.1.0\"\n",
            "[kits]\ntag = \"kits-v0.1.0\"\n",
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
            "[plugins.demo]\npath = \"plugins/demo\"\nrequires = []\n",
        ),
    );
    write_deploy_scripts(&root);
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    write(
        &root.join("plugins/demo/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo Plugin",
            "version": "0.4.0",
            "requires": [],
            "executable": {
                "linux": "bin/demo",
                "windows": "demo.exe"
            },
            "window": false
        })
        .to_string(),
    );
    write(&root.join("plugins/demo/bin/demo"), "plugin binary");
    write(&root.join("plugins/demo/demo.exe"), "windows plugin binary");
    write(&root.join("plugins/demo/share/data.txt"), "asset");
    #[cfg(unix)]
    make_executable(&root.join("plugins/demo/bin/demo"));

    let artifacts = tmp.path().join("artifacts");
    let linux_payload = tmp.path().join("linux-payload");
    write(&linux_payload.join("bin/base"), "binary");
    write(
        &linux_payload.join("applications/base.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/base\n",
    );
    let app_dir = artifacts.join("base");
    fs::create_dir_all(&app_dir).expect("mkdir app artifacts");
    package::create_tar_gz(
        &linux_payload,
        "base-0.2.50-linux",
        &app_dir.join("base-0.2.50-linux.tar.gz"),
    )
    .expect("linux app tar");
    let windows_payload = tmp.path().join("windows-payload");
    write(&windows_payload.join("base.exe"), "windows binary");
    package::create_zip(
        &windows_payload,
        &app_dir.join("base-0.2.50-windows-x64.zip"),
    )
    .expect("windows app zip");
    write(&artifacts.join("helper/warp-installer"), "linux helper");
    write(
        &artifacts.join("helper/warp-installer.exe"),
        "windows helper",
    );

    let out = tmp.path().join("dist");
    let result = warp_installer::engine::suite::assemble(
        &root,
        &warp_installer::engine::suite::AssembleOptions {
            version: "0.1.0".to_string(),
            artifacts,
            out: out.clone(),
            helper_linux: None,
            helper_windows: None,
        },
    );
    result.expect("assemble suite with plugins");

    let unpacked = tmp.path().join("linux-unpacked");
    package::extract_tar_gz(&out.join("linux/warp-suite-0.1.0-linux.tar.gz"), &unpacked)
        .expect("extract linux suite");
    let linux_bundle = package::payload_root(&unpacked).expect("linux root");
    assert!(linux_bundle.join("plugins/pomodoro/plugin.json").is_file());
    assert!(linux_bundle.join("plugins/demo/plugin.json").is_file());
    assert!(linux_bundle.join("plugins/demo/bin/demo").is_file());
    assert!(linux_bundle.join("plugins/demo/demo.exe").is_file());
    assert!(linux_bundle.join("plugins/demo/share/data.txt").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(linux_bundle.join("plugins/demo/bin/demo"))
            .expect("stat plugin executable")
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "the Linux plugin executable keeps its bit");
    }
    let linux_index: Value = serde_json::from_str(
        &fs::read_to_string(linux_bundle.join("package-index.json")).expect("linux index"),
    )
    .expect("linux index json");
    let packages = linux_index["packages"].as_array().expect("linux packages");
    let pomodoro = packages
        .iter()
        .find(|package| package["id"] == "plugin:pomodoro")
        .unwrap_or_else(|| panic!("plugin:pomodoro missing from {linux_index}"));
    assert_eq!(pomodoro["kind"], "plugin");
    assert_eq!(pomodoro["name"], "Pomodoro");
    assert_eq!(pomodoro["version"], "1.0.0");
    assert_eq!(pomodoro["platform"], "linux-x64");
    assert_eq!(pomodoro["files"], json!(["plugins/pomodoro/plugin.json"]));
    assert_eq!(pomodoro["requires"], json!(["app:base"]));
    assert_eq!(pomodoro["executable"], Value::Null);
    let demo = packages
        .iter()
        .find(|package| package["id"] == "plugin:demo")
        .unwrap_or_else(|| panic!("plugin:demo missing from {linux_index}"));
    assert_eq!(demo["kind"], "plugin");
    assert_eq!(demo["version"], "0.4.0");
    assert_eq!(demo["platform"], "linux-x64");
    assert_eq!(
        demo["files"],
        json!([
            "plugins/demo/bin/demo",
            "plugins/demo/demo.exe",
            "plugins/demo/plugin.json",
            "plugins/demo/share/data.txt"
        ])
    );
    assert_eq!(demo["requires"], json!([]));
    assert_eq!(demo["executable"], "plugins/demo/bin/demo");
    assert!(
        packages.iter().any(|package| package["id"] == "app:base"),
        "the app package stays in the index: {linux_index}"
    );
    for package in packages {
        let files = package["files"].as_array().expect("files");
        assert!(
            !files
                .iter()
                .any(|file| matches!(file.as_str(), Some("bin/warp-installer" | "bin/warp-suite"))),
            "shared helpers stay unowned: {package}"
        );
    }
    let revisions = fs::read_to_string(linux_bundle.join("REVISIONS.txt")).expect("revisions");
    assert!(revisions.contains("plugin pomodoro"), "{revisions}");
    assert!(revisions.contains("plugin demo"), "{revisions}");

    let windows_unpacked = tmp.path().join("windows-unpacked");
    package::extract_zip(
        &out.join("windows/warp-suite-0.1.0-windows-x64.zip"),
        &windows_unpacked,
    )
    .expect("extract windows suite");
    let windows_bundle = windows_unpacked.join("warp-suite-0.1.0-windows-x64");
    assert!(
        windows_bundle
            .join("plugins/pomodoro/plugin.json")
            .is_file()
    );
    assert!(windows_bundle.join("plugins/demo/demo.exe").is_file());
    assert!(windows_bundle.join("plugins/demo/plugin.json").is_file());
    let windows_index: Value = serde_json::from_str(
        &fs::read_to_string(windows_bundle.join("package-index.json")).expect("windows index"),
    )
    .expect("windows index json");
    let packages = windows_index["packages"]
        .as_array()
        .expect("windows packages");
    let pomodoro = packages
        .iter()
        .find(|package| package["id"] == "plugin:pomodoro")
        .unwrap_or_else(|| panic!("plugin:pomodoro missing from {windows_index}"));
    assert_eq!(pomodoro["platform"], "windows-x64");
    assert_eq!(pomodoro["requires"], json!(["app:base"]));
    assert_eq!(pomodoro["executable"], Value::Null);
    let demo = packages
        .iter()
        .find(|package| package["id"] == "plugin:demo")
        .unwrap_or_else(|| panic!("plugin:demo missing from {windows_index}"));
    assert_eq!(demo["platform"], "windows-x64");
    assert_eq!(demo["executable"], "plugins/demo/demo.exe");
    let sums = fs::read_to_string(out.join("SHA256SUMS")).expect("sums");
    assert!(
        sums.contains("windows/warp-suite-0.1.0-windows-x64.zip"),
        "{sums}"
    );
}

#[test]
fn suite_assemble_stages_native_plugin_payloads_in_both_bundles() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_app_native_suite(&root);
    write_deploy_scripts(&root);

    // Prepare the non-host platform's built payload; the host platform is built
    // on demand by suite assembly with the shared target directory.
    let other = other_platform();
    let other_key = other_platform_key();
    let other_payload_name = if other == "windows-x64" {
        "native-demo-0.1.0-windows-x64"
    } else {
        "native-demo-0.1.0-linux"
    };
    let other_payload =
        build::plugin_dist_dir(&root, "native-demo", other).join(other_payload_name);
    write(
        &other_payload.join("plugin.json"),
        &native_manifest("native-demo", "0.1.0").to_string(),
    );
    write(
        &other_payload.join(native_library_path(other_key)),
        "prebuilt other-platform library",
    );

    let artifacts = tmp.path().join("artifacts");
    let linux_payload = tmp.path().join("linux-payload");
    write(&linux_payload.join("bin/base"), "base binary");
    #[cfg(unix)]
    make_executable(&linux_payload.join("bin/base"));
    write(
        &linux_payload.join("applications/base.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/base\n",
    );
    let app_dir = artifacts.join("base");
    fs::create_dir_all(&app_dir).expect("mkdir app artifacts");
    package::create_tar_gz(
        &linux_payload,
        "base-0.1.0-linux",
        &app_dir.join("base-0.1.0-linux.tar.gz"),
    )
    .expect("linux app tar");
    let windows_payload = tmp.path().join("windows-payload");
    write(&windows_payload.join("base.exe"), "windows base binary");
    package::create_zip(
        &windows_payload,
        &app_dir.join("base-0.1.0-windows-x64.zip"),
    )
    .expect("windows app zip");
    write(&artifacts.join("helper/warp-installer"), "linux helper");
    write(
        &artifacts.join("helper/warp-installer.exe"),
        "windows helper",
    );

    let out = tmp.path().join("out");
    warp_installer::engine::suite::assemble(
        &root,
        &warp_installer::engine::suite::AssembleOptions {
            version: "0.1.0".to_string(),
            artifacts,
            out: out.clone(),
            helper_linux: None,
            helper_windows: None,
        },
    )
    .expect("assemble native suite");

    let unpacked = tmp.path().join("linux-unpacked");
    package::extract_tar_gz(&out.join("linux/warp-suite-0.1.0-linux.tar.gz"), &unpacked)
        .expect("extract linux suite");
    let linux_bundle = package::payload_root(&unpacked).expect("linux root");
    assert!(
        linux_bundle
            .join("plugins/native-demo/plugin.json")
            .is_file()
    );
    assert!(
        linux_bundle
            .join("plugins/native-demo")
            .join(native_library_path("linux"))
            .is_file()
    );
    for absent in ["Cargo.toml", "Cargo.lock", "src/lib.rs"] {
        assert!(
            !linux_bundle
                .join("plugins/native-demo")
                .join(absent)
                .exists()
        );
    }
    let linux_index: Value = serde_json::from_str(
        &fs::read_to_string(linux_bundle.join("package-index.json")).expect("linux index"),
    )
    .expect("linux index json");
    let linux_packages = linux_index["packages"].as_array().expect("linux packages");
    let linux_plugin = linux_packages
        .iter()
        .find(|package| package["id"] == "plugin:native-demo")
        .unwrap_or_else(|| panic!("plugin:native-demo missing from {linux_index}"));
    let mut linux_files = vec![
        format!("plugins/native-demo/{}", native_library_path("linux")),
        "plugins/native-demo/plugin.json".to_string(),
    ];
    linux_files.sort();
    assert_eq!(linux_plugin["files"], json!(linux_files));
    assert_eq!(linux_plugin["requires"], json!([]));
    assert_eq!(linux_plugin["executable"], Value::Null);
    assert_eq!(linux_plugin["kind"], "plugin");
    assert_eq!(linux_plugin["version"], "0.1.0");

    let windows_unpacked = tmp.path().join("windows-unpacked");
    package::extract_zip(
        &out.join("windows/warp-suite-0.1.0-windows-x64.zip"),
        &windows_unpacked,
    )
    .expect("extract windows suite");
    let windows_bundle = windows_unpacked.join("warp-suite-0.1.0-windows-x64");
    assert!(
        windows_bundle
            .join("plugins/native-demo/plugin.json")
            .is_file()
    );
    assert!(
        windows_bundle
            .join("plugins/native-demo")
            .join(native_library_path("windows"))
            .is_file()
    );
    let windows_index: Value = serde_json::from_str(
        &fs::read_to_string(windows_bundle.join("package-index.json")).expect("windows index"),
    )
    .expect("windows index json");
    let windows_packages = windows_index["packages"]
        .as_array()
        .expect("windows packages");
    let windows_plugin = windows_packages
        .iter()
        .find(|package| package["id"] == "plugin:native-demo")
        .unwrap_or_else(|| panic!("plugin:native-demo missing from {windows_index}"));
    let mut windows_files = vec![
        format!("plugins/native-demo/{}", native_library_path("windows")),
        "plugins/native-demo/plugin.json".to_string(),
    ];
    windows_files.sort();
    assert_eq!(windows_plugin["files"], json!(windows_files));
    assert_eq!(windows_plugin["requires"], json!([]));
    assert_eq!(windows_plugin["executable"], Value::Null);
    let revisions = fs::read_to_string(linux_bundle.join("REVISIONS.txt")).expect("revisions");
    assert!(
        revisions.contains("plugin native-demo 0.1.0"),
        "{revisions}"
    );
}

#[cfg(unix)]
fn write_plugin_bundle(root: &Path, include_plugin_payload: bool) -> PathBuf {
    let bundle = root.join("bundle");
    write(&bundle.join("bin/warp-installer"), "helper");
    make_executable(&bundle.join("bin/warp-installer"));
    write(&bundle.join("bin/base"), "app");
    make_executable(&bundle.join("bin/base"));
    write(
        &bundle.join("applications/base.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/base\n",
    );
    if include_plugin_payload {
        write(
            &bundle.join("plugins/pomodoro/plugin.json"),
            &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
        );
    }
    write(
        &bundle.join("plugins/demo/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "demo",
            "name": "Demo Plugin",
            "version": "0.4.0",
            "requires": [],
            "executable": {"linux": "bin/demo"},
            "window": false
        })
        .to_string(),
    );
    write(&bundle.join("plugins/demo/bin/demo"), "plugin binary");
    make_executable(&bundle.join("plugins/demo/bin/demo"));
    let index = json!({
        "schema_version": 1,
        "packages": [
            {
                "id": "app:base",
                "kind": "app",
                "name": "Base App",
                "version": "0.2.50",
                "platform": "linux-x64",
                "files": ["applications/base.desktop", "bin/base"],
                "requires": [],
                "executable": "bin/base"
            },
            {
                "id": "plugin:pomodoro",
                "kind": "plugin",
                "name": "Pomodoro",
                "version": "1.0.0",
                "platform": "linux-x64",
                "files": ["plugins/pomodoro/plugin.json"],
                "requires": ["app:base"],
                "executable": null
            },
            {
                "id": "plugin:demo",
                "kind": "plugin",
                "name": "Demo Plugin",
                "version": "0.4.0",
                "platform": "linux-x64",
                "files": ["plugins/demo/bin/demo", "plugins/demo/plugin.json"],
                "requires": [],
                "executable": "plugins/demo/bin/demo"
            }
        ]
    });
    write(
        &bundle.join("package-index.json"),
        &serde_json::to_string_pretty(&index).expect("index json"),
    );
    bundle
}

#[cfg(unix)]
fn run_install(home: &Path, args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("WARP_SUITE_BIN")
        .env_remove("WARP_SUITE_PREFIX")
        .env_remove("XDG_BIN_HOME")
        .env_remove("XDG_DATA_HOME")
        .output()
        .expect("run warp-installer")
}

#[cfg(unix)]
#[test]
fn indexed_bundle_install_registers_plugins_and_uninstall_removes_them() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_plugin_bundle(tmp.path(), true);
    let install = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&install);
    assert!(install.status.success(), "{rendered}");
    assert!(
        rendered.contains("2 plugin(s)"),
        "bundle install reports the plugin packages it registered: {rendered}"
    );

    let plugin_dir = home.join(".warp/station/plugins/pomodoro");
    let demo_dir = home.join(".warp/station/plugins/demo");
    assert_eq!(
        fs::read_to_string(plugin_dir.join("plugin.json")).expect("installed plugin.json"),
        app_backed_manifest("pomodoro", &["app:base"]).to_string()
    );
    assert!(demo_dir.join("plugin.json").is_file());
    assert!(demo_dir.join("bin/demo").is_file());
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(demo_dir.join("bin/demo"))
            .expect("stat plugin executable")
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "plugin executable bit is installed");
    }
    assert!(home.join(".local/bin/base").is_file());
    assert!(
        home.join(".local/share/applications/base.desktop")
            .is_file()
    );

    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    let canonical_bundle = fs::canonicalize(&bundle).expect("canonical bundle");
    let record = &packages["packages"]["plugin:pomodoro"];
    assert_eq!(record["kind"], "plugin", "{packages}");
    assert_eq!(record["name"], "Pomodoro", "{packages}");
    assert_eq!(record["version"], "1.0.0", "{packages}");
    assert_eq!(record["platform"], "linux-x64", "{packages}");
    assert_eq!(record["installed"], true, "{packages}");
    assert_eq!(record["source"]["kind"], "suite", "{packages}");
    assert_eq!(
        record["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    assert_eq!(record["requires"], json!(["app:base"]), "{packages}");
    assert_eq!(record["executable"], Value::Null, "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");
    assert_eq!(
        record["files"],
        json!([plugin_dir.join("plugin.json")]),
        "{packages}"
    );
    let demo_record = &packages["packages"]["plugin:demo"];
    assert_eq!(demo_record["executable"], json!(demo_dir.join("bin/demo")));
    assert_eq!(demo_record["install_dir"], json!(demo_dir));
    assert_eq!(
        demo_record["files"],
        json!([demo_dir.join("bin/demo"), demo_dir.join("plugin.json")]),
        "{packages}"
    );
    assert!(packages["packages"]["app:base"].is_object());

    let bundle_state: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/bundle-install.json")).expect("bundle state"),
    )
    .expect("bundle state json");
    let state_packages: Vec<&str> = bundle_state["packages"]
        .as_array()
        .expect("state packages")
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert!(
        state_packages.contains(&"plugin:pomodoro")
            && state_packages.contains(&"plugin:demo")
            && state_packages.contains(&"app:base"),
        "{bundle_state}"
    );
    let state_files: Vec<&str> = bundle_state["files"]
        .as_array()
        .expect("state files")
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect();
    assert!(
        state_files
            .iter()
            .any(|file| file.ends_with("station/plugins/pomodoro/plugin.json")),
        "{bundle_state}"
    );

    // User plugin data is never part of the package install and must survive.
    let plugin_data = home.join(".warp/station/plugin-data/pomodoro/data.txt");
    write(&plugin_data, "user data");

    let uninstall = run_install(&home, &["uninstall", "--bundle"]);
    let rendered = text(&uninstall);
    assert!(uninstall.status.success(), "{rendered}");
    assert!(!plugin_dir.join("plugin.json").exists());
    assert!(!demo_dir.join("plugin.json").exists());
    assert!(!demo_dir.join("bin/demo").exists());
    assert!(!home.join(".local/bin/base").exists());
    assert!(!home.join(".warp/bundle-install.json").exists());
    assert!(plugin_data.is_file(), "plugin user data is preserved");
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages")
            .is_empty(),
        "bundle uninstall removes plugin records: {packages}"
    );
    let apps = fs::read_to_string(home.join(".warp/apps.json")).expect("apps registry");
    let apps: Value = serde_json::from_str(&apps).expect("apps json");
    assert!(
        !apps["apps"].as_object().expect("apps").contains_key("base"),
        "bundle uninstall removes app registrations too: {apps}"
    );
}

#[cfg(unix)]
fn write_native_plugin_bundle(root: &Path) -> PathBuf {
    let bundle = root.join("native-bundle");
    write(&bundle.join("bin/warp-installer"), "helper");
    make_executable(&bundle.join("bin/warp-installer"));
    write(
        &bundle.join("plugins/native-demo/plugin.json"),
        &native_manifest("native-demo", "0.1.0").to_string(),
    );
    write(
        &bundle
            .join("plugins/native-demo")
            .join(current_library_path()),
        "native library",
    );
    let mut files = vec![
        format!("plugins/native-demo/{}", current_library_path()),
        "plugins/native-demo/plugin.json".to_string(),
    ];
    files.sort();
    let index = json!({
        "schema_version": 1,
        "packages": [{
            "id": "plugin:native-demo",
            "kind": "plugin",
            "name": "Native Demo",
            "version": "0.1.0",
            "platform": host_platform(),
            "files": files,
            "requires": [],
            "executable": null
        }]
    });
    write(
        &bundle.join("package-index.json"),
        &serde_json::to_string_pretty(&index).expect("index json"),
    );
    bundle
}

#[cfg(unix)]
#[test]
fn indexed_bundle_installs_and_uninstalls_a_native_plugin_payload() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_native_plugin_bundle(tmp.path());
    let install = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&install);
    assert!(install.status.success(), "{rendered}");
    assert!(rendered.contains("1 plugin(s)"), "{rendered}");

    let plugin_dir = home.join(".warp/station/plugins/native-demo");
    let library = plugin_dir.join(current_library_path());
    assert_eq!(
        fs::read_to_string(plugin_dir.join("plugin.json")).expect("installed manifest"),
        native_manifest("native-demo", "0.1.0").to_string()
    );
    assert_eq!(
        fs::read_to_string(&library).expect("installed library"),
        "native library"
    );
    let expected_files = {
        let mut files = vec![library.clone(), plugin_dir.join("plugin.json")];
        files.sort();
        files
    };
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    let record = &packages["packages"]["plugin:native-demo"];
    assert_eq!(record["kind"], "plugin", "{packages}");
    assert_eq!(record["requires"], json!([]), "{packages}");
    assert_eq!(record["executable"], Value::Null, "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");
    assert_eq!(record["files"], json!(expected_files), "{packages}");
    let bundle_state: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/bundle-install.json")).expect("bundle state"),
    )
    .expect("bundle state json");
    assert_eq!(
        bundle_state["packages"],
        json!(["plugin:native-demo"]),
        "{bundle_state}"
    );
    let state_files: Vec<&str> = bundle_state["files"]
        .as_array()
        .expect("state files")
        .iter()
        .map(|file| file.as_str().expect("file"))
        .collect();
    assert!(
        state_files
            .iter()
            .any(|file| file.ends_with("station/plugins/native-demo/plugin.json")),
        "{bundle_state}"
    );
    assert!(
        state_files.iter().any(|file| file
            .ends_with("station/plugins/native-demo/lib/libfixture_native_plugin.so")
            || file.ends_with("station/plugins/native-demo/lib/fixture_native_plugin.dll")),
        "{bundle_state}"
    );

    let plugin_data = home.join(".warp/station/plugin-data/native-demo/data.txt");
    write(&plugin_data, "user data");
    let uninstall = run_install(&home, &["uninstall", "--bundle"]);
    let rendered = text(&uninstall);
    assert!(uninstall.status.success(), "{rendered}");
    assert!(!plugin_dir.join("plugin.json").exists());
    assert!(!library.exists());
    assert!(plugin_data.is_file(), "plugin user data is preserved");
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages")
            .is_empty(),
        "{packages}"
    );
}

#[cfg(unix)]
#[test]
fn indexed_bundle_rejects_a_native_plugin_missing_its_library() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_native_plugin_bundle(tmp.path());
    fs::remove_file(
        bundle
            .join("plugins/native-demo")
            .join(current_library_path()),
    )
    .expect("remove bundled library");
    let install = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&install);
    assert!(!install.status.success(), "{rendered}");
    assert!(
        rendered.contains("validate plugin package") || rendered.contains("is missing"),
        "{rendered}"
    );
    assert!(
        !home
            .join(".warp/station/plugins/native-demo/plugin.json")
            .exists()
    );
    assert!(!home.join(".warp/bundle-install.json").exists());
    assert!(!home.join(".warp/packages.json").exists());
}

#[cfg(unix)]
#[test]
fn indexed_bundle_rejects_missing_plugin_payload_or_corrupt_plugin_index() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_plugin_bundle(tmp.path(), false);
    let install = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&install);
    assert!(!install.status.success(), "{rendered}");
    assert!(rendered.contains("missing from"), "{rendered}");
    assert!(
        !home
            .join(".warp/station/plugins/pomodoro/plugin.json")
            .exists(),
        "a missing plugin payload must not be installed"
    );
    assert!(!home.join(".warp/bundle-install.json").exists());
    assert!(!home.join(".warp/packages.json").exists());

    // A corrupt plugin index entry is rejected before anything is installed.
    write(
        &bundle.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let index = json!({
        "schema_version": 1,
        "packages": [{
            "id": "plugin:pomodoro",
            "kind": "plugin",
            "name": "Pomodoro",
            "version": "1.0.0",
            "platform": "linux-x64",
            "files": ["plugins/pomodoro/plugin.json"],
            "requires": ["plugin:pomodoro"],
            "executable": null
        }]
    });
    write(
        &bundle.join("package-index.json"),
        &serde_json::to_string_pretty(&index).expect("index json"),
    );
    let corrupt = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&corrupt);
    assert!(!corrupt.status.success(), "{rendered}");
    assert!(rendered.contains("requires itself"), "{rendered}");
    assert!(
        !home
            .join(".warp/station/plugins/pomodoro/plugin.json")
            .exists(),
        "a corrupt plugin index must not install plugin files"
    );
    assert!(!home.join(".warp/bundle-install.json").exists());

    // A plugin payload whose manifest is corrupt or disagrees with the index
    // is rejected by the same manifest validation the build uses.
    let index = json!({
        "schema_version": 1,
        "packages": [{
            "id": "plugin:pomodoro",
            "kind": "plugin",
            "name": "Pomodoro",
            "version": "1.0.0",
            "platform": "linux-x64",
            "files": ["plugins/pomodoro/plugin.json"],
            "requires": ["app:base"],
            "executable": null
        }]
    });
    write(
        &bundle.join("package-index.json"),
        &serde_json::to_string_pretty(&index).expect("index json"),
    );
    write(&bundle.join("plugins/pomodoro/plugin.json"), "{}");
    let corrupt_payload = run_install(
        &home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    );
    let rendered = text(&corrupt_payload);
    assert!(!corrupt_payload.status.success(), "{rendered}");
    assert!(rendered.contains("validate plugin package"), "{rendered}");
    assert!(
        !home
            .join(".warp/station/plugins/pomodoro/plugin.json")
            .exists(),
        "a corrupt plugin payload must not be installed"
    );
    assert!(!home.join(".warp/bundle-install.json").exists());
}

#[cfg(unix)]
#[test]
fn channel_update_installs_and_updates_plugins_with_their_app_dependency() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[apps.base]\nrepo = \"example/base\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        ),
    );
    write_app_checkout_metadata(&root, "base", "0.2.50");
    write_local_app_payload(&root, "base", "0.2.50");
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:base"]).to_string(),
    );
    let root_text = root.to_str().expect("utf8 root");
    let built = run(
        &home,
        &["build", "--plugin", "pomodoro", "--root", root_text],
    );
    assert!(built.status.success(), "{}", text(&built));
    let remote = tmp.path().join("channel.git");
    init_bare_remote(&remote);
    write_channels_channel(&home, &remote, host_platform());
    let publish = run(
        &home,
        &["channel", "publish", "team", "--local", "--root", root_text],
    );
    let rendered = text(&publish);
    assert!(publish.status.success(), "{rendered}");
    assert!(rendered.contains("plugin:pomodoro"), "{rendered}");

    let update = run_install(&home, &["update", "--channel", "team", "--yes"]);
    let update_text = text(&update);
    assert!(update.status.success(), "{update_text}");
    assert!(update_text.contains("plugin:pomodoro"), "{update_text}");
    let app_bin = home.join(".local/bin/base");
    let plugin_dir = home.join(".warp/station/plugins/pomodoro");
    let plugin_json = plugin_dir.join("plugin.json");
    assert!(app_bin.is_file(), "{update_text}");
    assert!(plugin_json.is_file(), "{update_text}");
    let apps: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".warp/apps.json")).expect("apps"))
            .expect("apps json");
    assert_eq!(apps["apps"]["base"], json!(app_bin), "{apps}");
    assert!(
        !apps["apps"]
            .as_object()
            .expect("apps")
            .contains_key("pomodoro"),
        "update must never register a plugin as an app: {apps}"
    );
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["source"]["kind"], "channel",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["source"]["channel"], "team",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["version"], "1.0.0",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["requires"],
        json!(["app:base"]),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:base"]["installed"], true,
        "{packages}"
    );
    let state: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    let first_digest = state["plugins"]["pomodoro"]["digest"]
        .as_str()
        .expect("plugin digest")
        .to_string();
    assert_eq!(state["plugins"]["pomodoro"]["version"], "1.0.0", "{state}");
    assert!(
        !state["apps"]
            .as_object()
            .expect("apps")
            .contains_key("pomodoro"),
        "channel plugin state lives outside the app map: {state}"
    );

    // Unchanged digests are skipped on the next update.
    let repeat = run_install(&home, &["update", "--channel", "team", "--yes"]);
    let repeat_text = text(&repeat);
    assert!(repeat.status.success(), "{repeat_text}");
    assert!(repeat_text.contains("skip"), "{repeat_text}");
    assert!(repeat_text.contains("plugin:pomodoro"), "{repeat_text}");
    let state_after: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    assert_eq!(
        state_after["plugins"]["pomodoro"]["digest"],
        json!(first_digest),
        "{state_after}"
    );

    // Publish a new plugin version; a dry run reports the update and changes
    // nothing.
    let mut manifest = app_backed_manifest("pomodoro", &["app:base"]);
    manifest["version"] = json!("1.1.0");
    manifest["description"] = json!("Focus timer update");
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &manifest.to_string(),
    );
    let rebuilt = run(
        &home,
        &["build", "--plugin", "pomodoro", "--root", root_text],
    );
    assert!(rebuilt.status.success(), "{}", text(&rebuilt));
    let published = run(
        &home,
        &[
            "channel", "publish", "team", "--plugin", "pomodoro", "--local", "--root", root_text,
        ],
    );
    assert!(published.status.success(), "{}", text(&published));
    let dry = run_install(
        &home,
        &["update", "--channel", "team", "--yes", "--dry-run"],
    );
    let dry_text = text(&dry);
    assert!(dry.status.success(), "{dry_text}");
    assert!(dry_text.contains("would update"), "{dry_text}");
    assert!(dry_text.contains("plugin:pomodoro"), "{dry_text}");
    let state_dry: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    assert_eq!(
        state_dry["plugins"]["pomodoro"]["version"], "1.0.0",
        "{state_dry}"
    );
    let manifest_dry: Value =
        serde_json::from_str(&fs::read_to_string(&plugin_json).expect("plugin.json"))
            .expect("plugin manifest json");
    assert_eq!(manifest_dry["version"], "1.0.0", "{manifest_dry}");

    // An app selector leaves plugin packages alone.
    let selected = run_install(
        &home,
        &["update", "--channel", "team", "--app", "base", "--yes"],
    );
    assert!(selected.status.success(), "{}", text(&selected));
    let state_selected: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    assert_eq!(
        state_selected["plugins"]["pomodoro"]["version"], "1.0.0",
        "{state_selected}"
    );

    let updated = run_install(&home, &["update", "--channel", "team", "--yes"]);
    let updated_text = text(&updated);
    assert!(updated.status.success(), "{updated_text}");
    assert!(updated_text.contains("updated"), "{updated_text}");
    assert!(updated_text.contains("plugin:pomodoro"), "{updated_text}");
    let installed_manifest: Value =
        serde_json::from_str(&fs::read_to_string(&plugin_json).expect("plugin.json"))
            .expect("plugin manifest json");
    assert_eq!(
        installed_manifest["version"], "1.1.0",
        "{installed_manifest}"
    );
    let packages_after: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    assert_eq!(
        packages_after["packages"]["plugin:pomodoro"]["version"], "1.1.0",
        "{packages_after}"
    );
    let state_final: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    assert_eq!(
        state_final["plugins"]["pomodoro"]["version"], "1.1.0",
        "{state_final}"
    );
    assert_ne!(
        state_final["plugins"]["pomodoro"]["digest"],
        json!(first_digest),
        "an update must track the new artifact digest: {state_final}"
    );
}

#[cfg(unix)]
#[test]
fn channel_publish_builds_and_updates_a_native_plugin_without_an_app_dependency() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_app_native_suite(&root);
    let app = root.join("apps/base");
    git(&app, &["init", "--quiet", "-b", "main"]);
    git(&app, &["config", "user.email", "test@example.com"]);
    git(&app, &["config", "user.name", "Test"]);
    git(&app, &["config", "commit.gpgsign", "false"]);
    git(&app, &["add", "-A"]);
    git(&app, &["commit", "--quiet", "-m", "initial"]);
    let root_text = root.to_str().expect("utf8 root");
    let remote = tmp.path().join("channel.git");
    init_bare_remote(&remote);
    write_channels_channel(&home, &remote, host_platform());
    let platform = host_platform();

    let publish = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "native-demo",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&publish);
    assert!(publish.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:native-demo"),
        "{rendered}"
    );
    let manifest = manifest_json(&remote);
    let entry = &manifest["plugins"]["native-demo"][platform];
    assert_eq!(entry["version"], "0.1.0", "{manifest}");
    assert_eq!(entry["name"], "Native Demo", "{manifest}");
    assert_eq!(entry["requires"], json!([]), "{manifest}");
    assert_eq!(entry["executable"], Value::Null, "{manifest}");
    assert!(
        entry.get("library").is_none(),
        "the channel manifest schema is unchanged: {entry}"
    );
    let archive = archive_name("native-demo", "0.1.0");
    assert_eq!(entry["archive"], archive, "{manifest}");
    let digest = entry["digest"].as_str().expect("digest");
    assert!(digest.starts_with("sha256:"), "{digest}");
    let tag = entry["tag"].as_str().expect("tag");
    assert!(
        tag.starts_with(&format!("artifacts/plugins/native-demo/{platform}/")),
        "{tag}"
    );
    let bytes = remote_artifact(&remote, tag, &archive);
    assert_eq!(format!("sha256:{}", support::sha256_hex(&bytes)), digest);
    let downloaded = tmp.path().join("native-download.tar.gz");
    fs::write(&downloaded, &bytes).expect("write downloaded archive");
    let payload = extract_plugin_archive(&downloaded, &tmp.path().join("native-download"));
    let mut files = support::walk_files(&payload, &[])
        .expect("walk downloaded payload")
        .iter()
        .map(|file| file.to_string_lossy().replace('\\', "/"))
        .collect::<Vec<_>>();
    files.sort();
    let mut expected = vec![
        current_library_path().to_string(),
        "plugin.json".to_string(),
    ];
    expected.sort();
    assert_eq!(files, expected);

    let update = run_install(&home, &["update", "--channel", "team", "--yes"]);
    let update_text = text(&update);
    assert!(update.status.success(), "{update_text}");
    assert!(update_text.contains("plugin:native-demo"), "{update_text}");
    let plugin_dir = home.join(".warp/station/plugins/native-demo");
    let plugin_library = plugin_dir.join(current_library_path());
    assert!(plugin_dir.join("plugin.json").is_file(), "{update_text}");
    assert!(plugin_library.is_file(), "{update_text}");
    assert!(
        !home.join(".local/bin/base").exists(),
        "a native plugin has no app package to install: {update_text}"
    );
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    let record = &packages["packages"]["plugin:native-demo"];
    assert_eq!(record["source"]["kind"], "channel", "{packages}");
    assert_eq!(record["source"]["channel"], "team", "{packages}");
    assert_eq!(record["version"], "0.1.0", "{packages}");
    assert_eq!(record["requires"], json!([]), "{packages}");
    assert_eq!(record["executable"], Value::Null, "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");
    let record_files = record["files"].as_array().expect("record files");
    assert!(
        record_files
            .iter()
            .any(|file| file == &json!(plugin_library)),
        "{packages}"
    );
    assert!(
        record_files
            .iter()
            .any(|file| file == &json!(plugin_dir.join("plugin.json"))),
        "{packages}"
    );
    let state: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/channel-state.json")).expect("state"),
    )
    .expect("state json");
    assert_eq!(
        state["plugins"]["native-demo"]["version"], "0.1.0",
        "{state}"
    );
    assert_eq!(state["plugins"]["native-demo"]["digest"], digest, "{state}");

    let plugin_data = home.join(".warp/station/plugin-data/native-demo/data.txt");
    write(&plugin_data, "plugin state");
    let mut updated_manifest = native_manifest("native-demo", "0.2.0");
    updated_manifest["description"] = json!("Native plugin update");
    write(
        &app.join("plugins/native-demo/plugin.json"),
        &updated_manifest.to_string(),
    );
    git(&app, &["add", "-A"]);
    git(&app, &["commit", "--quiet", "-m", "bump native plugin"]);
    let second_publish = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "native-demo",
            "--no-sync",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&second_publish);
    assert!(second_publish.status.success(), "{rendered}");
    assert!(
        rendered.contains("built        plugin:native-demo"),
        "{rendered}"
    );
    let manifest = manifest_json(&remote);
    assert_eq!(
        manifest["plugins"]["native-demo"][platform]["version"], "0.2.0",
        "{manifest}"
    );
    let updated = run_install(&home, &["update", "--channel", "team", "--yes"]);
    let updated_text = text(&updated);
    assert!(updated.status.success(), "{updated_text}");
    assert!(
        updated_text.contains("plugin:native-demo"),
        "{updated_text}"
    );
    assert!(
        plugin_library.is_file(),
        "the updated native library is installed: {updated_text}"
    );
    let installed_manifest: Value = serde_json::from_str(
        &fs::read_to_string(plugin_dir.join("plugin.json")).expect("installed manifest"),
    )
    .expect("installed manifest json");
    assert_eq!(
        installed_manifest["version"], "0.2.0",
        "{installed_manifest}"
    );
    assert!(plugin_data.is_file(), "plugin user data survives an update");
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    assert_eq!(
        packages["packages"]["plugin:native-demo"]["version"], "0.2.0",
        "{packages}"
    );

    let off = run_install(&home, &["packages", "off", "plugin:native-demo", "--yes"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!plugin_dir.join("plugin.json").exists(), "{off_text}");
    assert!(!plugin_library.exists(), "{off_text}");
    assert!(plugin_data.is_file(), "packages off preserves plugin data");
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    assert!(
        packages["packages"].get("plugin:native-demo").is_none(),
        "{packages}"
    );

    let on = run_install(
        &home,
        &[
            "packages",
            "on",
            "plugin:native-demo",
            "--source",
            "channel",
            "--yes",
        ],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(plugin_dir.join("plugin.json").is_file(), "{on_text}");
    assert!(plugin_library.is_file(), "{on_text}");
    assert!(plugin_data.is_file(), "packages on preserves plugin data");
    let packages: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages"),
    )
    .expect("packages json");
    let record = &packages["packages"]["plugin:native-demo"];
    assert_eq!(record["version"], "0.2.0", "{packages}");
    assert_eq!(record["requires"], json!([]), "{packages}");
    assert_eq!(record["executable"], Value::Null, "{packages}");
}

#[cfg(unix)]
#[test]
fn channel_publish_local_verifies_native_plugin_payload_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("suite");
    write_app_native_suite(&root);
    let root_text = root.to_str().expect("utf8 root");
    let built = run(
        &home,
        &[
            "build",
            "--plugin",
            "native-demo",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    assert!(built.status.success(), "{}", text(&built));
    let archive = root
        .join("dist")
        .join(host_platform())
        .join("plugins/native-demo")
        .join(archive_name("native-demo", "0.1.0"));
    let unpacked = tmp.path().join("tampered-unpacked");
    let payload = extract_plugin_archive(&archive, &unpacked);
    write(&payload.join("Cargo.toml"), "tampered source file");
    if cfg!(windows) {
        package::create_zip(&payload, &archive).expect("rebuild tampered zip");
    } else {
        let top = archive_name("native-demo", "0.1.0")
            .strip_suffix(".tar.gz")
            .expect("linux archive suffix")
            .to_string();
        package::create_tar_gz(&payload, &top, &archive).expect("rebuild tampered tar");
    }

    let remote = tmp.path().join("channel.git");
    init_bare_remote(&remote);
    write_channels_channel(&home, &remote, host_platform());
    let rejected = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "native-demo",
            "--local",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&rejected);
    assert!(!rejected.status.success(), "{rendered}");
    assert!(rendered.contains("files differ"), "{rendered}");
    assert!(rendered.contains("rebuild"), "{rendered}");

    let rebuilt = run(
        &home,
        &[
            "build",
            "--plugin",
            "native-demo",
            "--allow-dirty",
            "--root",
            root_text,
        ],
    );
    assert!(rebuilt.status.success(), "{}", text(&rebuilt));
    let published = run(
        &home,
        &[
            "channel",
            "publish",
            "team",
            "--plugin",
            "native-demo",
            "--local",
            "--root",
            root_text,
        ],
    );
    let rendered = text(&published);
    assert!(published.status.success(), "{rendered}");
    assert!(rendered.contains("packaged"), "{rendered}");
    assert!(rendered.contains("plugin:native-demo"), "{rendered}");
}

#[test]
fn plugin_dependency_cycles_are_rejected_before_publishing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[plugins.cycle-a]\npath = \"plugins/cycle-a\"\nrequires = [\"plugin:cycle-b\"]\n",
            "[plugins.cycle-b]\npath = \"plugins/cycle-b\"\nrequires = [\"plugin:cycle-a\"]\n",
        ),
    );
    write(
        &root.join("plugins/cycle-a/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "cycle-a",
            "name": "Cycle A",
            "version": "1.0.0",
            "requires": ["plugin:cycle-b"],
        })
        .to_string(),
    );
    write(
        &root.join("plugins/cycle-b/plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "cycle-b",
            "name": "Cycle B",
            "version": "1.0.0",
            "requires": ["plugin:cycle-a"],
        })
        .to_string(),
    );
    let suite = Suite::load(&root).expect("load suite");
    let loaded = plugins::suite_plugins(&suite).expect("load plugin entries");
    let error = plugins::validate_plugin_cycles(&loaded).expect_err("cycle");
    let message = format!("{error:#}");
    assert!(
        message.contains("cycle")
            && message.contains("plugin:cycle-a")
            && message.contains("plugin:cycle-b"),
        "{message}"
    );
}

#[test]
fn plugin_manifest_platforms_validate_and_default_to_both() {
    let manifest = PluginManifest::parse(&native_manifest("native-demo", "0.1.0").to_string())
        .expect("default platforms");
    assert_eq!(manifest.platforms, ["linux", "windows"]);
    assert!(manifest.supports("linux-x64"));
    assert!(manifest.supports("windows-x64"));

    let other = if cfg!(windows) { "linux" } else { "windows" };
    let library = if other == "windows" {
        "lib/native_demo.dll"
    } else {
        "lib/libnative_demo.so"
    };
    let raw = json!({
        "schema_version": 1,
        "id": "native-demo",
        "name": "Native Demo",
        "version": "0.1.0",
        "platforms": [other],
        "library": { other: library },
        "abi_version": 1,
    });
    let manifest = PluginManifest::parse(&raw.to_string()).expect("other-platform manifest");
    assert_eq!(manifest.platforms, [other]);
    assert!(!manifest.supports(host_platform()));
    assert!(manifest.supports(&format!("{other}-x64")));

    for platforms in [json!([]), json!(["linux", "linux"]), json!(["macos"])] {
        let mut bad = native_manifest("native-demo", "0.1.0");
        bad["platforms"] = platforms;
        let err = PluginManifest::parse(&bad.to_string()).expect_err("invalid platforms");
        assert!(format!("{err:#}").contains("platform"), "{err:#}");
    }
}

#[test]
fn a_plugin_for_another_platform_is_not_built_on_this_host() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("suite");
    write_app_native_suite(&root);
    let other = if cfg!(windows) { "linux" } else { "windows" };
    let library = if other == "windows" {
        "lib/fixture_native_plugin.dll"
    } else {
        "lib/libfixture_native_plugin.so"
    };
    let manifest = json!({
        "schema_version": 1,
        "id": "native-demo",
        "name": "Native Demo",
        "version": "0.1.0",
        "platforms": [other],
        "library": { other: library },
        "abi_version": 1,
    });
    write(
        &root.join("apps/base/plugins/native-demo/plugin.json"),
        &manifest.to_string(),
    );

    let suite = Suite::load(&root).expect("load suite");
    let plugin = plugins::suite_plugins(&suite)
        .expect("platform-limited plugin still loads")
        .remove(0);
    assert!(!plugin.manifest.supports(host_platform()));

    let error = build::build_suite_plugin(
        &suite,
        &plugin,
        &BuildOptions {
            require_clean: false,
        },
    )
    .expect_err("unsupported platform build");
    let message = format!("{error:#}");
    assert!(message.contains("not available on"), "{message}");
    assert!(message.contains(host_platform()), "{message}");
    assert!(!root.join("dist").exists(), "nothing was built");
}

fn run_in(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(binary());
    command
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("LOCALAPPDATA")
        .env_remove("APPDATA")
        .env_remove("WARP_SUITE_PREFIX")
        .env_remove("WARP_SUITE_BIN")
        .env_remove("XDG_BIN_HOME")
        .env_remove("XDG_DATA_HOME");
    command.output().expect("run warp-installer")
}

#[test]
fn install_local_builds_and_installs_plugins_and_packages_toggle_them() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[plugins.focus-tool]\npath = \"plugins/focus-tool\"\nrequires = []\n",
            "[plugins.native-tool]\npath = \"plugins/native-tool\"\nrequires = []\n"
        ),
    );

    let focus_src = root.join("plugins/focus-tool");
    write(
        &focus_src.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "focus-tool",
            "name": "Focus Tool",
            "version": "0.1.0",
            "executable": {
                "linux": "bin/focus-tool",
                "windows": "focus-tool.exe"
            }
        })
        .to_string(),
    );
    write(&focus_src.join("bin/focus-tool"), "#!/bin/sh\necho focus\n");
    #[cfg(unix)]
    make_executable(&focus_src.join("bin/focus-tool"));
    write(&focus_src.join("focus-tool.exe"), "fake exe\n");

    let native_src = root.join("plugins/native-tool");
    write(
        &native_src.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "native-tool",
            "name": "Native Tool",
            "version": "1.0.0",
            "abi_version": 1,
            "library": {
                "linux": "lib/native_tool.so",
                "windows": "lib/native_tool.dll"
            }
        })
        .to_string(),
    );
    write(&native_src.join("lib/native_tool.so"), "dummy so");
    write(&native_src.join("lib/native_tool.dll"), "dummy dll");

    // `--plugin` without `--local` is refused up front.
    let bad_flag = run_in(&home, &root, &["install", "--plugin", "focus-tool"]);
    assert!(!bad_flag.status.success());
    assert!(
        text(&bad_flag).contains("require --local"),
        "{}",
        text(&bad_flag)
    );

    // Before any build exists, an explicit plugin selector says how to build it.
    let missing = run_in(
        &home,
        &root,
        &[
            "install",
            "--local",
            "--plugin",
            "focus-tool",
            "--root",
            root.to_str().unwrap(),
        ],
    );
    let missing_text = text(&missing);
    assert!(!missing.status.success(), "{missing_text}");
    assert!(
        missing_text.contains("no local build")
            && missing_text.contains("build --plugin focus-tool"),
        "{missing_text}"
    );

    // Stage the native plugin payload directly (no cargo build needed) and
    // build + install the process plugin with --build --plugin (which selects
    // only plugins, so no app builds or app payloads are needed).
    let native_payload_name = if cfg!(windows) {
        "native-tool-1.0.0-windows-x64"
    } else {
        "native-tool-1.0.0-linux"
    };
    let native_payload = root
        .join("dist")
        .join(host_platform())
        .join("plugins/native-tool")
        .join(native_payload_name);
    write(
        &native_payload.join("plugin.json"),
        &fs::read_to_string(native_src.join("plugin.json")).unwrap(),
    );
    write(
        &native_payload.join("lib/native_tool.so"),
        "native library bytes",
    );
    write(
        &native_payload.join("lib/native_tool.dll"),
        "native library bytes",
    );

    let build_install = run_in(
        &home,
        &root,
        &[
            "install",
            "--local",
            "--build",
            "--plugin",
            "focus-tool",
            "--root",
            root.to_str().unwrap(),
        ],
    );
    let built_text = text(&build_install);
    assert!(build_install.status.success(), "{built_text}");
    assert!(built_text.contains("installed"), "{built_text}");

    let focus_dir = home.join(".warp/station/plugins/focus-tool");
    let native_dir = home.join(".warp/station/plugins/native-tool");
    let focus_file = if cfg!(windows) {
        focus_dir.join("focus-tool.exe")
    } else {
        focus_dir.join("bin/focus-tool")
    };
    assert!(focus_file.is_file(), "{built_text}");
    assert!(
        focus_dir.join("plugin.json").is_file(),
        "--plugin focus-tool must not install the other plugin: {}",
        native_dir.display()
    );
    assert!(
        !native_dir.exists(),
        "--plugin focus-tool must only install focus-tool"
    );

    let packages_path = home.join(".warp/packages.json");
    let registry: Value =
        serde_json::from_str(&fs::read_to_string(&packages_path).unwrap()).unwrap();
    assert_eq!(
        registry["packages"]["plugin:focus-tool"]["source"]["kind"],
        "local-build"
    );
    let install_dir_str = registry["packages"]["plugin:focus-tool"]["install_dir"]
        .as_str()
        .expect("install_dir string");
    assert_eq!(PathBuf::from(install_dir_str), focus_dir);

    // Now install the staged native plugin payload without rebuilding.
    let install_native = run_in(
        &home,
        &root,
        &[
            "install",
            "--local",
            "--plugin",
            "native-tool",
            "--root",
            root.to_str().unwrap(),
        ],
    );
    assert!(install_native.status.success(), "{}", text(&install_native));
    assert!(native_dir.join("plugin.json").is_file());

    // Re-running an unchanged local build skips it.
    let repeat = run_in(
        &home,
        &root,
        &[
            "install",
            "--local",
            "--plugin",
            "focus-tool",
            "--root",
            root.to_str().unwrap(),
        ],
    );
    let repeat_text = text(&repeat);
    assert!(repeat.status.success(), "{repeat_text}");
    assert!(repeat_text.contains("1 skipped"), "{repeat_text}");

    // `packages list` from the suite checkout offers local-build sources for both.
    let list = run_in(&home, &root, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    assert!(
        list_text.contains("plugin:focus-tool") && list_text.contains("local-build:"),
        "{list_text}"
    );

    // `packages off` removes owned files, keeps the plugin data and local_sources,
    // and `packages on --source local-build` reinstalls from the recorded payload.
    let off = run_in(&home, &home, &["packages", "off", "plugin:focus-tool"]);
    assert!(off.status.success(), "{}", text(&off));
    assert!(!focus_file.exists());
    let registry: Value =
        serde_json::from_str(&fs::read_to_string(&packages_path).unwrap()).unwrap();
    assert!(registry["packages"].get("plugin:focus-tool").is_none());
    assert_eq!(
        registry["local_sources"]["plugin:focus-tool"]["kind"],
        "local-build"
    );

    let on = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:focus-tool",
            "--source",
            "local-build",
        ],
    );
    assert!(on.status.success(), "{}", text(&on));
    assert!(focus_file.is_file(), "reinstall from local_sources failed");
}

#[test]
fn plugin_local_install_works_with_a_bundle_and_skips_conflicted_plugins() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("home");
    let root = tmp.path().join("suite");
    write_suite(
        &root,
        concat!(
            "[plugins.focus-tool]\npath = \"plugins/focus-tool\"\nrequires = []\n",
            "[plugins.other-tool]\npath = \"plugins/other-tool\"\nrequires = []\n"
        ),
    );
    let platform = host_platform();
    let suffix = if cfg!(windows) {
        "windows-x64"
    } else {
        "linux"
    };
    for (id, version) in [("focus-tool", "0.1.0"), ("other-tool", "0.2.0")] {
        let src = root.join(format!("plugins/{id}"));
        write(
            &src.join("plugin.json"),
            &json!({
                "schema_version": 1,
                "id": id,
                "name": id,
                "version": version,
                "executable": { "linux": "run.sh", "windows": "run.exe" }
            })
            .to_string(),
        );
        write(&src.join("run.sh"), "#!/bin/sh\necho ok\n");
        #[cfg(unix)]
        make_executable(&src.join("run.sh"));
        write(&src.join("run.exe"), "exe");
        let payload = root
            .join("dist")
            .join(platform)
            .join("plugins")
            .join(id)
            .join(format!("{id}-{version}-{suffix}"));
        write(
            &payload.join("plugin.json"),
            &fs::read_to_string(src.join("plugin.json")).unwrap(),
        );
        write(&payload.join("run.sh"), "#!/bin/sh\necho ok\n");
        #[cfg(unix)]
        make_executable(&payload.join("run.sh"));
        write(&payload.join("run.exe"), "exe");
    }

    // Simulate an installed combined bundle and a channel-managed plugin.
    write(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": platform,
            "files": [],
            "apps": { "warp-station": home.join(".local/bin/warp-station") },
            "packages": [],
            "bundle": root
        })
        .to_string(),
    );
    let other_dir = home.join(".warp/station/plugins/other-tool");
    write(
        &home.join(".warp/packages.json"),
        &json!({
            "schema_version": 1,
            "packages": {
                "plugin:other-tool": {
                    "id": "plugin:other-tool",
                    "kind": "plugin",
                    "name": "other-tool",
                    "version": "0.2.0",
                    "platform": platform,
                    "source": { "kind": "channel", "channel": "local-dev" },
                    "installed": true,
                    "files": [],
                    "executable": null,
                    "install_dir": other_dir,
                    "requires": []
                }
            },
            "local_sources": {}
        })
        .to_string(),
    );

    // Explicit plugin-only install succeeds even though a bundle is installed.
    let one = run_in(
        &home,
        &root,
        &[
            "install",
            "--local",
            "--plugin",
            "focus-tool",
            "--root",
            root.to_str().unwrap(),
        ],
    );
    assert!(one.status.success(), "{}", text(&one));
    let run_file = if cfg!(windows) { "run.exe" } else { "run.sh" };
    assert!(
        home.join(".warp/station/plugins/focus-tool")
            .join(run_file)
            .is_file()
    );

    // Bare (non-explicit) plugin selection without an app-bundle block skips
    // the channel-managed plugin instead of aborting all plugin copies.
    fs::remove_file(home.join(".warp/bundle-install.json")).expect("remove bundle state");
    let off_focus = run_in(&home, &root, &["packages", "off", "plugin:focus-tool"]);
    assert!(off_focus.status.success(), "{}", text(&off_focus));
    let bare = run_in(&home, &root, &["install", "--local"]);
    let bare_text = text(&bare);
    assert!(bare.status.success(), "{bare_text}");
    assert!(
        bare_text.contains("skip") && bare_text.contains("plugin:other-tool"),
        "{bare_text}"
    );
    assert!(bare_text.contains("1 skipped"), "{bare_text}");
    assert!(
        home.join(".warp/station/plugins/focus-tool")
            .join(run_file)
            .is_file()
    );
}
