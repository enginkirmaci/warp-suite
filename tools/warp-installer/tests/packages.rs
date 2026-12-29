//! Read-only `packages list` CLI checks with scratch HOME and local fixtures.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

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

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).expect("read json")).expect("parse json")
}

fn write_json(path: &Path, value: &Value) {
    write_file(
        path,
        &serde_json::to_string_pretty(value).expect("json text"),
    );
}

fn set_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = fs::metadata(path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("chmod");
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(unix)]
fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

#[cfg(unix)]
fn create_tar_gz(payload: &Path, top: &str, archive: &Path) {
    if let Some(parent) = archive.parent() {
        fs::create_dir_all(parent).expect("mkdir archive parent");
    }
    let file = fs::File::create(archive).expect("create archive");
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    builder.follow_symlinks(false);
    builder
        .append_dir_all(top, payload)
        .expect("append payload to tar");
    let encoder = builder.into_inner().expect("finish tar");
    encoder.finish().expect("finish gzip");
}

#[cfg(unix)]
struct ChannelApp<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    requires: &'a [&'a str],
}

#[cfg(unix)]
fn write_channel_payload(work: &Path, app: &str, version: &str) -> PathBuf {
    let payload = work.join(format!("{app}-{version}"));
    write_file(&payload.join("bin").join(app), "#!/bin/sh\necho app\n");
    write_file(
        &payload.join("applications").join(format!("{app}.desktop")),
        &format!("[Desktop Entry]\nExec=__WARP_SUITE_BIN__/{app}\n"),
    );
    write_file(&payload.join("LICENSE"), "license text");
    payload
}

/// Create a bare local channel repository with real payload artifacts and a
/// manifest that points at them. Returns the origin repository path.
#[cfg(unix)]
fn publish_channel(root: &Path, channel: &str, apps: &[ChannelApp<'_>]) -> PathBuf {
    publish_channel_with_plugins(root, channel, apps, &[])
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct ChannelPlugin<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    requires: &'a [&'a str],
    executable: Option<&'a str>,
}

#[cfg(unix)]
fn plugin_manifest(
    id: &str,
    name: &str,
    version: &str,
    requires: &[&str],
    executable: Option<&str>,
) -> Value {
    let mut manifest = json!({
        "schema_version": 1,
        "id": id,
        "name": name,
        "version": version,
        "requires": requires,
        "window": false,
    });
    if let Some(executable) = executable {
        let mut executables = Map::new();
        executables.insert(platform_key().to_string(), json!(executable));
        manifest["executable"] = Value::Object(executables);
    }
    manifest
}

/// Write a plugin package directory: its manifest, optional executable and
/// (for a standalone plugin) one asset file.
#[cfg(unix)]
fn write_plugin_package(dir: &Path, manifest: &Value, executable: Option<&str>) {
    write_file(&dir.join("plugin.json"), &manifest.to_string());
    if let Some(executable) = executable {
        let path = dir.join(executable);
        write_file(&path, "#!/bin/sh\necho plugin\n");
        set_executable(&path);
        write_file(&dir.join("share/plugin.txt"), "plugin asset");
    }
}

/// Create a bare local channel repository with real app and plugin payload
/// artifacts and a manifest that points at them.
#[cfg(unix)]
fn publish_channel_with_plugins(
    root: &Path,
    channel: &str,
    apps: &[ChannelApp<'_>],
    plugins: &[ChannelPlugin<'_>],
) -> PathBuf {
    let platform = host_platform();
    let work = root.join(format!("{channel}-channel-work"));
    fs::create_dir_all(&work).expect("mkdir channel work");
    let origin = root.join(format!("{channel}-origin.git"));
    let seed = root.join(format!("{channel}-seed"));
    fs::create_dir_all(&origin).expect("mkdir origin");
    git(&origin, &["init", "--quiet", "--bare", "-b", "main"]);
    fs::create_dir_all(&seed).expect("mkdir seed");
    git(&seed, &["init", "--quiet", "-b", "main"]);
    git(&seed, &["config", "user.email", "test@example.com"]);
    git(&seed, &["config", "user.name", "Test"]);

    let mut entries = Map::new();
    let mut artifacts: Vec<(String, PathBuf, String)> = Vec::new();
    for spec in apps {
        let payload = write_channel_payload(&work, spec.id, spec.version);
        let archive_name = format!("{}-{}-linux.tar.gz", spec.id, spec.version);
        let archive = work.join(&archive_name);
        create_tar_gz(
            &payload,
            &format!("{}-{}-linux", spec.id, spec.version),
            &archive,
        );
        let bytes = fs::read(&archive).expect("read archive");
        let digest = format!("sha256:{}", sha256_hex(&bytes));
        let hex = digest.strip_prefix("sha256:").expect("digest prefix");
        let tag = format!("artifacts/{}/{platform}/{hex}", spec.id);
        let entry = json!({
            "version": spec.version,
            "commit": "abc",
            "format": "tar.gz",
            "archive": archive_name,
            "digest": digest,
            "size": bytes.len(),
            "tag": tag,
            "display_name": spec.name,
            "gui_bin": spec.id,
            "bins": [spec.id],
            "requires": spec.requires,
        });
        entries.insert(spec.id.to_string(), object([(platform.to_string(), entry)]));
        artifacts.push((archive_name, archive, tag));
    }
    let mut plugin_entries = Map::new();
    for spec in plugins {
        let payload = work.join(format!("plugin-{}-{}-payload", spec.id, spec.version));
        let manifest = plugin_manifest(
            spec.id,
            spec.name,
            spec.version,
            spec.requires,
            spec.executable,
        );
        write_plugin_package(&payload, &manifest, spec.executable);
        let archive_name = format!("{}-{}-linux.tar.gz", spec.id, spec.version);
        let archive = work.join(format!("plugin-{archive_name}"));
        create_tar_gz(
            &payload,
            &format!("{}-{}-linux", spec.id, spec.version),
            &archive,
        );
        let bytes = fs::read(&archive).expect("read plugin archive");
        let digest = format!("sha256:{}", sha256_hex(&bytes));
        let hex = digest.strip_prefix("sha256:").expect("digest prefix");
        let tag = format!("artifacts/plugins/{}/{platform}/{hex}", spec.id);
        let entry = json!({
            "version": spec.version,
            "commit": "abc",
            "format": "tar.gz",
            "archive": archive_name,
            "digest": digest,
            "size": bytes.len(),
            "tag": tag,
            "name": spec.name,
            "display_name": spec.name,
            "requires": spec.requires,
            "executable": spec.executable,
        });
        plugin_entries.insert(spec.id.to_string(), object([(platform.to_string(), entry)]));
        artifacts.push((archive_name, archive, tag));
    }
    let mut manifest = json!({
        "schema_version": 1,
        "apps": Value::Object(entries),
    });
    if !plugin_entries.is_empty() {
        manifest["plugins"] = Value::Object(plugin_entries);
    }
    write_json(&seed.join("manifest.json"), &manifest);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "--quiet", "-m", "initial"]);
    git(
        &seed,
        &["remote", "add", "origin", origin.to_str().expect("utf8")],
    );
    git(&seed, &["push", "--quiet", "-u", "origin", "main"]);
    let manifest_commit = git(&seed, &["rev-parse", "HEAD"]);
    for (archive_name, archive, tag) in artifacts {
        fs::copy(&archive, seed.join(&archive_name)).expect("copy artifact");
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "--quiet", "-m", "artifact"]);
        git(&seed, &["tag", &tag]);
        git(&seed, &["push", "--quiet", "origin", &tag]);
        git(&seed, &["reset", "--hard", &manifest_commit]);
    }
    origin
}

#[cfg(unix)]
struct BundleApp<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    requires: &'a [&'a str],
}

/// Write a Linux combined suite bundle that carries a package index and can be
/// installed through `install --bundle`. Shared files are deliberately not
/// owned by any package.
#[cfg(unix)]
fn write_installable_bundle(root: &Path, apps: &[BundleApp<'_>]) -> PathBuf {
    write_installable_bundle_with_plugins(root, apps, &[])
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct BundlePlugin<'a> {
    id: &'a str,
    name: &'a str,
    version: &'a str,
    requires: &'a [&'a str],
    executable: Option<&'a str>,
}

