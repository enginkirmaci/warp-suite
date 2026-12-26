//! Read-only `packages list` CLI checks with scratch HOME and local fixtures.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Map, Value, json};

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

fn payload_name(app: &str, version: &str) -> String {
    if cfg!(windows) {
        format!("{app}-{version}-windows-x64")
    } else {
        format!("{app}-{version}-linux")
    }
}

fn run_in(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(binary());
    command
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("WARP_SUITE_BIN")
        .env_remove("WARP_SUITE_PREFIX")
        .env_remove("XDG_BIN_HOME")
        .env_remove("XDG_DATA_HOME");
    command.output().expect("run warp-installer")
}

fn run(home: &Path, args: &[&str]) -> Output {
    run_in(home, home, args)
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn write_file(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(path, body).expect("write");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {} failed:\n{}",
        args.join(" "),
        text(&output)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn object(entries: impl IntoIterator<Item = (String, Value)>) -> Value {
    Value::Object(entries.into_iter().collect::<Map<String, Value>>())
}

fn channel_manifest(apps: &[(&str, &str, &str)]) -> Value {
    let platform = host_platform();
    let mut entries = Map::new();
    for (app, name, version) in apps {
        let (format, archive) = if cfg!(windows) {
            ("zip", format!("{app}-{version}-windows-x64.zip"))
        } else {
            ("tar.gz", format!("{app}-{version}-linux.tar.gz"))
        };
        let digest = format!("sha256:{}", "0".repeat(64));
        let entry = json!({
            "version": version,
            "format": format,
            "archive": archive,
            "digest": digest,
            "size": 1,
            "tag": format!("artifacts/{app}/{platform}/{}", "0".repeat(64)),
            "display_name": name,
        });
        entries.insert(app.to_string(), object([(platform.to_string(), entry)]));
    }
    json!({
        "schema_version": 1,
        "apps": Value::Object(entries),
    })
}

/// Create a bare local channel repository on `main` whose `manifest.json` is
/// `manifest`, and return the repository path to configure as a channel.
fn channel_origin(root: &Path, name: &str, manifest: &Value) -> PathBuf {
    let origin = root.join(format!("{name}-origin.git"));
    let seed = root.join(format!("{name}-seed"));
    fs::create_dir_all(&origin).expect("mkdir origin");
    git(&origin, &["init", "--quiet", "--bare", "-b", "main"]);
    fs::create_dir_all(&seed).expect("mkdir seed");
    git(&seed, &["init", "--quiet", "-b", "main"]);
    git(&seed, &["config", "user.email", "test@example.com"]);
    git(&seed, &["config", "user.name", "Test"]);
    write_file(
        &seed.join("manifest.json"),
        &serde_json::to_string_pretty(manifest).expect("manifest json"),
    );
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "--quiet", "-m", "initial"]);
    git(
        &seed,
        &["remote", "add", "origin", origin.to_str().expect("utf8")],
    );
    git(&seed, &["push", "--quiet", "-u", "origin", "main"]);
    origin
}

fn write_channels(home: &Path, default: Option<&str>, channels: &[(&str, &Path)]) {
    let platform = host_platform();
    let mut entries = Map::new();
    for (name, repo) in channels {
        entries.insert(
            name.to_string(),
            json!({
                "repo": repo.to_string_lossy(),
                "branch": "main",
                "platforms": [platform],
            }),
        );
    }
    let document = json!({
        "schema_version": 1,
        "default": default,
        "channels": Value::Object(entries),
    });
    write_file(
        &home.join(".warp/channels.json"),
        &serde_json::to_string_pretty(&document).expect("channels json"),
    );
}

fn source_channel(name: &str) -> Value {
    json!({"kind": "channel", "channel": name})
}

fn source_suite(bundle: &Path) -> Value {
    json!({"kind": "suite", "bundle": bundle.to_string_lossy()})
}

fn source_local_build(payload_root: &Path) -> Value {
    json!({"kind": "local-build", "payload_root": payload_root.to_string_lossy()})
}

fn source_local_plugin(folder: &Path) -> Value {
    json!({"kind": "local-plugin", "folder": folder.to_string_lossy()})
}

