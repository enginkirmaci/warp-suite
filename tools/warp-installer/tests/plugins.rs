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
            "[apps.warp-pomodoro]\nrepo = \"enginkirmaci/warp-pomodoro\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
        ),
    );
    write(
        &root.join("apps/warp-pomodoro/app.toml"),
        "[app]\npackage = \"warp-pomodoro\"\n",
    );
    write(
        &root.join("apps/warp-pomodoro/version.toml"),
        "version = \"0.2.50\"\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
    );

    let suite = Suite::load(&root).expect("load suite");
    assert_eq!(suite.apps.len(), 1);
    let pin = suite.config.plugins.get("pomodoro").expect("plugin entry");
    assert_eq!(pin.path.as_deref(), Some("plugins/pomodoro"));
    assert_eq!(pin.requires, vec![package_id("app:warp-pomodoro")]);
    let loaded = plugins::suite_plugins(&suite).expect("load plugins");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].entry, "pomodoro");
    assert_eq!(loaded[0].id, package_id("plugin:pomodoro"));
    assert_eq!(loaded[0].requires, vec![package_id("app:warp-pomodoro")]);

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
fn first_party_pomodoro_is_a_configured_app_backed_plugin() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let suite = Suite::load(&root).expect("load warp-suite");
    let pin = suite
        .config
        .plugins
        .get("pomodoro")
        .expect("pomodoro plugin entry in suite.toml");
    assert_eq!(pin.path.as_deref(), Some("plugins/pomodoro"));
    assert!(pin.repo.is_none());
    assert_eq!(pin.requires, vec![package_id("app:warp-pomodoro")]);

    let loaded = plugins::suite_plugins(&suite).expect("load suite plugins");
    let pomodoro = loaded
        .iter()
        .find(|plugin| plugin.id == package_id("plugin:pomodoro"))
        .expect("plugin:pomodoro");
    assert_eq!(pomodoro.manifest.id, "pomodoro");
    assert_eq!(pomodoro.manifest.name, "Pomodoro");
    assert_eq!(pomodoro.manifest.version, "1.0.0");
    assert_eq!(
        pomodoro.manifest.requires,
        vec![package_id("app:warp-pomodoro")]
    );
    assert!(pomodoro.manifest.executable.is_empty());
    assert!(pomodoro.manifest.window);
    assert!(root.join("plugins/pomodoro/plugin.json").is_file());
    let in_place = PluginManifest::from_package(&root.join("plugins/pomodoro"))
        .expect("first-party plugin.json validates");
    assert_eq!(in_place, pomodoro.manifest);
}

#[test]
fn manifest_accepts_app_backed_standalone_and_first_party_pomodoro() {
    let app_backed =
        PluginManifest::parse(&app_backed_manifest("demo", &["app:warp-pomodoro"]).to_string())
            .expect("app-backed manifest");
    assert_eq!(app_backed.schema_version, 1);
    assert_eq!(app_backed.id, "demo");
    assert_eq!(app_backed.name, "Pomodoro");
    assert_eq!(app_backed.description, "Focus timer");
    assert_eq!(app_backed.version, "1.0.0");
    assert!(app_backed.executable.is_empty());
    assert_eq!(app_backed.requires, vec![package_id("app:warp-pomodoro")]);
    assert!(app_backed.window);
    assert_eq!(app_backed.package_id(), package_id("plugin:demo"));

    let pomodoro =
        PluginManifest::parse(&app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string())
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

    let mut both = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    both["executable"] = json!({"linux": "bin/demo", "windows": "demo.exe"});
    let both = PluginManifest::parse(&both.to_string()).expect("executable and requires");
    assert_eq!(both.requires, vec![package_id("app:warp-pomodoro")]);
    assert!(!both.executable.is_empty());

    let mut extra = app_backed_manifest("demo", &["plugin:pomodoro"]);
    extra["requires"] = json!(["app:warp-pomodoro", "plugin:pomodoro"]);
    extra["future_field"] = json!({"anything": [1, 2, 3]});
    extra["window"] = json!(false);
    let extra = PluginManifest::parse(&extra.to_string()).expect("unknown fields ignored");
    assert_eq!(
        extra.requires,
        vec![
            package_id("app:warp-pomodoro"),
            package_id("plugin:pomodoro")
        ]
    );
    assert!(!extra.window);
}

#[test]
fn manifest_matches_the_task_6_validation_rules() {
    let current = platform_key();
    let other = if cfg!(windows) { "linux" } else { "windows" };

    let mut schema = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    schema["schema_version"] = json!(2);
    invalid_manifest(schema, "schema_version 2 is not supported");

    invalid_manifest(
        without(
            app_backed_manifest("demo", &["app:warp-pomodoro"]),
            "schema_version",
        ),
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
        let mut value = app_backed_manifest("demo", &["app:warp-pomodoro"]);
        value["id"] = json!(id);
        invalid_manifest(value, "plugin id must be a lowercase slug");
    }
    for id in ["", "   "] {
        let mut value = app_backed_manifest("demo", &["app:warp-pomodoro"]);
        value["id"] = json!(id);
        invalid_manifest(value, "plugin id");
    }

    invalid_manifest(
        without(app_backed_manifest("demo", &["app:warp-pomodoro"]), "name"),
        "plugin name is required",
    );
    let mut blank_name = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    blank_name["name"] = json!("  ");
    invalid_manifest(blank_name, "plugin name is required");
    invalid_manifest(
        without(
            app_backed_manifest("demo", &["app:warp-pomodoro"]),
            "version",
        ),
        "plugin version is required",
    );
    let mut blank_version = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    blank_version["version"] = json!("");
    invalid_manifest(blank_version, "plugin version is required");

    let mut wrong_kind = app_backed_manifest("demo", &["other:warp-pomodoro"]);
    wrong_kind["requires"] = json!(["other:warp-pomodoro"]);
    invalid_manifest(wrong_kind, "invalid package id");

    let mut malformed = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    malformed["requires"] = json!(["warp-pomodoro"]);
    invalid_manifest(malformed, "invalid package id");

    let mut duplicate = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    duplicate["requires"] = json!(["app:warp-pomodoro", "app:warp-pomodoro"]);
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

    let mut wrong_type = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    wrong_type["requires"] = json!("app:warp-pomodoro");
    invalid_manifest(wrong_type, "invalid plugin.json");
    let mut wrong_window = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    wrong_window["window"] = json!("yes");
    invalid_manifest(wrong_window, "invalid plugin.json");
    let mut wrong_executable = app_backed_manifest("demo", &["app:warp-pomodoro"]);
    wrong_executable["executable"] = json!(["bin/demo"]);
    invalid_manifest(wrong_executable, "invalid plugin.json");
}