/// Like [`write_installable_bundle`], also staging plugin packages under
/// `plugins/<id>/` with matching package-index entries.
#[cfg(unix)]
fn write_installable_bundle_with_plugins(
    root: &Path,
    apps: &[BundleApp<'_>],
    plugins: &[BundlePlugin<'_>],
) -> PathBuf {
    let platform = host_platform();
    let bundle = root.join("bundle");
    write_file(&bundle.join("bin/warp-installer"), "helper");
    write_file(
        &bundle.join("share/shared/common.txt"),
        "shared bundle file",
    );
    set_executable(&bundle.join("bin/warp-installer"));
    let mut packages = Vec::new();
    for app in apps {
        write_file(&bundle.join("bin").join(app.id), "app");
        write_file(
            &bundle
                .join("applications")
                .join(format!("{}.desktop", app.id)),
            &format!("[Desktop Entry]\nExec=__WARP_SUITE_BIN__/{}\n", app.id),
        );
        set_executable(&bundle.join("bin").join(app.id));
        packages.push(json!({
            "id": format!("app:{}", app.id),
            "kind": "app",
            "name": app.name,
            "version": app.version,
            "platform": platform,
            "files": [
                format!("applications/{}.desktop", app.id),
                format!("bin/{}", app.id),
            ],
            "requires": app.requires,
            "executable": format!("bin/{}", app.id),
        }));
    }
    for plugin in plugins {
        let manifest = plugin_manifest(
            plugin.id,
            plugin.name,
            plugin.version,
            plugin.requires,
            plugin.executable,
        );
        let package_dir = bundle.join("plugins").join(plugin.id);
        write_plugin_package(&package_dir, &manifest, plugin.executable);
        let mut files = vec![format!("plugins/{}/plugin.json", plugin.id)];
        let mut executable = None;
        if let Some(path) = plugin.executable {
            let path = path.trim_start_matches("./");
            let relative = format!("plugins/{}/{}", plugin.id, path);
            files.push(relative.clone());
            files.push(format!("plugins/{}/share/plugin.txt", plugin.id));
            executable = Some(relative);
        }
        files.sort();
        packages.push(json!({
            "id": format!("plugin:{}", plugin.id),
            "kind": "plugin",
            "name": plugin.name,
            "version": plugin.version,
            "platform": platform,
            "files": files,
            "requires": plugin.requires,
            "executable": executable,
        }));
    }
    write_json(
        &bundle.join("package-index.json"),
        &json!({
            "schema_version": 1,
            "packages": packages,
        }),
    );
    bundle
}

#[cfg(unix)]
fn install_bundle(home: &Path, bundle: &Path) -> Output {
    run_in(
        home,
        home,
        &["install", "--bundle", bundle.to_str().expect("bundle path")],
    )
}

#[cfg(unix)]
fn write_channel_state(home: &Path, apps: Value) {
    write_json(
        &home.join(".warp/channel-state.json"),
        &json!({
            "schema_version": 1,
            "apps": apps,
        }),
    );
}

#[cfg(unix)]
fn write_apps_registry(home: &Path, apps: Value) {
    write_json(
        &home.join(".warp/apps.json"),
        &json!({
            "schema_version": 1,
            "apps": apps,
        }),
    );
}

#[cfg(unix)]
fn channel_state_app(
    channel: &str,
    platform: &str,
    version: &str,
    executable: &Path,
    files: &[PathBuf],
    mode: &str,
    format: &str,
) -> Value {
    json!({
        "channel": channel,
        "platform": platform,
        "version": version,
        "commit": "abc",
        "digest": "sha256:00",
        "format": format,
        "mode": mode,
        "executable": executable,
        "files": files,
    })
}

#[cfg(unix)]
fn legacy_installed_files(home: &Path, app: &str) -> (PathBuf, PathBuf, Vec<PathBuf>) {
    let executable = home.join(".local/bin").join(app);
    let desktop = home
        .join(".local/share/applications")
        .join(format!("{app}.desktop"));
    write_file(&executable, "#!/bin/sh\necho legacy\n");
    set_executable(&executable);
    write_file(
        &desktop,
        &format!("[Desktop Entry]\nExec=__WARP_SUITE_BIN__/{app}\n"),
    );
    (
        executable.clone(),
        desktop.clone(),
        vec![executable, desktop],
    )
}

#[cfg(target_os = "linux")]
fn spawn_sleep(path: &Path) -> std::process::Child {
    use std::process::Stdio;
    for _ in 0..100 {
        match Command::new(path)
            .arg("60")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => return child,
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("spawn sleep: {error}"),
        }
    }
    panic!("spawn sleep: executable stayed busy");
}

#[cfg(target_os = "linux")]
fn wait_for_process(path: &Path, pid: u32) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fs::read_link(format!("/proc/{pid}/exe")).is_err() && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let _ = path;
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
                "requires": ["app:warp-snapit"],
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
            "requires": ["app:warp-snapit"],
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
                    &["app:warp-snapit"],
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
        bundle_plugin.contains("requires=app:warp-snapit"),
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
        known_plugin_line.contains("requires=app:warp-snapit"),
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
                    &["app:warp-snapit"],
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

    let unknown_sub = run(home, &["packages", "frobnicate"]);
    let unknown_sub_text = text(&unknown_sub);
    assert!(!unknown_sub.status.success(), "{unknown_sub_text}");
    assert!(
        unknown_sub_text.contains("unknown packages command `frobnicate`"),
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

    assert!(
        help_text.contains("packages on <package-id>"),
        "{help_text}"
    );
    assert!(
        help_text.contains("packages off <package-id>"),
        "{help_text}"
    );
    assert!(
        help_text.contains("channel|suite|local-build|local-plugin"),
        "the help must document plugin sources: {help_text}"
    );
    assert!(
        help_text.contains("install an app or plugin package"),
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
        assert!(
            rendered.contains("packages on <package-id>"),
            "{args:?}: {rendered}"
        );
        assert!(
            rendered.contains("packages off <package-id>"),
            "{args:?}: {rendered}"
        );
    }
    for args in [
        &["packages", "on", "--help"][..],
        &["packages", "off", "--help"][..],
    ] {
        let output = run(home, args);
        let rendered = text(&output);
        assert!(output.status.success(), "{args:?}: {rendered}");
        assert!(
            rendered.contains("packages on <package-id>"),
            "{args:?}: {rendered}"
        );
        assert!(
            rendered.contains("packages off <package-id>"),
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

#[cfg(unix)]
#[test]
fn packages_on_off_channel_are_idempotent_and_dry_run_changes_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "chan-app",
            name: "Channel App",
            version: "0.4.0",
            requires: &[],
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let dry_on = run_in(
        &home,
        &home,
        &["packages", "on", "app:chan-app", "--dry-run"],
    );
    let dry_text = text(&dry_on);
    assert!(dry_on.status.success(), "{dry_text}");
    assert!(dry_text.contains("would install"), "{dry_text}");
    assert!(dry_text.contains("app:chan-app"), "{dry_text}");
    assert!(dry_text.contains("channel:team"), "{dry_text}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "a dry run must not write the channel state: {dry_text}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "a dry run must not write the package registry: {dry_text}"
    );
    assert!(
        !home.join(".warp/apps.json").exists(),
        "a dry run must not write the app registry: {dry_text}"
    );
    assert!(
        !home.join(".local/bin/chan-app").exists(),
        "a dry run must not install files: {dry_text}"
    );

    let on = run_in(&home, &home, &["packages", "on", "app:chan-app"]);
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(on_text.contains("installed"), "{on_text}");
    assert!(on_text.contains("app:chan-app"), "{on_text}");
    assert!(on_text.contains("channel:team"), "{on_text}");

    let executable = home.join(".local/bin/chan-app");
    let desktop = home.join(".local/share/applications/chan-app.desktop");
    let license = home.join(".local/share/doc/chan-app/LICENSE");
    assert!(executable.is_file(), "{on_text}");
    assert!(desktop.is_file(), "{on_text}");
    assert!(license.is_file(), "{on_text}");
    assert_eq!(
        read_json(&home.join(".warp/apps.json"))["apps"]["chan-app"],
        json!(executable)
    );

    let packages_path = home.join(".warp/packages.json");
    let packages = read_json(&packages_path);
    let record = &packages["packages"]["app:chan-app"];
    assert_eq!(record["installed"], true, "{packages}");
    assert_eq!(record["source"]["kind"], "channel", "{packages}");
    assert_eq!(record["source"]["channel"], "team", "{packages}");
    assert_eq!(record["requires"], json!([]), "{packages}");
    assert_eq!(record["executable"], json!(executable), "{packages}");
    let owned: Vec<String> = record["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file.as_str().expect("file").to_string())
        .collect();
    for file in [&executable, &desktop, &license] {
        assert!(
            owned.contains(&file.to_string_lossy().into_owned()),
            "record must own {}: {packages}",
            file.display()
        );
    }
    let state = read_json(&home.join(".warp/channel-state.json"));
    assert_eq!(state["apps"]["chan-app"]["channel"], "team", "{state}");
    assert_eq!(state["apps"]["chan-app"]["mode"], "installed", "{state}");

    let user_data = home.join(".warp/chan-app/data.txt");
    write_file(&user_data, "user data");

    let packages_before = fs::read(&packages_path).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let apps_before = fs::read(home.join(".warp/apps.json")).expect("apps before");
    let again = run_in(&home, &home, &["packages", "on", "app:chan-app"]);
    let again_text = text(&again);
    assert!(again.status.success(), "{again_text}");
    assert!(again_text.contains("already installed"), "{again_text}");
    assert_eq!(
        fs::read(&packages_path).expect("packages after no-op"),
        packages_before,
        "an already installed package must not change the registry"
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after no-op"),
        state_before,
        "an already installed package must not change the channel state"
    );
    assert_eq!(
        fs::read(home.join(".warp/apps.json")).expect("apps after no-op"),
        apps_before,
        "an already installed package must not change the app registry"
    );

    let dry_off = run_in(
        &home,
        &home,
        &["packages", "off", "app:chan-app", "--dry-run"],
    );
    let dry_off_text = text(&dry_off);
    assert!(dry_off.status.success(), "{dry_off_text}");
    assert!(dry_off_text.contains("would remove"), "{dry_off_text}");
    assert!(dry_off_text.contains("app:chan-app"), "{dry_off_text}");
    assert!(executable.is_file(), "{dry_off_text}");
    assert_eq!(
        fs::read(&packages_path).expect("packages after dry off"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after dry off"),
        state_before
    );

    let off = run_in(&home, &home, &["packages", "off", "app:chan-app"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(off_text.contains("uninstalled"), "{off_text}");
    assert!(off_text.contains("app:chan-app"), "{off_text}");
    assert!(!executable.exists(), "{off_text}");
    assert!(!desktop.exists(), "{off_text}");
    assert!(!license.exists(), "{off_text}");
    let apps_after = read_json(&home.join(".warp/apps.json"));
    assert!(
        apps_after["apps"].get("chan-app").is_none(),
        "the app registry entry must be removed: {apps_after}"
    );
    let packages_after = read_json(&packages_path);
    assert!(
        packages_after["packages"].get("app:chan-app").is_none(),
        "the package record must be removed: {packages_after}"
    );
    let state_after = read_json(&home.join(".warp/channel-state.json"));
    assert!(
        state_after["apps"].get("chan-app").is_none(),
        "the channel state entry must be removed: {state_after}"
    );
    assert!(user_data.is_file(), "user data must survive off");

    let packages_off_before = fs::read(&packages_path).expect("packages off before");
    let state_off_before =
        fs::read(home.join(".warp/channel-state.json")).expect("state off before");
    let apps_off_before = fs::read(home.join(".warp/apps.json")).expect("apps off before");
    let off_again = run_in(&home, &home, &["packages", "off", "app:chan-app"]);
    let off_again_text = text(&off_again);
    assert!(off_again.status.success(), "{off_again_text}");
    assert!(off_again_text.contains("already off"), "{off_again_text}");
    assert_eq!(
        fs::read(&packages_path).expect("packages after repeat off"),
        packages_off_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after repeat off"),
        state_off_before
    );
    assert_eq!(
        fs::read(home.join(".warp/apps.json")).expect("apps after repeat off"),
        apps_off_before
    );
}

#[cfg(unix)]
#[test]
fn packages_on_installs_dependencies_first_and_off_refuses_dependents() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[
            ChannelApp {
                id: "dep-app",
                name: "Dependency App",
                version: "0.1.0",
                requires: &[],
            },
            ChannelApp {
                id: "main-app",
                name: "Main App",
                version: "0.2.0",
                requires: &["app:dep-app"],
            },
        ],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let dry = run_in(
        &home,
        &home,
        &["packages", "on", "app:main-app", "--dry-run"],
    );
    let dry_text = text(&dry);
    assert!(dry.status.success(), "{dry_text}");
    assert!(
        dry_text.find("app:dep-app").expect("dep in dry run")
            < dry_text.find("app:main-app").expect("main in dry run"),
        "the dry run must list dependencies before the package: {dry_text}"
    );
    assert!(!home.join(".local/bin/main-app").exists(), "{dry_text}");
    assert!(!home.join(".local/bin/dep-app").exists(), "{dry_text}");

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "app:main-app", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(
        on_text.find("installed").expect("installed line")
            < on_text.find("app:main-app").expect("main installed"),
        "{on_text}"
    );
    assert!(
        on_text.find("app:dep-app").expect("dep installed")
            < on_text.find("app:main-app").expect("main installed"),
        "dependencies must be installed before the package: {on_text}"
    );
    assert!(home.join(".local/bin/dep-app").is_file(), "{on_text}");
    assert!(home.join(".local/bin/main-app").is_file(), "{on_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:main-app"]["requires"],
        json!(["app:dep-app"]),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:dep-app"]["installed"], true,
        "{packages}"
    );
    let main_state = read_json(&home.join(".warp/channel-state.json"));
    assert!(
        main_state["apps"].get("dep-app").is_some() && main_state["apps"].get("main-app").is_some(),
        "{main_state}"
    );

    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let refused = run_in(&home, &home, &["packages", "off", "app:dep-app"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("required by") && refused_text.contains("app:main-app"),
        "a dependent package must be named: {refused_text}"
    );
    assert!(home.join(".local/bin/dep-app").is_file(), "{refused_text}");
    assert!(home.join(".local/bin/main-app").is_file(), "{refused_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after refusal"),
        state_before
    );

    let off_main = run_in(&home, &home, &["packages", "off", "app:main-app"]);
    assert!(off_main.status.success(), "{}", text(&off_main));
    assert!(!home.join(".local/bin/main-app").exists());
    assert!(
        home.join(".local/bin/dep-app").is_file(),
        "removing the dependent must not remove its dependency"
    );
    let off_dep = run_in(&home, &home, &["packages", "off", "app:dep-app"]);
    assert!(off_dep.status.success(), "{}", text(&off_dep));
    assert!(!home.join(".local/bin/dep-app").exists());
}

#[cfg(unix)]
#[test]
fn packages_on_fails_cleanly_on_dependency_cycles_and_missing_dependencies() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let cyclic = publish_channel(
        tmp.path(),
        "cycle",
        &[
            ChannelApp {
                id: "cycle-a",
                name: "Cycle A",
                version: "0.1.0",
                requires: &["app:cycle-b"],
            },
            ChannelApp {
                id: "cycle-b",
                name: "Cycle B",
                version: "0.1.0",
                requires: &["app:cycle-a"],
            },
        ],
    );
    write_channels(&home, Some("cycle"), &[("cycle", &cyclic)]);

    let cycle = run_in(
        &home,
        &home,
        &["packages", "on", "app:cycle-a", "--source", "channel"],
    );
    let cycle_text = text(&cycle);
    assert!(!cycle.status.success(), "{cycle_text}");
    assert!(
        cycle_text.contains("cycle")
            && cycle_text.contains("app:cycle-a")
            && cycle_text.contains("app:cycle-b"),
        "a dependency cycle must be reported without guessing: {cycle_text}"
    );
    assert!(!home.join(".local/bin/cycle-a").exists(), "{cycle_text}");
    assert!(!home.join(".local/bin/cycle-b").exists(), "{cycle_text}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "a cycle must not leave state: {cycle_text}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "a cycle must not write the package registry: {cycle_text}"
    );

    let missing = publish_channel(
        tmp.path(),
        "missing",
        &[ChannelApp {
            id: "missing-main",
            name: "Missing Main",
            version: "0.1.0",
            requires: &["app:missing-dep"],
        }],
    );
    write_channels(&home, Some("missing"), &[("missing", &missing)]);
    let unavailable = run_in(
        &home,
        &home,
        &["packages", "on", "app:missing-main", "--source", "channel"],
    );
    let unavailable_text = text(&unavailable);
    assert!(!unavailable.status.success(), "{unavailable_text}");
    assert!(
        unavailable_text.contains("app:missing-dep"),
        "an unavailable dependency must be named: {unavailable_text}"
    );
    assert!(
        !home.join(".local/bin/missing-main").exists(),
        "the package must not be installed when a dependency is unavailable: {unavailable_text}"
    );
    assert!(
        !home.join(".local/bin/missing-dep").exists(),
        "{unavailable_text}"
    );
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "an unavailable dependency must not leave state: {unavailable_text}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "an unavailable dependency must not write the package registry: {unavailable_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_on_reports_ambiguous_sources_and_honors_source_and_channel_choices() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();

    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("shared-app", "Shared App", "0.3.0")],
        &[("shared-app", "0.3.0")],
    );
    let payload = suite_root
        .join("dist")
        .join(platform)
        .join("shared-app")
        .join(payload_name("shared-app", "0.3.0"));
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "shared-app",
            name: "Shared Channel App",
            version: "0.4.0",
            requires: &[],
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let bundle = write_bundle(
        &tmp.path().join("sources"),
        vec![
            json!({
                "id": "app:shared-app",
                "kind": "app",
                "name": "Shared Suite App",
                "version": "0.5.0",
                "platform": platform,
                "files": [],
                "requires": [],
            }),
            json!({
                "id": "app:suite-marker",
                "kind": "app",
                "name": "Suite Marker",
                "version": "0.1.0",
                "platform": platform,
                "files": [],
                "requires": [],
            }),
        ],
    );
    let mut marker = package_record(
        "app:suite-marker",
        "Suite Marker",
        "0.1.0",
        source_suite(&bundle),
        &[],
    );
    marker["installed"] = json!(false);
    write_registry(&home, [("app:suite-marker".to_string(), marker)], []);
    let registry_before = fs::read(home.join(".warp/packages.json")).expect("registry before");

    let ambiguous = run_in(&home, &suite_root, &["packages", "on", "app:shared-app"]);
    let ambiguous_text = text(&ambiguous);
    assert!(!ambiguous.status.success(), "{ambiguous_text}");
    assert!(
        ambiguous_text.contains("multiple sources")
            || ambiguous_text.contains("more than one source"),
        "{ambiguous_text}"
    );
    assert!(ambiguous_text.contains("channel:team"), "{ambiguous_text}");
    assert!(
        ambiguous_text.contains(&format!("suite:{}", canonical(&bundle).display())),
        "{ambiguous_text}"
    );
    assert!(
        ambiguous_text.contains(&format!("local-build:{}", canonical(&payload).display())),
        "{ambiguous_text}"
    );
    assert!(ambiguous_text.contains("--source"), "{ambiguous_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("registry after ambiguity"),
        registry_before,
        "ambiguous source resolution must change nothing"
    );
    assert!(
        !home.join(".local/bin/shared-app").exists(),
        "{ambiguous_text}"
    );

    let local = run_in(
        &home,
        &suite_root,
        &[
            "packages",
            "on",
            "app:shared-app",
            "--source",
            "local-build",
        ],
    );
    let local_text = text(&local);
    assert!(local.status.success(), "{local_text}");
    assert!(local_text.contains("local-build"), "{local_text}");
    assert!(home.join(".local/bin/shared-app").is_file(), "{local_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:shared-app"]["source"]["kind"], "local-build",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:shared-app"]["source"]["payload_root"],
        json!(canonical(&payload)),
        "{packages}"
    );
    let off_local = run_in(&home, &home, &["packages", "off", "app:shared-app"]);
    assert!(off_local.status.success(), "{}", text(&off_local));

    let channel = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "app:shared-app",
            "--source",
            "channel",
            "--channel",
            "team",
        ],
    );
    let channel_text = text(&channel);
    assert!(channel.status.success(), "{channel_text}");
    assert!(channel_text.contains("channel:team"), "{channel_text}");
    assert!(
        home.join(".local/bin/shared-app").is_file(),
        "{channel_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:shared-app"]["source"]["kind"], "channel",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:shared-app"]["source"]["channel"], "team",
        "{packages}"
    );
    let off_channel = run_in(&home, &home, &["packages", "off", "app:shared-app"]);
    assert!(off_channel.status.success(), "{}", text(&off_channel));
}

