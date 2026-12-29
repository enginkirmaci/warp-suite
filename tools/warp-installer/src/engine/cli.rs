//! Command-line parsing for the delivery engine.

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use super::build::{self, BuildOptions};
use super::channel::{self, PublishOptions, UpdateContext, UpdateOptions};
use super::config::{Standalone, Suite, find_suite_root};
use super::install;
use super::package;
use super::packages::{self, CatalogOptions, CatalogState};
use super::plugins;
use super::running::{self, ClosePrompt};
use super::setup::{self, SetupOptions};
use super::suite;
use super::support::{canonicalize, host_platform, write_text};
use warpui_kit_platform::packages::{PackageId, PackageKind, PackageRegistry, SourceKind};

pub fn usage() -> &'static str {
    "\
warp-installer engine commands, grouped by what you are doing:

Develop
  setup [--root DIR] [--source DIR] [--check] [--dry-run] [--no-clone] [--replace-target]
        clone missing app and pinned plugin repositories, link them into apps/ and plugins/,
        and repair app target and kit links
  sync [--root DIR] [--app NAME]... [--plugin NAME]... [--check] [--dry-run]
        fast-forward the suite checkout and linked app and plugin checkouts;
        --app/--plugin narrow the run to those entries
  build [--root DIR] [--app NAME]... [--plugin NAME]... [--changed] [--dry-run] [--allow-dirty]
        build apps and plugin packages and write their canonical payloads and platform packages;
        --app/--plugin narrow the scope to those entries; --changed builds only packages whose
        fingerprint changed, --dry-run only reports

Release
  build --standalone [--root APP_DIR] [--allow-dirty]
        build one app from its own repository (used by the app release workflow)
  kit build
        write the kit source snapshot, fact file and checksums under dist/kits/,
        named by the kit line ([kit].version), not by the suite version
  suite assemble --version V [--artifacts DIR] [--out DIR] [--helper-linux PATH] [--helper-windows PATH]
        assemble the combined suite from pinned app releases and configured plugin packages
        without rebuilding them

Publish
  channel list
  channel set <name> <repo> [--branch BRANCH] [--default] [--platform PLATFORM]...
        platforms default to the current host for a new channel and are preserved otherwise
  channel default <name>
  channel publish [NAME] [--app NAME]... [--plugin NAME]... [--retire PACKAGE-ID]... [--local] [--no-sync] [--dry-run]
        sync apps and plugin checkouts, build only changed packages, and publish their artifact
        tags and manifest; --app/--plugin narrow the scope; --retire withdraws a package from the
        channel on this platform (full publish also retires packages no longer configured);
        --local publishes the payloads that local builds already produced under dist/

Install
  install [--bundle DIR] [--no-shortcut] [--yes]
        install an extracted combined suite bundle for the current user
  install --local [--root DIR] [--app NAME]... [--plugin NAME]... [--build] [--allow-dirty] [--dry-run] [--no-shortcut] [--yes]
        install local dist builds (apps and/or configured plugins); --build builds them first;
        without selectors all apps and configured plugins are selected; dirty trees allowed
  update [--channel NAME] [--app NAME]... [--only-missing] [--adopt] [--dry-run] [--no-shortcut] [--yes]
        fetch only artifacts whose digest differs from the installed state and install them;
        channel plugin packages update too unless --app selects apps only; packages the
        channel retired are removed when they came from that channel
  uninstall [--app NAME]... | --all | --bundle [--yes]
        remove channel- or locally-installed apps and their recorded files

  On Windows, installing an app creates its Start Menu shortcut. Pass
  --no-shortcut to install, update or packages on to skip creating shortcuts.

  install, update and uninstall check for running suite apps and their CLI
  companions before replacing or removing files. They list them and ask before
  closing; Enter or yes approves closing, no aborts, and --yes approves closing
  without asking. Without an interactive terminal they refuse to continue while
  such processes run.

Inspect
  status
        show configured channels and managed installs
  packages list [--installed|--available] [--kind app|plugin] [--channel NAME]
        list installed and available app and plugin packages from channels,
        suite bundles, local builds and recorded local plugins
  packages on <package-id> [--source channel|suite|local-build|local-plugin] [--channel NAME] [--dry-run] [--no-shortcut] [--yes]
        install an app or plugin package and its missing dependencies from a known source;
        --dry-run prints the resolved plan without changing anything
  packages off <package-id> [--dry-run] [--yes]
        remove an app or plugin package and only its owned files and registrations;
        refuses while another installed package requires it
  version | --version
        print the delivery engine's version

Examples:
  warp-installer setup --check  # Check app links and setup state without changing anything.
  warp-installer sync  # Fast-forward the suite and linked app checkouts on main.
  warp-installer sync --app warp-notes --check  # Check Warp Notes for updates without modifying the checkout.
  warp-installer install --local --build --app warp-notes  # Build Warp Notes without an archive and install it locally.
  warp-installer install --local --build  # Build and install all supported apps and configured plugins locally.
  warp-installer install --local --build --plugin pomodoro  # Build and install one plugin package locally.
  warp-installer channel list  # Show configured channels, branches and allowed platforms.
  warp-installer channel set team <repo> --branch main --default --platform windows-x64  # Save team as a channel that accepts Windows publishes.
  warp-installer channel publish team --app warp-scribe  # Publish changed Warp Scribe artifacts to team.
  warp-installer channel publish team --retire plugin:example  # Withdraw a package from the team channel.
  warp-installer channel publish team --local  # Publish local builds without syncing or rebuilding.
  warp-installer update --channel team  # Install team artifacts that differ from the installed state.
  warp-installer build --changed --dry-run  # Report which apps would rebuild without starting a build.
  warp-installer packages list --kind plugin  # Show plugin packages from every known source.
  warp-installer packages on plugin:pomodoro  # Install a plugin package and any missing dependencies.
  warp-installer --version  # Print the delivery engine version.
"
}