fn package_record(id: &str, name: &str, version: &str, source: Value, requires: &[&str]) -> Value {
    json!({
        "id": id,
        "kind": id.split(':').next().expect("kind"),
        "name": name,
        "version": version,
        "platform": host_platform(),
        "source": source,
        "installed": true,
        "files": [],
        "executable": null,
        "install_dir": null,
        "requires": requires,
    })
}

fn write_registry(
    home: &Path,
    packages: impl IntoIterator<Item = (String, Value)>,
    local_sources: impl IntoIterator<Item = (String, Value)>,
) {
    let document = json!({
        "schema_version": 1,
        "packages": Value::Object(packages.into_iter().collect::<Map<String, Value>>()),
        "local_sources": Value::Object(local_sources.into_iter().collect::<Map<String, Value>>()),
    });
    write_file(
        &home.join(".warp/packages.json"),
        &serde_json::to_string_pretty(&document).expect("packages json"),
    );
}

fn write_bundle(root: &Path, packages: Vec<Value>) -> PathBuf {
    let bundle = root.join("bundle");
    fs::create_dir_all(bundle.join("bin")).expect("mkdir bundle bin");
    write_file(&bundle.join("bin/suite-app"), "app");
    write_file(&bundle.join("bin/warp-notes"), "app");
    write_file(
        &bundle.join("package-index.json"),
        &serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "packages": packages,
        }))
        .expect("index json"),
    );
    bundle
}

fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn write_suite_checkout(root: &Path, apps: &[(&str, &str, &str)], payloads: &[(&str, &str)]) {
    write_file(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = []\n",
    );
    let mut suite = String::from("[suite]\nversion = \"0.1.0\"\n");
    for (name, _, version) in apps {
        suite.push_str(&format!(
            "\n[apps.{name}]\nrepo = \"example/{name}\"\ntag = \"v{version}\"\n"
        ));
    }
    write_file(&root.join("suite.toml"), &suite);
    for (name, display, version) in apps {
        let app = root.join("apps").join(name);
        write_file(
            &app.join("app.toml"),
            &format!("[app]\npackage = \"{name}\"\ndisplay_name = \"{display}\"\n"),
        );
        write_file(
            &app.join("version.toml"),
            &format!("version = \"{version}\"\n"),
        );
    }
    for (name, version) in payloads {
        let payload = root
            .join("dist")
            .join(host_platform())
            .join(name)
            .join(payload_name(name, version));
        write_file(&payload.join("bin").join(name), "app");
    }
}

fn line_for<'a>(rendered: &'a str, id: &str) -> &'a str {
    rendered
        .lines()
        .find(|line| line.split_whitespace().any(|token| token == id))
        .unwrap_or_else(|| panic!("no line for `{id}` in:\n{rendered}"))
}

fn package_lines(rendered: &str) -> Vec<&str> {
    rendered
        .lines()
        .filter(|line| line.starts_with("installed") || line.starts_with("not installed"))
        .collect()
}

fn entry_ids(rendered: &str) -> Vec<&str> {
    package_lines(rendered)
        .into_iter()
        .filter_map(|line| {
            line.split_whitespace()
                .find(|token| token.contains(':') && !token.contains("/") && !token.contains('='))
        })
        .collect()
}