#[cfg(unix)]
#[test]
fn packages_local_build_on_off_keep_known_source_and_fail_clearly_when_missing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let missing_suite = tmp.path().join("missing-builds-suite");
    write_suite_checkout(
        &missing_suite,
        &[("missing-local", "Missing Local", "0.3.0")],
        &[],
    );
    let missing_build = run_in(
        &home,
        &missing_suite,
        &[
            "packages",
            "on",
            "app:missing-local",
            "--source",
            "local-build",
        ],
    );
    let missing_build_text = text(&missing_build);
    assert!(!missing_build.status.success(), "{missing_build_text}");
    assert!(
        missing_build_text.contains("no local build")
            && missing_build_text.contains("build --app missing-local"),
        "a payload that was never built must explain how to build it: {missing_build_text}"
    );
    assert!(
        !home.join(".local/bin/missing-local").exists(),
        "{missing_build_text}"
    );
    assert!(
        !home.join(".warp/channel-state.json").exists()
            && !home.join(".warp/packages.json").exists(),
        "a missing local payload must not leave state: {missing_build_text}"
    );

    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("local-app", "Local App", "0.2.0")],
        &[("local-app", "0.2.0")],
    );
    let platform = host_platform();
    let payload = suite_root
        .join("dist")
        .join(platform)
        .join("local-app")
        .join(payload_name("local-app", "0.2.0"));

    let on = run_in(
        &home,
        &suite_root,
        &["packages", "on", "app:local-app", "--source", "local-build"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(on_text.contains("local-build"), "{on_text}");
    assert!(on_text.contains("app:local-app"), "{on_text}");
    let executable = home.join(".local/bin/local-app");
    assert!(executable.is_file(), "{on_text}");
    assert_eq!(
        read_json(&home.join(".warp/apps.json"))["apps"]["local-app"],
        json!(executable),
        "{on_text}"
    );
    let packages_path = home.join(".warp/packages.json");
    let packages = read_json(&packages_path);
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["kind"], "local-build",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["payload_root"],
        json!(canonical(&payload)),
        "{packages}"
    );
    let state = read_json(&home.join(".warp/channel-state.json"));
    assert_eq!(state["apps"]["local-app"]["channel"], "local", "{state}");
    assert_eq!(state["apps"]["local-app"]["mode"], "local", "{state}");

    let off = run_in(&home, &home, &["packages", "off", "app:local-app"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!executable.exists(), "{off_text}");
    let packages = read_json(&packages_path);
    assert!(
        packages["packages"].get("app:local-app").is_none(),
        "{packages}"
    );
    assert_eq!(
        packages["local_sources"]["app:local-app"]["kind"], "local-build",
        "a known local source must survive off: {packages}"
    );
    assert_eq!(
        packages["local_sources"]["app:local-app"]["payload_root"],
        json!(canonical(&payload)),
        "{packages}"
    );
    assert!(
        read_json(&home.join(".warp/channel-state.json"))["apps"]
            .get("local-app")
            .is_none()
    );
    assert!(
        read_json(&home.join(".warp/apps.json"))["apps"]
            .get("local-app")
            .is_none()
    );

    // Reinstall from the recorded local source even outside the suite checkout.
    let again = run_in(
        &home,
        &home,
        &["packages", "on", "app:local-app", "--source", "local-build"],
    );
    let again_text = text(&again);
    assert!(again.status.success(), "{again_text}");
    assert!(executable.is_file(), "{again_text}");

    fs::rename(&payload, tmp.path().join("payload-gone")).expect("move payload away");
    let off_missing = run_in(&home, &home, &["packages", "off", "app:local-app"]);
    assert!(off_missing.status.success(), "{}", text(&off_missing));
    assert!(!executable.exists());
    assert!(
        read_json(&home.join(".warp/channel-state.json"))["apps"]
            .get("local-app")
            .is_none()
    );

    let missing = run_in(
        &home,
        &home,
        &["packages", "on", "app:local-app", "--source", "local-build"],
    );
    let missing_text = text(&missing);
    assert!(!missing.status.success(), "{missing_text}");
    assert!(
        missing_text.contains("payload root") && missing_text.contains("does not exist"),
        "a missing local payload must fail clearly: {missing_text}"
    );
    assert!(
        missing_text.contains("build"),
        "the error must say how to build the payload: {missing_text}"
    );
    assert!(!executable.exists(), "{missing_text}");
    let packages = read_json(&packages_path);
    assert!(
        packages["packages"].get("app:local-app").is_none(),
        "a failed on must not leave an installed record: {packages}"
    );
}

#[cfg(unix)]
#[test]
fn packages_suite_per_package_off_and_on_persist_the_bundle_source() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[
            BundleApp {
                id: "warp-notes",
                name: "Warp Notes",
                version: "0.1.71",
                requires: &[],
            },
            BundleApp {
                id: "warp-snapit",
                name: "Warp SnapIt",
                version: "0.2.50",
                requires: &[],
            },
        ],
    );
    let canonical_bundle = canonical(&bundle);

    let install = install_bundle(&home, &bundle);
    let install_text = text(&install);
    assert!(install.status.success(), "{install_text}");
    let notes_bin = home.join(".local/bin/warp-notes");
    let notes_desktop = home.join(".local/share/applications/warp-notes.desktop");
    let pomodoro_bin = home.join(".local/bin/warp-snapit");
    let pomodoro_desktop = home.join(".local/share/applications/warp-snapit.desktop");
    let shared = home.join(".local/share/shared/common.txt");
    let helper = home.join(".local/bin/warp-installer");
    for file in [
        &notes_bin,
        &notes_desktop,
        &pomodoro_bin,
        &pomodoro_desktop,
        &shared,
        &helper,
    ] {
        assert!(
            file.is_file(),
            "{} missing after install: {install_text}",
            file.display()
        );
    }
    let state_path = home.join(".warp/bundle-install.json");
    let state = read_json(&state_path);
    assert_eq!(
        state["bundle"],
        json!(canonical_bundle),
        "the bundle source must be recorded: {state}"
    );
    let state_packages: Vec<String> = state["packages"]
        .as_array()
        .expect("bundle packages")
        .iter()
        .map(|id| id.as_str().expect("id").to_string())
        .collect();
    assert_eq!(
        state_packages,
        vec!["app:warp-notes", "app:warp-snapit"],
        "{state}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:warp-notes"]["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(apps["apps"]["warp-notes"], json!(notes_bin), "{apps}");
    assert_eq!(apps["apps"]["warp-snapit"], json!(pomodoro_bin), "{apps}");
    let user_data = home.join(".warp/warp-notes/data.txt");
    write_file(&user_data, "user notes");

    let off_notes = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let off_notes_text = text(&off_notes);
    assert!(off_notes.status.success(), "{off_notes_text}");
    assert!(off_notes_text.contains("uninstalled"), "{off_notes_text}");
    assert!(!notes_bin.exists(), "{off_notes_text}");
    assert!(!notes_desktop.exists(), "{off_notes_text}");
    assert!(
        pomodoro_bin.is_file(),
        "other packages must stay: {off_notes_text}"
    );
    assert!(
        pomodoro_desktop.is_file(),
        "other packages must stay: {off_notes_text}"
    );
    assert!(
        shared.is_file(),
        "unrelated bundle files must stay: {off_notes_text}"
    );
    assert!(
        helper.is_file(),
        "the shared helper must stay: {off_notes_text}"
    );
    assert!(user_data.is_file(), "user data must stay: {off_notes_text}");
    let apps = read_json(&home.join(".warp/apps.json"));
    assert!(apps["apps"].get("warp-notes").is_none(), "{apps}");
    assert_eq!(apps["apps"]["warp-snapit"], json!(pomodoro_bin), "{apps}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("app:warp-notes").is_none(),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:warp-snapit"]["installed"], true,
        "{packages}"
    );
    let state = read_json(&state_path);
    assert_eq!(
        state["packages"],
        json!(["app:warp-snapit"]),
        "the bundle membership must drop only the removed package: {state}"
    );
    assert_eq!(state["bundle"], json!(canonical_bundle), "{state}");

    let off_last = run_in(&home, &home, &["packages", "off", "app:warp-snapit"]);
    let off_last_text = text(&off_last);
    assert!(off_last.status.success(), "{off_last_text}");
    assert!(!pomodoro_bin.exists(), "{off_last_text}");
    assert!(!pomodoro_desktop.exists(), "{off_last_text}");
    assert!(shared.is_file(), "{off_last_text}");
    assert!(helper.is_file(), "{off_last_text}");
    let state = read_json(&state_path);
    assert_eq!(
        state["bundle"],
        json!(canonical_bundle),
        "the bundle source must survive removing the last package: {state}"
    );
    assert_eq!(state["packages"], json!([]), "{state}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages map")
            .is_empty(),
        "{packages}"
    );

    // Reopen from the recorded bundle source without a suite checkout.
    let reopen = run_in(
        &home,
        &home,
        &["packages", "on", "app:warp-notes", "--source", "suite"],
    );
    let reopen_text = text(&reopen);
    assert!(reopen.status.success(), "{reopen_text}");
    assert!(reopen_text.contains("suite:"), "{reopen_text}");
    assert!(notes_bin.is_file(), "{reopen_text}");
    assert!(notes_desktop.is_file(), "{reopen_text}");
    assert_eq!(
        read_json(&home.join(".warp/apps.json"))["apps"]["warp-notes"],
        json!(notes_bin)
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:warp-notes"]["source"]["kind"], "suite",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:warp-notes"]["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    assert_eq!(
        read_json(&state_path)["packages"],
        json!(["app:warp-notes"])
    );

    // Off must still work when the bundle directory is gone; on must explain
    // that the recorded bundle source is missing.
    let parked = tmp.path().join("bundle-parked");
    fs::rename(&bundle, &parked).expect("park bundle");
    let off_missing_source = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let off_missing_text = text(&off_missing_source);
    assert!(off_missing_source.status.success(), "{off_missing_text}");
    assert!(!notes_bin.exists(), "{off_missing_text}");
    assert!(shared.is_file(), "{off_missing_text}");
    let state = read_json(&state_path);
    assert_eq!(
        state["bundle"],
        json!(canonical_bundle),
        "off must keep the recorded bundle source: {state}"
    );
    assert_eq!(state["packages"], json!([]), "{state}");

    let on_missing_source = run_in(
        &home,
        &home,
        &["packages", "on", "app:warp-notes", "--source", "suite"],
    );
    let on_missing_text = text(&on_missing_source);
    assert!(!on_missing_source.status.success(), "{on_missing_text}");
    assert!(
        on_missing_text.contains("does not exist") && on_missing_text.contains("install --bundle"),
        "a missing bundle source must explain how to restore it: {on_missing_text}"
    );
    assert!(!notes_bin.exists(), "{on_missing_text}");

    fs::rename(&parked, &bundle).expect("restore bundle");
    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(!helper.exists(), "{uninstall_text}");
    assert!(!shared.exists(), "{uninstall_text}");
    assert!(
        !state_path.exists(),
        "uninstall --bundle must clear the recorded bundle source: {uninstall_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_suite_requires_install_dependencies_and_refuse_removing_them() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[
            BundleApp {
                id: "warp-notes",
                name: "Warp Notes",
                version: "0.1.71",
                requires: &[],
            },
            BundleApp {
                id: "warp-snapit",
                name: "Warp SnapIt",
                version: "0.2.50",
                requires: &["app:warp-notes"],
            },
        ],
    );
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));

    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/bundle-install.json")).expect("state before");
    let refused = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("required by") && refused_text.contains("app:warp-snapit"),
        "a suite dependent must be named: {refused_text}"
    );
    assert!(
        home.join(".local/bin/warp-notes").is_file(),
        "{refused_text}"
    );
    assert!(
        home.join(".local/bin/warp-snapit").is_file(),
        "{refused_text}"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/bundle-install.json")).expect("state after refusal"),
        state_before
    );

    let off_app = run_in(&home, &home, &["packages", "off", "app:warp-snapit"]);
    assert!(off_app.status.success(), "{}", text(&off_app));
    let off_dep = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    assert!(off_dep.status.success(), "{}", text(&off_dep));
    assert!(!home.join(".local/bin/warp-notes").exists());
    assert!(!home.join(".local/bin/warp-snapit").exists());

    // Turn the dependent back on from the bundle; its dependency must be
    // installed first from the same bundle source.
    let on = run_in(
        &home,
        &home,
        &["packages", "on", "app:warp-snapit", "--source", "suite"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(
        on_text.find("app:warp-notes").expect("dependency line")
            < on_text.find("app:warp-snapit").expect("dependent line"),
        "the suite dependency must be installed before its dependent: {on_text}"
    );
    assert!(home.join(".local/bin/warp-notes").is_file(), "{on_text}");
    assert!(home.join(".local/bin/warp-snapit").is_file(), "{on_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:warp-snapit"]["requires"],
        json!(["app:warp-notes"]),
        "{packages}"
    );
    assert_eq!(
        read_json(&home.join(".warp/bundle-install.json"))["packages"],
        json!(["app:warp-notes", "app:warp-snapit"])
    );

    let refused_again = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let refused_again_text = text(&refused_again);
    assert!(!refused_again.status.success(), "{refused_again_text}");
    assert!(
        refused_again_text.contains("app:warp-snapit"),
        "{refused_again_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_mode_guards_keep_bundle_and_channel_local_installs_apart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("local-app", "Local App", "0.2.0")],
        &[("local-app", "0.2.0")],
    );
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "chan-app",
            name: "Channel App",
            version: "0.4.0",
            requires: &[],
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    let bundle = write_installable_bundle(
        tmp.path(),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));

    let channel_blocked = run_in(
        &home,
        &home,
        &["packages", "on", "app:chan-app", "--source", "channel"],
    );
    let channel_blocked_text = text(&channel_blocked);
    assert!(!channel_blocked.status.success(), "{channel_blocked_text}");
    assert!(
        channel_blocked_text.contains("combined suite bundle")
            && channel_blocked_text.contains("uninstall --bundle"),
        "a channel install must explain the bundle-mode switch: {channel_blocked_text}"
    );
    assert!(
        !home.join(".local/bin/chan-app").exists(),
        "{channel_blocked_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("app:chan-app").is_none(),
        "{packages}"
    );

    let local_blocked = run_in(
        &home,
        &home,
        &[
            "install",
            "--local",
            "--root",
            suite_root.to_str().expect("suite root"),
            "--app",
            "local-app",
            "--yes",
        ],
    );
    let local_blocked_text = text(&local_blocked);
    assert!(!local_blocked.status.success(), "{local_blocked_text}");
    assert!(
        local_blocked_text.contains("uninstall --bundle"),
        "{local_blocked_text}"
    );
    assert!(
        !home.join(".local/bin/local-app").exists(),
        "{local_blocked_text}"
    );

    let off = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    assert!(off.status.success(), "{}", text(&off));
    assert!(
        !read_json(&home.join(".warp/bundle-install.json"))["bundle"].is_null(),
        "the bundle source stays recorded while the bundle remains installed"
    );
    let local_blocked_still = run_in(
        &home,
        &suite_root,
        &["packages", "on", "app:local-app", "--source", "local-build"],
    );
    let local_blocked_still_text = text(&local_blocked_still);
    assert!(
        !local_blocked_still.status.success(),
        "{local_blocked_still_text}"
    );
    assert!(
        local_blocked_still_text.contains("combined suite bundle")
            && local_blocked_still_text.contains("uninstall --bundle"),
        "an installed bundle with no app records still owns the app mode: {local_blocked_still_text}"
    );
    assert!(
        !home.join(".local/bin/local-app").exists(),
        "{local_blocked_still_text}"
    );

    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    assert!(uninstall.status.success(), "{}", text(&uninstall));

    let channel = run_in(
        &home,
        &home,
        &["packages", "on", "app:chan-app", "--source", "channel"],
    );
    assert!(channel.status.success(), "{}", text(&channel));
    assert!(home.join(".local/bin/chan-app").is_file());

    let bundle_blocked = install_bundle(&home, &bundle);
    let bundle_blocked_text = text(&bundle_blocked);
    assert!(!bundle_blocked.status.success(), "{bundle_blocked_text}");
    assert!(
        bundle_blocked_text.contains("uninstall --app") && bundle_blocked_text.contains("chan-app"),
        "installing a bundle over channel/local apps must explain the switch: {bundle_blocked_text}"
    );
    assert!(
        home.join(".local/bin/chan-app").is_file(),
        "a refused bundle install must not remove the channel app: {bundle_blocked_text}"
    );
    assert!(
        !home.join(".warp/bundle-install.json").exists(),
        "{bundle_blocked_text}"
    );

    let off_channel = run_in(&home, &home, &["packages", "off", "app:chan-app"]);
    assert!(off_channel.status.success(), "{}", text(&off_channel));
    let retried = install_bundle(&home, &bundle);
    assert!(retried.status.success(), "{}", text(&retried));
}

#[cfg(unix)]
#[test]
fn legacy_channel_state_migrates_and_existing_commands_keep_the_registry_in_sync() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();
    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("local-app", "Local App", "0.2.0")],
        &[("local-app", "0.2.0")],
    );
    let payload = suite_root
        .join("dist")
        .join(platform)
        .join("local-app")
        .join(payload_name("local-app", "0.2.0"));

    let (chan_exe, chan_desktop, chan_files) = legacy_installed_files(&home, "chan-legacy");
    let (local_exe, local_desktop, local_files) = legacy_installed_files(&home, "local-app");
    write_apps_registry(
        &home,
        json!({
            "chan-legacy": chan_exe,
            "local-app": local_exe,
        }),
    );
    write_channel_state(
        &home,
        json!({
            "chan-legacy": channel_state_app("team", platform, "0.6.0", &chan_exe, &chan_files, "installed", "tar.gz"),
            "local-app": channel_state_app("local", platform, "0.2.0", &local_exe, &local_files, "local", "dir"),
        }),
    );

    let list = run_in(&home, &suite_root, &["packages", "list", "--installed"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    let chan_line = line_for(&list_text, "app:chan-legacy");
    assert!(chan_line.starts_with("installed"), "{chan_line}");
    assert!(chan_line.contains("sources=channel:team"), "{chan_line}");
    let local_line = line_for(&list_text, "app:local-app");
    assert!(local_line.starts_with("installed"), "{local_line}");
    assert!(
        local_line.contains(&format!(
            "sources=local-build:{}",
            canonical(&payload).display()
        )),
        "{local_line}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "listing legacy installs must not write the package registry"
    );

    let on = run_in(&home, &suite_root, &["packages", "on", "app:chan-legacy"]);
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(on_text.contains("already installed"), "{on_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:chan-legacy"]["source"]["kind"], "channel",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:chan-legacy"]["source"]["channel"], "team",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["kind"], "local-build",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["payload_root"],
        json!(canonical(&payload)),
        "{packages}"
    );
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let repeat = run_in(&home, &suite_root, &["packages", "on", "app:chan-legacy"]);
    assert!(repeat.status.success(), "{}", text(&repeat));
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after repeat"),
        packages_before,
        "legacy migration must be idempotent"
    );

    let uninstall = run_in(
        &home,
        &suite_root,
        &["uninstall", "--app", "local-app", "--yes"],
    );
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(!local_exe.exists(), "{uninstall_text}");
    assert!(!local_desktop.exists(), "{uninstall_text}");
    assert!(chan_exe.is_file(), "{uninstall_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("app:local-app").is_none(),
        "existing uninstall must remove the package record: {packages}"
    );
    assert_eq!(
        packages["packages"]["app:chan-legacy"]["installed"], true,
        "{packages}"
    );
    assert_eq!(
        packages["local_sources"]["app:local-app"]["kind"], "local-build",
        "the known local source must survive uninstall: {packages}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert!(apps["apps"].get("local-app").is_none(), "{apps}");
    assert_eq!(apps["apps"]["chan-legacy"], json!(chan_exe), "{apps}");
    let state = read_json(&home.join(".warp/channel-state.json"));
    assert!(state["apps"].get("local-app").is_none(), "{state}");
    assert!(state["apps"].get("chan-legacy").is_some(), "{state}");

    let off = run_in(&home, &suite_root, &["packages", "off", "app:chan-legacy"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!chan_exe.exists(), "{off_text}");
    assert!(!chan_desktop.exists(), "{off_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages map")
            .is_empty(),
        "{packages}"
    );
    assert!(
        read_json(&home.join(".warp/channel-state.json"))["apps"]
            .get("chan-legacy")
            .is_none()
    );
    assert!(
        read_json(&home.join(".warp/apps.json"))["apps"]
            .get("chan-legacy")
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn existing_install_local_and_uninstall_sync_the_package_registry() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();
    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("local-app", "Local App", "0.2.0")],
        &[("local-app", "0.2.0")],
    );
    let payload = suite_root
        .join("dist")
        .join(platform)
        .join("local-app")
        .join(payload_name("local-app", "0.2.0"));

    let install = run_in(
        &home,
        &home,
        &[
            "install",
            "--local",
            "--root",
            suite_root.to_str().expect("suite root"),
            "--app",
            "local-app",
            "--yes",
        ],
    );
    let install_text = text(&install);
    assert!(install.status.success(), "{install_text}");
    assert!(
        home.join(".local/bin/local-app").is_file(),
        "{install_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["kind"], "local-build",
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:local-app"]["source"]["payload_root"],
        json!(canonical(&payload)),
        "{packages}"
    );
    let list = run_in(&home, &home, &["packages", "list", "--installed"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    assert!(
        line_for(&list_text, "app:local-app").starts_with("installed"),
        "{list_text}"
    );

    let uninstall = run_in(&home, &home, &["uninstall", "--all", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(
        !home.join(".local/bin/local-app").exists(),
        "{uninstall_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages map")
            .is_empty(),
        "uninstall --all must clear the package record: {packages}"
    );
    assert!(
        read_json(&home.join(".warp/channel-state.json"))["apps"]
            .as_object()
            .expect("channel apps")
            .is_empty()
    );
}

#[cfg(unix)]
#[test]
fn packages_off_refuses_out_of_root_and_mismatched_records_without_deleting() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();

    // A channel/local record that names a file outside the installer roots.
    let outside = home.join("outside.txt");
    write_file(&outside, "do not delete");
    let mut evil = package_record("app:evil", "Evil", "1.0.0", source_channel("team"), &[]);
    evil["files"] = json!([outside]);
    evil["executable"] = json!(outside);
    write_registry(&home, [("app:evil".to_string(), evil)], []);
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let refused = run_in(&home, &home, &["packages", "off", "app:evil"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("installer roots"),
        "an out-of-root file must be refused: {refused_text}"
    );
    assert!(outside.is_file(), "an out-of-root file must not be deleted");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before,
        "a refused removal must not change the registry"
    );

    // A suite record whose bundle source is not the installed bundle.
    let bundle_a = write_installable_bundle(
        &tmp.path().join("bundle-a"),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    let bundle_b = tmp.path().join("missing-bundle-b");
    let notes_bin = home.join(".local/bin/warp-notes");
    let notes_desktop = home.join(".local/share/applications/warp-notes.desktop");
    write_file(&notes_bin, "app");
    set_executable(&notes_bin);
    write_file(
        &notes_desktop,
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
    );
    let files = vec![notes_desktop.clone(), notes_bin.clone()];
    write_json(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": platform,
            "files": [],
            "apps": {},
            "packages": ["app:warp-notes"],
            "bundle": canonical(&bundle_a),
        }),
    );
    let mut mismatched = package_record(
        "app:warp-notes",
        "Warp Notes",
        "0.1.71",
        source_suite(&bundle_b),
        &[],
    );
    mismatched["files"] = json!(files);
    mismatched["executable"] = json!(notes_bin);
    write_registry(&home, [("app:warp-notes".to_string(), mismatched)], []);
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/bundle-install.json")).expect("state before");
    let refused = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("does not match the installed bundle"),
        "a record from another bundle must be refused: {refused_text}"
    );
    assert!(
        notes_bin.is_file(),
        "mismatched records must not delete files"
    );
    assert!(
        notes_desktop.is_file(),
        "mismatched records must not delete files"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/bundle-install.json")).expect("state after refusal"),
        state_before
    );

    // A suite record with an out-of-root file and a missing bundle directory.
    let missing_bundle = tmp.path().join("missing-bundle");
    write_json(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": platform,
            "files": [],
            "apps": {},
            "packages": ["app:warp-notes"],
            "bundle": missing_bundle,
        }),
    );
    let mut evil_suite = package_record(
        "app:warp-notes",
        "Warp Notes",
        "0.1.71",
        source_suite(&missing_bundle),
        &[],
    );
    evil_suite["files"] = json!([outside]);
    evil_suite["executable"] = serde_json::Value::Null;
    write_registry(&home, [("app:warp-notes".to_string(), evil_suite)], []);
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let refused = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(refused_text.contains("installer roots"), "{refused_text}");
    assert!(outside.is_file(), "an out-of-root file must not be deleted");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );

    // A channel-state entry that disagrees with the package record.
    let channel_exe = home.join(".local/bin/chan-mismatch");
    let channel_desktop = home.join(".local/share/applications/chan-mismatch.desktop");
    write_file(&channel_exe, "app");
    let mut permissions = fs::metadata(&channel_exe).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&channel_exe, permissions).expect("chmod");
    write_file(
        &channel_desktop,
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/chan-mismatch\n",
    );
    let _ = fs::remove_file(home.join(".warp/bundle-install.json"));
    write_channel_state(
        &home,
        json!({
            "chan-mismatch": channel_state_app(
                "team",
                platform,
                "1.0.0",
                &channel_exe,
                std::slice::from_ref(&channel_exe),
                "installed",
                "tar.gz",
            ),
        }),
    );
    let mut mismatch_record = package_record(
        "app:chan-mismatch",
        "Channel Mismatch",
        "1.0.0",
        source_channel("team"),
        &[],
    );
    mismatch_record["files"] = json!([channel_desktop, channel_exe]);
    mismatch_record["executable"] = json!(channel_exe);
    write_registry(
        &home,
        [("app:chan-mismatch".to_string(), mismatch_record)],
        [],
    );
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let refused = run_in(&home, &home, &["packages", "off", "app:chan-mismatch"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("does not match") || refused_text.contains("disagrees"),
        "a record that disagrees with channel state must be refused: {refused_text}"
    );
    assert!(
        channel_exe.is_file(),
        "mismatched state must not delete files"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after refusal"),
        state_before
    );
}

