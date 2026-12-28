//! Small CLI-level checks for the engine commands that need no network.
//!
//! The channel repository is only configured here; publish/update are tested
//! through the engine's local-git fixtures.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_warp-installer")
}

fn run(home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(binary());
    command
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home);
    command.output().expect("run warp-installer")
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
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

fn write_file(path: &Path, body: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(path, body).expect("write");
}

#[cfg(target_os = "linux")]
fn spawn_sleep(path: &Path) -> std::process::Child {
    for _ in 0..100 {
        match Command::new(path)
            .arg("60")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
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

struct RepoFixture {
    seed: PathBuf,
    checkout: PathBuf,
}

impl RepoFixture {
    fn new(root: &Path, name: &str, checkout: PathBuf, files: &[(&str, &str)]) -> Self {
        let origin = root.join(format!("{name}-origin.git"));
        let seed = root.join(format!("{name}-seed"));
        fs::create_dir_all(&origin).expect("mkdir origin");
        git(&origin, &["init", "--quiet", "--bare", "-b", "main"]);
        fs::create_dir_all(&seed).expect("mkdir seed");
        git(&seed, &["init", "--quiet", "-b", "main"]);
        git(&seed, &["config", "user.email", "test@example.com"]);
        git(&seed, &["config", "user.name", "Test"]);
        for (path, body) in files {
            write_file(&seed.join(path), body);
        }
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "--quiet", "-m", "initial"]);
        git(
            &seed,
            &["remote", "add", "origin", origin.to_str().expect("utf8")],
        );
        git(&seed, &["push", "--quiet", "-u", "origin", "main"]);
        if let Some(parent) = checkout.parent() {
            fs::create_dir_all(parent).expect("mkdir checkout parent");
        }
        let output = Command::new("git")
            .args(["clone", "--quiet"])
            .arg(&origin)
            .arg(&checkout)
            .output()
            .expect("run git clone");
        assert!(output.status.success(), "{}", text(&output));
        Self { seed, checkout }
    }

    fn advance(&self, path: &str, body: &str) -> String {
        write_file(&self.seed.join(path), body);
        git(&self.seed, &["add", "-A"]);
        git(
            &self.seed,
            &["commit", "--quiet", "-m", &format!("update {path}")],
        );
        let head = git(&self.seed, &["rev-parse", "HEAD"]);
        git(&self.seed, &["push", "--quiet", "origin", "main"]);
        head
    }

    fn head(&self) -> String {
        git(&self.checkout, &["rev-parse", "HEAD"])
    }
}

#[cfg(unix)]
#[test]
fn setup_reads_the_suite_toolchain_when_started_elsewhere() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("warp-suite");
    let tools = tmp.path().join("tools");
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&root).expect("mkdir root");
    fs::create_dir_all(&tools).expect("mkdir tools");
    fs::create_dir_all(&elsewhere).expect("mkdir elsewhere");
    fs::write(
        root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.100\"\n",
    )
    .expect("write toolchain");
    fs::write(root.join(".toolchain-fixture"), "").expect("write marker");
    fs::write(
        root.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n\
         [kits]\ntag = \"kits-v0.1.0\"\n\
         [apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
    )
    .expect("write suite");
    fs::write(
        tools.join("rustc"),
        "#!/bin/sh\nif [ -f .toolchain-fixture ]; then\n\
         \techo 'rustc 1.100.0 (test)'\nelse\n\
         \techo 'rustc 1.99.1 (test)'\nfi\n",
    )
    .expect("write rustc");
    fs::write(
        tools.join("cargo"),
        "#!/bin/sh\necho 'cargo 1.100.0 (test)'\n",
    )
    .expect("write cargo");
    for name in ["rustc", "cargo"] {
        let path = tools.join(name);
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
    }
    let path = format!(
        "{}:{}",
        tools.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = Command::new(binary())
        .args(["setup", "--root"])
        .arg(&root)
        .arg("--check")
        .current_dir(&elsewhere)
        .env("HOME", tmp.path())
        .env("PATH", path)
        .output()
        .expect("run setup");
    let rendered = text(&output);
    assert!(output.status.success(), "{rendered}");
    assert!(!rendered.contains("rustc reports"), "{rendered}");
}