pub fn run(args: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    let rest = &args[1..];
    match command {
        "setup" => setup_command(rest),
        "sync" => sync_command(rest),
        "build" => build_command(rest),
        "channel" => channel_command(rest),
        "update" => update_command(rest, registry_path),
        "install" => install_command(rest, registry_path),
        "uninstall" => uninstall_command(rest, registry_path),
        "status" => status_command(rest),
        "packages" => packages_command(rest, registry_path),
        "suite" => suite_command(rest),
        "kit" => kit_command(rest),
        "help" | "--help" | "-h" => {
            print!("{}", usage());
            Ok(())
        }
        other => bail!("unknown command `{other}`\n\n{}", usage()),
    }
}

fn suite_root(root: Option<&Path>) -> anyhow::Result<PathBuf> {
    match root {
        Some(root) => {
            Ok(canonicalize(root).with_context(|| format!("resolve {}", root.display()))?)
        }
        None => find_suite_root(&std::env::current_dir().context("read current directory")?),
    }
}

fn value<'a>(args: &'a [String], index: &mut usize, option: &str) -> anyhow::Result<&'a str> {
    *index += 1;
    args.get(*index)
        .map(String::as_str)
        .ok_or_else(|| anyhow::anyhow!("{option} needs a value"))
}

fn prompt_stdin(question: &str) -> anyhow::Result<String> {
    if !std::io::stdin().is_terminal() {
        bail!(
            "no channel configured and stdin is not interactive; run `warp-installer channel set <name> <repo>` first"
        );
    }
    print!("{question}");
    std::io::stdout().flush().context("flush prompt")?;
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("read channel repository")?;
    Ok(line.trim().to_string())
}

fn confirm_stdin(question: &str) -> anyhow::Result<bool> {
    if !std::io::stdin().is_terminal() {
        bail!(
            "running suite apps or CLIs must be closed first, but stdin is not interactive; \
             close them and retry, or pass --yes to let warp-installer close them"
        );
    }
    print!("{question}");
    std::io::stdout().flush().context("flush prompt")?;
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("read answer")?;
    Ok(confirm_answer(&line))
}

/// An empty answer (Enter) confirms, matching the prompt's `[Y/n]` default.
fn confirm_answer(line: &str) -> bool {
    let answer = line.trim().to_ascii_lowercase();
    answer.is_empty() || answer == "y" || answer == "yes"
}

fn setup_command(args: &[String]) -> anyhow::Result<()> {
    let mut root = None;
    let mut source = None;
    let mut check = false;
    let mut dry_run = false;
    let mut clone_missing = true;
    let mut replace_target = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => root = Some(PathBuf::from(value(args, &mut index, "--root")?)),
            "--source" => source = Some(PathBuf::from(value(args, &mut index, "--source")?)),
            "--check" => check = true,
            "--dry-run" => dry_run = true,
            "--no-clone" => clone_missing = false,
            "--replace-target" => replace_target = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for setup\n\n{}", usage()),
        }
        index += 1;
    }
    let root = suite_root(root.as_deref())?;
    let source = source.unwrap_or_else(|| root.parent().unwrap_or(&root).to_path_buf());
    setup::setup(
        &root,
        &SetupOptions {
            source,
            check,
            dry_run,
            clone_missing,
            replace_target,
        },
    )
}