#[test]
fn packages_list_merges_every_source_and_filters() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".warp")).expect("mkdir home warp");
    let platform = host_platform();

    let team = channel_origin(
        tmp.path(),
        "team",
        &channel_manifest(&[
            ("channel-app", "Channel App", "0.4.0"),
            ("shared-app", "Shared App", "0.4.0"),
            ("installed-app", "Installed App", "0.5.0"),
        ]),
    );
    let other = channel_origin(
        tmp.path(),
        "other",
        &channel_manifest(&[
            ("other-app", "Other App", "0.9.0"),
            ("shared-app", "Shared App (other)", "0.8.0"),
        ]),
    );
    write_channels(&home, Some("team"), &[("team", &team), ("other", &other)]);

    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[
            ("local-app", "Local App", "0.2.0"),
            ("shared-app", "Shared App", "0.2.0"),
        ],
        &[("local-app", "0.2.0"), ("shared-app", "0.2.0")],
    );

    let bundle = write_bundle(
        &tmp.path().join("sources"),
        vec![
            json!({
                "id": "app:suite-app",
                "kind": "app",
                "name": "Suite App",
                "version": "0.3.0",
                "platform": platform,
                "files": ["bin/suite-app"],
                "requires": [],
                "executable": "bin/suite-app",
            }),
            json!({
                "id": "app:shared-app",
                "kind": "app",
                "name": "Shared App",
                "version": "0.3.0",
                "platform": platform,
                "files": [],
                "requires": [],
            }),
            json!({
                "id": "app:installed-suite-app",
                "kind": "app",
                "name": "Installed Suite App",
                "version": "0.2.0",
                "platform": platform,
                "files": [],
                "requires": [],
            }),
            json!({
                "id": "plugin:bundle-plugin",
                "kind": "plugin",
                "name": "Bundle Plugin",
                "version": "1.0.0",
                "platform": platform,
                "files": [],
                "requires": ["app:warp-pomodoro"],
            }),
        ],
    );
    let canonical_bundle = canonical(&bundle);

    let known_payload = tmp
        .path()
        .join("payloads")
        .join(payload_name("known-local", "0.7.0"));
    write_file(&known_payload.join("bin/known-local"), "app");
    let known_plugin = tmp.path().join("plugins/known-plugin");
    write_file(
        &known_plugin.join("plugin.json"),
        &serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "id": "known-plugin",
            "name": "Known Plugin",
            "version": "1.2.0",
            "requires": ["app:warp-pomodoro"],
        }))
        .expect("plugin json"),
    );
    let gone_plugin = tmp.path().join("plugins/gone-plugin");

    write_registry(
        &home,
        [
            (
                "app:installed-app".to_string(),
                package_record(
                    "app:installed-app",
                    "Installed App",
                    "0.1.0",
                    source_channel("team"),
                    &[],
                ),
            ),
            (
                "app:installed-suite-app".to_string(),
                package_record(
                    "app:installed-suite-app",
                    "Installed Suite App",
                    "0.2.0",
                    source_suite(&bundle),
                    &[],
                ),
            ),
            (
                "plugin:bundle-plugin".to_string(),
                package_record(
                    "plugin:bundle-plugin",
                    "Bundle Plugin",
                    "1.0.0",
                    source_suite(&bundle),
                    &["app:warp-pomodoro"],
                ),
            ),
            (
                "plugin:gone-plugin".to_string(),
                package_record(
                    "plugin:gone-plugin",
                    "Gone Plugin",
                    "0.5.0",
                    source_local_plugin(&gone_plugin),
                    &[],
                ),
            ),
        ],
        [
            (
                "app:known-local".to_string(),
                source_local_build(&known_payload),
            ),
            (
                "plugin:gone-plugin".to_string(),
                source_local_plugin(&gone_plugin),
            ),
            (
                "plugin:known-plugin".to_string(),
                source_local_plugin(&known_plugin),
            ),
        ],
    );
    let packages_before =
        fs::read(home.join(".warp/packages.json")).expect("packages registry before");
    let channels_before = fs::read(home.join(".warp/channels.json")).expect("channels before");

    let output = run_in(&home, &suite_root, &["packages", "list"]);
    let rendered = text(&output);
    assert!(output.status.success(), "{rendered}");
    assert_eq!(
        package_lines(&rendered).len(),
        10,
        "every source's packages must be merged once:\n{rendered}"
    );

    let channel_app = line_for(&rendered, "app:channel-app");
    assert!(channel_app.starts_with("not installed"), "{channel_app}");
    assert!(channel_app.contains("kind=app"), "{channel_app}");
    assert!(
        channel_app.contains("name=\"Channel App\""),
        "{channel_app}"
    );
    assert!(channel_app.contains("version=0.4.0"), "{channel_app}");
    assert!(
        channel_app.contains(&format!("platform={platform}")),
        "{channel_app}"
    );
    assert!(
        channel_app.contains("sources=channel:team"),
        "{channel_app}"
    );
    assert!(channel_app.contains("requires=-"), "{channel_app}");

    let installed_app = line_for(&rendered, "app:installed-app");
    assert!(installed_app.starts_with("installed"), "{installed_app}");
    assert!(
        installed_app.contains("version=0.1.0"),
        "installed version wins over the channel's newer offer: {installed_app}"
    );
    assert!(
        installed_app.contains("sources=channel:team@0.5.0"),
        "the source keeps its own offered version: {installed_app}"
    );

    let installed_suite = line_for(&rendered, "app:installed-suite-app");
    assert!(
        installed_suite.starts_with("installed"),
        "{installed_suite}"
    );
    assert!(
        installed_suite.contains(&format!("sources=suite:{}", canonical_bundle.display())),
        "{installed_suite}"
    );

    let known_local = line_for(&rendered, "app:known-local");
    assert!(known_local.starts_with("not installed"), "{known_local}");
    assert!(known_local.contains("version=0.7.0"), "{known_local}");
    assert!(
        known_local.contains(&format!(
            "sources=local-build:{}",
            canonical(&known_payload).display()
        )),
        "{known_local}"
    );

    let local_app = line_for(&rendered, "app:local-app");
    assert!(local_app.starts_with("not installed"), "{local_app}");
    assert!(local_app.contains("name=\"Local App\""), "{local_app}");
    assert!(local_app.contains("version=0.2.0"), "{local_app}");
    assert!(
        local_app.contains(&format!(
            "sources=local-build:{}",
            canonical(
                &suite_root
                    .join("dist")
                    .join(platform)
                    .join("local-app")
                    .join(payload_name("local-app", "0.2.0"))
            )
            .display()
        )),
        "{local_app}"
    );

    let shared_app = line_for(&rendered, "app:shared-app");
    assert!(shared_app.starts_with("not installed"), "{shared_app}");
    assert!(
        shared_app.contains("version=0.4.0"),
        "the channel is the first available source: {shared_app}"
    );
    let shared_sources = format!(
        "sources=channel:team, suite:{}@0.3.0, local-build:{}@0.2.0",
        canonical_bundle.display(),
        canonical(
            &suite_root
                .join("dist")
                .join(platform)
                .join("shared-app")
                .join(payload_name("shared-app", "0.2.0"))
        )
        .display()
    );
    assert!(shared_app.contains(&shared_sources), "{shared_app}");
    assert_eq!(
        rendered.matches("app:shared-app").count(),
        1,
        "one package id must be listed once across all sources:\n{rendered}"
    );
    assert_eq!(
        shared_app.matches("channel:team").count(),
        1,
        "{shared_app}"
    );
    assert_eq!(
        shared_app
            .matches(&format!("suite:{}", canonical_bundle.display()))
            .count(),
        1,
        "{shared_app}"
    );

    let bundle_plugin = line_for(&rendered, "plugin:bundle-plugin");
    assert!(bundle_plugin.starts_with("installed"), "{bundle_plugin}");
    assert!(bundle_plugin.contains("kind=plugin"), "{bundle_plugin}");
    assert!(
        bundle_plugin.contains("requires=app:warp-pomodoro"),
        "{bundle_plugin}"
    );
    assert!(
        bundle_plugin.contains(&format!("sources=suite:{}", canonical_bundle.display())),
        "{bundle_plugin}"
    );

    let gone_plugin_line = line_for(&rendered, "plugin:gone-plugin");
    assert!(
        gone_plugin_line.starts_with("installed"),
        "{gone_plugin_line}"
    );
    assert!(
        gone_plugin_line.contains(&format!(
            "sources=local-plugin:{} (unavailable:",
            canonical(&gone_plugin).display()
        )),
        "an installed package still lists its missing source as unavailable: {gone_plugin_line}"
    );

    let known_plugin_line = line_for(&rendered, "plugin:known-plugin");
    assert!(
        known_plugin_line.starts_with("not installed"),
        "{known_plugin_line}"
    );
    assert!(
        known_plugin_line.contains("kind=plugin"),
        "{known_plugin_line}"
    );
    assert!(
        known_plugin_line.contains("name=\"Known Plugin\""),
        "{known_plugin_line}"
    );
    assert!(
        known_plugin_line.contains("version=1.2.0"),
        "{known_plugin_line}"
    );
    assert!(
        known_plugin_line.contains("requires=app:warp-pomodoro"),
        "{known_plugin_line}"
    );
    assert!(
        known_plugin_line.contains(&format!(
            "sources=local-plugin:{}",
            canonical(&known_plugin).display()
        )),
        "{known_plugin_line}"
    );

    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages registry after"),
        packages_before,
        "listing must not change the package registry"
    );
    assert_eq!(
        fs::read(home.join(".warp/channels.json")).expect("channels after"),
        channels_before,
        "listing must not change the channel configuration"
    );
    assert!(
        !home.join(".warp/packages.json.lock").exists(),
        "listing must not take or leave the registry write lock"
    );

    let installed = run_in(&home, &suite_root, &["packages", "list", "--installed"]);
    let installed_text = text(&installed);
    assert!(installed.status.success(), "{installed_text}");
    assert_eq!(
        entry_ids(&installed_text),
        vec![
            "app:installed-app",
            "app:installed-suite-app",
            "plugin:bundle-plugin",
            "plugin:gone-plugin",
        ],
        "{installed_text}"
    );
    assert!(
        package_lines(&installed_text)
            .iter()
            .all(|line| line.starts_with("installed")),
        "{installed_text}"
    );

    let available = run_in(&home, &suite_root, &["packages", "list", "--available"]);
    let available_text = text(&available);
    assert!(available.status.success(), "{available_text}");
    assert_eq!(
        entry_ids(&available_text),
        vec![
            "app:channel-app",
            "app:known-local",
            "app:local-app",
            "app:shared-app",
            "app:suite-app",
            "plugin:known-plugin",
        ],
        "{available_text}"
    );
    assert!(
        package_lines(&available_text)
            .iter()
            .all(|line| line.starts_with("not installed")),
        "{available_text}"
    );

    let apps = run_in(&home, &suite_root, &["packages", "list", "--kind", "app"]);
    let apps_text = text(&apps);
    assert!(apps.status.success(), "{apps_text}");
    assert_eq!(
        entry_ids(&apps_text),
        vec![
            "app:channel-app",
            "app:installed-app",
            "app:installed-suite-app",
            "app:known-local",
            "app:local-app",
            "app:shared-app",
            "app:suite-app",
        ],
        "{apps_text}"
    );

    let plugins = run_in(
        &home,
        &suite_root,
        &["packages", "list", "--kind", "plugin"],
    );
    let plugins_text = text(&plugins);
    assert!(plugins.status.success(), "{plugins_text}");
    assert_eq!(
        entry_ids(&plugins_text),
        vec![
            "plugin:bundle-plugin",
            "plugin:gone-plugin",
            "plugin:known-plugin",
        ],
        "{plugins_text}"
    );
    assert!(
        package_lines(&plugins_text)
            .iter()
            .all(|line| line.contains("kind=plugin")),
        "{plugins_text}"
    );

    let other_channel = run_in(
        &home,
        &suite_root,
        &["packages", "list", "--channel", "other"],
    );
    let other_text = text(&other_channel);
    assert!(other_channel.status.success(), "{other_text}");
    assert!(
        entry_ids(&other_text).contains(&"app:other-app"),
        "{other_text}"
    );
    assert!(
        !entry_ids(&other_text).contains(&"app:channel-app"),
        "the default channel's packages must not appear when another channel is selected:\n{other_text}"
    );
    let other_shared = line_for(&other_text, "app:shared-app");
    assert!(other_shared.contains("version=0.8.0"), "{other_shared}");
    assert!(
        other_shared.contains("sources=channel:other"),
        "{other_shared}"
    );
    let other_installed = line_for(&other_text, "app:installed-app");
    assert!(
        other_installed.starts_with("installed")
            && other_installed.contains("channel:team")
            && other_installed.contains("unavailable"),
        "an installed package from an unselected channel stays listed as installed with its source unavailable: {other_installed}"
    );
}