#[test]
fn channel_configuration_and_status_round_trip_through_the_cli() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    let set = run(
        home,
        &[
            "channel",
            "set",
            "team",
            "https://example.invalid/team.git",
            "--default",
        ],
    );
    assert!(set.status.success(), "{}", text(&set));
    let second = run(
        home,
        &[
            "channel",
            "set",
            "testers",
            "https://example.invalid/testers.git",
            "--platform",
            "windows-x64",
        ],
    );
    assert!(second.status.success(), "{}", text(&second));
    let default = run(home, &["channel", "default", "testers"]);
    assert!(default.status.success(), "{}", text(&default));

    let list = run(home, &["channel", "list"]);
    assert!(list.status.success(), "{}", text(&list));
    let listing = String::from_utf8_lossy(&list.stdout);
    assert!(listing.contains("team"), "{listing}");
    assert!(listing.contains("testers"), "{listing}");
    assert!(
        listing.lines().any(|line| line.contains("* testers")),
        "{listing}"
    );

    let file = home.join(".warp/channels.json");
    let text_file = fs::read_to_string(&file).expect("channels file");
    assert!(
        text_file.contains("https://example.invalid/team.git"),
        "{text_file}"
    );
    assert!(
        text_file.contains("https://example.invalid/testers.git"),
        "{text_file}"
    );
    assert!(text_file.contains("windows-x64"), "{text_file}");

    let status = run(home, &["status"]);
    assert!(status.status.success(), "{}", text(&status));
    let report = String::from_utf8_lossy(&status.stdout);
    assert!(report.contains("platform"), "{report}");
    assert!(report.contains("channel * testers"), "{report}");
    assert!(report.contains("no managed apps installed"), "{report}");
}

#[test]
fn channel_publish_local_uses_dist_payloads_without_syncing_app_origins() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    let root = tmp.path().join("warp-suite");
    let app = root.join("apps/demo");
    write_file(
        &root.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n\n[apps.demo]\nrepo = \"https://invalid.invalid/demo.git\"\ntag = \"v0.1.0\"\n",
    );
    write_file(
        &app.join("app.toml"),
        "[app]\npackage = \"demo\"\ndisplay_name = \"Demo\"\n",
    );
    write_file(&app.join("version.toml"), "version = \"0.1.0\"\n");
    git(&app, &["init", "--quiet", "-b", "main"]);
    git(&app, &["config", "user.email", "test@example.com"]);
    git(&app, &["config", "user.name", "Test"]);
    git(&app, &["add", "-A"]);
    git(&app, &["commit", "--quiet", "-m", "initial"]);
    git(
        &app,
        &[
            "remote",
            "add",
            "origin",
            "https://invalid.invalid/demo.git",
        ],
    );

    let platform = if cfg!(windows) {
        "windows-x64"
    } else {
        "linux-x64"
    };
    let payload_name = if cfg!(windows) {
        "demo-0.1.0-windows-x64"
    } else {
        "demo-0.1.0-linux"
    };
    let payload = root
        .join("dist")
        .join(platform)
        .join("demo")
        .join(payload_name);
    if cfg!(windows) {
        write_file(&payload.join("demo.exe"), "demo");
    } else {
        write_file(&payload.join("bin/demo"), "demo");
    }

    let remote = tmp.path().join("channel.git");
    fs::create_dir_all(&remote).expect("mkdir remote");
    git(&remote, &["init", "--quiet", "--bare", "-b", "main"]);

    let set = run(
        home,
        &[
            "channel",
            "set",
            "team",
            remote.to_str().expect("utf8"),
            "--default",
            "--platform",
            platform,
        ],
    );
    assert!(set.status.success(), "{}", text(&set));

    // The app origin is invalid: any sync attempt would fail. --local must
    // package the dist payload and publish it without touching that remote.
    let publish = run(
        home,
        &[
            "channel",
            "publish",
            "team",
            "--local",
            "--root",
            root.to_str().expect("utf8"),
        ],
    );
    let rendered = text(&publish);
    assert!(publish.status.success(), "{rendered}");
    assert!(rendered.contains("packaged"), "{rendered}");
    assert!(!rendered.contains("fetch"), "{rendered}");

    let tags = git(&remote, &["tag", "--list"]);
    assert!(tags.contains("artifacts/demo/"), "{tags}");
    let manifest = git(&remote, &["show", "main:manifest.json"]);
    assert!(manifest.contains("\"demo\""), "{manifest}");
    assert!(manifest.contains("\"version\": \"0.1.0\""), "{manifest}");

    let retire = run(
        home,
        &[
            "channel",
            "publish",
            "team",
            "--retire",
            "app:demo",
            "--local",
            "--root",
            root.to_str().expect("utf8"),
        ],
    );
    let rendered = text(&retire);
    assert!(retire.status.success(), "{rendered}");
    assert!(rendered.contains("retired      app:demo"), "{rendered}");
    assert!(
        git(&remote, &["show", "main:manifest.json"]).contains("\"apps\": {}"),
        "the active apps map must be empty"
    );
    let manifest = git(&remote, &["show", "main:manifest.json"]);
    assert!(manifest.contains("\"retired\""), "{manifest}");
    assert!(manifest.contains("\"app:demo\""), "{manifest}");
    assert!(
        git(&remote, &["tag", "--list"]).contains("artifacts/demo/"),
        "retirement must keep the artifact tag"
    );
}