fn sync_command(args: &[String]) -> anyhow::Result<()> {
    let mut root = None;
    let mut apps = Vec::new();
    let mut plugin_names = Vec::new();
    let mut check = false;
    let mut dry_run = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => root = Some(PathBuf::from(value(args, &mut index, "--root")?)),
            "--app" => apps.push(value(args, &mut index, "--app")?.to_string()),
            "--plugin" => plugin_names.push(value(args, &mut index, "--plugin")?.to_string()),
            "--check" => check = true,
            "--dry-run" => dry_run = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for sync\n\n{}", usage()),
        }
        index += 1;
    }
    let root = suite_root(root.as_deref())?;
    let mut results = Vec::new();
    if apps.is_empty() && plugin_names.is_empty() {
        results.push(setup::sync_suite(&root, check, dry_run));
    }
    // Load the pin table after the suite fast-forward so an updated suite.toml
    // selects the apps it names.
    let suite = Suite::load(&root)?;
    if !apps.is_empty() || plugin_names.is_empty() {
        results.extend(setup::sync_apps(&suite, &apps, check, dry_run)?);
    }
    if !plugin_names.is_empty() || apps.is_empty() {
        results.extend(setup::sync_plugins(&suite, &plugin_names, check, dry_run)?);
    }
    let failed = setup::report_sync(&results);
    if failed > 0 {
        bail!("{failed} checkout(s) need attention");
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct BuildRecord {
    #[serde(default = "record_schema")]
    schema_version: u32,
    #[serde(default)]
    apps: BTreeMap<String, String>,
    #[serde(default)]
    plugins: BTreeMap<String, String>,
}

fn record_schema() -> u32 {
    1
}

fn load_record(path: &Path) -> BuildRecord {
    fs_read(path)
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(|record: &BuildRecord| record.schema_version == 1)
        .unwrap_or_default()
}

fn fs_read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn save_record(path: &Path, record: &BuildRecord) -> anyhow::Result<()> {
    let mut text = serde_json::to_string_pretty(record).context("serialize build record")?;
    text.push('\n');
    write_text(path, &text)
}

fn build_command(args: &[String]) -> anyhow::Result<()> {
    let mut root = None;
    let mut apps = Vec::new();
    let mut plugin_names = Vec::new();
    let mut standalone = false;
    let mut allow_dirty = false;
    let mut changed = false;
    let mut dry_run = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--root" => root = Some(PathBuf::from(value(args, &mut index, "--root")?)),
            "--app" => apps.push(value(args, &mut index, "--app")?.to_string()),
            "--plugin" => plugin_names.push(value(args, &mut index, "--plugin")?.to_string()),
            "--standalone" => standalone = true,
            "--allow-dirty" => allow_dirty = true,
            "--changed" => changed = true,
            "--dry-run" => dry_run = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for build\n\n{}", usage()),
        }
        index += 1;
    }
    if dry_run && !changed {
        bail!("--dry-run requires --changed");
    }
    let platform = host_platform();
    let options = BuildOptions {
        require_clean: !allow_dirty && !dry_run,
    };
    if standalone {
        if !apps.is_empty() {
            bail!("--app cannot be combined with --standalone");
        }
        if !plugin_names.is_empty() {
            bail!("--plugin cannot be combined with --standalone");
        }
        let root = root.unwrap_or(std::env::current_dir().context("read current directory")?);
        let app = Standalone::load(&root)?;
        if !app.supports(platform) {
            bail!("{} does not support {platform}", app.app_id);
        }
        let record_path = root.join(".build").join("warp-suite-build.json");
        if changed {
            let mut record = load_record(&record_path);
            let fingerprint = build::fingerprint_standalone(&app)?;
            let archive_name = package::archive_name(&app.app_id, &app.version, platform)?;
            let archive = root.join("dist").join(&archive_name);
            if !fingerprint.dirty
                && record.apps.get(&app.app_id) == Some(&fingerprint.value)
                && archive.is_file()
            {
                println!("unchanged    {}", app.app_id);
                return Ok(());
            }
            if dry_run {
                println!(
                    "would build  {}: {}",
                    app.app_id,
                    short_commit(&fingerprint.commit)
                );
                return Ok(());
            }
            let info = build::build_standalone_app(&app, &options)?;
            record
                .apps
                .insert(app.app_id.clone(), info.fingerprint.clone());
            record.schema_version = 1;
            save_record(&record_path, &record)?;
            print_package(&info);
            return Ok(());
        }
        let info = build::build_standalone_app(&app, &options)?;
        print_package(&info);
        return Ok(());
    }

    let root = suite_root(root.as_deref())?;
    let suite = Suite::load(&root)?;
    // Without selectors every configured app and plugin is built. `--app`
    // keeps the existing app-only scope; `--plugin` selects plugins alone
    // (and rejects an unknown entry before any work starts). Both may be
    // combined to build a chosen subset of each kind.
    let build_apps = !apps.is_empty() || plugin_names.is_empty();
    let build_plugins = !plugin_names.is_empty() || apps.is_empty();
    let selected_apps = if build_apps {
        suite.select(&apps)?
    } else {
        Vec::new()
    };
    let selected_plugins = if build_plugins {
        plugins::suite_plugins_for(&suite, &plugin_names)?
    } else {
        Vec::new()
    };
    let record_path = root.join(".build").join("warp-suite-build.json");
    let mut record = if changed {
        load_record(&record_path)
    } else {
        BuildRecord::default()
    };
    let mut failed_apps = Vec::new();
    for app in selected_apps {
        if !app.supports(platform) {
            if apps.is_empty() {
                println!("skip         {}: not built on {platform}", app.name);
            } else {
                println!("error        {}: not available on {platform}", app.name);
                failed_apps.push(app.name.clone());
            }
            continue;
        }
        if changed {
            let fingerprint = match build::fingerprint_suite(&suite, app) {
                Ok(fingerprint) => fingerprint,
                Err(error) => {
                    println!("error        {}: {error:#}", app.name);
                    failed_apps.push(app.name.clone());
                    continue;
                }
            };
            if !fingerprint.dirty
                && record.apps.get(&app.name) == Some(&fingerprint.value)
                && built_archive(&root, app, platform)?.is_file()
            {
                println!("unchanged    {}", app.name);
                continue;
            }
            if dry_run {
                println!(
                    "would build  {}: {}",
                    app.name,
                    short_commit(&fingerprint.commit)
                );
                continue;
            }
        }
        match build::build_suite_app(&suite, app, &options) {
            Ok(info) => {
                print_package(&info);
                record
                    .apps
                    .insert(app.name.clone(), info.fingerprint.clone());
            }
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                failed_apps.push(app.name.clone());
            }
        }
    }
    let mut failed_plugins = Vec::new();
    for plugin in &selected_plugins {
        if !plugin.manifest.supports(platform) {
            if plugin_names.is_empty() {
                println!("skip         {}: not built on {platform}", plugin.id);
            } else {
                println!(
                    "error        {}: not available on {platform} (platforms: {})",
                    plugin.id,
                    plugin.manifest.platforms.join(", ")
                );
                failed_plugins.push(plugin.entry.clone());
            }
            continue;
        }
        if changed {
            let fingerprint = match build::fingerprint_plugin(plugin) {
                Ok(fingerprint) => fingerprint,
                Err(error) => {
                    println!("error        {}: {error:#}", plugin.id);
                    failed_plugins.push(plugin.entry.clone());
                    continue;
                }
            };
            let archive = match build::plugin_archive_path(&root, plugin, platform) {
                Ok(archive) => archive,
                Err(error) => {
                    println!("error        {}: {error:#}", plugin.id);
                    failed_plugins.push(plugin.entry.clone());
                    continue;
                }
            };
            if !fingerprint.dirty
                && record.plugins.get(&plugin.entry) == Some(&fingerprint.value)
                && archive.is_file()
            {
                println!("unchanged    {}", plugin.id);
                continue;
            }
            if dry_run {
                println!(
                    "would build  {}: {}",
                    plugin.id,
                    short_commit(&fingerprint.commit)
                );
                continue;
            }
        }
        match build::build_suite_plugin(&suite, plugin, &options) {
            Ok(info) => {
                print_plugin_package(&info);
                record
                    .plugins
                    .insert(plugin.entry.clone(), info.fingerprint.clone());
            }
            Err(error) => {
                println!("error        {}: {error:#}", plugin.id);
                failed_plugins.push(plugin.entry.clone());
            }
        }
    }
    if changed && !dry_run {
        record.schema_version = 1;
        save_record(&record_path, &record)?;
    }
    let mut failures = Vec::new();
    if !failed_apps.is_empty() {
        failures.push(format!(
            "{} app build(s) failed: {}",
            failed_apps.len(),
            failed_apps.join(", ")
        ));
    }
    if !failed_plugins.is_empty() {
        failures.push(format!(
            "{} plugin build(s) failed: {}",
            failed_plugins.len(),
            failed_plugins.join(", ")
        ));
    }
    if !failures.is_empty() {
        bail!("{}", failures.join("; "));
    }
    Ok(())
}

fn built_archive(root: &Path, app: &super::config::App, platform: &str) -> anyhow::Result<PathBuf> {
    let version = app.version()?;
    let name = package::archive_name(&app.name, &version, platform)?;
    Ok(root.join("dist").join(platform).join(&app.name).join(name))
}

fn short_commit(commit: &str) -> &str {
    &commit[..commit.len().min(7)]
}