#[test]
fn packages_list_reports_missing_sources_and_keeps_listing_known_packages() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".warp")).expect("mkdir home warp");

    let unreachable = tmp.path().join("missing-channel.git");
    write_channels(&home, Some("team"), &[("team", &unreachable)]);

    let missing_bundle = tmp.path().join("gone-bundle");
    let missing_plugin = tmp.path().join("plugins/missing-plugin");
    write_registry(
        &home,
        [
            (
                "app:suite-gone".to_string(),
                package_record(
                    "app:suite-gone",
                    "Suite Gone",
                    "0.1.0",
                    source_suite(&missing_bundle),
                    &[],
                ),
            ),
            (
                "plugin:local-gone".to_string(),
                package_record(
                    "plugin:local-gone",
                    "Local Gone",
                    "1.0.0",
                    source_local_plugin(&missing_plugin),
                    &["app:warp-pomodoro"],
                ),
            ),
        ],
        [(
            "plugin:local-gone".to_string(),
            source_local_plugin(&missing_plugin),
        )],
    );
    let packages_before =
        fs::read(home.join(".warp/packages.json")).expect("packages registry before");

    // Run outside any suite checkout so local-build discovery is unavailable.
    let output = run_in(&home, &home, &["packages", "list"]);
    let rendered = text(&output);
    assert!(
        output.status.success(),
        "a missing source must not fail the listing:\n{rendered}"
    );
    assert!(
        line_for(&rendered, "app:suite-gone").starts_with("installed"),
        "{rendered}"
    );
    assert!(
        line_for(&rendered, "plugin:local-gone").contains(&format!(
            "local-plugin:{} (unavailable:",
            canonical(&missing_plugin).display()
        )),
        "{rendered}"
    );

    let unavailable: Vec<&str> = rendered
        .lines()
        .filter(|line| line.starts_with("unavailable"))
        .collect();
    let unavailable_text = unavailable.join("\n");
    assert!(
        unavailable_text.contains("channel:team"),
        "the unreachable channel is reported:\n{rendered}"
    );
    assert!(
        unavailable_text.contains(&format!("suite:{}", canonical(&missing_bundle).display()))
            && unavailable_text.contains("does not exist"),
        "the missing suite bundle is reported:\n{rendered}"
    );
    assert!(
        unavailable_text.contains("local-build") && unavailable_text.contains("suite checkout"),
        "the missing suite checkout is reported:\n{rendered}"
    );

    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages registry after"),
        packages_before,
        "listing missing sources must not change the package registry"
    );
}