#[cfg(unix)]
#[test]
fn installs_and_uninstalls_a_combined_bundle_through_the_cli() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    let seeded_packages = r#"{"schema_version":1,"packages":{"app:demo":{"id":"app:demo","kind":"app","name":"Demo App","version":"0.2.50","platform":"linux-x64","source":{"kind":"channel","channel":"stable"},"installed":true,"files":[],"executable":null,"install_dir":null,"requires":[]}},"local_sources":{}}"#;
    write_file(&home.join(".warp/packages.json"), seeded_packages);
    let bundle = tmp.path().join("bundle");
    fs::create_dir_all(bundle.join("bin")).expect("mkdir");
    fs::create_dir_all(bundle.join("applications")).expect("mkdir");
    fs::create_dir_all(bundle.join("icons/hicolor/16x16/apps")).expect("mkdir");
    fs::create_dir_all(bundle.join("share/warp-notes")).expect("mkdir");
    fs::write(bundle.join("bin/warp-installer"), "helper").expect("write");
    fs::write(bundle.join("bin/warp-notes"), "app").expect("write");
    for path in [
        bundle.join("bin/warp-installer"),
        bundle.join("bin/warp-notes"),
    ] {
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
    }
    fs::write(
        bundle.join("applications/warp-notes.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
    )
    .expect("write");
    fs::write(bundle.join("icons/hicolor/16x16/apps/warpnotes.png"), "png").expect("write");
    fs::write(bundle.join("share/warp-notes/data"), "data").expect("write");

    let bin_root = home.join("custom-bin");
    let data_root = home.join("custom-share");
    let install = Command::new(binary())
        .args(["install", "--bundle"])
        .arg(&bundle)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("WARP_SUITE_BIN", &bin_root)
        .env("XDG_BIN_HOME", &bin_root)
        .env("XDG_DATA_HOME", &data_root)
        .env_remove("WARP_SUITE_PREFIX")
        .output()
        .expect("run install");
    assert!(install.status.success(), "{}", text(&install));
    assert!(bin_root.join("warp-notes").is_file());
    assert!(bin_root.join("warp-installer").is_file());
    assert!(data_root.join("applications/warp-notes.desktop").is_file());
    assert!(home.join(".warp/bundle-install.json").is_file());
    let registry = fs::read_to_string(home.join(".warp/apps.json")).expect("registry");
    assert!(registry.contains("\"warp-notes\""), "{registry}");
    assert_eq!(
        fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
        seeded_packages,
        "a legacy index-less bundle must not require or rewrite the package registry"
    );

    let uninstall = Command::new(binary())
        .args(["uninstall", "--bundle"])
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("WARP_SUITE_BIN", &bin_root)
        .env("XDG_BIN_HOME", &bin_root)
        .env("XDG_DATA_HOME", &data_root)
        .env_remove("WARP_SUITE_PREFIX")
        .output()
        .expect("run uninstall");
    assert!(uninstall.status.success(), "{}", text(&uninstall));
    assert!(!bin_root.join("warp-notes").exists());
    assert!(!home.join(".warp/bundle-install.json").exists());
    let registry = fs::read_to_string(home.join(".warp/apps.json")).expect("registry");
    assert!(!registry.contains("\"warp-notes\""), "{registry}");
    assert_eq!(
        fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
        seeded_packages,
        "a legacy bundle uninstall must leave the package registry alone"
    );
}