fn print_package(info: &build::PackageInfo) {
    println!(
        "built        {}: {} [{}]",
        info.app_id, info.version, info.platform
    );
    println!("  archive    {} ({})", info.archive.display(), info.digest);
}

fn print_plugin_package(info: &build::PluginPackageInfo) {
    println!(
        "built        {}: {} [{}]",
        info.id, info.version, info.platform
    );
    let requires = if info.requires.is_empty() {
        "-".to_string()
    } else {
        info.requires
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!("  requires   {requires}");
    if let Some(executable) = &info.executable {
        println!("  executable {executable}");
    }
    if let Some(library) = &info.library {
        println!("  library    {library}");
    }
    println!("  archive    {} ({})", info.archive.display(), info.digest);
}

fn print_payload(info: &build::BuiltPayload) {
    println!(
        "built        {}: {} [{}]",
        info.app_id, info.version, info.platform
    );
    println!("  payload    {}", info.payload_dir.display());
}

fn channel_command(args: &[String]) -> anyhow::Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    let rest = &args[1..];
    match sub {
        "list"
            if rest
                .iter()
                .any(|arg| matches!(arg.as_str(), "-h" | "--help")) =>
        {
            println!("{}", usage());
            Ok(())
        }
        "list" => channel_list(rest),
        "set" => channel_set(rest),
        "default"
            if rest
                .iter()
                .any(|arg| matches!(arg.as_str(), "-h" | "--help")) =>
        {
            println!("{}", usage());
            Ok(())
        }
        "default" => channel_default(rest),
        "publish"
            if rest
                .iter()
                .any(|arg| matches!(arg.as_str(), "-h" | "--help")) =>
        {
            println!("{}", usage());
            Ok(())
        }
        "publish" => channel_publish(rest),
        "help" | "--help" | "-h" => {
            println!("{}", usage());
            Ok(())
        }
        other => bail!("unknown channel command `{other}`\n\n{}", usage()),
    }
}

fn channel_config_path() -> PathBuf {
    channel::channels_file()
}

fn platform_label(platforms: &[String]) -> String {
    if platforms.is_empty() {
        "all".to_string()
    } else {
        platforms.join(", ")
    }
}

fn channel_list(rest: &[String]) -> anyhow::Result<()> {
    if !rest.is_empty() {
        bail!("channel list takes no options");
    }
    let config = channel::load_channels(&channel_config_path())?;
    if config.channels.is_empty() {
        println!("no channels configured");
        return Ok(());
    }
    for (name, channel) in &config.channels {
        let marker = if config.default.as_deref() == Some(name) {
            "*"
        } else {
            " "
        };
        println!(
            "{marker} {name}\t{} ({}) platforms: {}",
            channel.repo,
            channel.branch,
            platform_label(&channel.platforms)
        );
    }
    Ok(())
}

fn channel_set(rest: &[String]) -> anyhow::Result<()> {
    let mut name = None;
    let mut repo = None;
    let mut branch = None;
    let mut make_default = false;
    let mut platforms = Vec::new();
    let mut platforms_set = false;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--branch" => branch = Some(value(rest, &mut index, "--branch")?.to_string()),
            "--default" => make_default = true,
            "--platform" => {
                platforms.push(value(rest, &mut index, "--platform")?.to_string());
                platforms_set = true;
            }
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other if other.starts_with('-') => bail!("unknown option `{other}` for channel set"),
            other => {
                if name.is_none() {
                    name = Some(other.to_string());
                } else if repo.is_none() {
                    repo = Some(other.to_string());
                } else {
                    bail!("channel set takes a name and a repo");
                }
            }
        }
        index += 1;
    }
    let name = name.ok_or_else(|| anyhow::anyhow!("channel set needs a name"))?;
    let repo = repo.ok_or_else(|| anyhow::anyhow!("channel set needs a repository"))?;
    channel::set_channel(
        &channel_config_path(),
        &name,
        &repo,
        branch.as_deref(),
        platforms_set.then_some(platforms.as_slice()),
        make_default,
    )
}

fn channel_default(rest: &[String]) -> anyhow::Result<()> {
    if rest.len() != 1 {
        bail!("channel default takes exactly one channel name");
    }
    let name = &rest[0];
    let path = channel_config_path();
    let mut config = channel::load_channels(&path)?;
    if !config.channels.contains_key(name) {
        bail!("unknown channel `{name}`; add it with `warp-installer channel set`");
    }
    config.default = Some(name.clone());
    channel::save_channels(&path, &config)
}

struct PublishCli {
    name: Option<String>,
    apps: Vec<String>,
    plugins: Vec<String>,
    retire: Vec<String>,
    root: Option<PathBuf>,
    sync: bool,
    local: bool,
    dry_run: bool,
}

fn parse_publish(rest: &[String]) -> anyhow::Result<PublishCli> {
    let mut parsed = PublishCli {
        name: None,
        apps: Vec::new(),
        plugins: Vec::new(),
        retire: Vec::new(),
        root: None,
        sync: true,
        local: false,
        dry_run: false,
    };
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--channel" => {
                let name = value(rest, &mut index, "--channel")?;
                if parsed.name.is_some() {
                    bail!("channel name given twice");
                }
                parsed.name = Some(name.to_string());
            }
            "--app" => parsed
                .apps
                .push(value(rest, &mut index, "--app")?.to_string()),
            "--plugin" => parsed
                .plugins
                .push(value(rest, &mut index, "--plugin")?.to_string()),
            "--retire" => parsed
                .retire
                .push(value(rest, &mut index, "--retire")?.to_string()),
            "--root" => parsed.root = Some(PathBuf::from(value(rest, &mut index, "--root")?)),
            "--no-sync" => parsed.sync = false,
            "--local" => parsed.local = true,
            "--dry-run" => parsed.dry_run = true,
            "-h" | "--help" => bail!("{}", usage()),
            other if other.starts_with('-') => {
                bail!("unknown option `{other}` for channel publish")
            }
            other => {
                if parsed.name.is_some() {
                    bail!("unexpected argument `{other}`");
                }
                parsed.name = Some(other.to_string());
            }
        }
        index += 1;
    }
    Ok(parsed)
}