#[test]
fn packages_list_handles_a_legacy_bundle_without_a_package_index() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".warp")).expect("mkdir home warp");
    write_file(
        &home.join(".warp/bundle-install.json"),
        &serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "platform": host_platform(),
            "files": [home.join("bin/warp-notes")],
            "apps": {"warp-notes": home.join("bin/warp-notes")},
            "packages": [],
        }))
        .expect("bundle state json"),
    );

    let output = run_in(&home, &home, &["packages", "list"]);
    let rendered = text(&output);
    assert!(
        output.status.success(),
        "a legacy bundle must not fail the listing:\n{rendered}"
    );
    let unavailable: Vec<&str> = rendered
        .lines()
        .filter(|line| line.starts_with("unavailable"))
        .collect();
    let unavailable_text = unavailable.join("\n");
    assert!(
        unavailable_text.contains("suite")
            && (unavailable_text.contains("legacy") || unavailable_text.contains("package index")),
        "the legacy bundle is reported without a package index:\n{rendered}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "listing a legacy bundle must not create the package registry"
    );
}

#[test]
fn packages_list_does_not_create_a_registry_or_channel_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");

    let output = run_in(&home, &home, &["packages", "list"]);
    let rendered = text(&output);
    assert!(output.status.success(), "{rendered}");
    assert!(rendered.contains("no packages"), "{rendered}");
    assert!(rendered.contains("unavailable"), "{rendered}");
    assert!(
        !home.join(".warp").exists(),
        "a read-only listing must not create ~/.warp:\n{rendered}"
    );
}