#[test]
fn manifest_accepts_pomodoro_as_a_requirement_but_rejects_self_reference() {
    let requirement =
        PluginManifest::parse(&app_backed_manifest("demo", &["plugin:pomodoro"]).to_string())
            .expect("plugin:pomodoro requirement");
    assert_eq!(requirement.requires, vec![package_id("plugin:pomodoro")]);

    let mut reserved = app_backed_manifest("pomodoro", &["app:warp-pomodoro"]);
    reserved["requires"] = json!(["app:warp-pomodoro", "plugin:pomodoro"]);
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\", \"app:warp-pomodoro\"]\n",
    );
    write(
        &duplicate_pin.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
    );
    let error = plugins::suite_plugins(&Suite::load(&mismatch).expect("load"))
        .expect_err("requires mismatch");
    let message = format!("{error:#}");
    assert!(message.contains("do not match plugin.json"), "{message}");
    assert!(message.contains("app:warp-notes"), "{message}");
    assert!(message.contains("app:warp-pomodoro"), "{message}");

    let duplicate_ids = tmp.path().join("duplicate-ids");
    write_suite(
        &duplicate_ids,
        concat!(
            "[plugins.first]\npath = \"plugins/first\"\nrequires = [\"app:warp-pomodoro\"]\n",
            "[plugins.second]\npath = \"plugins/second\"\nrequires = [\"app:warp-pomodoro\"]\n",
        ),
    );
    write(
        &duplicate_ids.join("plugins/first/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
    );
    write(
        &duplicate_ids.join("plugins/second/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
    assert_eq!(built.requires, vec![package_id("app:warp-pomodoro")]);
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
    assert_eq!(packaged.requires, vec![package_id("app:warp-pomodoro")]);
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
        "[plugins.pomodoro]\nrepo = \"example/plugin-pomodoro\"\ntag = \"v0.1.0\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &repo_root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        &app_backed_manifest("local", &["app:warp-pomodoro"]).to_string(),
    );
    write_suite(
        &local_root,
        &format!(
            "[plugins.local]\npath = {:?}\nrequires = [\"app:warp-pomodoro\"]\n",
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
    let mut manifest = app_backed_manifest("pomodoro", &["app:warp-pomodoro"]);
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\", \"app:warp-notes\"]\n",
    );
    manifest["requires"] = json!(["app:warp-pomodoro", "app:warp-notes"]);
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    let dir = root.join("plugins/pomodoro");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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

    let mut manifest = app_backed_manifest("pomodoro", &["app:warp-pomodoro"]);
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
    assert!(
        rendered.contains("requires   app:warp-pomodoro"),
        "{rendered}"
    );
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

    let mut manifest = app_backed_manifest("pomodoro", &["app:warp-pomodoro"]);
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
            "[apps.warp-pomodoro]\nrepo = \"example/warp-pomodoro\"\ntag = \"v0.2.50\"\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
        ),
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        !rendered.contains("built        warp-pomodoro"),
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
            "warp-pomodoro",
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\", \"app:warp-pomodoro\"]\n",
    );
    write(
        &bad_requirements.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
    assert!(rendered.contains("app:warp-pomodoro"), "{rendered}");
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
            "[plugins.missing]\nrepo = \"example/missing\"\ntag = \"v0.1.0\"\nrequires = [\"app:warp-pomodoro\"]\n",
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
        ),
    );
    write(
        &root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        &app_backed_manifest("demo", &["app:warp-pomodoro"]).to_string(),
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
            "[plugins.demo]\nrepo = {:?}\ntag = \"v0.1.0\"\nrequires = [\"app:warp-pomodoro\"]\n",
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

    let mut updated = app_backed_manifest("demo", &["app:warp-pomodoro"]);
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
        "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    write(
        &local_root.join("plugins/pomodoro/plugin.json"),
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    let dir = root.join("plugins/demo");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("demo", &["app:warp-pomodoro"]).to_string(),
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
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    let dir = root.join("plugins/demo");
    write(
        &dir.join("plugin.json"),
        &app_backed_manifest("demo", &["app:warp-pomodoro"]).to_string(),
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
        "[plugins.demo]\npath = \"plugins/demo\"\nrequires = [\"app:warp-pomodoro\"]\n",
    );
    let mut manifest = app_backed_manifest("demo", &["app:warp-pomodoro"]);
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
            "[plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:warp-pomodoro\"]\n",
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
        &app_backed_manifest("pomodoro", &["app:warp-pomodoro"]).to_string(),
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