#[cfg(target_os = "linux")]
#[test]
fn packages_on_and_off_ask_before_closing_running_apps() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let suite_root = tmp.path().join("warp-suite");
    let app_dir = suite_root.join("apps/warp-demo-cli");
    write_file(
        &suite_root.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = []\n",
    );
    write_file(
        &suite_root.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n\n[apps.warp-demo-cli]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
    );
    write_file(
        &app_dir.join("app.toml"),
        "[app]\npackage = \"warp-demo-cli\"\ndisplay_name = \"Warp Demo CLI\"\n",
    );
    write_file(&app_dir.join("version.toml"), "version = \"0.1.0\"\n");
    let payload = suite_root.join("dist/linux-x64/warp-demo-cli/warp-demo-cli-0.1.0-linux");
    fs::create_dir_all(payload.join("bin")).expect("mkdir payload bin");
    fs::copy("/bin/sleep", payload.join("bin/warp-demo-cli")).expect("copy sleep");
    let mut permissions = fs::metadata(payload.join("bin/warp-demo-cli"))
        .expect("metadata")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(payload.join("bin/warp-demo-cli"), permissions).expect("chmod");

    let target = home.join(".local/bin/warp-demo-cli");
    fs::create_dir_all(target.parent().expect("bin parent")).expect("mkdir bin");
    fs::copy("/bin/sleep", &target).expect("copy running target");
    let mut permissions = fs::metadata(&target).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&target, permissions).expect("chmod");
    let before = fs::read(&target).expect("read target before");
    let mut first = spawn_sleep(&target);
    wait_for_process(&target, first.id());

    let declined = run_in(
        &home,
        &suite_root,
        &[
            "packages",
            "on",
            "app:warp-demo-cli",
            "--source",
            "local-build",
        ],
    );
    let declined_text = text(&declined);
    assert!(!declined.status.success(), "{declined_text}");
    assert!(declined_text.contains("running"), "{declined_text}");
    assert!(declined_text.contains("--yes"), "{declined_text}");
    assert_eq!(
        fs::read(&target).expect("read target after decline"),
        before,
        "a declined install must not replace the running file"
    );
    assert!(
        fs::read_link(format!("/proc/{}/exe", first.id())).is_ok(),
        "a declined install must leave the process running"
    );
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "a declined install must not write state"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "a declined install must not write the package registry"
    );

    let approved = run_in(
        &home,
        &suite_root,
        &[
            "packages",
            "on",
            "app:warp-demo-cli",
            "--source",
            "local-build",
            "--yes",
        ],
    );
    let approved_text = text(&approved);
    assert!(approved.status.success(), "{approved_text}");
    assert!(
        fs::read_link(format!("/proc/{}/exe", first.id())).is_err(),
        "the approved install must close the running process"
    );
    let _ = first.wait();
    assert!(target.is_file(), "{approved_text}");

    let mut second = spawn_sleep(&target);
    wait_for_process(&target, second.id());
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let declined_off = run_in(&home, &home, &["packages", "off", "app:warp-demo-cli"]);
    let declined_off_text = text(&declined_off);
    assert!(!declined_off.status.success(), "{declined_off_text}");
    assert!(declined_off_text.contains("running"), "{declined_off_text}");
    assert!(declined_off_text.contains("--yes"), "{declined_off_text}");
    assert!(target.is_file(), "a declined off must keep the files");
    assert!(
        fs::read_link(format!("/proc/{}/exe", second.id())).is_ok(),
        "a declined off must leave the process running"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after declined off"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after declined off"),
        state_before
    );

    let approved_off = run_in(
        &home,
        &home,
        &["packages", "off", "app:warp-demo-cli", "--yes"],
    );
    let approved_off_text = text(&approved_off);
    assert!(approved_off.status.success(), "{approved_off_text}");
    assert!(!target.exists(), "{approved_off_text}");
    assert!(
        fs::read_link(format!("/proc/{}/exe", second.id())).is_err(),
        "the approved off must close the running process"
    );
    let _ = second.wait();
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("app:warp-demo-cli").is_none(),
        "{packages}"
    );
    assert!(
        read_json(&home.join(".warp/channel-state.json"))["apps"]
            .get("warp-demo-cli")
            .is_none()
    );
}

#[test]
fn packages_toggle_reports_invalid_options_and_unknown_packages() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    fs::create_dir_all(home).expect("mkdir home");

    let invalid_id = run(home, &["packages", "on", "warp-notes"]);
    let invalid_text = text(&invalid_id);
    assert!(!invalid_id.status.success(), "{invalid_text}");
    assert!(
        invalid_text.contains("invalid package id"),
        "{invalid_text}"
    );
    assert!(invalid_text.contains("warp-installer:"), "{invalid_text}");

    let missing_id = run(home, &["packages", "on"]);
    let missing_text = text(&missing_id);
    assert!(!missing_id.status.success(), "{missing_text}");
    assert!(
        missing_text.contains("packages on needs a package id"),
        "{missing_text}"
    );

    let bad_source = run(
        home,
        &["packages", "on", "app:warp-notes", "--source", "git"],
    );
    let bad_source_text = text(&bad_source);
    assert!(!bad_source.status.success(), "{bad_source_text}");
    assert!(
        bad_source_text.contains("unknown source `git`"),
        "{bad_source_text}"
    );

    let plugin_source = run(
        home,
        &[
            "packages",
            "on",
            "plugin:focus-timer",
            "--source",
            "local-build",
        ],
    );
    let plugin_source_text = text(&plugin_source);
    assert!(!plugin_source.status.success(), "{plugin_source_text}");
    assert!(
        plugin_source_text.contains("local-build"),
        "{plugin_source_text}"
    );

    let plugin_on = run(home, &["packages", "on", "plugin:focus-timer"]);
    let plugin_on_text = text(&plugin_on);
    assert!(!plugin_on.status.success(), "{plugin_on_text}");
    assert!(
        plugin_on_text.contains("plugin:focus-timer") && plugin_on_text.contains("not available"),
        "an unknown plugin must fail cleanly: {plugin_on_text}"
    );
    let plugin_off = run(home, &["packages", "off", "plugin:focus-timer"]);
    let plugin_off_text = text(&plugin_off);
    assert!(plugin_off.status.success(), "{plugin_off_text}");
    assert!(
        plugin_off_text.contains("already off"),
        "an uninstalled plugin is already off: {plugin_off_text}"
    );
    assert!(
        !home.join(".warp").exists(),
        "rejected or idempotent plugin commands must not create state"
    );

    let bad_off_option = run(
        home,
        &["packages", "off", "app:warp-notes", "--source", "channel"],
    );
    let bad_off_text = text(&bad_off_option);
    assert!(!bad_off_option.status.success(), "{bad_off_text}");
    assert!(
        bad_off_text.contains("unknown option `--source` for packages off"),
        "{bad_off_text}"
    );

    let unknown_sub = run(home, &["packages", "frobnicate"]);
    let unknown_text = text(&unknown_sub);
    assert!(!unknown_sub.status.success(), "{unknown_text}");
    assert!(
        unknown_text.contains("unknown packages command `frobnicate`"),
        "{unknown_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_suite_off_keeps_a_file_shared_with_an_unowned_bundle_destination() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    // `icons/collide.png` and `share/icons/collide.png` map to the same
    // installed file. Only the first is owned by the package; the second is a
    // shared bundle file that must survive removing the package.
    write_file(&bundle.join("icons/collide.png"), "package icon");
    write_file(&bundle.join("share/icons/collide.png"), "shared icon");
    let index_path = bundle.join("package-index.json");
    let mut index = read_json(&index_path);
    index["packages"][0]["files"]
        .as_array_mut()
        .expect("package files")
        .push(json!("icons/collide.png"));
    write_json(&index_path, &index);

    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));
    let collide = home.join(".local/share/icons/collide.png");
    assert!(collide.is_file(), "{}", text(&install));
    let packages = read_json(&home.join(".warp/packages.json"));
    let owned: Vec<String> = packages["packages"]["app:warp-notes"]["files"]
        .as_array()
        .expect("record files")
        .iter()
        .map(|file| file.as_str().expect("file").to_string())
        .collect();
    assert!(
        owned.contains(&collide.to_string_lossy().into_owned()),
        "the record owns the mapped destination: {packages}"
    );

    let off = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(
        collide.is_file(),
        "a destination shared with an unowned bundle file must not be removed: {off_text}"
    );
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "the package's other files must still be removed: {off_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_on_rolls_back_dependency_files_and_registries_when_a_later_install_fails() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[
            ChannelApp {
                id: "dep-app",
                name: "Dependency App",
                version: "0.1.0",
                requires: &[],
            },
            ChannelApp {
                id: "main-app",
                name: "Main App",
                version: "0.2.0",
                requires: &["app:dep-app"],
            },
        ],
    );
    // The manifest lists a binary the artifact does not contain. Preparation
    // succeeds; the install loop installs the dependency first and must roll
    // everything back when the package itself fails.
    let seed = tmp.path().join("team-seed");
    let mut manifest = read_json(&seed.join("manifest.json"));
    manifest["apps"]["main-app"][host_platform()]["bins"] = json!(["main-app", "missing-bin"]);
    write_json(&seed.join("manifest.json"), &manifest);
    git(&seed, &["add", "-A"]);
    git(
        &seed,
        &[
            "commit",
            "--quiet",
            "-m",
            "list a missing binary in the package payload",
        ],
    );
    git(&seed, &["push", "--quiet", "origin", "main"]);
    write_channels(&home, Some("team"), &[("team", &origin)]);

    fs::create_dir_all(home.join(".warp")).expect("mkdir warp");
    write_apps_registry(&home, json!({"keep": home.join(".local/bin/keep")}));
    write_channel_state(&home, json!({}));
    write_json(
        &home.join(".warp/packages.json"),
        &json!({
            "schema_version": 1,
            "packages": {},
            "local_sources": {},
        }),
    );
    let apps_path = home.join(".warp/apps.json");
    let state_path = home.join(".warp/channel-state.json");
    let packages_path = home.join(".warp/packages.json");
    let apps_before = read_json(&apps_path);
    let state_before = fs::read(&state_path).expect("state before");
    let packages_before = fs::read(&packages_path).expect("packages before");
    let user_dep = home.join(".local/bin/dep-app");
    let user_main = home.join(".local/bin/main-app");
    write_file(&user_dep, "user dependency file");
    write_file(&user_main, "user main file");

    let output = run_in(
        &home,
        &home,
        &["packages", "on", "app:main-app", "--source", "channel"],
    );
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(
        rendered.contains("missing-bin"),
        "the install failure must name the missing payload binary: {rendered}"
    );
    assert_eq!(
        fs::read_to_string(&user_dep).expect("pre-existing dependency file"),
        "user dependency file",
        "a rolled-back dependency install must restore the file it replaced: {rendered}"
    );
    assert_eq!(
        fs::read_to_string(&user_main).expect("pre-existing main file"),
        "user main file",
        "a failed install before writing must not delete a pre-existing planned destination: {rendered}"
    );
    for file in [
        home.join(".local/share/applications/dep-app.desktop"),
        home.join(".local/share/applications/main-app.desktop"),
    ] {
        assert!(
            !file.exists(),
            "a rolled-back install must not leave {}: {rendered}",
            file.display()
        );
    }
    assert_eq!(
        read_json(&apps_path),
        apps_before,
        "the app registry must be restored to its previous entries: {rendered}"
    );
    assert_eq!(
        fs::read(&state_path).expect("state after"),
        state_before,
        "the channel state must not change on a failed install: {rendered}"
    );
    assert_eq!(
        fs::read(&packages_path).expect("packages after"),
        packages_before,
        "the package registry must not change on a failed install: {rendered}"
    );
    assert!(
        !home.join(".warp/bundle-install.json").exists(),
        "a channel install failure must not create bundle state: {rendered}"
    );
}