#[test]
fn packages_list_reports_a_corrupt_registry_without_rewriting_it() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(home.join(".warp")).expect("mkdir home warp");
    let corrupt = b"{ not a package registry".to_vec();
    fs::write(home.join(".warp/packages.json"), &corrupt).expect("write corrupt registry");

    let output = run_in(&home, &home, &["packages", "list"]);
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(rendered.contains("warp-installer:"), "{rendered}");
    assert!(rendered.contains("package registry"), "{rendered}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages registry"),
        corrupt,
        "a corrupt registry is reported, never rewritten or replaced"
    );
    assert!(
        !home.join(".warp/packages.json.lock").exists(),
        "{rendered}"
    );
}

#[test]
fn packages_list_rejects_conflicting_and_unknown_options() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    fs::create_dir_all(home).expect("mkdir home");

    let both = run(home, &["packages", "list", "--installed", "--available"]);
    let both_text = text(&both);
    assert!(!both.status.success(), "{both_text}");
    assert!(
        both_text.contains("pick --installed or --available, not both"),
        "{both_text}"
    );
    assert!(both_text.contains("warp-installer:"), "{both_text}");

    let kind = run(home, &["packages", "list", "--kind", "tool"]);
    let kind_text = text(&kind);
    assert!(!kind.status.success(), "{kind_text}");
    assert!(
        kind_text.contains("unknown kind `tool` (expected app or plugin)"),
        "{kind_text}"
    );

    let unknown = run(home, &["packages", "list", "--bogus"]);
    let unknown_text = text(&unknown);
    assert!(!unknown.status.success(), "{unknown_text}");
    assert!(
        unknown_text.contains("unknown option `--bogus` for packages list"),
        "{unknown_text}"
    );

    let missing_kind = run(home, &["packages", "list", "--kind"]);
    let missing_kind_text = text(&missing_kind);
    assert!(!missing_kind.status.success(), "{missing_kind_text}");
    assert!(
        missing_kind_text.contains("--kind needs a value"),
        "{missing_kind_text}"
    );

    let missing_channel = run(home, &["packages", "list", "--channel"]);
    let missing_channel_text = text(&missing_channel);
    assert!(!missing_channel.status.success(), "{missing_channel_text}");
    assert!(
        missing_channel_text.contains("--channel needs a value"),
        "{missing_channel_text}"
    );

    let unknown_sub = run(home, &["packages", "on", "app:warp-notes"]);
    let unknown_sub_text = text(&unknown_sub);
    assert!(!unknown_sub.status.success(), "{unknown_sub_text}");
    assert!(
        unknown_sub_text.contains("unknown packages command `on`"),
        "{unknown_sub_text}"
    );

    let unknown_channel = run(home, &["packages", "list", "--channel", "nope"]);
    let unknown_channel_text = text(&unknown_channel);
    assert!(!unknown_channel.status.success(), "{unknown_channel_text}");
    assert!(
        unknown_channel_text.contains("unknown channel `nope`"),
        "{unknown_channel_text}"
    );
}