fn channel_publish(rest: &[String]) -> anyhow::Result<()> {
    let cli = parse_publish(rest)?;
    let (name, config) = channel::resolve_channel(
        &channel_config_path(),
        cli.name.as_deref(),
        true,
        &mut |question| prompt_stdin(question),
    )?;
    let root = suite_root(cli.root.as_deref())?;
    let mut suite = Suite::load(&root)?;
    let mut blocked = Vec::new();
    let mut blocked_plugins = Vec::new();
    let retire_requested = !cli.retire.is_empty();
    let publish_apps = !cli.apps.is_empty() || (cli.plugins.is_empty() && !retire_requested);
    let publish_plugins = !cli.plugins.is_empty() || (cli.apps.is_empty() && !retire_requested);
    if cli.local {
        if cli.dry_run {
            println!(
                "dry run: local builds will be published; app and plugin checkouts were not synced"
            );
        }
    } else if cli.sync && !cli.dry_run {
        let mut results = Vec::new();
        if publish_apps {
            results.extend(setup::sync_apps(&suite, &cli.apps, false, false)?);
        }
        if publish_plugins {
            results.extend(setup::sync_plugins(&suite, &cli.plugins, false, false)?);
        }
        setup::report_sync(&results);
        for result in &results {
            if result.outcome.is_error() {
                if let Some(entry) = result.name.strip_prefix("plugin:") {
                    blocked_plugins.push(entry.to_string());
                } else {
                    blocked.push(result.name.clone());
                }
            }
        }
        suite = Suite::load(&root)?;
    } else if !cli.dry_run {
        println!("no-sync: using the current app and plugin checkouts without fetching");
    } else if cli.dry_run {
        println!("dry run: app and plugin checkouts were not synced");
    }
    let summary = channel::publish(
        &config,
        &name,
        &suite,
        &PublishOptions {
            apps: cli.apps,
            plugins: cli.plugins,
            retire: cli.retire,
            dry_run: cli.dry_run,
            local: cli.local,
            blocked,
            blocked_plugins,
        },
    )?;
    println!(
        "channel {name}: {} built, {} reused, {} retired, {} unavailable, {} failed",
        summary.built.len(),
        summary.reused.len(),
        summary.retired.len(),
        summary.unavailable.len(),
        summary.failed.len()
    );
    if summary.built.is_empty()
        && summary.reused.is_empty()
        && summary.retired.is_empty()
        && !summary.unavailable.is_empty()
    {
        if cli.local {
            eprintln!(
                "hint: no local build was publishable; run `warp-installer install --local --build` first"
            );
        } else if !cli.sync {
            eprintln!(
                "hint: --no-sync only skips the fetch; a source publish still needs a clean main \
                 checkout. Use `warp-installer channel publish {name} --local` to publish the \
                 existing local builds."
            );
        } else {
            eprintln!(
                "hint: the selected checkouts were not clean, on main, or could not be synced; a \
                 source publish only builds from a clean main checkout. Use `warp-installer \
                 channel publish {name} --local` to publish the existing local builds."
            );
        }
    }
    if !summary.failed.is_empty() {
        bail!(
            "{} package build(s) failed: {}",
            summary.failed.len(),
            summary.failed.join(", ")
        );
    }
    Ok(())
}

fn update_command(args: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let mut channel_name = None;
    let mut apps = Vec::new();
    let mut only_missing = false;
    let mut adopt = false;
    let mut dry_run = false;
    let mut no_shortcut = false;
    let mut yes = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--channel" => channel_name = Some(value(args, &mut index, "--channel")?.to_string()),
            "--app" => apps.push(value(args, &mut index, "--app")?.to_string()),
            "--only-missing" => only_missing = true,
            "--adopt" => adopt = true,
            "--dry-run" => dry_run = true,
            "--no-shortcut" => no_shortcut = true,
            "--yes" | "-y" => yes = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for update\n\n{}", usage()),
        }
        index += 1;
    }
    let (name, config) = channel::resolve_channel(
        &channel_config_path(),
        channel_name.as_deref(),
        true,
        &mut |question| prompt_stdin(question),
    )?;
    let mut context = UpdateContext::from_env();
    context.registry_path = registry_path.to_path_buf();
    let mut ask = |question: &str| confirm_stdin(question);
    let mut close = if yes {
        ClosePrompt::Yes
    } else {
        ClosePrompt::Ask(&mut ask)
    };
    let summary = channel::update(
        &config,
        &name,
        &UpdateOptions {
            apps,
            only_missing,
            adopt,
            dry_run,
            no_shortcut,
        },
        &context,
        &mut close,
    )?;
    println!(
        "channel {name}: {} installed, {} updated, {} retired, {} skipped, {} failed",
        summary.installed.len(),
        summary.updated.len(),
        summary.retired.len(),
        summary.skipped.len(),
        summary.failed.len()
    );
    if !summary.failed.is_empty() {
        bail!(
            "{} app(s) failed: {}",
            summary.failed.len(),
            summary.failed.join(", ")
        );
    }
    Ok(())
}