#[cfg(unix)]
#[test]
fn indexed_bundle_registers_package_ownership_and_uninstall_clears_it() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let bundle = tmp.path().join("bundle");
    fs::create_dir_all(bundle.join("bin")).expect("mkdir");
    fs::create_dir_all(bundle.join("applications")).expect("mkdir");
    fs::create_dir_all(bundle.join("icons/hicolor/16x16/apps")).expect("mkdir");
    fs::create_dir_all(bundle.join("share/warp-notes")).expect("mkdir");
    fs::create_dir_all(bundle.join("share/shared")).expect("mkdir");
    write_file(&bundle.join("bin/warp-installer"), "helper");
    write_file(&bundle.join("bin/warp-notes"), "app");
    for path in [
        bundle.join("bin/warp-installer"),
        bundle.join("bin/warp-notes"),
    ] {
        let mut permissions = fs::metadata(&path).expect("metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("chmod");
    }
    write_file(
        &bundle.join("applications/warp-notes.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
    );
    write_file(
        &bundle.join("icons/hicolor/16x16/apps/warpnotes.png"),
        "png",
    );
    write_file(&bundle.join("share/warp-notes/data"), "data");
    write_file(&bundle.join("share/shared/common.txt"), "shared");
    write_file(
        &bundle.join("package-index.json"),
        r#"{
  "schema_version": 1,
  "packages": [
    {
      "id": "app:warp-notes",
      "kind": "app",
      "name": "Warp Notes",
      "version": "0.1.71",
      "platform": "linux-x64",
      "files": [
        "applications/warp-notes.desktop",
        "bin/warp-notes",
        "icons/hicolor/16x16/apps/warpnotes.png",
        "share/warp-notes/data"
      ],
      "requires": [],
      "executable": "bin/warp-notes"
    }
  ]
}"#,
    );
    let bin_root = home.join("custom-bin");
    let data_root = home.join("custom-share");
    write_file(&bin_root.join("user-tool"), "user file");
    write_file(&data_root.join("user-data.txt"), "user file");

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
    assert!(install.status.success(), "{}", text(&install));

    let apps_json: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/apps.json")).expect("apps registry"),
    )
    .expect("apps json");
    assert_eq!(
        apps_json["apps"]["warp-notes"],
        serde_json::json!(bin_root.join("warp-notes"))
    );

    let packages: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    assert_eq!(packages["schema_version"], 1);
    let record = &packages["packages"]["app:warp-notes"];
    assert_eq!(record["id"], "app:warp-notes", "{packages}");
    assert_eq!(record["kind"], "app");
    assert_eq!(record["name"], "Warp Notes");
    assert_eq!(record["version"], "0.1.71");
    assert_eq!(record["platform"], "linux-x64");
    assert_eq!(record["installed"], true);
    assert_eq!(record["requires"], serde_json::json!([]));
    let canonical_bundle = fs::canonicalize(&bundle).expect("canonical bundle");
    assert_eq!(record["source"]["kind"], "suite", "{packages}");
    assert_eq!(
        record["source"]["bundle"],
        serde_json::json!(canonical_bundle)
    );
    assert_eq!(
        record["executable"],
        serde_json::json!(bin_root.join("warp-notes"))
    );
    let files = record["files"]
        .as_array()
        .expect("package files")
        .iter()
        .map(|file| file.as_str().expect("file string").to_string())
        .collect::<std::collections::BTreeSet<_>>();
    let expected = [
        bin_root.join("warp-notes"),
        data_root.join("applications/warp-notes.desktop"),
        data_root.join("icons/hicolor/16x16/apps/warpnotes.png"),
        data_root.join("warp-notes/data"),
    ]
    .into_iter()
    .map(|path| path.to_string_lossy().into_owned())
    .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(files, expected, "{packages}");
    assert!(
        !files.contains(
            &bin_root
                .join("warp-installer")
                .to_string_lossy()
                .into_owned()
        ),
        "the shared helper must not be package-owned: {packages}"
    );
    assert!(
        !files.contains(
            &data_root
                .join("shared/common.txt")
                .to_string_lossy()
                .into_owned()
        ),
        "the shared bundle file must not be package-owned: {packages}"
    );
    assert!(bin_root.join("warp-notes").is_file());
    assert!(data_root.join("applications/warp-notes.desktop").is_file());
    assert!(data_root.join("shared/common.txt").is_file());
    let bundle_state: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/bundle-install.json")).expect("bundle state"),
    )
    .expect("bundle state json");
    let state_files = bundle_state["files"]
        .as_array()
        .expect("state files")
        .iter()
        .map(|file| file.as_str().expect("state file").to_string())
        .collect::<std::collections::BTreeSet<_>>();
    assert!(
        state_files.contains(
            &data_root
                .join("shared/common.txt")
                .to_string_lossy()
                .into_owned()
        ),
        "{bundle_state}"
    );
    assert!(
        state_files.contains(
            &bin_root
                .join("warp-installer")
                .to_string_lossy()
                .into_owned()
        ),
        "{bundle_state}"
    );

    let uninstall = Command::new(binary())
        .args(["uninstall", "--bundle"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("WARP_SUITE_BIN", &bin_root)
        .env("XDG_BIN_HOME", &bin_root)
        .env("XDG_DATA_HOME", &data_root)
        .env_remove("WARP_SUITE_PREFIX")
        .output()
        .expect("run uninstall");
    assert!(uninstall.status.success(), "{}", text(&uninstall));
    assert!(!bin_root.join("warp-notes").exists());
    assert!(!bin_root.join("warp-installer").exists());
    assert!(!data_root.join("applications/warp-notes.desktop").exists());
    assert!(!data_root.join("shared/common.txt").exists());
    assert!(bin_root.join("user-tool").is_file(), "user files must stay");
    assert!(
        data_root.join("user-data.txt").is_file(),
        "user files must stay"
    );
    assert!(!home.join(".warp/bundle-install.json").exists());
    let apps_after = fs::read_to_string(home.join(".warp/apps.json")).expect("apps registry");
    assert!(!apps_after.contains("\"warp-notes\""), "{apps_after}");
    let packages_after: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(home.join(".warp/packages.json")).expect("packages registry"),
    )
    .expect("packages json");
    assert_eq!(
        packages_after["packages"],
        serde_json::json!({}),
        "a bundle uninstall clears the bundle's package records"
    );
}