#[cfg(unix)]
#[test]
fn packages_off_and_uninstall_repair_stale_suite_membership_after_a_failed_registry_write() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    let canonical_bundle = canonical(&bundle);
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));

    // Simulate a failed off that saved the new bundle state (membership and
    // apps cleared) before the registry write failed: the registry record and
    // installed files are still there.
    let state_path = home.join(".warp/bundle-install.json");
    let mut state = read_json(&state_path);
    state["packages"] = json!([]);
    state["apps"] = json!({});
    write_json(&state_path, &state);

    let repaired = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let repaired_text = text(&repaired);
    assert!(repaired.status.success(), "{repaired_text}");
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "{repaired_text}"
    );
    assert!(
        !home
            .join(".local/share/applications/warp-notes.desktop")
            .exists(),
        "{repaired_text}"
    );
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "{repaired_text}"
    );
    assert!(
        read_json(&home.join(".warp/apps.json"))["apps"]
            .get("warp-notes")
            .is_none(),
        "{repaired_text}"
    );
    assert_eq!(
        read_json(&state_path)["bundle"],
        json!(canonical_bundle),
        "the bundle source must stay recorded after a repaired off"
    );

    // Reinstall and leave a stale Suite record while the state has lost its
    // membership again; whole-bundle uninstall must sweep matching records.
    let reinstall = install_bundle(&home, &bundle);
    assert!(reinstall.status.success(), "{}", text(&reinstall));
    let mut stale = read_json(&state_path);
    stale["packages"] = json!([]);
    stale["apps"] = json!({});
    write_json(&state_path, &stale);
    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(!state_path.exists(), "{uninstall_text}");
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "{uninstall_text}"
    );
    assert!(
        !home.join(".local/bin/warp-installer").exists(),
        "{uninstall_text}"
    );
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "uninstall --bundle must sweep stale matching Suite records: {uninstall_text}"
    );
    assert!(
        read_json(&home.join(".warp/apps.json"))["apps"]
            .get("warp-notes")
            .is_none(),
        "uninstall --bundle must remove stale app registry entries: {uninstall_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_suite_dependencies_must_come_from_the_installed_bundle() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();
    let bundle_a = write_bundle(
        &tmp.path().join("bundle-a"),
        vec![json!({
            "id": "app:suite-target",
            "kind": "app",
            "name": "Suite Target",
            "version": "0.1.0",
            "platform": platform,
            "files": [],
            "requires": ["app:suite-dep"],
        })],
    );
    let bundle_b = write_bundle(
        &tmp.path().join("bundle-b"),
        vec![json!({
            "id": "app:suite-dep",
            "kind": "app",
            "name": "Suite Dependency",
            "version": "0.1.0",
            "platform": platform,
            "files": [],
            "requires": [],
        })],
    );
    write_json(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": platform,
            "files": [],
            "apps": {},
            "packages": [],
            "bundle": canonical(&bundle_a),
        }),
    );
    let mut dep = package_record(
        "app:suite-dep",
        "Suite Dependency",
        "0.1.0",
        source_suite(&bundle_b),
        &[],
    );
    dep["installed"] = json!(false);
    write_registry(&home, [("app:suite-dep".to_string(), dep)], []);
    let state_path = home.join(".warp/bundle-install.json");
    let packages_path = home.join(".warp/packages.json");
    let state_before = fs::read(&state_path).expect("state before");
    let packages_before = fs::read(&packages_path).expect("packages before");

    let output = run_in(
        &home,
        &home,
        &["packages", "on", "app:suite-target", "--source", "suite"],
    );
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(
        rendered.contains("app:suite-dep") && rendered.contains("not the installed bundle"),
        "a dependency from another bundle must be refused: {rendered}"
    );
    assert_eq!(
        fs::read(&state_path).expect("state after"),
        state_before,
        "the refused suite install must not change bundle state: {rendered}"
    );
    assert_eq!(
        fs::read(&packages_path).expect("packages after"),
        packages_before,
        "the refused suite install must not change the package registry: {rendered}"
    );
    assert!(
        !home.join(".local/bin/suite-target").exists()
            && !home.join(".local/bin/suite-dep").exists(),
        "the refused suite install must not write files: {rendered}"
    );
}

#[cfg(unix)]
#[test]
fn packages_off_repairs_without_bundle_state_and_unbundle_resolves_validated_records() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));
    let state_path = home.join(".warp/bundle-install.json");
    fs::remove_file(&state_path).expect("remove bundle state");

    // Without bundle-install.json the Suite record is validated against its
    // own source bundle and package index.
    let off = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!home.join(".local/bin/warp-notes").exists(), "{off_text}");
    assert!(
        !home
            .join(".local/share/applications/warp-notes.desktop")
            .exists(),
        "{off_text}"
    );
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "{off_text}"
    );
    assert_eq!(
        read_json(&state_path)["bundle"],
        json!(canonical(&bundle)),
        "repairing off records the bundle source again"
    );

    // uninstall --bundle resolves a missing-state Suite record through its own
    // validated bundle/index and sweeps it.
    let reinstall = install_bundle(&home, &bundle);
    assert!(reinstall.status.success(), "{}", text(&reinstall));
    fs::remove_file(&state_path).expect("remove bundle state again");
    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "{uninstall_text}"
    );
    assert!(
        !home.join(".local/bin/warp-installer").exists(),
        "{uninstall_text}"
    );
    assert!(!state_path.exists(), "{uninstall_text}");
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "uninstall --bundle must sweep the own-validated record: {uninstall_text}"
    );

    // If the record's own bundle/index cannot be validated either, fail
    // clearly instead of leaving the record behind with a success message.
    let reinstall = install_bundle(&home, &bundle);
    assert!(reinstall.status.success(), "{}", text(&reinstall));
    fs::remove_file(&state_path).expect("remove bundle state a third time");
    let parked = tmp.path().join("bundle-parked");
    fs::rename(&bundle, &parked).expect("park bundle");
    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(!uninstall.status.success(), "{uninstall_text}");
    assert!(
        uninstall_text.contains("app:warp-notes") && uninstall_text.contains("packages off"),
        "the failure must name the unresolved record and the repair command: {uninstall_text}"
    );
    assert!(
        home.join(".local/bin/warp-notes").is_file(),
        "a refused whole-bundle uninstall must not delete app files: {uninstall_text}"
    );
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_some(),
        "{uninstall_text}"
    );
    fs::rename(&parked, &bundle).expect("restore bundle");
}

#[cfg(unix)]
#[test]
fn packages_off_and_uninstall_recover_mismatched_bundle_records() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle(
        tmp.path(),
        &[BundleApp {
            id: "warp-notes",
            name: "Warp Notes",
            version: "0.1.71",
            requires: &[],
        }],
    );
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));
    let state_path = home.join(".warp/bundle-install.json");
    let wrong_bundle = tmp.path().join("another-bundle");
    let mut state = read_json(&state_path);
    state["bundle"] = json!(wrong_bundle);
    state["packages"] = json!([]);
    state["apps"] = json!({});
    write_json(&state_path, &state);

    // packages off validates the record against its own source bundle/index
    // even when the bundle state names another bundle and has no membership.
    let off = run_in(&home, &home, &["packages", "off", "app:warp-notes"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!home.join(".local/bin/warp-notes").exists(), "{off_text}");
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "{off_text}"
    );

    let reinstall = install_bundle(&home, &bundle);
    assert!(reinstall.status.success(), "{}", text(&reinstall));
    let mut state = read_json(&state_path);
    state["bundle"] = json!(wrong_bundle);
    state["packages"] = json!([]);
    state["apps"] = json!({});
    write_json(&state_path, &state);
    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "{uninstall_text}"
    );
    assert!(!state_path.exists(), "{uninstall_text}");
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .get("app:warp-notes")
            .is_none(),
        "uninstall --bundle must sweep the own-validated mismatched record: {uninstall_text}"
    );
}