fn uninstall_command(args: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let mut apps = Vec::new();
    let mut all = false;
    let mut bundle = false;
    let mut yes = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--app" => apps.push(value(args, &mut index, "--app")?.to_string()),
            "--all" => all = true,
            "--bundle" => bundle = true,
            "--yes" | "-y" => yes = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for uninstall\n\n{}", usage()),
        }
        index += 1;
    }
    let mut ask = |question: &str| confirm_stdin(question);
    let mut close = if yes {
        ClosePrompt::Yes
    } else {
        ClosePrompt::Ask(&mut ask)
    };
    if bundle {
        if all || !apps.is_empty() {
            bail!("pick --bundle, --all, or --app, not more than one");
        }
        let packages = PackageRegistry::open();
        let removed = install::uninstall_bundle(
            &install::bundle_state_file(),
            registry_path,
            &packages,
            &mut close,
        )?;
        println!("uninstalled bundle ({removed} files)");
        return Ok(());
    }
    if all && !apps.is_empty() {
        bail!("pick --all or --app, not both");
    }
    if !all && apps.is_empty() {
        bail!("uninstall needs --app NAME or --all");
    }
    let state_path = install::state_file();
    let mut state = install::load_state(&state_path)?;
    let before_state = state.clone();
    let names: Vec<String> = if all {
        state.apps.keys().cloned().collect()
    } else {
        for name in &apps {
            if !state.apps.contains_key(name) {
                bail!("`{name}` is not managed by this helper");
            }
        }
        apps
    };
    let mut targets = Vec::new();
    for name in &names {
        if let Some(installed) = state.apps.get(name) {
            targets.extend(installed.files.iter().cloned());
        }
    }
    running::close_running(&targets, &mut close)?;
    let package_registry = install::package_registry_for(&state_path);
    let raw_packages = package_registry.load().with_context(|| {
        format!(
            "read package registry {}",
            package_registry.path().display()
        )
    })?;
    let removed_ids: Vec<PackageId> = names
        .iter()
        .map(|name| {
            let local = before_state
                .apps
                .get(name)
                .is_some_and(|installed| installed.mode == "local" || installed.channel == "local");
            packages::legacy_package_id(name, local)
        })
        .collect::<anyhow::Result<_>>()?;
    let mut registry_baseline = raw_packages.clone();
    for (name, removed_id) in names.into_iter().zip(removed_ids.iter().cloned()) {
        let Some(installed) = state.apps.get(&name).cloned() else {
            continue;
        };
        let removed = install::uninstall(&name, &installed, registry_path, &mut close)?;
        state.apps.remove(&name);
        install::save_state(&state_path, &state)?;
        packages::write_registry_transition(
            &package_registry,
            &registry_baseline,
            &state,
            &[],
            std::slice::from_ref(&removed_id),
        )?;
        registry_baseline.remove(&removed_id);
        println!("uninstalled  {name} ({removed} files)");
    }
    Ok(())
}

fn install_command(args: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let mut bundle = None;
    let mut local = false;
    let mut apps = Vec::new();
    let mut plugin_names = Vec::new();
    let mut root = None;
    let mut dry_run = false;
    let mut build_local = false;
    let mut allow_dirty = false;
    let mut no_shortcut = false;
    let mut yes = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--bundle" => {
                bundle = Some(PathBuf::from(value(args, &mut index, "--bundle")?));
            }
            "--local" => local = true,
            "--app" => apps.push(value(args, &mut index, "--app")?.to_string()),
            "--plugin" => plugin_names.push(value(args, &mut index, "--plugin")?.to_string()),
            "--root" => root = Some(PathBuf::from(value(args, &mut index, "--root")?)),
            "--dry-run" => dry_run = true,
            "--build" => build_local = true,
            "--allow-dirty" => allow_dirty = true,
            "--no-shortcut" => no_shortcut = true,
            "--yes" | "-y" => yes = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for install\n\n{}", usage()),
        }
        index += 1;
    }
    let mut ask = |question: &str| confirm_stdin(question);
    let mut close = if yes {
        ClosePrompt::Yes
    } else {
        ClosePrompt::Ask(&mut ask)
    };
    let install_options = install::InstallOptions { no_shortcut };
    if local {
        if bundle.is_some() {
            bail!("pick --bundle or --local, not both");
        }
        if build_local && dry_run {
            bail!("pick --build or --dry-run, not both");
        }
        if allow_dirty && !build_local {
            bail!("--allow-dirty requires --build");
        }
        // A combined bundle owns app installation mode, not plugin packages:
        // plugin-only local runs may proceed while an indexed or legacy
        // bundle is installed (individual plugin conflicts are reported below).
        let apps_in_scope = !apps.is_empty() || plugin_names.is_empty();
        if apps_in_scope
            && install::bundle_state_installed(&install::load_bundle_state(
                &install::bundle_state_file(),
            )?)
        {
            bail!(
                "a combined suite bundle is installed; run `warp-installer uninstall --bundle` \
                 before installing local app builds"
            );
        }
        let root = suite_root(root.as_deref())?;
        if build_local {
            let report = build_local_packages(&root, &apps, &plugin_names)?;
            if report.failed.is_empty() {
                let summary = install::install_local(
                    &root,
                    &apps,
                    &plugin_names,
                    dry_run,
                    registry_path,
                    &install::InstallRoots::from_env(),
                    &install::state_file(),
                    &install_options,
                    &mut close,
                )?;
                println!(
                    "local install: {} installed, {} updated, {} skipped",
                    summary.installed.len(),
                    summary.updated.len(),
                    summary.skipped.len()
                );
            } else {
                // Install whatever built successfully instead of letting one
                // failed app keep built plugins out of Station.
                if !report.built_apps.is_empty() || !report.built_plugins.is_empty() {
                    let summary = install::install_local(
                        &root,
                        &report.built_apps,
                        &report.built_plugins,
                        dry_run,
                        registry_path,
                        &install::InstallRoots::from_env(),
                        &install::state_file(),
                        &install_options,
                        &mut close,
                    )?;
                    println!(
                        "local install: {} installed, {} updated, {} skipped",
                        summary.installed.len(),
                        summary.updated.len(),
                        summary.skipped.len()
                    );
                }
                bail!("builds failed: {}", report.failed.join("; "));
            }
        } else {
            let summary = install::install_local(
                &root,
                &apps,
                &plugin_names,
                dry_run,
                registry_path,
                &install::InstallRoots::from_env(),
                &install::state_file(),
                &install_options,
                &mut close,
            )?;
            println!(
                "local install: {} installed, {} updated, {} skipped",
                summary.installed.len(),
                summary.updated.len(),
                summary.skipped.len()
            );
        }
        return Ok(());
    }
    if !apps.is_empty()
        || !plugin_names.is_empty()
        || root.is_some()
        || dry_run
        || build_local
        || allow_dirty
    {
        bail!("--app, --plugin, --root, --dry-run, --build and --allow-dirty require --local");
    }
    let channel_state = install::load_state(&install::state_file())?;
    let bundle = bundle.unwrap_or(std::env::current_dir().context("read current directory")?);
    let indexed = package::load_index(&bundle)?.is_some();
    if indexed {
        if let Some((name, _)) = channel_state.apps.iter().next() {
            bail!(
                "`{name}` is installed from a channel or local build; run `warp-installer \
                 uninstall --app {name}` (or `--all`) before installing a combined suite bundle"
            );
        }
    } else if let Some((name, _)) = channel_state
        .apps
        .iter()
        .find(|(_, installed)| installed.channel == "local")
    {
        bail!(
            "local build for `{name}` is installed; run `warp-installer uninstall --app {name}` \
             (or `--all`) before installing a combined bundle"
        );
    }
    let packages = PackageRegistry::open();
    let state = install::install_bundle(
        &bundle,
        &install::InstallRoots::from_env(),
        registry_path,
        &packages,
        &install::bundle_state_file(),
        &install_options,
        &mut close,
    )?;
    let plugins = state
        .packages
        .iter()
        .filter(|id| id.kind() == PackageKind::Plugin)
        .count();
    if plugins == 0 {
        println!(
            "installed bundle: {} files, {} app(s)",
            state.files.len(),
            state.apps.len()
        );
    } else {
        println!(
            "installed bundle: {} files, {} app(s), {} plugin(s)",
            state.files.len(),
            state.apps.len(),
            plugins
        );
    }
    Ok(())
}