#[test]
fn install_local_build_flags_are_validated() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();

    let both = run(home, &["install", "--local", "--build", "--dry-run"]);
    assert!(!both.status.success());
    assert!(
        text(&both).contains("pick --build or --dry-run"),
        "{}",
        text(&both)
    );

    let dirty = run(home, &["install", "--local", "--allow-dirty"]);
    assert!(!dirty.status.success());
    assert!(
        text(&dirty).contains("--allow-dirty requires --build"),
        "{}",
        text(&dirty)
    );

    let outside = run(home, &["install", "--build"]);
    assert!(!outside.status.success());
    assert!(
        text(&outside).contains("require --local"),
        "{}",
        text(&outside)
    );
}

#[test]
fn no_shortcut_flag_is_accepted_by_install_update_and_packages_on() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path();
    for args in [
        &["install", "--no-shortcut", "--help"][..],
        &["update", "--no-shortcut", "--help"][..],
        &["packages", "on", "app:demo", "--no-shortcut", "--help"][..],
    ] {
        let output = run(home, args);
        let rendered = text(&output);
        assert!(output.status.success(), "{rendered}");
        assert!(rendered.contains("--no-shortcut"), "{rendered}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn install_local_asks_before_closing_a_running_app() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).expect("mkdir home");
    let root = tmp.path().join("warp-suite");
    let app = root.join("apps/warp-demo-local-cli");
    write_file(
        &root.join("suite.toml"),
        "[suite]\nversion = \"0.1.0\"\n\n[apps.warp-demo-local-cli]\nrepo = \"https://invalid.invalid/demo.git\"\ntag = \"v0.1.0\"\n",
    );
    write_file(
        &app.join("app.toml"),
        "[app]\npackage = \"warp-demo-local-cli\"\ndisplay_name = \"Warp Demo CLI\"\n",
    );
    write_file(&app.join("version.toml"), "version = \"0.1.0\"\n");
    let payload = root.join("dist/linux-x64/warp-demo-local-cli/warp-demo-local-cli-0.1.0-linux");
    write_file(
        &payload.join("bin/warp-demo-local-cli"),
        "#!/bin/sh\necho demo\n",
    );
    write_file(
        &payload.join("applications/warp-demo-local-cli.desktop"),
        "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-demo-local-cli\n",
    );
    write_file(&payload.join("LICENSE"), "license");

    let bin_root = home.join("custom-bin");
    let data_root = home.join("custom-share");
    let running_dir = tmp.path().join("running");
    fs::create_dir_all(&running_dir).expect("mkdir running");
    let running = running_dir.join("warp-demo-local-cli");
    fs::copy("/bin/sleep", &running).expect("copy sleep");
    let mut permissions = fs::metadata(&running).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&running, permissions).expect("chmod");
    let mut child = spawn_sleep(&running);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fs::read_link(format!("/proc/{}/exe", child.id())).is_err()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let install = |extra: &[&str]| {
        let mut command = Command::new(binary());
        command
            .args(["install", "--local", "--root"])
            .arg(&root)
            .arg("--app")
            .arg("warp-demo-local-cli")
            .args(extra)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("WARP_SUITE_BIN", &bin_root)
            .env("XDG_BIN_HOME", &bin_root)
            .env("XDG_DATA_HOME", &data_root)
            .env_remove("WARP_SUITE_PREFIX")
            .output()
            .expect("run install")
    };

    let declined = install(&[]);
    let rendered = text(&declined);
    assert!(!declined.status.success(), "{rendered}");
    assert!(rendered.contains("running"), "{rendered}");
    assert!(rendered.contains("--yes"), "{rendered}");
    assert!(
        !home.join(".warp/channel-state.json").exists(),
        "a declined install must not write state"
    );
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_ok(),
        "a declined install must leave the app running"
    );

    let approved = install(&["--yes"]);
    let rendered = text(&approved);
    assert!(approved.status.success(), "{rendered}");
    assert!(bin_root.join("warp-demo-local-cli").is_file());
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_err(),
        "the approved install must close the app"
    );
    let _ = child.wait();
}