#[cfg(unix)]
#[test]
fn legacy_bundle_reinstall_does_not_read_or_write_a_corrupt_package_registry() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = tmp.path().join("legacy-bundle");
    write_file(&bundle.join("bin/warp-installer"), "helper");
    write_file(&bundle.join("bin/warp-notes"), "app");
    set_executable(&bundle.join("bin/warp-installer"));
    set_executable(&bundle.join("bin/warp-notes"));
    write_file(
        &bundle.join("applications/warp-notes.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
    );
    assert!(
        !bundle.join("package-index.json").exists(),
        "this fixture is an index-less legacy bundle"
    );

    let first = install_bundle(&home, &bundle);
    assert!(first.status.success(), "{}", text(&first));
    let packages_path = home.join(".warp/packages.json");
    assert!(
        !packages_path.exists(),
        "a legacy bundle install must not create the package registry"
    );
    let corrupt = b"{ not a package registry".to_vec();
    fs::write(&packages_path, &corrupt).expect("write corrupt registry");

    let reinstall = install_bundle(&home, &bundle);
    let reinstall_text = text(&reinstall);
    assert!(
        reinstall.status.success(),
        "reinstalling a legacy bundle must not read the package registry: {reinstall_text}"
    );
    assert_eq!(
        fs::read(&packages_path).expect("corrupt registry after"),
        corrupt,
        "reinstalling a legacy bundle must leave the package registry untouched: {reinstall_text}"
    );
    assert!(
        !home.join(".warp/packages.json.lock").exists(),
        "reinstalling a legacy bundle must not create a package registry lock: {reinstall_text}"
    );
    assert!(
        home.join(".local/bin/warp-notes").is_file(),
        "{reinstall_text}"
    );
    assert!(
        home.join(".warp/bundle-install.json").is_file(),
        "{reinstall_text}"
    );

    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(
        uninstall.status.success(),
        "uninstalling a legacy bundle must not read the package registry: {uninstall_text}"
    );
    assert!(
        !home.join(".local/bin/warp-notes").exists(),
        "{uninstall_text}"
    );
    assert!(
        !home.join(".warp/bundle-install.json").exists(),
        "{uninstall_text}"
    );
    assert_eq!(
        fs::read(&packages_path).expect("corrupt registry after uninstall"),
        corrupt,
        "uninstalling a legacy bundle must leave the package registry untouched: {uninstall_text}"
    );
    assert!(
        !home.join(".warp/packages.json.lock").exists(),
        "uninstalling a legacy bundle must not create a package registry lock: {uninstall_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_local_on_cleans_up_a_partial_install_failure() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let suite_root = tmp.path().join("warp-suite");
    write_suite_checkout(
        &suite_root,
        &[("partial-app", "Partial App", "0.2.0")],
        &[("partial-app", "0.2.0")],
    );
    let payload = suite_root
        .join("dist")
        .join(host_platform())
        .join("partial-app")
        .join(payload_name("partial-app", "0.2.0"));
    write_file(
        &payload.join("applications/partial-app.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/partial-app\n",
    );
    write_file(&payload.join("LICENSE"), "license");
    // The installer writes the binary first and then fails to create the
    // applications directory because a regular file occupies its path.
    let obstruction = home.join(".local/share/applications");
    write_file(&obstruction, "user file");
    let user_bin = home.join(".local/bin/partial-app");
    write_file(&user_bin, "user binary");

    let output = run_in(
        &home,
        &suite_root,
        &[
            "packages",
            "on",
            "app:partial-app",
            "--source",
            "local-build",
        ],
    );
    let rendered = text(&output);
    assert!(!output.status.success(), "{rendered}");
    assert!(
        rendered.contains("applications"),
        "the failure must name the blocked destination: {rendered}"
    );
    assert_eq!(
        fs::read_to_string(&user_bin).expect("pre-existing binary"),
        "user binary",
        "a partial install must restore a pre-existing file it overwrote: {rendered}"
    );
    assert_eq!(
        fs::read_to_string(&obstruction).expect("obstruction"),
        "user file",
        "the user's obstructing file must not be removed: {rendered}"
    );
    assert!(
        !home.join(".warp/apps.json").exists(),
        "a partial install must not write the app registry: {rendered}"
    );
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "a partial install must not write channel state: {rendered}"
    );
    assert!(
        !home.join(".warp/packages.json").exists(),
        "a partial install must not write the package registry: {rendered}"
    );
}

#[cfg(unix)]
#[test]
fn packages_channel_plugin_on_off_installs_app_dependency_and_tracks_state() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let platform = host_platform();
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
        &[ChannelPlugin {
            id: "pomodoro",
            name: "Pomodoro",
            version: "1.0.0",
            requires: &["app:warp-snapit"],
            executable: None,
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let list = run_in(&home, &home, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    let plugin_line = line_for(&list_text, "plugin:pomodoro");
    assert!(plugin_line.starts_with("not installed"), "{plugin_line}");
    assert!(plugin_line.contains("kind=plugin"), "{plugin_line}");
    assert!(plugin_line.contains("name=\"Pomodoro\""), "{plugin_line}");
    assert!(plugin_line.contains("version=1.0.0"), "{plugin_line}");
    assert!(
        plugin_line.contains("requires=app:warp-snapit"),
        "{plugin_line}"
    );
    assert!(
        plugin_line.contains("sources=channel:team"),
        "{plugin_line}"
    );

    let dry = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:pomodoro", "--dry-run"],
    );
    let dry_text = text(&dry);
    assert!(dry.status.success(), "{dry_text}");
    assert!(dry_text.contains("would install"), "{dry_text}");
    assert!(dry_text.contains("app:warp-snapit"), "{dry_text}");
    assert!(dry_text.contains("plugin:pomodoro"), "{dry_text}");
    assert!(
        dry_text.find("app:warp-snapit").expect("dependency")
            < dry_text.find("plugin:pomodoro").expect("plugin"),
        "dependencies must be planned before the plugin: {dry_text}"
    );
    assert!(!home.join(".warp/packages.json").exists(), "{dry_text}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "{dry_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/pomodoro").exists(),
        "{dry_text}"
    );
    assert!(!home.join(".local/bin/warp-snapit").exists(), "{dry_text}");

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:pomodoro", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(
        on_text.find("app:warp-snapit").expect("dependency")
            < on_text.find("plugin:pomodoro").expect("plugin"),
        "the app dependency must be installed before the plugin: {on_text}"
    );
    let app_bin = home.join(".local/bin/warp-snapit");
    let plugin_dir = home.join(".warp/station/plugins/pomodoro");
    let plugin_json = plugin_dir.join("plugin.json");
    assert!(app_bin.is_file(), "{on_text}");
    assert!(plugin_json.is_file(), "{on_text}");
    assert_eq!(
        read_json(&plugin_json)["requires"],
        json!(["app:warp-snapit"]),
        "{on_text}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(apps["apps"]["warp-snapit"], json!(app_bin), "{apps}");
    assert!(
        !apps["apps"]
            .as_object()
            .expect("apps")
            .contains_key("pomodoro"),
        "a plugin must never be registered as an app: {apps}"
    );

    let packages = read_json(&home.join(".warp/packages.json"));
    let record = &packages["packages"]["plugin:pomodoro"];
    assert_eq!(record["kind"], "plugin", "{packages}");
    assert_eq!(record["installed"], true, "{packages}");
    assert_eq!(record["source"]["kind"], "channel", "{packages}");
    assert_eq!(record["source"]["channel"], "team", "{packages}");
    assert_eq!(record["requires"], json!(["app:warp-snapit"]), "{packages}");
    assert_eq!(record["executable"], Value::Null, "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");
    assert_eq!(record["files"], json!([plugin_json]), "{packages}");
    assert_eq!(
        packages["packages"]["app:warp-snapit"]["source"]["kind"], "channel",
        "{packages}"
    );

    let installed_list = run_in(
        &home,
        &home,
        &["packages", "list", "--installed", "--kind", "plugin"],
    );
    let installed_list_text = text(&installed_list);
    assert!(installed_list.status.success(), "{installed_list_text}");
    let installed_line = line_for(&installed_list_text, "plugin:pomodoro");
    assert!(installed_line.starts_with("installed"), "{installed_line}");
    assert!(
        installed_line.contains("sources=channel:team"),
        "an installed channel plugin must stay listed from its record: {installed_line}"
    );

    let state = read_json(&home.join(".warp/channel-state.json"));
    let plugin_state = &state["plugins"]["pomodoro"];
    assert_eq!(plugin_state["channel"], "team", "{state}");
    assert_eq!(plugin_state["platform"], platform, "{state}");
    assert_eq!(plugin_state["version"], "1.0.0", "{state}");
    assert!(
        plugin_state["digest"]
            .as_str()
            .expect("digest")
            .starts_with("sha256:"),
        "{state}"
    );
    assert_eq!(plugin_state["executable"], Value::Null, "{state}");
    assert_eq!(plugin_state["files"], json!([plugin_json]), "{state}");
    assert!(
        !state["apps"]
            .as_object()
            .expect("apps")
            .contains_key("pomodoro"),
        "channel plugin state must not live in the app state map: {state}"
    );

    // Idempotent on: nothing changes.
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let apps_before = fs::read(home.join(".warp/apps.json")).expect("apps before");
    let again = run_in(&home, &home, &["packages", "on", "plugin:pomodoro"]);
    let again_text = text(&again);
    assert!(again.status.success(), "{again_text}");
    assert!(again_text.contains("already installed"), "{again_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after"),
        state_before
    );
    assert_eq!(
        fs::read(home.join(".warp/apps.json")).expect("apps after"),
        apps_before
    );

    // A plugin can be a dependent too: its app dependency cannot be turned off.
    let refused = run_in(&home, &home, &["packages", "off", "app:warp-snapit"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("required by") && refused_text.contains("plugin:pomodoro"),
        "the plugin dependent must be named: {refused_text}"
    );
    assert!(app_bin.is_file(), "{refused_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after refusal"),
        packages_before
    );

    // User data and unowned extra files survive off; an unowned file keeps the
    // plugin folder.
    let data = home.join(".warp/station/plugin-data/pomodoro/data.txt");
    write_file(&data, "user data");
    let extra = plugin_dir.join("extra.txt");
    write_file(&extra, "unowned file");

    let dry_off = run_in(
        &home,
        &home,
        &["packages", "off", "plugin:pomodoro", "--dry-run"],
    );
    let dry_off_text = text(&dry_off);
    assert!(dry_off.status.success(), "{dry_off_text}");
    assert!(dry_off_text.contains("would remove"), "{dry_off_text}");
    assert!(plugin_json.is_file(), "{dry_off_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after dry off"),
        packages_before
    );

    let off = run_in(&home, &home, &["packages", "off", "plugin:pomodoro"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(off_text.contains("uninstalled"), "{off_text}");
    assert!(off_text.contains("plugin:pomodoro"), "{off_text}");
    assert!(!plugin_json.exists(), "{off_text}");
    assert!(
        extra.is_file(),
        "unowned plugin files must survive off: {off_text}"
    );
    assert!(
        data.is_file(),
        "plugin user data must survive off: {off_text}"
    );
    assert!(
        app_bin.is_file(),
        "removing a plugin must not remove its app dependency: {off_text}"
    );
    let packages_after = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages_after["packages"].get("plugin:pomodoro").is_none(),
        "{packages_after}"
    );
    assert_eq!(
        packages_after["packages"]["app:warp-snapit"]["installed"], true,
        "{packages_after}"
    );
    let state_after = read_json(&home.join(".warp/channel-state.json"));
    assert!(
        state_after["plugins"].get("pomodoro").is_none(),
        "{state_after}"
    );
    assert!(
        state_after["apps"].get("warp-snapit").is_some(),
        "{state_after}"
    );

    // Already off is idempotent and changes nothing.
    let off_before = fs::read(home.join(".warp/packages.json")).expect("packages before repeat");
    let repeat = run_in(&home, &home, &["packages", "off", "plugin:pomodoro"]);
    let repeat_text = text(&repeat);
    assert!(repeat.status.success(), "{repeat_text}");
    assert!(repeat_text.contains("already off"), "{repeat_text}");
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after repeat"),
        off_before
    );
}

#[cfg(unix)]
#[test]
fn packages_channel_standalone_plugin_installs_and_removes_its_executable() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "demo",
            name: "Demo Plugin",
            version: "0.4.0",
            requires: &[],
            executable: Some("bin/demo"),
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:demo", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(on_text.contains("installed"), "{on_text}");
    let plugin_dir = home.join(".warp/station/plugins/demo");
    let plugin_json = plugin_dir.join("plugin.json");
    let executable = plugin_dir.join("bin/demo");
    let asset = plugin_dir.join("share/plugin.txt");
    assert!(plugin_json.is_file(), "{on_text}");
    assert!(executable.is_file(), "{on_text}");
    assert!(asset.is_file(), "{on_text}");
    assert_ne!(
        fs::metadata(&executable)
            .expect("stat executable")
            .permissions()
            .mode()
            & 0o111,
        0,
        "the installed plugin executable keeps its execute bit"
    );
    assert!(
        !home.join(".warp/apps.json").exists(),
        "a standalone plugin install must not write the app registry: {on_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    let record = &packages["packages"]["plugin:demo"];
    assert_eq!(record["executable"], json!(executable), "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");
    let owned: Vec<String> = record["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file.as_str().expect("file").to_string())
        .collect();
    for file in [&plugin_json, &executable, &asset] {
        assert!(
            owned.contains(&file.to_string_lossy().into_owned()),
            "record must own {}: {packages}",
            file.display()
        );
    }

    // User data outside the package folder and unowned extra files are kept.
    let data = home.join(".warp/station/plugin-data/demo/data.txt");
    write_file(&data, "user data");
    let extra = plugin_dir.join("extra.txt");
    write_file(&extra, "unowned file");
    let off = run_in(&home, &home, &["packages", "off", "plugin:demo"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!plugin_json.exists(), "{off_text}");
    assert!(!executable.exists(), "{off_text}");
    assert!(!asset.exists(), "{off_text}");
    assert!(extra.is_file(), "{off_text}");
    assert!(data.is_file(), "{off_text}");

    // Without unowned files, the empty nested plugin directory is pruned.
    let reinstall = run_in(&home, &home, &["packages", "on", "plugin:demo"]);
    assert!(reinstall.status.success(), "{}", text(&reinstall));
    fs::remove_file(&extra).expect("remove extra file");
    let off_clean = run_in(&home, &home, &["packages", "off", "plugin:demo"]);
    let off_clean_text = text(&off_clean);
    assert!(off_clean.status.success(), "{off_clean_text}");
    assert!(
        !plugin_dir.exists(),
        "empty plugin directories must be pruned: {off_clean_text}"
    );
    assert!(data.is_file(), "plugin data stays: {off_clean_text}");
    let state = read_json(&home.join(".warp/channel-state.json"));
    assert!(
        state.get("plugins").is_none() || state["plugins"].as_object().is_some_and(Map::is_empty),
        "the removed plugin leaves no channel plugin state: {state}"
    );
}

#[cfg(unix)]
#[test]
fn packages_suite_plugin_on_off_keeps_the_app_registry_plugin_free() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle_with_plugins(
        tmp.path(),
        &[BundleApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
        &[
            BundlePlugin {
                id: "pomodoro",
                name: "Pomodoro",
                version: "1.0.0",
                requires: &["app:warp-snapit"],
                executable: None,
            },
            BundlePlugin {
                id: "warp-notes",
                name: "Warp Notes Plugin",
                version: "0.4.0",
                requires: &[],
                executable: Some("bin/warp-notes"),
            },
        ],
    );
    let canonical_bundle = canonical(&bundle);
    write_json(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": host_platform(),
            "files": [],
            "apps": {},
            "packages": [],
            "bundle": canonical_bundle,
        }),
    );

    // A plugin whose executable name collides with a suite app is installed as
    // a plugin and never registered in apps.json.
    let on_plugin = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:warp-notes", "--source", "suite"],
    );
    let on_plugin_text = text(&on_plugin);
    assert!(on_plugin.status.success(), "{on_plugin_text}");
    let notes_dir = home.join(".warp/station/plugins/warp-notes");
    let notes_exe = notes_dir.join("bin/warp-notes");
    assert!(notes_dir.join("plugin.json").is_file(), "{on_plugin_text}");
    assert!(notes_exe.is_file(), "{on_plugin_text}");
    assert!(
        !home.join(".warp/apps.json").exists(),
        "a plugin executable must not be registered as a suite app: {on_plugin_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    let record = &packages["packages"]["plugin:warp-notes"];
    assert_eq!(record["kind"], "plugin", "{packages}");
    assert_eq!(record["source"]["kind"], "suite", "{packages}");
    assert_eq!(
        record["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    assert_eq!(record["executable"], json!(notes_exe), "{packages}");
    assert_eq!(record["install_dir"], json!(notes_dir), "{packages}");
    let state = read_json(&home.join(".warp/bundle-install.json"));
    assert_eq!(state["packages"], json!(["plugin:warp-notes"]), "{state}");

    let off_plugin = run_in(&home, &home, &["packages", "off", "plugin:warp-notes"]);
    let off_plugin_text = text(&off_plugin);
    assert!(off_plugin.status.success(), "{off_plugin_text}");
    assert!(!notes_dir.exists(), "{off_plugin_text}");
    assert!(
        !home.join(".warp/apps.json").exists(),
        "removing the plugin must not touch the app registry: {off_plugin_text}"
    );
    let state = read_json(&home.join(".warp/bundle-install.json"));
    assert_eq!(state["packages"], json!([]), "{state}");
    assert_eq!(state["bundle"], json!(canonical_bundle), "{state}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:warp-notes").is_none(),
        "{packages}"
    );

    // Turning on the dependent plugin installs its app dependency first from
    // the same bundle and keeps the plugin out of apps.json.
    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:pomodoro", "--source", "suite"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(
        on_text.find("app:warp-snapit").expect("dependency")
            < on_text.find("plugin:pomodoro").expect("plugin"),
        "the suite app dependency must be installed first: {on_text}"
    );
    let app_bin = home.join(".local/bin/warp-snapit");
    let plugin_dir = home.join(".warp/station/plugins/pomodoro");
    assert!(app_bin.is_file(), "{on_text}");
    assert!(plugin_dir.join("plugin.json").is_file(), "{on_text}");
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(apps["apps"]["warp-snapit"], json!(app_bin), "{apps}");
    assert!(
        !apps["apps"]
            .as_object()
            .expect("apps")
            .contains_key("pomodoro"),
        "{apps}"
    );
    let state = read_json(&home.join(".warp/bundle-install.json"));
    assert_eq!(
        state["packages"],
        json!(["app:warp-snapit", "plugin:pomodoro"]),
        "{state}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["plugin:pomodoro"]["install_dir"],
        json!(plugin_dir),
        "{packages}"
    );

    let off = run_in(&home, &home, &["packages", "off", "plugin:pomodoro"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!plugin_dir.exists(), "{off_text}");
    assert!(
        app_bin.is_file(),
        "removing the plugin must not remove its suite app dependency: {off_text}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(apps["apps"]["warp-snapit"], json!(app_bin), "{apps}");
    let state = read_json(&home.join(".warp/bundle-install.json"));
    assert_eq!(state["packages"], json!(["app:warp-snapit"]), "{state}");
}

#[cfg(unix)]
#[test]
fn packages_local_plugin_on_off_reinstalls_and_preserves_source_and_data() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let local_dir = tmp.path().join("plugins/focus-timer");
    let manifest = plugin_manifest(
        "focus-timer",
        "Focus Timer",
        "1.0.0",
        &["app:warp-snapit"],
        Some("bin/focus-timer"),
    );
    write_plugin_package(&local_dir, &manifest, Some("bin/focus-timer"));
    let origin = publish_channel(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    write_registry(
        &home,
        [],
        [(
            "plugin:focus-timer".to_string(),
            source_local_plugin(&local_dir),
        )],
    );

    let list = run_in(&home, &home, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    let line = line_for(&list_text, "plugin:focus-timer");
    assert!(line.starts_with("not installed"), "{line}");
    assert!(line.contains("name=\"Focus Timer\""), "{line}");
    assert!(line.contains("version=1.0.0"), "{line}");
    assert!(line.contains("requires=app:warp-snapit"), "{line}");
    assert!(
        line.contains(&format!(
            "sources=local-plugin:{}",
            canonical(&local_dir).display()
        )),
        "{line}"
    );

    let on = run_in(&home, &home, &["packages", "on", "plugin:focus-timer"]);
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    let plugin_dir = home.join(".warp/station/plugins/focus-timer");
    let plugin_json = plugin_dir.join("plugin.json");
    let executable = plugin_dir.join("bin/focus-timer");
    let asset = plugin_dir.join("share/plugin.txt");
    assert!(plugin_json.is_file(), "{on_text}");
    assert!(executable.is_file(), "{on_text}");
    assert!(asset.is_file(), "{on_text}");
    assert!(
        home.join(".local/bin/warp-snapit").is_file(),
        "the app dependency is installed from its unique available source: {on_text}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(
        apps["apps"]["warp-snapit"],
        json!(home.join(".local/bin/warp-snapit")),
        "{apps}"
    );
    assert!(
        !apps["apps"]
            .as_object()
            .expect("apps")
            .contains_key("focus-timer"),
        "{apps}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    let record = &packages["packages"]["plugin:focus-timer"];
    assert_eq!(record["source"]["kind"], "local-plugin", "{packages}");
    assert_eq!(
        record["source"]["folder"],
        json!(canonical(&local_dir)),
        "{packages}"
    );
    assert_eq!(record["executable"], json!(executable), "{packages}");
    assert_eq!(
        packages["packages"]["app:warp-snapit"]["source"]["kind"], "channel",
        "{packages}"
    );

    let data = home.join(".warp/station/plugin-data/focus-timer/data.txt");
    write_file(&data, "user data");
    let extra = plugin_dir.join("extra.txt");
    write_file(&extra, "unowned file");
    let off = run_in(&home, &home, &["packages", "off", "plugin:focus-timer"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!plugin_json.exists(), "{off_text}");
    assert!(!executable.exists(), "{off_text}");
    assert!(extra.is_file(), "{off_text}");
    assert!(data.is_file(), "{off_text}");
    assert!(
        home.join(".local/bin/warp-snapit").is_file(),
        "the dependency stays when the plugin is removed: {off_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:focus-timer").is_none(),
        "{packages}"
    );
    assert_eq!(
        packages["local_sources"]["plugin:focus-timer"]["kind"], "local-plugin",
        "the known local source must survive off: {packages}"
    );
    assert_eq!(
        packages["local_sources"]["plugin:focus-timer"]["folder"],
        json!(canonical(&local_dir)),
        "{packages}"
    );

    // Reinstall from the recorded source folder even after removing the extra
    // unowned file and running outside any suite checkout.
    fs::remove_file(&extra).expect("remove extra file");
    let again = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:focus-timer",
            "--source",
            "local-plugin",
        ],
    );
    let again_text = text(&again);
    assert!(again.status.success(), "{again_text}");
    assert!(plugin_json.is_file(), "{again_text}");
    assert!(executable.is_file(), "{again_text}");
    assert!(asset.is_file(), "{again_text}");

    // Off still works when the source folder is gone and prunes the empty
    // package folder, while keeping the known source record.
    let parked = tmp.path().join("focus-timer-parked");
    fs::rename(&local_dir, &parked).expect("move local plugin folder away");
    let off_missing = run_in(&home, &home, &["packages", "off", "plugin:focus-timer"]);
    let off_missing_text = text(&off_missing);
    assert!(off_missing.status.success(), "{off_missing_text}");
    assert!(!plugin_dir.exists(), "{off_missing_text}");
    assert!(data.is_file(), "{off_missing_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:focus-timer").is_none(),
        "{packages}"
    );
    assert_eq!(
        packages["local_sources"]["plugin:focus-timer"]["folder"],
        json!(canonical(&local_dir)),
        "{packages}"
    );

    let missing = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:focus-timer",
            "--source",
            "local-plugin",
        ],
    );
    let missing_text = text(&missing);
    assert!(!missing.status.success(), "{missing_text}");
    assert!(
        missing_text.contains("does not exist") && missing_text.contains("source folder"),
        "a missing local plugin source must fail clearly: {missing_text}"
    );
    assert!(!plugin_dir.exists(), "{missing_text}");
    assert!(
        !read_json(&home.join(".warp/packages.json"))["packages"]
            .as_object()
            .expect("packages")
            .contains_key("plugin:focus-timer"),
        "a failed local reinstall must not create an installed record"
    );
}

#[cfg(unix)]
#[test]
fn packages_local_plugin_sources_require_the_manifest_contract_and_reserved_ids() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");

    // A manifest with neither an executable nor requirements is invalid.
    let bad_dir = tmp.path().join("plugins/bad");
    write_file(
        &bad_dir.join("plugin.json"),
        &json!({
            "schema_version": 1,
            "id": "bad",
            "name": "Bad Plugin",
            "version": "1.0.0",
            "requires": [],
        })
        .to_string(),
    );
    // A manifest whose id disagrees with the package id is invalid.
    let mismatch_dir = tmp.path().join("plugins/mismatch");
    write_plugin_package(
        &mismatch_dir,
        &plugin_manifest("other", "Other Plugin", "1.0.0", &["app:warp-snapit"], None),
        None,
    );
    write_registry(
        &home,
        [],
        [
            ("plugin:bad".to_string(), source_local_plugin(&bad_dir)),
            (
                "plugin:mismatch".to_string(),
                source_local_plugin(&mismatch_dir),
            ),
        ],
    );
    let registry_before = fs::read(home.join(".warp/packages.json")).expect("registry before");

    let list = run_in(&home, &home, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    let bad_line = line_for(&list_text, "plugin:bad");
    assert!(
        bad_line.contains("(unavailable:")
            && (bad_line.contains("executable") || bad_line.contains("requires")),
        "an invalid local plugin manifest must be reported as unavailable: {bad_line}"
    );
    let mismatch_line = line_for(&list_text, "plugin:mismatch");
    assert!(
        mismatch_line.contains("(unavailable:")
            && mismatch_line.contains("manifest for `plugin:other`"),
        "{mismatch_line}"
    );

    let bad_on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:bad", "--source", "local-plugin"],
    );
    let bad_on_text = text(&bad_on);
    assert!(!bad_on.status.success(), "{bad_on_text}");
    assert!(
        bad_on_text.contains("executable") || bad_on_text.contains("requires"),
        "{bad_on_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/bad").exists(),
        "{bad_on_text}"
    );

    let mismatch_on = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:mismatch",
            "--source",
            "local-plugin",
        ],
    );
    let mismatch_on_text = text(&mismatch_on);
    assert!(!mismatch_on.status.success(), "{mismatch_on_text}");
    assert!(
        mismatch_on_text.contains("manifest for `plugin:other`"),
        "{mismatch_on_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/mismatch").exists(),
        "{mismatch_on_text}"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("registry after failures"),
        registry_before,
        "failed local plugin installs must not change the registry"
    );

    // The first-party `pomodoro` id cannot be a local-plugin package.
    let reserved_dir = tmp.path().join("plugins/pomodoro-local");
    write_plugin_package(
        &reserved_dir,
        &plugin_manifest("pomodoro", "Pomodoro", "1.0.0", &["app:warp-snapit"], None),
        None,
    );
    write_registry(
        &home,
        [],
        [(
            "plugin:pomodoro".to_string(),
            source_local_plugin(&reserved_dir),
        )],
    );
    let reserved_list = run_in(&home, &home, &["packages", "list"]);
    let reserved_list_text = text(&reserved_list);
    assert!(!reserved_list.status.success(), "{reserved_list_text}");
    assert!(
        reserved_list_text.contains("first-party") && reserved_list_text.contains("local-plugin"),
        "a reserved local-plugin pomodoro record must be rejected: {reserved_list_text}"
    );
    let reserved_on = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:pomodoro",
            "--source",
            "local-plugin",
        ],
    );
    let reserved_on_text = text(&reserved_on);
    assert!(!reserved_on.status.success(), "{reserved_on_text}");
    assert!(
        reserved_on_text.contains("first-party") && reserved_on_text.contains("local-plugin"),
        "{reserved_on_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/pomodoro").exists(),
        "{reserved_on_text}"
    );

    // A local folder whose manifest claims the reserved id is rejected too.
    let reserved_other = tmp.path().join("plugins/reserved-other");
    write_plugin_package(
        &reserved_other,
        &plugin_manifest("pomodoro", "Pomodoro", "1.0.0", &["app:warp-snapit"], None),
        None,
    );
    write_registry(
        &home,
        [],
        [(
            "plugin:other".to_string(),
            source_local_plugin(&reserved_other),
        )],
    );
    let reserved_other_on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:other", "--source", "local-plugin"],
    );
    let reserved_other_text = text(&reserved_other_on);
    assert!(!reserved_other_on.status.success(), "{reserved_other_text}");
    assert!(
        reserved_other_text.contains("first-party")
            || reserved_other_text.contains("manifest for `plugin:pomodoro`"),
        "{reserved_other_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/other").exists(),
        "{reserved_other_text}"
    );
}