#[test]
fn packages_list_is_documented_in_help() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();

    let help = run(home, &["--help"]);
    let help_text = text(&help);
    assert!(help.status.success(), "{help_text}");
    assert!(
        help_text.contains(
            "packages list [--installed|--available] [--kind app|plugin] [--channel NAME]"
        ),
        "{help_text}"
    );

    for args in [
        &["packages", "--help"][..],
        &["packages", "list", "--help"][..],
        &["packages"][..],
    ] {
        let output = run(home, args);
        let rendered = text(&output);
        assert!(output.status.success(), "{args:?}: {rendered}");
        assert!(
            rendered.contains(
                "packages list [--installed|--available] [--kind app|plugin] [--channel NAME]"
            ),
            "{args:?}: {rendered}"
        );
    }
}

#[cfg(unix)]
#[test]
fn packages_list_handles_an_installed_legacy_bundle_without_writing() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = tmp.path().join("bundle");
    write_file(&bundle.join("bin/warp-installer"), "helper");
    write_file(&bundle.join("bin/warp-notes"), "app");
    write_file(
        &bundle.join("applications/warp-notes.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
    );
    for path in [
        &bundle.join("bin/warp-installer"),
        &bundle.join("bin/warp-notes"),
    ] {
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("chmod");
    }
    let bin_root = home.join("custom-bin");
    let data_root = home.join("custom-share");
    let install = Command::new(binary())
        .args(["install", "--bundle"])
        .arg(&bundle)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("WARP_SUITE_BIN", &bin_root)
        .env("XDG_BIN_HOME", &bin_root)
        .env("XDG_DATA_HOME", &data_root)
        .env_remove("WARP_SUITE_PREFIX")
        .output()
        .expect("run install");
    let install_text = text(&install);
    assert!(install.status.success(), "{install_text}");
    assert!(
        !home.join(".warp/packages.json").exists(),
        "a legacy bundle install must not write the package registry"
    );
    let state_before =
        fs::read(home.join(".warp/bundle-install.json")).expect("bundle state before");

    let output = run_in(&home, &home, &["packages", "list"]);
    let rendered = text(&output);
    assert!(output.status.success(), "{rendered}");
    assert!(rendered.contains("no packages"), "{rendered}");
    let unavailable: String = rendered
        .lines()
        .filter(|line| line.starts_with("unavailable"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        unavailable.contains("suite")
            && (unavailable.contains("legacy") || unavailable.contains("package index")),
        "{rendered}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "listing a legacy bundle must not create the package registry"
    );
    assert_eq!(
        fs::read(home.join(".warp/bundle-install.json")).expect("bundle state after"),
        state_before,
        "listing must not change the bundle install state"
    );
}