#[cfg(target_os = "linux")]
#[test]
fn uninstall_asks_before_closing_a_running_cli() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let home = tmp.path().join("home");
    let bin_root = home.join("custom-bin");
    fs::create_dir_all(&bin_root).expect("mkdir bin root");
    let target = bin_root.join("warp-demo-remove-cli");
    fs::copy("/bin/sleep", &target).expect("copy sleep");
    let mut permissions = fs::metadata(&target).expect("metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&target, permissions).expect("chmod");
    write_file(
        &home.join(".warp/channel-state.json"),
        &format!(
            "{{\n  \"schema_version\": 1,\n  \"apps\": {{\n    \"warp-demo-remove-cli\": {{\n      \"channel\": \"local\",\n      \"platform\": \"linux-x64\",\n      \"version\": \"0.1.0\",\n      \"commit\": \"abc\",\n      \"digest\": \"sha256:00\",\n      \"format\": \"dir\",\n      \"mode\": \"local\",\n      \"executable\": \"{}\",\n      \"files\": [\"{}\"]\n    }}\n  }}\n}}\n",
            target.display(),
            target.display()
        ),
    );
    let mut child = spawn_sleep(&target);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while fs::read_link(format!("/proc/{}/exe", child.id())).is_err()
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }

    let uninstall = |extra: &[&str]| {
        let mut command = Command::new(binary());
        command
            .args(["uninstall", "--app", "warp-demo-remove-cli"])
            .args(extra)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("WARP_SUITE_BIN", &bin_root)
            .env("XDG_BIN_HOME", &bin_root)
            .env("XDG_DATA_HOME", home.join("custom-share"))
            .env_remove("WARP_SUITE_PREFIX")
            .output()
            .expect("run uninstall")
    };

    let declined = uninstall(&[]);
    let rendered = text(&declined);
    assert!(!declined.status.success(), "{rendered}");
    assert!(rendered.contains("running"), "{rendered}");
    assert!(rendered.contains("--yes"), "{rendered}");
    assert!(target.is_file(), "a declined uninstall must keep the files");
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_ok(),
        "a declined uninstall must leave the CLI running"
    );

    let approved = uninstall(&["--yes"]);
    let rendered = text(&approved);
    assert!(approved.status.success(), "{rendered}");
    assert!(!target.exists());
    assert!(
        fs::read_link(format!("/proc/{}/exe", child.id())).is_err(),
        "the approved uninstall must close the CLI"
    );
    let _ = child.wait();
}