struct LocalBuildReport {
    built_apps: Vec<String>,
    built_plugins: Vec<String>,
    failed: Vec<String>,
}

fn build_local_packages(
    root: &Path,
    apps: &[String],
    plugin_names: &[String],
) -> anyhow::Result<LocalBuildReport> {
    let suite = Suite::load(root)?;
    let platform = host_platform();
    let build_apps = !apps.is_empty() || plugin_names.is_empty();
    let build_plugins = !plugin_names.is_empty() || apps.is_empty();
    let options = BuildOptions {
        require_clean: false,
    };
    let mut report = LocalBuildReport {
        built_apps: Vec::new(),
        built_plugins: Vec::new(),
        failed: Vec::new(),
    };
    if build_apps {
        for app in suite.select(apps)? {
            if !app.supports(platform) {
                if !apps.is_empty() {
                    report
                        .failed
                        .push(format!("{0}: not supported on {platform}", app.name));
                } else {
                    println!("skip         {}: not built for {platform}", app.name);
                }
                continue;
            }
            match build::build_suite_payload(&suite, app, &options) {
                Ok(info) => {
                    print_payload(&info);
                    report.built_apps.push(app.name.clone());
                }
                Err(error) => {
                    let label = format!("{}: {error:#}", app.name);
                    println!("error        {label}");
                    report.failed.push(label);
                }
            }
        }
    }
    if build_plugins {
        for plugin in plugins::suite_plugins_for(&suite, plugin_names)? {
            if !plugin.manifest.supports(platform) {
                if !plugin_names.is_empty() {
                    let label = format!(
                        "plugin `{}` is not available on {platform} (platforms: {})",
                        plugin.id,
                        plugin.manifest.platforms.join(", ")
                    );
                    println!("error        {label}");
                    report.failed.push(label);
                } else {
                    println!("skip         {}: not built on {platform}", plugin.id);
                }
                continue;
            }
            match build::build_suite_plugin(&suite, &plugin, &options) {
                Ok(info) => {
                    print_plugin_package(&info);
                    report.built_plugins.push(plugin.entry.clone());
                }
                Err(error) => {
                    let label = format!("{}: {error:#}", plugin.id);
                    println!("error        {label}");
                    report.failed.push(label);
                }
            }
        }
    }
    if report.failed.is_empty() && report.built_apps.is_empty() && report.built_plugins.is_empty() {
        bail!("no selected apps or plugins support {platform}");
    }
    Ok(report)
}

fn status_command(args: &[String]) -> anyhow::Result<()> {
    if !args.is_empty() {
        bail!("status takes no options");
    }
    println!("platform {}", host_platform());
    let config = channel::load_channels(&channel_config_path())?;
    if config.channels.is_empty() {
        println!("no channels configured");
    } else {
        for (name, channel) in &config.channels {
            let marker = if config.default.as_deref() == Some(name) {
                "*"
            } else {
                " "
            };
            println!(
                "channel {marker} {name}\t{} ({}) platforms: {}",
                channel.repo,
                channel.branch,
                platform_label(&channel.platforms)
            );
        }
    }
    let state = install::load_state(&install::state_file())?;
    if state.apps.is_empty() {
        println!("no managed apps installed");
    } else {
        for (name, installed) in &state.apps {
            println!(
                "installed {name}\t{} {} ({})",
                installed.version,
                installed.channel,
                installed.executable.display()
            );
        }
    }
    Ok(())
}

fn packages_command(args: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    let rest = &args[1..];
    match sub {
        "list" => packages_list(rest),
        "on" => packages_on(rest, registry_path),
        "off" => packages_off(rest, registry_path),
        "help" | "--help" | "-h" => {
            println!("{}", usage());
            Ok(())
        }
        other => bail!("unknown packages command `{other}`\n\n{}", usage()),
    }
}

fn packages_on(rest: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let mut id = None;
    let mut source = None;
    let mut channel = None;
    let mut dry_run = false;
    let mut no_shortcut = false;
    let mut yes = false;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--source" => {
                let text = value(rest, &mut index, "--source")?;
                let Some(parsed) = SourceKind::parse(text) else {
                    bail!(
                        "unknown source `{text}` (expected channel, suite, local-build or local-plugin)"
                    );
                };
                source = Some(parsed);
            }
            "--channel" => channel = Some(value(rest, &mut index, "--channel")?.to_string()),
            "--dry-run" => dry_run = true,
            "--no-shortcut" => no_shortcut = true,
            "--yes" | "-y" => yes = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other if other.starts_with('-') => {
                bail!("unknown option `{other}` for packages on\n\n{}", usage())
            }
            other => {
                if id.is_some() {
                    bail!("packages on takes one package id, not `{other}`");
                }
                id = Some(other.to_string());
            }
        }
        index += 1;
    }
    let id_text = id.ok_or_else(|| anyhow::anyhow!("packages on needs a package id"))?;
    let id = PackageId::parse(&id_text).with_context(|| format!("package id `{id_text}`"))?;
    let mut ask = |question: &str| confirm_stdin(question);
    let mut close = if yes {
        ClosePrompt::Yes
    } else {
        ClosePrompt::Ask(&mut ask)
    };
    packages::on(
        &id,
        &packages::OnOptions {
            source,
            channel,
            dry_run,
            no_shortcut,
        },
        registry_path,
        &mut close,
    )
}