#[cfg(unix)]
#[test]
fn packages_local_plugin_sources_reject_native_library_manifests() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let native_dir = tmp.path().join("plugins/native-local");
    let library = if cfg!(windows) {
        "lib/native_local.dll"
    } else {
        "lib/libnative_local.so"
    };
    let mut manifest = plugin_manifest("native-local", "Native Local", "1.0.0", &[], None);
    manifest["library"] = json!({platform_key(): library});
    manifest["abi_version"] = json!(1);
    write_plugin_package(&native_dir, &manifest, None);
    write_file(&native_dir.join(library), "native library");
    write_registry(
        &home,
        [],
        [(
            "plugin:native-local".to_string(),
            source_local_plugin(&native_dir),
        )],
    );
    let registry_before = fs::read(home.join(".warp/packages.json")).expect("registry before");

    let list = run_in(&home, &home, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    let line = line_for(&list_text, "plugin:native-local");
    assert!(
        line.contains("(unavailable:") && line.contains("native library"),
        "a native local-plugin source must be reported unavailable: {line}"
    );
    assert!(
        line.contains("channel or suite bundle"),
        "the reason names trusted package sources: {line}"
    );

    let on = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:native-local",
            "--source",
            "local-plugin",
        ],
    );
    let on_text = text(&on);
    assert!(!on.status.success(), "{on_text}");
    assert!(on_text.contains("native library"), "{on_text}");
    assert!(on_text.contains("channel or suite bundle"), "{on_text}");
    assert!(
        !home.join(".warp/station/plugins/native-local").exists(),
        "{on_text}"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("registry after rejection"),
        registry_before,
        "rejecting a native local-plugin source must not change the registry"
    );
}

#[cfg(unix)]
#[test]
fn packages_plugin_dependencies_install_in_order_and_cycles_or_missing_fail_cleanly() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[ChannelApp {
            id: "consumer",
            name: "Consumer App",
            version: "0.1.0",
            requires: &["plugin:base"],
        }],
        &[
            ChannelPlugin {
                id: "base",
                name: "Base Plugin",
                version: "1.0.0",
                requires: &[],
                executable: Some("bin/base"),
            },
            ChannelPlugin {
                id: "top",
                name: "Top Plugin",
                version: "1.0.0",
                requires: &["plugin:base"],
                executable: Some("bin/top"),
            },
            ChannelPlugin {
                id: "cycle-a",
                name: "Cycle A",
                version: "1.0.0",
                requires: &["plugin:cycle-b"],
                executable: Some("bin/cycle-a"),
            },
            ChannelPlugin {
                id: "cycle-b",
                name: "Cycle B",
                version: "1.0.0",
                requires: &["plugin:cycle-a"],
                executable: Some("bin/cycle-b"),
            },
            ChannelPlugin {
                id: "missing-main",
                name: "Missing Main",
                version: "1.0.0",
                requires: &["app:missing-dep"],
                executable: None,
            },
        ],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);

    let cycle = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:cycle-a", "--source", "channel"],
    );
    let cycle_text = text(&cycle);
    assert!(!cycle.status.success(), "{cycle_text}");
    assert!(
        cycle_text.contains("cycle")
            && cycle_text.contains("plugin:cycle-a")
            && cycle_text.contains("plugin:cycle-b"),
        "a plugin dependency cycle must be reported: {cycle_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/cycle-a").exists()
            && !home.join(".warp/station/plugins/cycle-b").exists(),
        "{cycle_text}"
    );
    assert!(!home.join(".warp/packages.json").exists(), "{cycle_text}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "{cycle_text}"
    );

    let missing = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:missing-main",
            "--source",
            "channel",
        ],
    );
    let missing_text = text(&missing);
    assert!(!missing.status.success(), "{missing_text}");
    assert!(
        missing_text.contains("app:missing-dep"),
        "an unavailable plugin dependency must be named: {missing_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/missing-main").exists(),
        "{missing_text}"
    );
    assert!(!home.join(".warp/packages.json").exists(), "{missing_text}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "{missing_text}"
    );

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:top", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    assert!(
        on_text.find("plugin:base").expect("dependency")
            < on_text.find("plugin:top").expect("dependent"),
        "the plugin dependency must be installed first: {on_text}"
    );
    let base_dir = home.join(".warp/station/plugins/base");
    let top_dir = home.join(".warp/station/plugins/top");
    assert!(base_dir.join("plugin.json").is_file(), "{on_text}");
    assert!(top_dir.join("plugin.json").is_file(), "{on_text}");
    assert!(
        !home.join(".warp/apps.json").exists(),
        "plugin-only installs must not write the app registry: {on_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:top"]["requires"],
        json!(["plugin:base"]),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["plugin:base"]["installed"], true,
        "{packages}"
    );

    let refused = run_in(&home, &home, &["packages", "off", "plugin:base"]);
    let refused_text = text(&refused);
    assert!(!refused_text.is_empty());
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("required by") && refused_text.contains("plugin:top"),
        "the plugin dependent must be listed: {refused_text}"
    );
    assert!(base_dir.join("plugin.json").is_file(), "{refused_text}");

    let off_top = run_in(&home, &home, &["packages", "off", "plugin:top"]);
    assert!(off_top.status.success(), "{}", text(&off_top));
    assert!(!top_dir.exists());
    assert!(
        base_dir.join("plugin.json").is_file(),
        "removing a dependent must not remove its dependency"
    );
    let off_base = run_in(&home, &home, &["packages", "off", "plugin:base"]);
    assert!(off_base.status.success(), "{}", text(&off_base));
    assert!(!base_dir.exists());

    // An app can require a plugin too: the plugin installs first, and the app
    // blocks turning the plugin off until the app is off.
    let on_app = run_in(
        &home,
        &home,
        &["packages", "on", "app:consumer", "--source", "channel"],
    );
    let on_app_text = text(&on_app);
    assert!(on_app.status.success(), "{on_app_text}");
    assert!(
        on_app_text.find("plugin:base").expect("plugin dependency")
            < on_app_text.find("app:consumer").expect("consumer"),
        "the required plugin must be installed before the app: {on_app_text}"
    );
    let consumer_bin = home.join(".local/bin/consumer");
    assert!(consumer_bin.is_file(), "{on_app_text}");
    assert!(base_dir.join("plugin.json").is_file(), "{on_app_text}");
    let refused = run_in(&home, &home, &["packages", "off", "plugin:base"]);
    let refused_text = text(&refused);
    assert!(!refused.status.success(), "{refused_text}");
    assert!(
        refused_text.contains("required by") && refused_text.contains("app:consumer"),
        "an app dependent must block removing its plugin: {refused_text}"
    );
    assert!(base_dir.join("plugin.json").is_file(), "{refused_text}");
    let off_app = run_in(&home, &home, &["packages", "off", "app:consumer"]);
    assert!(off_app.status.success(), "{}", text(&off_app));
    let off_base = run_in(&home, &home, &["packages", "off", "plugin:base"]);
    assert!(off_base.status.success(), "{}", text(&off_base));
}

#[cfg(unix)]
#[test]
fn packages_plugin_on_reports_ambiguous_sources_and_honors_source_and_channel() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let team = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "shared-plugin",
            name: "Shared Plugin",
            version: "1.0.0",
            requires: &[],
            executable: Some("bin/shared"),
        }],
    );
    let beta = publish_channel_with_plugins(
        tmp.path(),
        "beta",
        &[ChannelApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
        &[ChannelPlugin {
            id: "beta-plugin",
            name: "Beta Plugin",
            version: "0.7.0",
            requires: &["app:warp-snapit"],
            executable: None,
        }],
    );

    let bundle = write_installable_bundle_with_plugins(
        &tmp.path().join("suite-bundle"),
        &[],
        &[BundlePlugin {
            id: "shared-plugin",
            name: "Shared Plugin",
            version: "0.9.0",
            requires: &[],
            executable: Some("bin/shared"),
        }],
    );
    let canonical_bundle = canonical(&bundle);
    write_json(
        &home.join(".warp/bundle-install.json"),
        &json!({
            "schema_version": 1,
            "platform": host_platform(),
            "files": [],
            "apps": {},
            "packages": [],
            "bundle": canonical_bundle,
        }),
    );
    let local_dir = tmp.path().join("plugins/shared-local");
    write_plugin_package(
        &local_dir,
        &plugin_manifest(
            "shared-plugin",
            "Shared Plugin",
            "0.8.0",
            &[],
            Some("bin/shared"),
        ),
        Some("bin/shared"),
    );
    write_registry(
        &home,
        [],
        [(
            "plugin:shared-plugin".to_string(),
            source_local_plugin(&local_dir),
        )],
    );
    write_channels(&home, Some("team"), &[("team", &team), ("beta", &beta)]);

    let ambiguous = run_in(&home, &home, &["packages", "on", "plugin:shared-plugin"]);
    let ambiguous_text = text(&ambiguous);
    assert!(!ambiguous.status.success(), "{ambiguous_text}");
    assert!(
        ambiguous_text.contains("multiple sources")
            || ambiguous_text.contains("more than one source"),
        "{ambiguous_text}"
    );
    assert!(ambiguous_text.contains("channel:team"), "{ambiguous_text}");
    assert!(
        ambiguous_text.contains(&format!("suite:{}", canonical_bundle.display())),
        "{ambiguous_text}"
    );
    assert!(
        ambiguous_text.contains(&format!("local-plugin:{}", canonical(&local_dir).display())),
        "{ambiguous_text}"
    );
    assert!(ambiguous_text.contains("--source"), "{ambiguous_text}");
    assert!(
        !home.join(".warp/station/plugins/shared-plugin").exists(),
        "{ambiguous_text}"
    );
    assert!(
        read_json(&home.join(".warp/packages.json"))["packages"]
            .as_object()
            .expect("packages")
            .is_empty(),
        "ambiguous source resolution must change nothing"
    );

    let from_channel = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:shared-plugin",
            "--source",
            "channel",
        ],
    );
    let from_channel_text = text(&from_channel);
    assert!(from_channel.status.success(), "{from_channel_text}");
    let plugin_json = home.join(".warp/station/plugins/shared-plugin/plugin.json");
    assert_eq!(
        read_json(&plugin_json)["version"],
        "1.0.0",
        "{from_channel_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:shared-plugin"]["source"]["kind"], "channel",
        "{packages}"
    );
    let off_channel = run_in(&home, &home, &["packages", "off", "plugin:shared-plugin"]);
    assert!(off_channel.status.success(), "{}", text(&off_channel));

    let from_suite = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:shared-plugin",
            "--source",
            "suite",
        ],
    );
    let from_suite_text = text(&from_suite);
    assert!(from_suite.status.success(), "{from_suite_text}");
    assert_eq!(
        read_json(&plugin_json)["version"],
        "0.9.0",
        "{from_suite_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:shared-plugin"]["source"]["bundle"],
        json!(canonical_bundle),
        "{packages}"
    );
    let off_suite = run_in(&home, &home, &["packages", "off", "plugin:shared-plugin"]);
    assert!(off_suite.status.success(), "{}", text(&off_suite));

    let from_local = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:shared-plugin",
            "--source",
            "local-plugin",
        ],
    );
    let from_local_text = text(&from_local);
    assert!(from_local.status.success(), "{from_local_text}");
    assert_eq!(
        read_json(&plugin_json)["version"],
        "0.8.0",
        "{from_local_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:shared-plugin"]["source"]["kind"], "local-plugin",
        "{packages}"
    );
    let off_local = run_in(&home, &home, &["packages", "off", "plugin:shared-plugin"]);
    assert!(off_local.status.success(), "{}", text(&off_local));

    // --channel selects a non-default channel and its app dependency.
    fs::remove_file(home.join(".warp/bundle-install.json")).expect("remove bundle state");
    let from_beta = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:beta-plugin", "--channel", "beta"],
    );
    let from_beta_text = text(&from_beta);
    assert!(from_beta.status.success(), "{from_beta_text}");
    let beta_dir = home.join(".warp/station/plugins/beta-plugin");
    assert!(beta_dir.join("plugin.json").is_file(), "{from_beta_text}");
    assert_eq!(
        read_json(&home.join(".warp/station/plugins/beta-plugin/plugin.json"))["version"],
        "0.7.0",
        "{from_beta_text}"
    );
    assert!(
        home.join(".local/bin/warp-snapit").is_file(),
        "{from_beta_text}"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert_eq!(
        packages["packages"]["plugin:beta-plugin"]["source"]["channel"], "beta",
        "{packages}"
    );
    let off_beta = run_in(&home, &home, &["packages", "off", "plugin:beta-plugin"]);
    assert!(off_beta.status.success(), "{}", text(&off_beta));
    assert!(!beta_dir.exists());
}

#[cfg(unix)]
#[test]
fn packages_channel_plugin_artifacts_must_match_the_entry_and_manifest_contract() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "tampered",
            name: "Tampered Plugin",
            version: "1.0.0",
            requires: &[],
            executable: Some("bin/tampered"),
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    let seed = tmp.path().join("team-seed");
    let platform = host_platform();

    let mut manifest = read_json(&seed.join("manifest.json"));
    manifest["plugins"]["tampered"][platform]["version"] = json!("9.9.9");
    write_json(&seed.join("manifest.json"), &manifest);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "--quiet", "-m", "tamper version"]);
    git(&seed, &["push", "--quiet", "origin", "main"]);

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:tampered", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(!on.status.success(), "{on_text}");
    assert!(
        on_text.contains("does not match the channel entry version"),
        "a packaged manifest that disagrees with its entry must be rejected: {on_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/tampered").exists(),
        "{on_text}"
    );
    assert!(!home.join(".warp/packages.json").exists(), "{on_text}");
    assert!(!home.join(".warp/channel-state.json").exists(), "{on_text}");

    manifest["plugins"]["tampered"][platform]["name"] = json!("");
    manifest["plugins"]["tampered"][platform]["display_name"] = json!("");
    write_json(&seed.join("manifest.json"), &manifest);
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "--quiet", "-m", "drop plugin name"]);
    git(&seed, &["push", "--quiet", "origin", "main"]);

    let list = run_in(&home, &home, &["packages", "list", "--kind", "plugin"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    assert!(
        list_text.contains("has no name") && list_text.contains("channel:team"),
        "an invalid channel plugin entry must be reported by the catalog: {list_text}"
    );
    let invalid = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:tampered", "--source", "channel"],
    );
    let invalid_text = text(&invalid);
    assert!(!invalid.status.success(), "{invalid_text}");
    assert!(
        invalid_text.contains("tampered") && invalid_text.contains("has no name"),
        "{invalid_text}"
    );
    assert!(
        !home.join(".warp/station/plugins/tampered").exists(),
        "{invalid_text}"
    );
    assert!(!home.join(".warp/packages.json").exists(), "{invalid_text}");
}