#[test]
fn help_lists_common_workflow_examples() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = run(tmp.path(), &["--help"]);
    assert!(output.status.success(), "{}", text(&output));
    let body = text(&output);
    assert!(body.contains("Examples:"), "{body}");
    for example in [
        "warp-installer setup --check  # Check app links and setup state without changing anything.",
        "warp-installer sync  # Fast-forward the suite and linked app checkouts on main.",
        "warp-installer sync --app warp-notes --check  # Check Warp Notes for updates without modifying the checkout.",
        "warp-installer install --local --build --app warp-notes  # Build Warp Notes without an archive and install it locally.",
        "warp-installer install --local --build  # Build and install all supported apps and configured plugins locally.",
        "warp-installer channel list  # Show configured channels, branches and allowed platforms.",
        "warp-installer channel set team <repo> --branch main --default --platform windows-x64  # Save team as a channel that accepts Windows publishes.",
        "warp-installer channel publish team --app warp-scribe  # Publish changed Warp Scribe artifacts to team.",
        "warp-installer channel publish team --retire plugin:example  # Withdraw a package from the team channel.",
        "warp-installer update --channel team  # Install team artifacts that differ from the installed state.",
    ] {
        assert!(
            body.contains(example),
            "missing `{example}` in help:\n{body}"
        );
    }
}

#[test]
fn version_names_the_engine_line() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = run(tmp.path(), &["--version"]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains(&format!("warp-installer {}", env!("CARGO_PKG_VERSION"))),
        "{}",
        text(&output)
    );
}

#[test]
fn build_dry_run_needs_changed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let output = run(tmp.path(), &["build", "--dry-run"]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        text(&output).contains("--dry-run requires --changed"),
        "{}",
        text(&output)
    );
}

#[test]
fn sync_fast_forwards_the_suite_checkout() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let checkout = tmp.path().join("warp-suite");
    let suite = RepoFixture::new(
        tmp.path(),
        "suite",
        checkout.clone(),
        &[(
            "suite.toml",
            "[suite]\nversion = \"0.1.0\"\n[kits]\ntag = \"kits-v0.1.0\"\n",
        )],
    );
    let before = suite.head();
    let after = suite.advance("note.txt", "updated\n");
    let root = checkout.to_str().expect("utf8");

    let check = run(tmp.path(), &["sync", "--root", root, "--check"]);
    assert!(!check.status.success(), "{}", text(&check));
    let check_text = text(&check);
    assert!(
        check_text.contains("suite") && check_text.contains("behind"),
        "{check_text}"
    );
    assert_eq!(suite.head(), before);

    let dry = run(tmp.path(), &["sync", "--root", root, "--dry-run"]);
    assert!(dry.status.success(), "{}", text(&dry));
    let dry_text = text(&dry);
    assert!(
        dry_text.contains("suite") && dry_text.contains("plan"),
        "{dry_text}"
    );
    assert_eq!(suite.head(), before);

    let updated = run(tmp.path(), &["sync", "--root", root]);
    assert!(updated.status.success(), "{}", text(&updated));
    let updated_text = text(&updated);
    assert!(
        updated_text.contains("suite") && updated_text.contains("updated"),
        "{updated_text}"
    );
    assert_eq!(suite.head(), after);

    let again = run(tmp.path(), &["sync", "--root", root]);
    assert!(again.status.success(), "{}", text(&again));
    assert!(text(&again).contains("up to date"), "{}", text(&again));
}

#[test]
fn sync_app_filter_leaves_the_suite_checkout_alone() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let checkout = tmp.path().join("warp-suite");
    let suite = RepoFixture::new(
        tmp.path(),
        "suite",
        checkout.clone(),
        &[(
            "suite.toml",
            "[suite]\nversion = \"0.1.0\"\n[kits]\ntag = \"kits-v0.1.0\"\n\
             [apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
        )],
    );
    let app = RepoFixture::new(
        tmp.path(),
        "demo",
        checkout.join("apps/demo"),
        &[("Cargo.toml", "[package]\nname = \"demo\"\n")],
    );
    let suite_before = suite.head();
    let suite_after = suite.advance("note.txt", "suite update\n");
    let app_after = app.advance(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.2.0\"\n",
    );
    let root = checkout.to_str().expect("utf8");

    let filtered = run(tmp.path(), &["sync", "--root", root, "--app", "demo"]);
    assert!(filtered.status.success(), "{}", text(&filtered));
    let filtered_text = text(&filtered);
    assert!(
        filtered_text.contains("demo") && filtered_text.contains("updated"),
        "{filtered_text}"
    );
    assert!(!filtered_text.contains("suite"), "{filtered_text}");
    assert_eq!(app.head(), app_after);
    assert_eq!(suite.head(), suite_before);

    let plain = run(tmp.path(), &["sync", "--root", root]);
    assert!(plain.status.success(), "{}", text(&plain));
    assert_eq!(suite.head(), suite_after);
}