fn packages_off(rest: &[String], registry_path: &Path) -> anyhow::Result<()> {
    let mut id = None;
    let mut dry_run = false;
    let mut yes = false;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--dry-run" => dry_run = true,
            "--yes" | "-y" => yes = true,
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other if other.starts_with('-') => {
                bail!("unknown option `{other}` for packages off\n\n{}", usage())
            }
            other => {
                if id.is_some() {
                    bail!("packages off takes one package id, not `{other}`");
                }
                id = Some(other.to_string());
            }
        }
        index += 1;
    }
    let id_text = id.ok_or_else(|| anyhow::anyhow!("packages off needs a package id"))?;
    let id = PackageId::parse(&id_text).with_context(|| format!("package id `{id_text}`"))?;
    let mut ask = |question: &str| confirm_stdin(question);
    let mut close = if yes {
        ClosePrompt::Yes
    } else {
        ClosePrompt::Ask(&mut ask)
    };
    packages::off(&id, dry_run, registry_path, &mut close)
}

fn packages_list(rest: &[String]) -> anyhow::Result<()> {
    let mut installed = false;
    let mut available = false;
    let mut kind = None;
    let mut channel = None;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--installed" => installed = true,
            "--available" => available = true,
            "--kind" => {
                let name = value(rest, &mut index, "--kind")?;
                let Some(parsed) = PackageKind::parse(name) else {
                    bail!("unknown kind `{name}` (expected app or plugin)");
                };
                kind = Some(parsed);
            }
            "--channel" => channel = Some(value(rest, &mut index, "--channel")?.to_string()),
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for packages list\n\n{}", usage()),
        }
        index += 1;
    }
    if installed && available {
        bail!("pick --installed or --available, not both");
    }
    let state = if installed {
        CatalogState::Installed
    } else if available {
        CatalogState::Available
    } else {
        CatalogState::All
    };
    let catalog = packages::catalog(&CatalogOptions {
        channel,
        kind,
        state,
    })?;
    print_catalog(&catalog);
    Ok(())
}

fn print_catalog(catalog: &packages::PackageCatalog) {
    if catalog.packages.is_empty() {
        println!("no packages");
    }
    for package in &catalog.packages {
        let state = if package.installed {
            "installed"
        } else {
            "not installed"
        };
        let sources = package
            .sources
            .iter()
            .map(|source| catalog_source_label(source, &package.version))
            .collect::<Vec<_>>()
            .join(", ");
        let requires = if package.requires.is_empty() {
            "-".to_string()
        } else {
            package
                .requires
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        println!(
            "{state:<13} {}  kind={}  name=\"{}\"  version={}  platform={}  requires={}  sources={}",
            package.id,
            package.kind.as_str(),
            package.name,
            package.version,
            package.platform,
            requires,
            sources
        );
    }
    for issue in &catalog.issues {
        println!("unavailable   {}: {}", issue.label(), issue.reason);
    }
}

fn catalog_source_label(source: &packages::CatalogSource, entry_version: &str) -> String {
    let mut label = source.label();
    if source.version != entry_version {
        label.push('@');
        label.push_str(&source.version);
    }
    if !source.available {
        label.push_str(" (unavailable");
        if let Some(reason) = &source.unavailable_reason {
            label.push_str(": ");
            label.push_str(reason);
        }
        label.push(')');
    }
    label
}

fn suite_command(args: &[String]) -> anyhow::Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    if sub != "assemble" {
        bail!("unknown suite command `{sub}`\n\n{}", usage());
    }
    let rest = &args[1..];
    let mut version = None;
    let mut root = None;
    let mut artifacts = None;
    let mut out = None;
    let mut helper_linux = None;
    let mut helper_windows = None;
    let mut index = 0;
    while index < rest.len() {
        match rest[index].as_str() {
            "--version" => version = Some(value(rest, &mut index, "--version")?.to_string()),
            "--root" => root = Some(PathBuf::from(value(rest, &mut index, "--root")?)),
            "--artifacts" => {
                artifacts = Some(PathBuf::from(value(rest, &mut index, "--artifacts")?))
            }
            "--out" => out = Some(PathBuf::from(value(rest, &mut index, "--out")?)),
            "--helper-linux" => {
                helper_linux = Some(PathBuf::from(value(rest, &mut index, "--helper-linux")?))
            }
            "--helper-windows" => {
                helper_windows = Some(PathBuf::from(value(rest, &mut index, "--helper-windows")?))
            }
            "-h" | "--help" => {
                println!("{}", usage());
                return Ok(());
            }
            other => bail!("unknown option `{other}` for suite assemble"),
        }
        index += 1;
    }
    let version = version.ok_or_else(|| anyhow::anyhow!("suite assemble needs --version"))?;
    let root = suite_root(root.as_deref())?;
    let artifacts = artifacts.unwrap_or_else(|| root.join("artifacts"));
    let out = out.unwrap_or_else(|| root.join("dist"));
    suite::assemble(
        &root,
        &suite::AssembleOptions {
            version,
            artifacts,
            out,
            helper_linux,
            helper_windows,
        },
    )
}

fn kit_command(args: &[String]) -> anyhow::Result<()> {
    let Some(sub) = args.first().map(String::as_str) else {
        print!("{}", usage());
        return Ok(());
    };
    if sub != "build" {
        bail!("unknown kit command `{sub}`\n\n{}", usage());
    }
    if args.len() > 1 {
        bail!("kit build takes no options");
    }
    let root = suite_root(None)?;
    let archive = suite::kit_build(&root)?;
    println!("kits -> {}", archive.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::confirm_answer;

    #[test]
    fn enter_confirms_because_yes_is_the_default() {
        assert!(confirm_answer(""));
        assert!(confirm_answer("\n"));
        assert!(confirm_answer("  \r\n"));
    }

    #[test]
    fn explicit_yes_confirms_and_no_aborts() {
        assert!(confirm_answer("y"));
        assert!(confirm_answer("yes"));
        assert!(confirm_answer("YES\n"));
        assert!(!confirm_answer("n"));
        assert!(!confirm_answer("no"));
        assert!(!confirm_answer("anything else"));
    }
}