#[cfg(unix)]
#[test]
fn install_bundle_rejects_plugins_with_missing_requires_or_channel_conflicts() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // An indexed plugin whose required package is absent from the index must
    // fail before anything is written.
    let incomplete_home = tmp.path().join("incomplete-home");
    fs::create_dir_all(&incomplete_home).expect("mkdir incomplete home");
    let incomplete = write_installable_bundle_with_plugins(
        &tmp.path().join("incomplete"),
        &[],
        &[BundlePlugin {
            id: "pomodoro",
            name: "Pomodoro",
            version: "1.0.0",
            requires: &["app:warp-snapit"],
            executable: None,
        }],
    );
    let install = install_bundle(&incomplete_home, &incomplete);
    let install_text = text(&install);
    assert!(!install.status.success(), "{install_text}");
    assert!(
        install_text.contains("app:warp-snapit")
            && install_text.contains("not in the bundle's package index"),
        "{install_text}"
    );
    assert!(
        !incomplete_home
            .join(".warp/station/plugins/pomodoro")
            .exists(),
        "{install_text}"
    );
    assert!(
        !incomplete_home.join(".warp/packages.json").exists(),
        "{install_text}"
    );
    assert!(
        !incomplete_home.join(".warp/bundle-install.json").exists(),
        "{install_text}"
    );

    // A plugin dependency cycle inside the index is refused before install.
    let cycle_home = tmp.path().join("cycle-home");
    fs::create_dir_all(&cycle_home).expect("mkdir cycle home");
    let cyclic = write_installable_bundle_with_plugins(
        &tmp.path().join("cyclic"),
        &[],
        &[
            BundlePlugin {
                id: "cycle-a",
                name: "Cycle A",
                version: "1.0.0",
                requires: &["plugin:cycle-b"],
                executable: Some("bin/cycle-a"),
            },
            BundlePlugin {
                id: "cycle-b",
                name: "Cycle B",
                version: "1.0.0",
                requires: &["plugin:cycle-a"],
                executable: Some("bin/cycle-b"),
            },
        ],
    );
    let cycle_install = install_bundle(&cycle_home, &cyclic);
    let cycle_text = text(&cycle_install);
    assert!(!cycle_install.status.success(), "{cycle_text}");
    assert!(
        cycle_text.contains("dependency cycle")
            && cycle_text.contains("plugin:cycle-a")
            && cycle_text.contains("plugin:cycle-b"),
        "{cycle_text}"
    );
    assert!(
        !cycle_home.join(".warp/station/plugins/cycle-a").exists()
            && !cycle_home.join(".warp/station/plugins/cycle-b").exists(),
        "{cycle_text}"
    );
    assert!(
        !cycle_home.join(".warp/packages.json").exists()
            && !cycle_home.join(".warp/bundle-install.json").exists(),
        "{cycle_text}"
    );

    // A channel-installed plugin that the bundle index also carries is a
    // source conflict: refuse before replacing anything.
    let home = tmp.path().join("conflict-home");
    fs::create_dir_all(&home).expect("mkdir conflict home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "conflict",
            name: "Conflict Plugin",
            version: "1.0.0",
            requires: &[],
            executable: Some("bin/conflict"),
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:conflict", "--source", "channel"],
    );
    let on_text = text(&on);
    assert!(on.status.success(), "{on_text}");
    let plugin_json = home.join(".warp/station/plugins/conflict/plugin.json");
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");
    let manifest_before = fs::read_to_string(&plugin_json).expect("plugin manifest before");
    let bundle = write_installable_bundle_with_plugins(
        &tmp.path().join("conflict-bundle"),
        &[],
        &[BundlePlugin {
            id: "conflict",
            name: "Conflict Plugin",
            version: "2.0.0",
            requires: &[],
            executable: Some("bin/conflict"),
        }],
    );
    let bundle_install = install_bundle(&home, &bundle);
    let bundle_text = text(&bundle_install);
    assert!(!bundle_install.status.success(), "{bundle_text}");
    assert!(
        bundle_text.contains("plugin:conflict") && bundle_text.contains("packages off"),
        "the conflicting plugin must be named with a way to turn it off: {bundle_text}"
    );
    assert_eq!(
        fs::read_to_string(&plugin_json).expect("plugin manifest after"),
        manifest_before,
        "the channel-installed plugin files must survive the refused bundle install"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after"),
        state_before
    );
    assert!(
        !home.join(".warp/bundle-install.json").exists(),
        "{bundle_text}"
    );
}

#[cfg(unix)]
#[test]
fn indexed_bundle_plugin_executables_are_never_registered_as_suite_apps() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle_with_plugins(
        tmp.path(),
        &[],
        &[BundlePlugin {
            id: "warp-notes",
            name: "Warp Notes Plugin",
            version: "0.4.0",
            requires: &[],
            executable: Some("bin/warp-notes"),
        }],
    );

    let install = install_bundle(&home, &bundle);
    let install_text = text(&install);
    assert!(install.status.success(), "{install_text}");
    let plugin_dir = home.join(".warp/station/plugins/warp-notes");
    let plugin_json = plugin_dir.join("plugin.json");
    let executable = plugin_dir.join("bin/warp-notes");
    assert!(plugin_json.is_file(), "{install_text}");
    assert!(executable.is_file(), "{install_text}");
    if home.join(".warp/apps.json").is_file() {
        let apps = read_json(&home.join(".warp/apps.json"));
        assert!(
            !apps["apps"]
                .as_object()
                .expect("apps")
                .contains_key("warp-notes"),
            "a plugin executable must not be registered as an app: {apps}"
        );
    }
    let packages = read_json(&home.join(".warp/packages.json"));
    let record = &packages["packages"]["plugin:warp-notes"];
    assert_eq!(record["kind"], "plugin", "{packages}");
    assert_eq!(record["executable"], json!(executable), "{packages}");
    assert_eq!(record["install_dir"], json!(plugin_dir), "{packages}");

    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    let uninstall_text = text(&uninstall);
    assert!(uninstall.status.success(), "{uninstall_text}");
    assert!(!plugin_dir.exists(), "{uninstall_text}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:warp-notes").is_none(),
        "{packages}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn packages_off_plugin_asks_before_closing_a_running_plugin_executable() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "close-demo",
            name: "Close Demo Plugin",
            version: "0.4.0",
            requires: &[],
            executable: Some("bin/close-demo"),
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:close-demo", "--source", "channel"],
    );
    assert!(on.status.success(), "{}", text(&on));
    let target = home.join(".warp/station/plugins/close-demo/bin/close-demo");
    fs::copy("/bin/sleep", &target).expect("copy running plugin executable");
    let mut permissions = fs::metadata(&target).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&target, permissions).expect("chmod");
    let mut child = spawn_sleep(&target);
    wait_for_process(&target, child.id());
    let packages_before = fs::read(home.join(".warp/packages.json")).expect("packages before");
    let state_before = fs::read(home.join(".warp/channel-state.json")).expect("state before");

    let declined = run_in(&home, &home, &["packages", "off", "plugin:close-demo"]);
    let declined_text = text(&declined);
    assert!(!declined.status.success(), "{declined_text}");
    assert!(
        declined_text.contains("running") && declined_text.contains("--yes"),
        "a running plugin executable needs the close prompt: {declined_text}"
    );
    assert!(target.is_file(), "{declined_text}");
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_ok(),
        "a declined off must leave the plugin process running"
    );
    assert_eq!(
        fs::read(home.join(".warp/packages.json")).expect("packages after decline"),
        packages_before
    );
    assert_eq!(
        fs::read(home.join(".warp/channel-state.json")).expect("state after decline"),
        state_before
    );

    let approved = run_in(
        &home,
        &home,
        &["packages", "off", "plugin:close-demo", "--yes"],
    );
    let approved_text = text(&approved);
    assert!(approved.status.success(), "{approved_text}");
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_err(),
        "the approved off must close the plugin process"
    );
    let _ = child.wait();
    assert!(!home.join(".warp/station/plugins/close-demo").exists());
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:close-demo").is_none(),
        "{packages}"
    );
}

#[cfg(unix)]
#[test]
fn packages_plugin_on_rolls_back_files_when_the_registry_write_fails() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let origin = publish_channel_with_plugins(
        tmp.path(),
        "team",
        &[],
        &[ChannelPlugin {
            id: "rollback",
            name: "Rollback Plugin",
            version: "1.0.0",
            requires: &[],
            executable: Some("bin/rollback"),
        }],
    );
    write_channels(&home, Some("team"), &[("team", &origin)]);
    write_registry(&home, [], []);
    let warp_dir = home.join(".warp");
    fs::create_dir_all(warp_dir.join("station/plugins")).expect("precreate plugin root");
    let packages_before = fs::read(warp_dir.join("packages.json")).expect("packages before");
    fs::set_permissions(&warp_dir, fs::Permissions::from_mode(0o555))
        .expect("make package registry directory read-only");

    let on = run_in(
        &home,
        &home,
        &["packages", "on", "plugin:rollback", "--source", "channel"],
    );
    fs::set_permissions(&warp_dir, fs::Permissions::from_mode(0o755))
        .expect("restore package registry directory");
    let on_text = text(&on);
    assert!(!on.status.success(), "{on_text}");
    assert!(
        on_text.contains("registry"),
        "the registry write failure must be reported: {on_text}"
    );
    assert!(
        !warp_dir.join("station/plugins/rollback").exists(),
        "a failed plugin on must remove the files and empty folders it wrote: {on_text}"
    );
    assert_eq!(
        fs::read(warp_dir.join("packages.json")).expect("packages after failure"),
        packages_before,
        "a failed plugin on must leave the registry unchanged"
    );
    assert!(
        !warp_dir.join("channel-state.json").exists(),
        "a failed plugin on must not leave channel state: {on_text}"
    );
}

#[cfg(unix)]
#[test]
fn whole_bundle_plugin_off_keeps_the_app_and_bundle_membership_consistent() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle_with_plugins(
        tmp.path(),
        &[BundleApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
        &[BundlePlugin {
            id: "pomodoro",
            name: "Pomodoro",
            version: "1.0.0",
            requires: &["app:warp-snapit"],
            executable: None,
        }],
    );
    let canonical_bundle = canonical(&bundle);
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));
    let app_bin = home.join(".local/bin/warp-snapit");
    let plugin_dir = home.join(".warp/station/plugins/pomodoro");
    assert!(app_bin.is_file(), "{}", text(&install));
    assert!(plugin_dir.join("plugin.json").is_file());
    write_file(
        &home.join(".warp/station/plugin-data/pomodoro/data.txt"),
        "user data",
    );

    let off = run_in(&home, &home, &["packages", "off", "plugin:pomodoro"]);
    let off_text = text(&off);
    assert!(off.status.success(), "{off_text}");
    assert!(!plugin_dir.exists(), "{off_text}");
    assert!(
        app_bin.is_file(),
        "removing one suite plugin must keep the suite app: {off_text}"
    );
    assert!(
        home.join(".warp/station/plugin-data/pomodoro/data.txt")
            .is_file(),
        "{off_text}"
    );
    let apps = read_json(&home.join(".warp/apps.json"));
    assert_eq!(apps["apps"]["warp-snapit"], json!(app_bin), "{apps}");
    let state = read_json(&home.join(".warp/bundle-install.json"));
    assert_eq!(
        state["packages"],
        json!(["app:warp-snapit"]),
        "only the plugin leaves the bundle membership: {state}"
    );
    assert_eq!(state["bundle"], json!(canonical_bundle), "{state}");
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"].get("plugin:pomodoro").is_none(),
        "{packages}"
    );
    assert_eq!(
        packages["packages"]["app:warp-snapit"]["installed"], true,
        "{packages}"
    );

    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    assert!(uninstall.status.success(), "{}", text(&uninstall));
    assert!(!app_bin.exists());
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(
        packages["packages"]
            .as_object()
            .expect("packages")
            .is_empty(),
        "{packages}"
    );
}

#[test]
fn bundle_uninstall_keeps_plugin_files_reinstalled_from_another_source() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = write_installable_bundle_with_plugins(
        tmp.path(),
        &[BundleApp {
            id: "warp-snapit",
            name: "Warp SnapIt",
            version: "0.2.50",
            requires: &[],
        }],
        &[BundlePlugin {
            id: "focus-tool",
            name: "Focus Tool",
            version: "1.0.0",
            requires: &[],
            executable: Some("bin/focus-tool"),
        }],
    );
    let install = install_bundle(&home, &bundle);
    assert!(install.status.success(), "{}", text(&install));

    let off = run_in(&home, &home, &["packages", "off", "plugin:focus-tool"]);
    assert!(off.status.success(), "{}", text(&off));
    let plugin_dir = home.join(".warp/station/plugins/focus-tool");
    assert!(!plugin_dir.join("plugin.json").exists());

    let local_source = tmp.path().join("local-focus-source");
    write_file(
        &local_source.join("plugin.json"),
        &plugin_manifest(
            "focus-tool",
            "Focus Tool",
            "1.0.0",
            &[],
            Some("bin/focus-tool"),
        )
        .to_string(),
    );
    let local_exe = local_source.join("bin/focus-tool");
    write_file(&local_exe, "local focus binary");
    set_executable(&local_exe);

    let mut packages = read_json(&home.join(".warp/packages.json"));
    packages["local_sources"]["plugin:focus-tool"] =
        json!({ "kind": "local-plugin", "folder": local_source });
    write_file(
        &home.join(".warp/packages.json"),
        &serde_json::to_string_pretty(&packages).expect("json"),
    );
    let on = run_in(
        &home,
        &home,
        &[
            "packages",
            "on",
            "plugin:focus-tool",
            "--source",
            "local-plugin",
        ],
    );
    assert!(on.status.success(), "{}", text(&on));
    assert!(plugin_dir.join("plugin.json").is_file());

    // Reinsert a stale bundle file entry to exercise ownership protection too.
    let state_path = home.join(".warp/bundle-install.json");
    let mut state = read_json(&state_path);
    let stale_file = plugin_dir.join("plugin.json");
    state["files"]
        .as_array_mut()
        .expect("bundle files")
        .push(json!(stale_file));
    write_file(
        &state_path,
        &serde_json::to_string_pretty(&state).expect("json"),
    );

    let uninstall = run_in(&home, &home, &["uninstall", "--bundle", "--yes"]);
    assert!(uninstall.status.success(), "{}", text(&uninstall));
    assert!(!home.join(".local/bin/warp-snapit").exists());
    assert!(
        plugin_dir.join("plugin.json").is_file() && plugin_dir.join("bin/focus-tool").is_file(),
        "uninstall --bundle must not delete a plugin now owned by another source"
    );
    let packages = read_json(&home.join(".warp/packages.json"));
    assert!(packages["packages"].get("plugin:focus-tool").is_some());
}

#[test]
fn retired_channel_packages_are_listed_unavailable_and_refuse_install() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let platform = host_platform();
    let manifest = json!({
        "schema_version": 1,
        "apps": {},
        "retired": {
            "app:gone": {
                platform: {
                    "display_name": "Gone",
                    "version": "1.2.3",
                    "format": "tar.gz",
                    "archive": "gone-1.2.3-linux.tar.gz",
                    "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
                    "tag": "artifacts/gone/linux-x64/0000000000000000000000000000000000000000000000000000000000000000",
                    "requires": [],
                }
            },
            "plugin:gone-plugin": {
                platform: {
                    "name": "Gone Plugin",
                    "display_name": "Gone Plugin",
                    "version": "2.0.0",
                    "format": "tar.gz",
                    "archive": "gone-plugin-2.0.0-linux.tar.gz",
                    "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
                    "tag": "artifacts/plugins/gone-plugin/linux-x64/0000000000000000000000000000000000000000000000000000000000000000",
                    "requires": ["app:warp-snapit"],
                }
            }
        }
    });
    let team = channel_origin(tmp.path(), "team", &manifest);
    write_channels(&home, Some("team"), &[("team", &team)]);

    let list = run(&home, &["packages", "list", "--available"]);
    let list_text = text(&list);
    assert!(list.status.success(), "{list_text}");
    assert!(list_text.contains("app:gone"), "{list_text}");
    assert!(list_text.contains("plugin:gone-plugin"), "{list_text}");
    assert!(
        list_text.contains("retired from channel `team`"),
        "{list_text}"
    );
    assert!(
        list_text.contains("requires=app:warp-snapit"),
        "{list_text}"
    );

    for id in ["app:gone", "plugin:gone-plugin"] {
        let install = run(
            &home,
            &["packages", "on", id, "--source", "channel", "--dry-run"],
        );
        let install_text = text(&install);
        assert!(!install.status.success(), "{install_text}");
        assert!(
            install_text.contains("retired from channel `team`"),
            "{install_text}"
        );
    }

    let inferred = run(&home, &["packages", "on", "app:gone", "--dry-run"]);
    let inferred_text = text(&inferred);
    assert!(!inferred.status.success(), "{inferred_text}");
    assert!(
        inferred_text.contains("retired from channel `team`"),
        "{inferred_text}"
    );
}
