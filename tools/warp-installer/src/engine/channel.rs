//! The team channel: a manifest on `main` and one immutable artifact tag per
//! payload digest, with no LFS dependency.

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use super::build::{self, BuildOptions, PackageInfo, PluginPackageInfo};
use super::config::{App, Suite};
use super::git;
use super::install::{self, InstallRoots};
use super::package;
use super::plugins;
use super::running::{self, ClosePrompt};
use super::support::{self, host_platform, sha256_hex, write_text};
use warpui_kit_platform::packages::{
    PackageId, PackageKind, PackageRecord, PackageSource, SourceKind,
};
use warpui_kit_platform::{paths, registry};

pub const MANIFEST_FILE: &str = "manifest.json";
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
pub const CHANNELS_SCHEMA_VERSION: u32 = 1;
pub const RETAIN_VERSIONS: usize = 3;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelConfig {
    pub repo: String,
    #[serde(default = "default_branch")]
    pub branch: String,
    /// Platforms this channel accepts. Empty means unrestricted for older
    /// channel files that predate the policy.
    #[serde(default)]
    pub platforms: Vec<String>,
}

fn default_branch() -> String {
    "main".to_string()
}

impl ChannelConfig {
    pub fn allows_platform(&self, platform: &str) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|allowed| allowed == platform)
    }
}

fn normalize_platforms(platforms: &[String]) -> anyhow::Result<Vec<String>> {
    let mut normalized = Vec::new();
    for platform in platforms {
        let platform = platform.trim();
        if platform.is_empty() {
            continue;
        }
        if platform != "windows-x64" && platform != "linux-x64" {
            bail!("unknown platform `{platform}` (expected windows-x64 or linux-x64)");
        }
        if !normalized.iter().any(|existing| existing == platform) {
            normalized.push(platform.to_string());
        }
    }
    normalized.sort();
    Ok(normalized)
}

fn ensure_channel_platform(
    channel: &ChannelConfig,
    channel_name: &str,
    platform: &str,
) -> anyhow::Result<()> {
    if channel.allows_platform(platform) {
        return Ok(());
    }
    bail!(
        "channel `{channel_name}` only accepts {}; this machine is {platform}. \
         Use a matching host or change the channel with \
         `warp-installer channel set {channel_name} <repo> --platform {platform}`",
        channel.platforms.join(", ")
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelsFile {
    #[serde(default = "channels_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub channels: BTreeMap<String, ChannelConfig>,
}

fn channels_schema() -> u32 {
    CHANNELS_SCHEMA_VERSION
}

impl Default for ChannelsFile {
    fn default() -> Self {
        Self {
            schema_version: CHANNELS_SCHEMA_VERSION,
            default: None,
            channels: BTreeMap::new(),
        }
    }
}

pub fn channels_file() -> PathBuf {
    paths::suite_root().join("channels.json")
}

pub fn load_channels(path: &Path) -> anyhow::Result<ChannelsFile> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ChannelsFile::default());
        }
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let config: ChannelsFile =
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    if config.schema_version != CHANNELS_SCHEMA_VERSION {
        bail!(
            "{} has schema_version {}, not {CHANNELS_SCHEMA_VERSION}",
            path.display(),
            config.schema_version
        );
    }
    Ok(config)
}

pub fn save_channels(path: &Path, config: &ChannelsFile) -> anyhow::Result<()> {
    let mut text = serde_json::to_string_pretty(config).context("serialize channel config")?;
    text.push('\n');
    write_text(path, &text)
}

pub fn set_channel(
    path: &Path,
    name: &str,
    repo: &str,
    branch: Option<&str>,
    platforms: Option<&[String]>,
    make_default: bool,
) -> anyhow::Result<()> {
    if name.trim().is_empty() {
        bail!("a channel name cannot be empty");
    }
    if repo.trim().is_empty() {
        bail!("a channel repository cannot be empty");
    }
    let mut config = load_channels(path)?;
    let existing = config.channels.get(name);
    let branch = match branch {
        Some(branch) => branch.trim().to_string().pipe_nonempty("main"),
        None => existing
            .map(|channel| channel.branch.clone())
            .unwrap_or_else(|| "main".to_string()),
    };
    let platforms = match platforms {
        Some(platforms) => normalize_platforms(platforms)?,
        None => existing
            .map(|channel| channel.platforms.clone())
            .unwrap_or_else(|| vec![host_platform().to_string()]),
    };
    config.channels.insert(
        name.to_string(),
        ChannelConfig {
            repo: repo.trim().to_string(),
            branch,
            platforms,
        },
    );
    if make_default || config.default.is_none() {
        config.default = Some(name.to_string());
    }
    save_channels(path, &config)
}

trait PipeNonEmpty {
    fn pipe_nonempty(self, fallback: &str) -> String;
}

impl PipeNonEmpty for String {
    fn pipe_nonempty(self, fallback: &str) -> String {
        if self.is_empty() {
            fallback.to_string()
        } else {
            self
        }
    }
}

/// Resolve the channel used by a command. A first run with no configured
/// channel asks for the repository URL through `prompt` and stores it locally.
pub fn resolve_channel(
    path: &Path,
    requested: Option<&str>,
    allow_create: bool,
    prompt: &mut dyn FnMut(&str) -> anyhow::Result<String>,
) -> anyhow::Result<(String, ChannelConfig)> {
    let mut config = load_channels(path)?;
    if let Some(name) = requested {
        if let Some(channel) = config.channels.get(name).cloned() {
            return Ok((name.to_string(), channel));
        }
        if !allow_create {
            bail!(
                "unknown channel `{name}` (known: {})",
                config
                    .channels
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        let repo = ask_repo(prompt)?;
        let channel = ChannelConfig {
            repo,
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        config.channels.insert(name.to_string(), channel.clone());
        if config.default.is_none() {
            config.default = Some(name.to_string());
        }
        save_channels(path, &config)?;
        return Ok((name.to_string(), channel));
    }

    if let Some(name) = config.default.clone()
        && let Some(channel) = config.channels.get(&name).cloned()
    {
        return Ok((name, channel));
    }
    if config.channels.len() == 1 {
        let (name, channel) = config
            .channels
            .iter()
            .next()
            .map(|(name, channel)| (name.clone(), channel.clone()))
            .context("channel map is unexpectedly empty")?;
        return Ok((name, channel));
    }
    if config.channels.is_empty() {
        if !allow_create {
            bail!("no channel configured; run `warp-installer channel set <name> <repo>` first");
        }
        let repo = ask_repo(prompt)?;
        let name = "default".to_string();
        let channel = ChannelConfig {
            repo,
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        config.channels.insert(name.clone(), channel.clone());
        config.default = Some(name.clone());
        save_channels(path, &config)?;
        return Ok((name, channel));
    }
    bail!(
        "several channels are configured ({}); pass --channel <name> or set a default",
        config
            .channels
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn ask_repo(prompt: &mut dyn FnMut(&str) -> anyhow::Result<String>) -> anyhow::Result<String> {
    let answer = prompt("Channel repository URL or path: ")?;
    let answer = answer.trim();
    if answer.is_empty() {
        bail!("no channel repository entered");
    }
    Ok(answer.to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelEntry {
    pub version: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub kit: String,
    #[serde(default)]
    pub fingerprint: String,
    pub format: String,
    pub archive: String,
    pub digest: String,
    #[serde(default)]
    pub size: u64,
    pub tag: String,
    #[serde(default)]
    pub retained_tags: Vec<String>,
    #[serde(default = "default_true")]
    pub source_available: bool,
    #[serde(default)]
    pub display_name: String,
    /// Manifest name carried by plugin entries; empty (and omitted) for apps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub gui_bin: String,
    #[serde(default)]
    pub bins: Vec<String>,
    /// Canonical package ids this app package requires.
    #[serde(default)]
    pub requires: Vec<PackageId>,
    /// The plugin executable relative to the package root, when declared.
    /// App entries omit this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub executable: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChannelManifest {
    #[serde(default = "manifest_schema")]
    pub schema_version: u32,
    #[serde(default)]
    pub apps: BTreeMap<String, BTreeMap<String, ChannelEntry>>,
    /// Plugin packages, keyed by bare plugin id and then platform. Absent from
    /// manifests published before plugins were supported and omitted when the
    /// channel has no plugin packages; older Installer clients ignore it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plugins: BTreeMap<String, BTreeMap<String, ChannelEntry>>,
    /// Withdrawn packages, keyed by canonical package id (`app:<slug>` or
    /// `plugin:<slug>`) and then platform. The value is the last active entry,
    /// moved here so clients know to remove an installed copy and a later
    /// publish can reuse its artifact and retention window. Older clients
    /// ignore this section.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub retired: BTreeMap<String, BTreeMap<String, ChannelEntry>>,
}

fn manifest_schema() -> u32 {
    MANIFEST_SCHEMA_VERSION
}

impl Default for ChannelManifest {
    fn default() -> Self {
        Self {
            schema_version: MANIFEST_SCHEMA_VERSION,
            apps: BTreeMap::new(),
            plugins: BTreeMap::new(),
            retired: BTreeMap::new(),
        }
    }
}

impl ChannelManifest {
    pub fn validate(&self) -> anyhow::Result<()> {
        if self.schema_version != MANIFEST_SCHEMA_VERSION {
            bail!(
                "channel manifest has schema_version {}, not {MANIFEST_SCHEMA_VERSION}",
                self.schema_version
            );
        }
        for (id_text, platforms) in &self.retired {
            let id = PackageId::parse(id_text)
                .map_err(|error| anyhow!("channel manifest retired key `{id_text}`: {error}"))?;
            for platform in platforms.keys() {
                let active = match id.kind() {
                    PackageKind::App => self.entry(id.name(), platform),
                    PackageKind::Plugin => self.plugin_entry(id.name(), platform),
                };
                if active.is_some() {
                    bail!("channel manifest lists `{id}` as both active and retired on {platform}");
                }
            }
        }
        for (app, platforms) in &self.apps {
            for (platform, entry) in platforms {
                for requirement in &entry.requires {
                    if self.retired_entry(requirement, platform).is_some() {
                        bail!(
                            "active app `{app}` requires retired package `{requirement}` on {platform}"
                        );
                    }
                }
            }
        }
        for (plugin, platforms) in &self.plugins {
            for (platform, entry) in platforms {
                for requirement in &entry.requires {
                    if self.retired_entry(requirement, platform).is_some() {
                        bail!(
                            "active plugin `plugin:{plugin}` requires retired package `{requirement}` on {platform}"
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub fn entry(&self, app: &str, platform: &str) -> Option<&ChannelEntry> {
        self.apps
            .get(app)
            .and_then(|platforms| platforms.get(platform))
    }

    pub fn plugin_entry(&self, plugin: &str, platform: &str) -> Option<&ChannelEntry> {
        self.plugins
            .get(plugin)
            .and_then(|platforms| platforms.get(platform))
    }

    /// The last active entry of a withdrawn package on one platform, when
    /// present.
    pub fn retired_entry(&self, id: &PackageId, platform: &str) -> Option<&ChannelEntry> {
        self.retired
            .get(&id.to_string())
            .and_then(|platforms| platforms.get(platform))
    }

    /// The entry a publish compares against: the active entry when present,
    /// otherwise the tombstone's last active entry. The two never coexist for
    /// the same id and platform after validation.
    pub fn prior_entry(&self, id: &PackageId, platform: &str) -> Option<&ChannelEntry> {
        let active = match id.kind() {
            PackageKind::App => self.entry(id.name(), platform),
            PackageKind::Plugin => self.plugin_entry(id.name(), platform),
        };
        active.or_else(|| self.retired_entry(id, platform))
    }

    /// The packages retired on one platform, in canonical id order.
    pub fn retired_packages(&self, platform: &str) -> anyhow::Result<Vec<PackageId>> {
        let mut ids = Vec::new();
        for (id_text, platforms) in &self.retired {
            if platforms.contains_key(platform) {
                ids.push(PackageId::parse(id_text).map_err(|error| {
                    anyhow!("channel manifest retired key `{id_text}`: {error}")
                })?);
            }
        }
        Ok(ids)
    }

    fn take_active(&mut self, id: &PackageId, platform: &str) -> Option<ChannelEntry> {
        let (entry, empty) = match id.kind() {
            PackageKind::App => {
                let platforms = self.apps.get_mut(id.name())?;
                let entry = platforms.remove(platform)?;
                (entry, platforms.is_empty())
            }
            PackageKind::Plugin => {
                let platforms = self.plugins.get_mut(id.name())?;
                let entry = platforms.remove(platform)?;
                (entry, platforms.is_empty())
            }
        };
        if empty {
            match id.kind() {
                PackageKind::App => {
                    self.apps.remove(id.name());
                }
                PackageKind::Plugin => {
                    self.plugins.remove(id.name());
                }
            }
        }
        Some(entry)
    }

    /// Put an active entry in place and clear any tombstone for its id and
    /// platform. Used when a retired package is republished or its unchanged
    /// artifact is reused.
    fn activate(&mut self, id: &PackageId, platform: &str, mut entry: ChannelEntry) {
        entry.source_available = true;
        match id.kind() {
            PackageKind::App => {
                self.apps
                    .entry(id.name().to_string())
                    .or_default()
                    .insert(platform.to_string(), entry);
            }
            PackageKind::Plugin => {
                self.plugins
                    .entry(id.name().to_string())
                    .or_default()
                    .insert(platform.to_string(), entry);
            }
        }
        self.unretire(id, platform);
    }

    /// Withdraw an active package on one platform, leaving a tombstone. Returns
    /// false when the package was not active (it may already be retired).
    pub fn retire(&mut self, id: &PackageId, platform: &str) -> bool {
        let Some(active) = self.take_active(id, platform) else {
            return false;
        };
        self.retired
            .entry(id.to_string())
            .or_default()
            .insert(platform.to_string(), active);
        true
    }

    /// Make a package active again on one platform; returns whether a
    /// tombstone was removed.
    pub fn unretire(&mut self, id: &PackageId, platform: &str) -> bool {
        let Some(platforms) = self.retired.get_mut(&id.to_string()) else {
            return false;
        };
        let removed = platforms.remove(platform).is_some();
        if platforms.is_empty() {
            self.retired.remove(&id.to_string());
        }
        removed
    }
}

/// Read a channel's manifest from its configured branch without writing user
/// configuration or publishing anything. `None` means the branch carries no
/// `manifest.json` yet.
pub fn read_manifest(config: &ChannelConfig) -> anyhow::Result<Option<ChannelManifest>> {
    let remote = OpenChannel::open(config, true, false)?;
    Ok(remote.manifest.clone())
}

/// The tag name for one artifact. The digest makes the tag unreachable from
/// any other content, and the platform keeps Linux and Windows apart.
pub fn artifact_tag(app: &str, platform: &str, digest: &str) -> String {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    format!("artifacts/{app}/{platform}/{hex}")
}

/// The tag name for one plugin artifact. Plugin artifacts live under their own
/// `artifacts/plugins/` namespace so a plugin id can never collide with an app
/// name, and the digest still makes the tag content-addressed.
pub fn plugin_artifact_tag(plugin: &str, platform: &str, digest: &str) -> String {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    format!("artifacts/plugins/{plugin}/{platform}/{hex}")
}

/// The name a channel plugin entry carries: `name` for entries written by this
/// engine, falling back to `display_name`, then the bare id.
pub(super) fn plugin_entry_name(plugin: &str, entry: &ChannelEntry) -> String {
    if !entry.name.trim().is_empty() {
        entry.name.trim().to_string()
    } else if !entry.display_name.trim().is_empty() {
        entry.display_name.trim().to_string()
    } else {
        plugin.to_string()
    }
}

/// Check the fields a channel's plugin entry carries before its artifact is
/// fetched. The packaged manifest is validated again against the entry after
/// extraction.
pub(super) fn validate_plugin_entry(plugin: &str, entry: &ChannelEntry) -> anyhow::Result<()> {
    let id = PackageId::plugin(plugin)
        .map_err(|error| anyhow!("plugin `{plugin}` is not a valid package id: {error}"))?;
    if entry.name.trim().is_empty() && entry.display_name.trim().is_empty() {
        bail!("channel plugin `{id}` has no name");
    }
    if entry.version.trim().is_empty() {
        bail!("channel plugin `{id}` has no version");
    }
    let mut seen = BTreeSet::new();
    for requirement in &entry.requires {
        if requirement == &id {
            bail!("channel plugin `{id}` requires itself");
        }
        if !seen.insert(requirement) {
            bail!("channel plugin `{id}` lists `{requirement}` more than once in requires");
        }
    }
    if let Some(executable) = &entry.executable {
        plugins::validate_executable_relative(executable)
            .with_context(|| format!("channel plugin `{id}` executable"))?;
    }
    Ok(())
}

fn git_command(dir: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(dir).args(args);
    command
}

fn git_output(dir: &Path, args: &[&str]) -> anyhow::Result<Output> {
    support::output_of(git_command(dir, args), &format!("git {}", args.join(" ")))
}

fn git_checked(dir: &Path, args: &[&str]) -> anyhow::Result<Output> {
    let output = git_output(dir, args)?;
    support::require_success(output, &format!("git {}", args.join(" ")))
}

fn git_text(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    Ok(support::text_of(&git_checked(dir, args)?.stdout))
}

fn apply_identity(command: &mut Command, dir: &Path) {
    if git::git_text_opt(dir, &["config", "user.name"]).is_none() {
        command
            .env("GIT_AUTHOR_NAME", "warp-suite")
            .env("GIT_COMMITTER_NAME", "warp-suite");
    }
    if git::git_text_opt(dir, &["config", "user.email"]).is_none() {
        command
            .env("GIT_AUTHOR_EMAIL", "warp-suite@localhost")
            .env("GIT_COMMITTER_EMAIL", "warp-suite@localhost");
    }
}

fn git_with_input(
    dir: &Path,
    args: &[&str],
    input: &[u8],
    identity: bool,
) -> anyhow::Result<Output> {
    let mut command = git_command(dir, args);
    if identity {
        apply_identity(&mut command, dir);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start git {}", args.join(" ")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input)
            .with_context(|| format!("write input to git {}", args.join(" ")))?;
    }
    child
        .wait_with_output()
        .with_context(|| format!("wait for git {}", args.join(" ")))
}

fn remote_has(repo_dir: &Path, full_ref: &str) -> anyhow::Result<bool> {
    let output = git_output(repo_dir, &["ls-remote", "--exit-code", "origin", full_ref])?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(2) => Ok(false),
        _ => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "git ls-remote {full_ref} failed ({}): {}",
                output.status,
                stderr.trim()
            )
        }
    }
}

struct OpenChannel {
    _temp: tempfile::TempDir,
    dir: PathBuf,
    branch: String,
    manifest: Option<ChannelManifest>,
}

impl OpenChannel {
    fn open(config: &ChannelConfig, shallow: bool, create: bool) -> anyhow::Result<Self> {
        let temp = tempfile::tempdir().context("create channel work directory")?;
        let dir = temp.path().join("repo");
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        let branch = if config.branch.trim().is_empty() {
            "main".to_string()
        } else {
            config.branch.trim().to_string()
        };
        let mut init = Command::new("git");
        init.args(["init", "--quiet", "-b"]).arg(&branch).arg(&dir);
        support::require_success(support::output_of(init, "git init")?, "git init")?;
        support::require_success(
            git_output(&dir, &["remote", "add", "origin", &config.repo])?,
            "git remote add origin",
        )?;
        let branch_ref = format!("refs/heads/{branch}");
        let exists = remote_has(&dir, &branch_ref)?;
        if !exists && !create {
            bail!(
                "channel {} has no branch {branch}; run `warp-installer channel publish` on the producer first",
                config.repo
            );
        }
        let manifest = if exists {
            let mut args = vec!["fetch", "--quiet", "--no-tags"];
            if shallow {
                args.extend(["--depth", "1"]);
            }
            args.extend(["origin", &branch_ref]);
            let output = git_output(&dir, &args)?;
            support::require_success(output, "git fetch channel manifest")?;
            support::require_success(
                git_output(&dir, &["checkout", "--quiet", "-B", &branch, "FETCH_HEAD"])?,
                "git checkout channel manifest",
            )?;
            let path = dir.join(MANIFEST_FILE);
            if path.is_file() {
                let text = fs::read_to_string(&path)
                    .with_context(|| format!("read {}", path.display()))?;
                let manifest: ChannelManifest = serde_json::from_str(&text)
                    .with_context(|| format!("parse {}", path.display()))?;
                manifest.validate()?;
                Some(manifest)
            } else {
                None
            }
        } else {
            None
        };
        Ok(Self {
            _temp: temp,
            dir,
            branch,
            manifest,
        })
    }

    fn manifest(&self) -> ChannelManifest {
        self.manifest.clone().unwrap_or_default()
    }

    fn write_manifest(&self, manifest: &ChannelManifest) -> anyhow::Result<()> {
        let text =
            serde_json::to_string_pretty(manifest).context("serialize channel manifest")? + "\n";
        write_text(&self.dir.join(MANIFEST_FILE), &text)
    }

    fn commit_and_push_manifest(&self, message: &str) -> anyhow::Result<bool> {
        let status = git_text(&self.dir, &["status", "--porcelain", "--", MANIFEST_FILE])?;
        if status.trim().is_empty() {
            return Ok(false);
        }
        support::require_success(
            git_output(&self.dir, &["add", "--", MANIFEST_FILE])?,
            "git add manifest.json",
        )?;
        let mut command = git_command(&self.dir, &["commit", "--quiet", "-m", message]);
        apply_identity(&mut command, &self.dir);
        support::require_success(
            support::output_of(command, "git commit channel manifest")?,
            "git commit channel manifest",
        )?;
        let output = git_command(&self.dir, &["push", "--quiet", "origin", &self.branch]);
        support::require_success(
            support::output_of(output, "git push channel manifest")?,
            "git push channel manifest",
        )?;
        Ok(true)
    }

    fn push_artifact(
        &self,
        archive: &Path,
        name: &str,
        tag: &str,
        message: &str,
    ) -> anyhow::Result<()> {
        let full_ref = format!("refs/tags/{tag}");
        if remote_has(&self.dir, &full_ref)? {
            return Ok(());
        }
        if name.contains(['\t', '\n', '\r']) {
            bail!("artifact name {name:?} cannot be stored in a git tree");
        }
        let blob = git_text(
            &self.dir,
            &["hash-object", "-w", &archive.to_string_lossy()],
        )?;
        let entry = format!("100644 blob {blob}\t{name}\n");
        let tree = support::text_of(
            &support::require_success(
                git_with_input(&self.dir, &["mktree"], entry.as_bytes(), false)?,
                "git mktree",
            )?
            .stdout,
        );
        let mut command = git_command(&self.dir, &["commit-tree", &tree, "-m", message]);
        apply_identity(&mut command, &self.dir);
        let commit = support::text_of(
            &support::require_success(
                support::output_of(command, "git commit-tree artifact")?,
                "git commit-tree artifact",
            )?
            .stdout,
        );
        support::require_success(
            git_output(&self.dir, &["update-ref", &full_ref, &commit])?,
            "git update-ref artifact tag",
        )?;
        let output = git_output(&self.dir, &["push", "--quiet", "origin", &full_ref])?;
        support::require_success(output, "git push artifact tag")?;
        Ok(())
    }

    fn fetch_artifact(&self, entry: &ChannelEntry) -> anyhow::Result<Vec<u8>> {
        if entry.tag.trim().is_empty() {
            bail!("manifest entry has no artifact tag");
        }
        if entry.archive.trim().is_empty() {
            bail!("manifest entry has no archive name");
        }
        let full_ref = format!("refs/tags/{}", entry.tag);
        support::require_success(
            git_output(
                &self.dir,
                &[
                    "fetch",
                    "--quiet",
                    "--no-tags",
                    "--depth",
                    "1",
                    "origin",
                    &full_ref,
                ],
            )?,
            "git fetch artifact tag",
        )?;
        let commit = git_text(&self.dir, &["rev-parse", "FETCH_HEAD^{commit}"])?;
        let spec = format!("{commit}:{}", entry.archive);
        let output = git_output(&self.dir, &["cat-file", "blob", &spec])?;
        let output = support::require_success(output, "git read artifact blob")?;
        Ok(output.stdout)
    }

    fn delete_tag(&self, tag: &str) -> anyhow::Result<()> {
        let full_ref = format!("refs/tags/{tag}");
        if !remote_has(&self.dir, &full_ref)? {
            return Ok(());
        }
        support::require_success(
            git_output(
                &self.dir,
                &["push", "--quiet", "origin", &format!(":{full_ref}")],
            )?,
            "git delete old artifact tag",
        )?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct PublishOptions {
    pub apps: Vec<String>,
    /// Plugin suite entry names to publish. Empty publishes every configured
    /// plugin unless apps were selected explicitly.
    pub plugins: Vec<String>,
    /// Canonical package ids to withdraw from this channel on the current
    /// platform. When this is the only selection, publish performs retirement
    /// and builds nothing.
    pub retire: Vec<String>,
    pub dry_run: bool,
    /// Publish the payloads that local builds already produced under
    /// `dist/<platform>/<app>/` instead of syncing and building the source
    /// checkouts. Local publishes intentionally accept dirty or non-`main`
    /// checkouts because that is where `install --local --build` builds from.
    pub local: bool,
    /// Apps whose sync failed or diverged in this run; their previous artifact
    /// stays published, but the current source must not be claimed as built.
    pub blocked: Vec<String>,
    /// Plugin entries whose sync failed or diverged in this run.
    pub blocked_plugins: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PublishSummary {
    pub built: Vec<String>,
    pub reused: Vec<String>,
    pub retired: Vec<String>,
    pub unavailable: Vec<String>,
    pub failed: Vec<String>,
    pub skipped: Vec<String>,
    pub manifest_changed: bool,
}

fn retained_with(previous: Option<&ChannelEntry>, new_tag: &str) -> Vec<String> {
    let mut tags = vec![new_tag.to_string()];
    if let Some(previous) = previous {
        if !previous.tag.is_empty() && !tags.contains(&previous.tag) {
            tags.push(previous.tag.clone());
        }
        for tag in &previous.retained_tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
    }
    tags.truncate(RETAIN_VERSIONS);
    tags
}

fn entry_from_package(info: &PackageInfo, previous: Option<&ChannelEntry>) -> ChannelEntry {
    let tag = artifact_tag(&info.app_id, &info.platform, &info.digest);
    let retained_tags = retained_with(previous, &tag);
    ChannelEntry {
        version: info.version.clone(),
        commit: info.commit.clone(),
        kit: info.kit.clone().unwrap_or_default(),
        fingerprint: info.fingerprint.clone(),
        format: info.format.clone(),
        archive: info.archive_name.clone(),
        digest: info.digest.clone(),
        size: info.size,
        tag,
        retained_tags,
        source_available: true,
        display_name: info.display_name.clone(),
        name: String::new(),
        gui_bin: info.gui_bin.clone(),
        bins: info.bins.clone(),
        requires: Vec::new(),
        executable: None,
    }
}

fn plugin_entry_from_package(
    info: &PluginPackageInfo,
    previous: Option<&ChannelEntry>,
) -> ChannelEntry {
    let tag = plugin_artifact_tag(info.id.name(), &info.platform, &info.digest);
    let retained_tags = retained_with(previous, &tag);
    ChannelEntry {
        version: info.version.clone(),
        commit: info.commit.clone(),
        kit: String::new(),
        fingerprint: info.fingerprint.clone(),
        format: info.format.clone(),
        archive: info.archive_name.clone(),
        digest: info.digest.clone(),
        size: info.size,
        tag,
        retained_tags,
        source_available: true,
        display_name: info.name.clone(),
        name: info.name.clone(),
        gui_bin: String::new(),
        bins: Vec::new(),
        requires: info.requires.clone(),
        executable: info.executable.clone(),
    }
}

fn mark_unavailable(manifest: &mut ChannelManifest, app: &str, platform: &str) {
    if let Some(entry) = manifest
        .apps
        .get_mut(app)
        .and_then(|platforms| platforms.get_mut(platform))
    {
        entry.source_available = false;
    }
}

fn mark_plugin_unavailable(manifest: &mut ChannelManifest, plugin: &str, platform: &str) {
    if let Some(entry) = manifest
        .plugins
        .get_mut(plugin)
        .and_then(|platforms| platforms.get_mut(platform))
    {
        entry.source_available = false;
    }
}

fn selected_ids(
    selected: &[&App],
    selected_plugins: &[plugins::SuitePlugin],
) -> anyhow::Result<BTreeSet<PackageId>> {
    let mut ids = BTreeSet::new();
    for app in selected {
        ids.insert(
            PackageId::app(&app.name)
                .with_context(|| format!("suite app `{}` is not a valid package id", app.name))?,
        );
    }
    for plugin in selected_plugins {
        ids.insert(plugin.id.clone());
    }
    Ok(ids)
}

/// A selected plugin may not require a package that is still retired after this
/// publish's retirement step. The built entries are checked again before the
/// manifest is written; this catches the common case before any build starts
/// and in `--dry-run`.
fn ensure_selected_requirements_are_active(
    manifest: &ChannelManifest,
    platform: &str,
    selected: &BTreeSet<PackageId>,
    selected_plugins: &[plugins::SuitePlugin],
) -> anyhow::Result<()> {
    for plugin in selected_plugins {
        for requirement in &plugin.requires {
            if selected.contains(requirement) {
                continue;
            }
            if manifest.retired_entry(requirement, platform).is_some() {
                bail!(
                    "cannot publish `{}`: it requires retired package `{requirement}`; publish \
                     the dependency too or restore it first",
                    plugin.id
                );
            }
        }
    }
    Ok(())
}

/// The retired packages an update applies on this platform. With no app
/// selector every retired package is included. `--app` keeps the command
/// app-scoped, but also includes retired plugins that (transitively) require a
/// selected retired app: their dependency cannot be removed while they remain.
fn retired_for_update(
    manifest: &ChannelManifest,
    platform: &str,
    apps: &[String],
) -> anyhow::Result<Vec<PackageId>> {
    let all = manifest.retired_packages(platform)?;
    if apps.is_empty() {
        return Ok(all);
    }
    let selected: BTreeSet<&str> = apps.iter().map(String::as_str).collect();
    let mut chosen: BTreeSet<PackageId> = all
        .iter()
        .filter(|id| id.kind() == PackageKind::App && selected.contains(id.name()))
        .cloned()
        .collect();
    loop {
        let mut changed = false;
        for id in &all {
            if id.kind() != PackageKind::Plugin || chosen.contains(id) {
                continue;
            }
            if manifest
                .retired_entry(id, platform)
                .is_some_and(|entry| entry.requires.iter().any(|req| chosen.contains(req)))
            {
                chosen.insert(id.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    Ok(all.into_iter().filter(|id| chosen.contains(id)).collect())
}

/// Withdraw packages named by `--retire`. All ids are validated before any
/// manifest mutation, so a typo or a conflict leaves the manifest untouched.
fn retire_explicit(
    manifest: &mut ChannelManifest,
    platform: &str,
    requested: &[String],
    selected: &BTreeSet<PackageId>,
    channel_name: &str,
    dry_run: bool,
    summary: &mut PublishSummary,
) -> anyhow::Result<()> {
    let mut ids = Vec::new();
    let mut seen = BTreeSet::new();
    for text in requested {
        let id = PackageId::parse(text)
            .with_context(|| format!("--retire `{text}` is not a canonical package id"))?;
        if seen.insert(id.clone()) {
            ids.push(id);
        }
    }
    for id in &ids {
        if selected.contains(id) {
            bail!("cannot retire `{id}` while publishing it in the same run; choose one");
        }
        let active = match id.kind() {
            PackageKind::App => manifest.entry(id.name(), platform),
            PackageKind::Plugin => manifest.plugin_entry(id.name(), platform),
        };
        if active.is_none() && manifest.retired_entry(id, platform).is_none() {
            bail!("channel {channel_name} has no active or retired package `{id}` on {platform}");
        }
    }
    for id in ids {
        if manifest.retire(&id, platform) {
            if dry_run {
                println!("would retire {id}: withdrawn from {channel_name}/{platform}");
            } else {
                println!("retired      {id}: withdrawn from {channel_name}/{platform}");
            }
            summary.retired.push(id.to_string());
        } else {
            println!("already retired {id}: not offered on {platform}");
        }
    }
    Ok(())
}

/// A full publish reconciles the channel with `suite.toml`: a package that is
/// no longer configured is withdrawn rather than silently dropped, so clients
/// that still have it can remove it. The tombstone stays until the package is
/// configured and published again.
fn retire_unconfigured(
    manifest: &mut ChannelManifest,
    platform: &str,
    selected: &[&App],
    selected_plugins: &[plugins::SuitePlugin],
    dry_run: bool,
    summary: &mut PublishSummary,
) -> anyhow::Result<()> {
    let configured_apps: BTreeSet<&str> = selected.iter().map(|app| app.name.as_str()).collect();
    let configured_plugins: BTreeSet<&PackageId> =
        selected_plugins.iter().map(|plugin| &plugin.id).collect();
    let stale_apps: Vec<String> = manifest
        .apps
        .keys()
        .filter(|app| !configured_apps.contains(app.as_str()))
        .cloned()
        .collect();
    let mut stale_plugins = Vec::new();
    for plugin in manifest.plugins.keys() {
        let id = PackageId::plugin(plugin)
            .with_context(|| format!("channel plugin `{plugin}` is not a valid package id"))?;
        if !configured_plugins.contains(&id) {
            stale_plugins.push(plugin.clone());
        }
    }
    for app in stale_apps {
        let id = PackageId::app(&app)
            .with_context(|| format!("channel app `{app}` is not a valid package id"))?;
        if manifest.retire(&id, platform) {
            if dry_run {
                println!("would retire {id}: no longer configured in the suite");
            } else {
                println!("retired      {id}: no longer configured in the suite");
            }
            summary.retired.push(id.to_string());
        }
    }
    for plugin in stale_plugins {
        let id = PackageId::plugin(&plugin)
            .with_context(|| format!("channel plugin `{plugin}` is not a valid package id"))?;
        if manifest.retire(&id, platform) {
            if dry_run {
                println!("would retire {id}: no longer configured in the suite");
            } else {
                println!("retired      {id}: no longer configured in the suite");
            }
            summary.retired.push(id.to_string());
        }
    }
    Ok(())
}

fn app_checkout_ready(app: &super::config::App) -> Result<bool, String> {
    if !app.dir.join("Cargo.toml").is_file() {
        return Err(format!("checkout missing at {}", app.dir.display()));
    }
    let dir = support::canonicalize(&app.dir).unwrap_or_else(|_| app.dir.clone());
    if !git::is_repo(&dir) {
        return Err(format!("{} is not a git checkout", dir.display()));
    }
    let branch = git::current_branch(&dir);
    if branch.as_deref() != Some("main") {
        return Err(format!(
            "on {}; only the committed main branch is published",
            branch.unwrap_or_else(|| "detached HEAD".to_string())
        ));
    }
    match git::is_clean(&dir, true) {
        Ok(true) => Ok(true),
        Ok(false) => Err("uncommitted or untracked files".to_string()),
        Err(error) => Err(error.to_string()),
    }
}

/// Build and publish only the apps whose source fingerprint changed since the
/// last manifest. The manifest is written after every artifact tag exists.
pub fn publish(
    channel: &ChannelConfig,
    channel_name: &str,
    suite: &Suite,
    options: &PublishOptions,
) -> anyhow::Result<PublishSummary> {
    if options.local {
        return publish_local(channel, channel_name, suite, options);
    }
    let platform = host_platform();
    ensure_channel_platform(channel, channel_name, platform)?;
    let remote = OpenChannel::open(channel, false, true)?;
    let mut manifest = remote.manifest();
    manifest.validate()?;
    // With no selectors every configured app and plugin is published. An
    // app selector narrows the run to apps, a plugin selector to plugins, and
    // both together publish the chosen subset of each. Retirement alone builds
    // nothing, and retirement combined with a selector publishes only that
    // selected subset.
    let retire_requested = !options.retire.is_empty();
    let publish_apps =
        !options.apps.is_empty() || (options.plugins.is_empty() && !retire_requested);
    let publish_plugins =
        !options.plugins.is_empty() || (options.apps.is_empty() && !retire_requested);
    let full_publish = options.apps.is_empty() && options.plugins.is_empty() && !retire_requested;
    let selected = if publish_apps {
        suite.select(&options.apps)?
    } else {
        Vec::new()
    };
    let selected_plugins = if publish_plugins {
        plugins::suite_plugins_for(suite, &options.plugins)?
    } else {
        Vec::new()
    };
    plugins::validate_plugin_cycles(&selected_plugins)?;
    let mut summary = PublishSummary::default();
    let published_ids = selected_ids(&selected, &selected_plugins)?;
    if retire_requested {
        retire_explicit(
            &mut manifest,
            platform,
            &options.retire,
            &published_ids,
            channel_name,
            options.dry_run,
            &mut summary,
        )?;
        manifest.validate()?;
    }
    if full_publish {
        retire_unconfigured(
            &mut manifest,
            platform,
            &selected,
            &selected_plugins,
            options.dry_run,
            &mut summary,
        )?;
        manifest.validate()?;
    }
    ensure_selected_requirements_are_active(
        &manifest,
        platform,
        &published_ids,
        &selected_plugins,
    )?;
    let mut pending: Vec<(String, PackageInfo, Option<ChannelEntry>)> = Vec::new();
    let mut pending_plugins: Vec<(String, PluginPackageInfo, Option<ChannelEntry>)> = Vec::new();

    for app in selected {
        if !app.supports(platform) {
            if options.apps.is_empty() {
                summary.skipped.push(app.name.clone());
            } else {
                println!("error        {}: not available on {platform}", app.name);
                summary.failed.push(app.name.clone());
            }
            continue;
        }
        let id = PackageId::app(&app.name)
            .with_context(|| format!("suite app `{}` is not a valid package id", app.name))?;
        let previous = manifest.prior_entry(&id, platform).cloned();
        if options.blocked.iter().any(|name| name == &app.name) {
            println!(
                "unavailable  {}: sync did not reach a usable state",
                app.name
            );
            summary.unavailable.push(app.name.clone());
            if previous.is_some() {
                mark_unavailable(&mut manifest, &app.name, platform);
            }
            continue;
        }
        let ready = match app_checkout_ready(app) {
            Ok(true) => true,
            Ok(false) => false,
            Err(reason) => {
                println!("unavailable  {}: {reason}", app.name);
                summary.unavailable.push(app.name.clone());
                if previous.is_some() {
                    mark_unavailable(&mut manifest, &app.name, platform);
                }
                false
            }
        };
        if !ready {
            if previous.is_none() {
                println!(
                    "missing      {}: no previous artifact and no clean source to build",
                    app.name
                );
            }
            continue;
        }
        let fingerprint = match build::fingerprint_suite(suite, app) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                summary.failed.push(app.name.clone());
                mark_unavailable(&mut manifest, &app.name, platform);
                continue;
            }
        };
        if let Some(previous) = previous.as_ref()
            && previous.fingerprint == fingerprint.value
        {
            manifest.activate(&id, platform, previous.clone());
            println!(
                "reuse        {}: fingerprint unchanged ({})",
                app.name,
                short_commit(&fingerprint.commit)
            );
            summary.reused.push(app.name.clone());
            continue;
        }
        if options.dry_run {
            println!(
                "would build  {}: {} -> {}",
                app.name,
                previous
                    .as_ref()
                    .map(|entry| short_commit(&entry.commit))
                    .unwrap_or_else(|| "none".to_string()),
                short_commit(&fingerprint.commit)
            );
            summary.built.push(app.name.clone());
            continue;
        }
        let build_options = BuildOptions {
            require_clean: true,
        };
        match build::build_suite_app(suite, app, &build_options) {
            Ok(package) => {
                println!(
                    "built        {}: {} ({channel_name}/{platform})",
                    app.name, package.version
                );
                pending.push((app.name.clone(), package, previous));
            }
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                summary.failed.push(app.name.clone());
                mark_unavailable(&mut manifest, &app.name, platform);
            }
        }
    }

    for plugin in &selected_plugins {
        let key = plugin.id.name().to_string();
        let label = plugin.id.to_string();
        if !plugin.manifest.supports(platform) {
            if !options.plugins.is_empty() {
                println!(
                    "error        {label}: not available on {platform} (platforms: {})",
                    plugin.manifest.platforms.join(", ")
                );
                summary.failed.push(label);
            } else {
                println!("skip         {label}: not built on {platform}");
            }
            continue;
        }
        let previous = manifest.prior_entry(&plugin.id, platform).cloned();
        if options
            .blocked_plugins
            .iter()
            .any(|entry| entry == &plugin.entry)
        {
            println!("unavailable  {label}: sync did not reach a usable state");
            summary.unavailable.push(label);
            if previous.is_some() {
                mark_plugin_unavailable(&mut manifest, &key, platform);
            }
            continue;
        }
        let fingerprint = match build::fingerprint_plugin(plugin) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                mark_plugin_unavailable(&mut manifest, &key, platform);
                continue;
            }
        };
        if fingerprint.dirty {
            println!("unavailable  {label}: uncommitted or untracked files");
            summary.unavailable.push(label);
            if previous.is_some() {
                mark_plugin_unavailable(&mut manifest, &key, platform);
            }
            continue;
        }
        if let Some(previous) = previous.as_ref()
            && previous.fingerprint == fingerprint.value
        {
            manifest.activate(&plugin.id, platform, previous.clone());
            println!(
                "reuse        {label}: fingerprint unchanged ({})",
                short_commit(&fingerprint.commit)
            );
            summary.reused.push(label);
            continue;
        }
        if options.dry_run {
            println!(
                "would build  {label}: {} -> {}",
                previous
                    .as_ref()
                    .map(|entry| short_commit(&entry.commit))
                    .unwrap_or_else(|| "none".to_string()),
                short_commit(&fingerprint.commit)
            );
            summary.built.push(label);
            continue;
        }
        let build_options = BuildOptions {
            require_clean: true,
        };
        match build::build_suite_plugin(suite, plugin, &build_options) {
            Ok(package) => {
                println!(
                    "built        {label}: {} ({channel_name}/{platform})",
                    package.version
                );
                pending_plugins.push((key, package, previous));
            }
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                mark_plugin_unavailable(&mut manifest, &key, platform);
            }
        }
    }

    if options.dry_run {
        return Ok(summary);
    }

    finish_publish(
        &remote,
        platform,
        &mut manifest,
        &mut summary,
        pending,
        pending_plugins,
    )?;
    Ok(summary)
}

/// Package and publish the payloads that local builds already produced under
/// `dist/<platform>/<app>/`. No sync and no cargo build run here: the local
/// checkout is read only for the facts a manifest entry needs, and an
/// unchanged payload is reused by its own fingerprint.
fn publish_local(
    channel: &ChannelConfig,
    channel_name: &str,
    suite: &Suite,
    options: &PublishOptions,
) -> anyhow::Result<PublishSummary> {
    let platform = host_platform();
    ensure_channel_platform(channel, channel_name, platform)?;
    let remote = OpenChannel::open(channel, false, true)?;
    let mut manifest = remote.manifest();
    manifest.validate()?;
    let retire_requested = !options.retire.is_empty();
    let publish_apps =
        !options.apps.is_empty() || (options.plugins.is_empty() && !retire_requested);
    let publish_plugins =
        !options.plugins.is_empty() || (options.apps.is_empty() && !retire_requested);
    let full_publish = options.apps.is_empty() && options.plugins.is_empty() && !retire_requested;
    let selected = if publish_apps {
        suite.select(&options.apps)?
    } else {
        Vec::new()
    };
    let selected_plugins = if publish_plugins {
        plugins::suite_plugins_for(suite, &options.plugins)?
    } else {
        Vec::new()
    };
    plugins::validate_plugin_cycles(&selected_plugins)?;
    let explicit = !options.apps.is_empty();
    let explicit_plugins = !options.plugins.is_empty();
    let dist_root = suite.root.join("dist").join(platform);
    let mut summary = PublishSummary::default();
    let published_ids = selected_ids(&selected, &selected_plugins)?;
    if retire_requested {
        retire_explicit(
            &mut manifest,
            platform,
            &options.retire,
            &published_ids,
            channel_name,
            options.dry_run,
            &mut summary,
        )?;
        manifest.validate()?;
    }
    if full_publish {
        retire_unconfigured(
            &mut manifest,
            platform,
            &selected,
            &selected_plugins,
            options.dry_run,
            &mut summary,
        )?;
        manifest.validate()?;
    }
    ensure_selected_requirements_are_active(
        &manifest,
        platform,
        &published_ids,
        &selected_plugins,
    )?;
    let mut pending: Vec<(String, PackageInfo, Option<ChannelEntry>)> = Vec::new();
    let mut pending_plugins: Vec<(String, PluginPackageInfo, Option<ChannelEntry>)> = Vec::new();
    let mut found = 0usize;

    for app in selected {
        if !app.supports(platform) {
            if explicit {
                println!("error        {}: not available on {platform}", app.name);
                summary.failed.push(app.name.clone());
            } else {
                summary.skipped.push(app.name.clone());
            }
            continue;
        }
        let id = PackageId::app(&app.name)
            .with_context(|| format!("suite app `{}` is not a valid package id", app.name))?;
        let previous = manifest.prior_entry(&id, platform).cloned();
        let version = match app.version() {
            Ok(version) => version,
            Err(error) => {
                println!("unavailable  {}: {error}", app.name);
                summary.unavailable.push(app.name.clone());
                if previous.is_some() {
                    mark_unavailable(&mut manifest, &app.name, platform);
                }
                continue;
            }
        };
        let archive_name = package::archive_name(&app.name, &version, platform)?;
        let payload_name = archive_name
            .strip_suffix(".zip")
            .or_else(|| archive_name.strip_suffix(".tar.gz"))
            .unwrap_or(&archive_name);
        let payload_dir = dist_root.join(&app.name).join(payload_name);
        if !payload_dir.is_dir() {
            let message = format!(
                "no local build at {}; run `warp-installer install --local --build --app {}` first",
                payload_dir.display(),
                app.name
            );
            if explicit {
                bail!("{}: {message}", app.name);
            }
            println!("missing      {}: {message}", app.name);
            summary.unavailable.push(app.name.clone());
            if previous.is_some() {
                mark_unavailable(&mut manifest, &app.name, platform);
            }
            continue;
        }
        found += 1;
        let payload_digest = match install::digest_of_payload(&payload_dir) {
            Ok(digest) => digest,
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                summary.failed.push(app.name.clone());
                if previous.is_some() {
                    mark_unavailable(&mut manifest, &app.name, platform);
                }
                continue;
            }
        };
        let fingerprint = match build::fingerprint_local_payload(app, &version, &payload_digest) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                summary.failed.push(app.name.clone());
                if previous.is_some() {
                    mark_unavailable(&mut manifest, &app.name, platform);
                }
                continue;
            }
        };
        if let Some(previous) = previous.as_ref()
            && previous.fingerprint == fingerprint.value
        {
            manifest.activate(&id, platform, previous.clone());
            println!(
                "reuse        {}: local build unchanged ({})",
                app.name,
                short_commit(&fingerprint.commit)
            );
            summary.reused.push(app.name.clone());
            continue;
        }
        if options.dry_run {
            println!(
                "would publish {}: {} from local build ({channel_name}/{platform})",
                app.name, version
            );
            summary.built.push(app.name.clone());
            continue;
        }
        let package = match package_local_payload(
            suite,
            app,
            &version,
            &archive_name,
            payload_name,
            &payload_dir,
            &fingerprint,
        ) {
            Ok(package) => package,
            Err(error) => {
                println!("error        {}: {error:#}", app.name);
                summary.failed.push(app.name.clone());
                if previous.is_some() {
                    mark_unavailable(&mut manifest, &app.name, platform);
                }
                continue;
            }
        };
        println!(
            "packaged     {}: {} ({channel_name}/{platform})",
            app.name, version
        );
        pending.push((app.name.clone(), package, previous));
    }

    for plugin in &selected_plugins {
        let key = plugin.id.name().to_string();
        let label = plugin.id.to_string();
        if !plugin.manifest.supports(platform) {
            if explicit_plugins {
                println!(
                    "error        {label}: not available on {platform} (platforms: {})",
                    plugin.manifest.platforms.join(", ")
                );
                summary.failed.push(label);
            } else {
                println!("skip         {label}: not built on {platform}");
            }
            continue;
        }
        let previous = manifest.prior_entry(&plugin.id, platform).cloned();
        let fingerprint = match build::fingerprint_plugin(plugin) {
            Ok(fingerprint) => fingerprint,
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                if previous.is_some() {
                    mark_plugin_unavailable(&mut manifest, &key, platform);
                }
                continue;
            }
        };
        let archive_path = match build::plugin_archive_path(&suite.root, plugin, platform) {
            Ok(path) => path,
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                if previous.is_some() {
                    mark_plugin_unavailable(&mut manifest, &key, platform);
                }
                continue;
            }
        };
        if !archive_path.is_file() {
            let message = format!(
                "no local plugin build at {}; run `warp-installer build --plugin {}` first",
                archive_path.display(),
                plugin.entry
            );
            if explicit_plugins {
                bail!("{label}: {message}");
            }
            println!("missing      {label}: {message}");
            summary.unavailable.push(label);
            if previous.is_some() {
                mark_plugin_unavailable(&mut manifest, &key, platform);
            }
            continue;
        }
        found += 1;
        let archive_name = archive_path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        let payload_name = archive_name
            .strip_suffix(".zip")
            .or_else(|| archive_name.strip_suffix(".tar.gz"))
            .unwrap_or(&archive_name)
            .to_string();
        let payload_dir = archive_path
            .parent()
            .map(|parent| parent.join(&payload_name))
            .unwrap_or_else(|| archive_path.with_file_name(&payload_name));
        let unpack = match tempfile::tempdir() {
            Ok(unpack) => unpack,
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                if previous.is_some() {
                    mark_plugin_unavailable(&mut manifest, &key, platform);
                }
                continue;
            }
        };
        let unpacked = unpack.path().join("payload");
        let extracted = if platform == "windows-x64" {
            package::extract_zip(&archive_path, &unpacked)
        } else {
            package::extract_tar_gz(&archive_path, &unpacked)
        };
        let verification = extracted.and_then(|()| {
            let payload = package::payload_root(&unpacked)?;
            verify_local_plugin_artifact(plugin, &payload)
        });
        if let Err(error) = verification {
            println!("error        {label}: {error:#}");
            summary.failed.push(label);
            if previous.is_some() {
                mark_plugin_unavailable(&mut manifest, &key, platform);
            }
            continue;
        }
        let digest = match support::digest_of_file(&archive_path) {
            Ok(digest) => digest,
            Err(error) => {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                if previous.is_some() {
                    mark_plugin_unavailable(&mut manifest, &key, platform);
                }
                continue;
            }
        };
        let size = match fs::metadata(&archive_path) {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                println!(
                    "error        {label}: stat {}: {error}",
                    archive_path.display()
                );
                summary.failed.push(label);
                if previous.is_some() {
                    mark_plugin_unavailable(&mut manifest, &key, platform);
                }
                continue;
            }
        };
        if let Some(previous) = previous.as_ref()
            && previous.fingerprint == fingerprint.value
            && previous.digest == digest
            && previous.size == size
        {
            manifest.activate(&plugin.id, platform, previous.clone());
            println!(
                "reuse        {label}: local plugin build unchanged ({})",
                short_commit(&fingerprint.commit)
            );
            summary.reused.push(label);
            continue;
        }
        if options.dry_run {
            println!(
                "would publish {label}: {} from local plugin build ({channel_name}/{platform})",
                plugin.manifest.version
            );
            summary.built.push(label);
            continue;
        }
        let executable = plugin
            .manifest
            .executable_for(plugin_platform_key(platform))
            .map(str::to_string);
        let library = plugin
            .manifest
            .library_for(plugin_platform_key(platform))
            .map(str::to_string);
        let package = PluginPackageInfo {
            id: plugin.id.clone(),
            entry: plugin.entry.clone(),
            name: plugin.manifest.name.clone(),
            version: plugin.manifest.version.clone(),
            platform: platform.to_string(),
            format: package::archive_format(platform)?.to_string(),
            archive_name,
            archive: archive_path,
            payload_dir,
            size,
            digest,
            requires: plugin.requires.clone(),
            executable,
            library,
            window: plugin.manifest.window,
            fingerprint: fingerprint.value.clone(),
            commit: fingerprint.commit.clone(),
        };
        println!(
            "packaged     {label}: {} ({channel_name}/{platform})",
            package.version
        );
        pending_plugins.push((key, package, previous));
    }

    if found == 0 && summary.retired.is_empty() && options.retire.is_empty() {
        bail!(
            "no local builds found for {platform} under {}; run \
             `warp-installer install --local --build` or `warp-installer build --plugin <entry>` first",
            dist_root.display()
        );
    }
    if options.dry_run {
        return Ok(summary);
    }
    finish_publish(
        &remote,
        platform,
        &mut manifest,
        &mut summary,
        pending,
        pending_plugins,
    )?;
    Ok(summary)
}

fn plugin_platform_key(platform: &str) -> &'static str {
    if platform == "windows-x64" {
        "windows"
    } else {
        "linux"
    }
}

/// A locally built plugin archive is only publishable when its payload is the
/// configured package: same manifest, same file list and same bytes. This
/// rejects stale, tampered or half-written archives before a tag is pushed.
fn verify_local_plugin_artifact(
    plugin: &plugins::SuitePlugin,
    payload: &Path,
) -> anyhow::Result<()> {
    let packaged = plugins::PluginManifest::from_package(payload)
        .with_context(|| format!("read packaged manifest for `{}`", plugin.id))?;
    let guidance = format!(
        "local plugin artifact does not match the configured package; rebuild it with \
         `warp-installer build --plugin {}`",
        plugin.entry
    );
    if packaged != plugin.manifest {
        bail!("{guidance}");
    }
    if plugin.manifest.is_native() {
        let relative = plugin
            .manifest
            .library_for(plugin_platform_key(host_platform()))
            .ok_or_else(|| anyhow!("native plugin `{}` has no host library path", plugin.id))?;
        let mut expected = vec![
            plugins::PLUGIN_MANIFEST_FILE.to_string(),
            plugins::normalize_manifest_path(relative),
        ];
        expected.sort();
        let mut payload_files = support::walk_files(payload, &[])?
            .iter()
            .map(|file| file.to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>();
        payload_files.sort();
        if payload_files != expected {
            bail!("{guidance} (files differ)");
        }
        let source_manifest = fs::read(plugin.dir().join(plugins::PLUGIN_MANIFEST_FILE))
            .with_context(|| format!("read package manifest for `{}`", plugin.id))?;
        let packaged_manifest = fs::read(payload.join(plugins::PLUGIN_MANIFEST_FILE))
            .with_context(|| format!("read artifact manifest for `{}`", plugin.id))?;
        if source_manifest != packaged_manifest {
            bail!("{guidance} (contents differ)");
        }
        return Ok(());
    }
    let slash = |files: &[PathBuf]| {
        let mut listed = files
            .iter()
            .map(|file| file.to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>();
        listed.sort();
        listed
    };
    let source_files = plugins::package_files(plugin.dir())?;
    let payload_files = support::walk_files(payload, &[])?;
    if slash(&source_files) != slash(&payload_files) {
        bail!("{guidance} (files differ)");
    }
    for relative in &source_files {
        let source = plugin.dir().join(relative);
        let packaged = payload.join(relative);
        let source_bytes =
            fs::read(&source).with_context(|| format!("read package file {}", source.display()))?;
        let packaged_bytes = fs::read(&packaged)
            .with_context(|| format!("read artifact file {}", packaged.display()))?;
        if source_bytes != packaged_bytes {
            bail!("{guidance} (contents differ)");
        }
    }
    Ok(())
}

fn package_local_payload(
    suite: &Suite,
    app: &App,
    version: &str,
    archive_name: &str,
    payload_name: &str,
    payload_dir: &Path,
    fingerprint: &build::SourceFingerprint,
) -> anyhow::Result<PackageInfo> {
    let platform = host_platform();
    let bins = install::payload_bins(payload_dir, platform)?;
    let gui_bin = install::payload_gui_bin(app, &bins, platform)?;
    let out_dir = payload_dir
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no output directory", payload_dir.display()))?;
    let archive = out_dir.join(archive_name);
    if platform == "windows-x64" {
        package::create_zip(payload_dir, &archive)?;
    } else {
        package::create_tar_gz(payload_dir, payload_name, &archive)?;
    }
    let digest = support::digest_of_file(&archive)?;
    let size = fs::metadata(&archive)
        .with_context(|| format!("stat {}", archive.display()))?
        .len();
    Ok(PackageInfo {
        app_id: app.app_id().to_string(),
        version: version.to_string(),
        commit: fingerprint.commit.clone(),
        display_name: app.display_name(),
        platform: platform.to_string(),
        format: package::archive_format(platform)?.to_string(),
        archive_name: archive_name.to_string(),
        archive,
        payload_dir: payload_dir.to_path_buf(),
        size,
        digest,
        bins,
        gui_bin,
        fingerprint: fingerprint.value.clone(),
        kit: Some(suite.kits_tag().to_string()).filter(|kit| !kit.is_empty()),
    })
}

fn finish_publish(
    remote: &OpenChannel,
    platform: &str,
    manifest: &mut ChannelManifest,
    summary: &mut PublishSummary,
    pending: Vec<(String, PackageInfo, Option<ChannelEntry>)>,
    pending_plugins: Vec<(String, PluginPackageInfo, Option<ChannelEntry>)>,
) -> anyhow::Result<()> {
    let mut pruned_tags = Vec::new();
    let pruned_from = |previous: &ChannelEntry| {
        let mut old = previous.retained_tags.clone();
        if !previous.tag.is_empty() {
            old.push(previous.tag.clone());
        }
        old
    };
    // Build the final active entries and validate the manifest before pushing
    // any artifact tag, so a rejected publish leaves no orphan tag behind.
    for (name, package, previous) in &pending {
        let entry = entry_from_package(package, previous.as_ref());
        if let Some(previous) = previous.as_ref() {
            for tag in pruned_from(previous) {
                if !entry.retained_tags.contains(&tag) {
                    pruned_tags.push(tag);
                }
            }
        }
        let id = PackageId::app(name)
            .with_context(|| format!("suite app `{name}` is not a valid package id"))?;
        manifest.activate(&id, platform, entry);
        summary.built.push(name.clone());
    }
    for (_, package, previous) in &pending_plugins {
        let entry = plugin_entry_from_package(package, previous.as_ref());
        if let Some(previous) = previous.as_ref() {
            for tag in pruned_from(previous) {
                if !entry.retained_tags.contains(&tag) {
                    pruned_tags.push(tag);
                }
            }
        }
        manifest.activate(&package.id, platform, entry);
        summary.built.push(package.id.to_string());
    }

    // Re-check the manifest after the new active entries and cleared tombstones
    // are in place: a newly published package must not require a package that
    // is still retired, and the active/retired sets must stay disjoint.
    manifest.validate()?;

    for (name, package, _) in &pending {
        let tag = artifact_tag(&package.app_id, &package.platform, &package.digest);
        let message = format!(
            "artifact: {} {} {}",
            package.app_id, package.version, package.commit
        );
        remote
            .push_artifact(&package.archive, &package.archive_name, &tag, &message)
            .with_context(|| format!("publish artifact for {name}"))?;
    }
    for (name, package, _) in &pending_plugins {
        let tag = plugin_artifact_tag(package.id.name(), &package.platform, &package.digest);
        let message = format!(
            "artifact: {} {} {}",
            package.id, package.version, package.commit
        );
        remote
            .push_artifact(&package.archive, &package.archive_name, &tag, &message)
            .with_context(|| format!("publish plugin artifact for {name}"))?;
    }

    remote.write_manifest(manifest)?;
    summary.manifest_changed =
        remote.commit_and_push_manifest(&format!("channel: update {platform} manifest"))?;
    for tag in pruned_tags {
        if let Err(error) = remote.delete_tag(&tag) {
            println!("warning: could not prune old tag {tag}: {error:#}");
        }
    }
    Ok(())
}

fn short_commit(commit: &str) -> String {
    commit.chars().take(7).collect()
}

#[derive(Clone, Debug, Default)]
pub struct UpdateOptions {
    pub apps: Vec<String>,
    pub only_missing: bool,
    pub adopt: bool,
    pub dry_run: bool,
    /// Skip Windows Start Menu shortcuts for installed apps.
    pub no_shortcut: bool,
}

#[derive(Clone, Debug, Default)]
pub struct UpdateSummary {
    pub installed: Vec<String>,
    pub updated: Vec<String>,
    pub retired: Vec<String>,
    pub skipped: Vec<String>,
    pub failed: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct UpdateContext {
    pub registry_path: PathBuf,
    pub state_path: PathBuf,
    pub roots: InstallRoots,
}

impl UpdateContext {
    pub fn from_env() -> Self {
        Self {
            registry_path: registry::file(),
            state_path: install::state_file(),
            roots: InstallRoots::from_env(),
        }
    }
}

fn digest_matches(actual: &str, expected: &str) -> bool {
    actual == expected || actual.strip_prefix("sha256:") == Some(expected)
}

/// One app that passed the skip and dry-run checks and will be fetched and
/// installed after the running-process preflight.
struct PendingUpdate {
    app: String,
    entry: ChannelEntry,
    installed: bool,
    managed: Option<install::InstalledApp>,
}

/// Fetch only the artifacts whose digest differs from the installed state and
/// install or update those apps.
/// Running suite apps and their CLI companions are closed after asking, unless
/// `close` already approves, before any file is replaced.
pub fn update(
    channel: &ChannelConfig,
    channel_name: &str,
    options: &UpdateOptions,
    context: &UpdateContext,
    close: &mut ClosePrompt<'_>,
) -> anyhow::Result<UpdateSummary> {
    let platform = host_platform();
    ensure_channel_platform(channel, channel_name, platform)?;
    let remote = OpenChannel::open(channel, true, false)?;
    let manifest = remote.manifest.clone().ok_or_else(|| {
        anyhow::anyhow!(
            "channel {} has no manifest on {}",
            channel.repo,
            remote.branch
        )
    })?;
    manifest.validate()?;
    let retired = retired_for_update(&manifest, platform, &options.apps)?;
    let mut entries: Vec<(String, ChannelEntry)> = Vec::new();
    for (app, platforms) in &manifest.apps {
        if let Some(entry) = platforms.get(platform)
            && (options.apps.is_empty() || options.apps.iter().any(|name| name == app))
        {
            entries.push((app.clone(), entry.clone()));
        }
    }
    if !options.apps.is_empty() {
        for requested in &options.apps {
            let retired_request = PackageId::app(requested)
                .ok()
                .is_some_and(|id| manifest.retired_entry(&id, platform).is_some());
            if manifest.entry(requested, platform).is_none() && !retired_request {
                bail!("channel {channel_name} has no {platform} artifact for `{requested}`");
            }
        }
    }
    // With no app selector, channel plugins are installed/updated too; an app
    // selector keeps the command app-only.
    let plugin_entries: Vec<(String, ChannelEntry)> = if options.apps.is_empty() {
        manifest
            .plugins
            .iter()
            .filter_map(|(plugin, platforms)| {
                platforms
                    .get(platform)
                    .map(|entry| (plugin.clone(), entry.clone()))
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut summary = UpdateSummary::default();
    // Apply channel retirements before installing or updating anything, so a
    // retirement that cannot proceed fails before this run changes any other
    // package.
    if !retired.is_empty() {
        if options.only_missing {
            for id in &retired {
                println!("skip         {id}: retired on channel {channel_name} (--only-missing)");
                summary.skipped.push(id.to_string());
            }
        } else {
            let env = super::packages::ToggleEnv::for_update(
                &context.registry_path,
                &context.state_path,
                &context.roots,
            );
            let outcome = super::packages::retire_channel_packages(
                channel_name,
                &retired,
                options.dry_run,
                &env,
                close,
            )?;
            summary
                .retired
                .extend(outcome.retired.iter().map(ToString::to_string));
            summary
                .skipped
                .extend(outcome.skipped.iter().map(ToString::to_string));
        }
    }

    let mut state = install::load_state(&context.state_path)?;
    let before_state = state.clone();
    let registry_file = registry::read_at(&context.registry_path)
        .with_context(|| format!("read {}", context.registry_path.display()))?;
    let package_registry = install::package_registry_for(&context.state_path);
    let raw_packages = package_registry.load().with_context(|| {
        format!(
            "read package registry {}",
            package_registry.path().display()
        )
    })?;
    let mut effective_packages = raw_packages.clone();
    super::packages::migrate_legacy_records(&mut effective_packages, &before_state)?;
    let bundle_state = install::load_bundle_state(&install::bundle_state_for(&context.state_path))?;
    if super::packages::bundle_mode_active(&effective_packages, &bundle_state)
        && !entries.is_empty()
    {
        bail!(
            "a combined suite bundle is installed; run `warp-installer uninstall --bundle` \
             before updating apps from channel `{channel_name}`"
        );
    }
    let mut package_ids = BTreeMap::new();
    for (app, _) in &entries {
        let id = PackageId::app(app).with_context(|| {
            format!("channel {channel_name} app `{app}` is not a valid package id")
        })?;
        let installed_locally = state
            .apps
            .get(app)
            .is_some_and(|installed| installed.channel == "local");
        let recorded_local = effective_packages
            .installed(&id)
            .is_some_and(|record| matches!(record.source, PackageSource::LocalBuild { .. }));
        if installed_locally || recorded_local {
            bail!(
                "local build for `{app}` is installed; run `warp-installer uninstall --app {app}` \
                 (or `warp-installer packages off app:{app}`) before updating it from channel \
                 `{channel_name}`"
            );
        }
        package_ids.insert(app.clone(), id);
    }
    let scratch = tempfile::tempdir().context("create artifact scratch directory")?;
    let mut pending: Vec<PendingUpdate> = Vec::new();
    let mut targets: Vec<PathBuf> = Vec::new();
    let mut new_records: Vec<PackageRecord> = Vec::new();

    for (app, entry) in entries {
        let managed = state.apps.get(&app).cloned();
        let installed = managed
            .as_ref()
            .is_some_and(|installed| registry::is_executable(&installed.executable));
        if installed
            && managed
                .as_ref()
                .is_some_and(|installed| digest_matches(&installed.digest, &entry.digest))
        {
            println!("skip         {app}: already installed at {}", entry.version);
            summary.skipped.push(app);
            continue;
        }
        if installed && options.only_missing {
            println!("skip         {app}: already installed");
            summary.skipped.push(app);
            continue;
        }
        let unmanaged = managed.is_none() && registry_file.path(&app).is_some();
        if unmanaged && options.only_missing {
            println!("skip         {app}: installed outside the channel");
            summary.skipped.push(app);
            continue;
        }
        if unmanaged && !options.adopt {
            println!("skip         {app}: installed outside the channel (use --adopt)");
            summary.skipped.push(app);
            continue;
        }
        let action = if installed { "update" } else { "install" };
        if options.dry_run {
            println!(
                "would {action:<6} {app}: {} ({})",
                entry.version,
                short_commit(&entry.commit)
            );
            if installed {
                summary.updated.push(app);
            } else {
                summary.installed.push(app);
            }
            continue;
        }
        if let Some(managed) = &managed {
            targets.extend(managed.files.iter().cloned());
        }
        let target_dir = if platform == "windows-x64" {
            context.roots.windows_prefix.join(&app)
        } else {
            context.roots.bin_root.clone()
        };
        for bin in &entry.bins {
            targets.push(target_dir.join(bin));
        }
        pending.push(PendingUpdate {
            app,
            entry,
            installed,
            managed,
        });
    }
    running::close_running(&targets, close)?;
    for PendingUpdate {
        app,
        entry,
        installed,
        managed,
    } in pending
    {
        let archive_path = match fetch_verified_archive(&remote, &app, &entry, scratch.path()) {
            Ok(path) => path,
            Err(error) => {
                println!("error        {app}: {error:#}");
                summary.failed.push(app);
                continue;
            }
        };
        let payload = install::PayloadInfo {
            app_id: &app,
            platform,
            version: &entry.version,
            commit: &entry.commit,
            digest: &entry.digest,
            format: &entry.format,
            bins: &entry.bins,
            gui_bin: &entry.gui_bin,
            display_name: &entry.display_name,
            channel: channel_name,
        };
        match install::install_archive(
            &archive_path,
            &payload,
            managed.as_ref(),
            &context.registry_path,
            &context.roots,
            &install::InstallOptions {
                no_shortcut: options.no_shortcut,
            },
        ) {
            Ok(new_state) => {
                state.apps.insert(app.clone(), new_state);
                if let Err(error) = install::save_state(&context.state_path, &state) {
                    println!("error        {app}: save state: {error:#}");
                    summary.failed.push(app);
                    continue;
                }
                let id = package_ids.get(&app).cloned().ok_or_else(|| {
                    anyhow!("the package id for `{app}` was not resolved before update")
                })?;
                let installed_state = state.apps.get(&app).cloned().ok_or_else(|| {
                    anyhow!("the installed state for `{app}` was not saved during update")
                })?;
                let name = if entry.display_name.trim().is_empty() {
                    app.clone()
                } else {
                    entry.display_name.clone()
                };
                let mut record = PackageRecord::new(
                    id,
                    name,
                    entry.version.clone(),
                    platform.to_string(),
                    PackageSource::Channel {
                        channel: channel_name.to_string(),
                    },
                );
                record.files = installed_state.files.clone();
                record.executable = Some(installed_state.executable.clone());
                record.requires = entry.requires.clone();
                record
                    .validate()
                    .with_context(|| format!("package record for `{app}`"))?;
                new_records.push(record);
                if installed {
                    println!("updated      {app}: {}", entry.version);
                    summary.updated.push(app);
                } else {
                    println!("installed    {app}: {}", entry.version);
                    summary.installed.push(app);
                }
            }
            Err(error) => {
                println!("error        {app}: {error:#}");
                summary.failed.push(app);
            }
        }
    }
    if !options.dry_run {
        super::packages::write_registry_transition(
            &package_registry,
            &raw_packages,
            &before_state,
            &new_records,
            &[],
        )?;
    }
    if !plugin_entries.is_empty() {
        let snapshot = super::packages::ChannelSnapshot {
            name: channel_name.to_string(),
            config: channel.clone(),
            manifest: manifest.clone(),
        };
        for (plugin, entry) in plugin_entries {
            let label = format!("plugin:{plugin}");
            let id = match PackageId::plugin(&plugin) {
                Ok(id) => id,
                Err(error) => {
                    println!("error        {label}: {error}");
                    summary.failed.push(label);
                    continue;
                }
            };
            if let Err(error) = validate_plugin_entry(&plugin, &entry) {
                println!("error        {label}: {error:#}");
                summary.failed.push(label);
                continue;
            }
            let freshness = (|| -> anyhow::Result<Option<String>> {
                let state = install::load_state(&context.state_path)?;
                let package_registry = install::package_registry_for(&context.state_path);
                let mut effective = package_registry.load()?;
                super::packages::migrate_legacy_records(&mut effective, &state)?;
                if let Some(record) = effective.installed(&id) {
                    if !matches!(record.source, PackageSource::Channel { .. }) {
                        return Ok(Some(format!(
                            "installed from {} (run `warp-installer packages off {id}` first)",
                            super::packages::package_source_label(&record.source)
                        )));
                    }
                    if options.only_missing {
                        return Ok(Some("already installed".to_string()));
                    }
                    if let Some(managed) = state.plugins.get(&plugin) {
                        let files_present = managed.files.iter().all(|file| file.is_file())
                            && managed
                                .executable
                                .as_ref()
                                .is_none_or(|executable| executable.is_file());
                        if files_present
                            && managed.channel == channel_name
                            && managed.version == entry.version
                            && digest_matches(&managed.digest, &entry.digest)
                        {
                            return Ok(Some(format!("already installed at {}", entry.version)));
                        }
                    }
                }
                Ok(None)
            })();
            match freshness {
                Ok(Some(reason)) => {
                    println!("skip         {label}: {reason}");
                    summary.skipped.push(label);
                    continue;
                }
                Err(error) => {
                    println!("error        {label}: {error:#}");
                    summary.failed.push(label);
                    continue;
                }
                Ok(None) => {}
            }
            let plugin_options = super::packages::OnOptions {
                source: Some(SourceKind::Channel),
                channel: Some(snapshot.name.clone()),
                dry_run: options.dry_run,
                no_shortcut: options.no_shortcut,
            };
            match super::packages::update_channel_plugin(
                &id,
                &snapshot,
                &plugin_options,
                &context.state_path,
                &context.registry_path,
                &context.roots,
                close,
            ) {
                Ok(super::packages::ChannelPluginOutcome::Installed) => {
                    summary.installed.push(label);
                }
                Ok(super::packages::ChannelPluginOutcome::Updated) => {
                    summary.updated.push(label);
                }
                Err(error) => {
                    println!("error        {label}: {error:#}");
                    summary.failed.push(label);
                }
            }
        }
    }
    Ok(summary)
}

fn fetch_verified_archive(
    remote: &OpenChannel,
    app: &str,
    entry: &ChannelEntry,
    scratch: &Path,
) -> anyhow::Result<PathBuf> {
    fetch_verified_artifact(remote, app, app, entry, scratch)
}

fn fetch_verified_plugin_archive(
    remote: &OpenChannel,
    plugin: &str,
    entry: &ChannelEntry,
    scratch: &Path,
) -> anyhow::Result<PathBuf> {
    fetch_verified_artifact(remote, plugin, &format!("plugin-{plugin}"), entry, scratch)
}

fn fetch_verified_artifact(
    remote: &OpenChannel,
    label: &str,
    file_label: &str,
    entry: &ChannelEntry,
    scratch: &Path,
) -> anyhow::Result<PathBuf> {
    let bytes = remote.fetch_artifact(entry)?;
    let actual = format!("sha256:{}", sha256_hex(&bytes));
    if !digest_matches(&actual, &entry.digest) {
        bail!(
            "artifact digest mismatch (manifest {}, fetched {})",
            entry.digest,
            actual
        );
    }
    if entry.size > 0 && bytes.len() as u64 != entry.size {
        bail!(
            "artifact size mismatch (manifest {}, fetched {})",
            entry.size,
            bytes.len()
        );
    }
    let archive_name = Path::new(&entry.archive)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| format!("{label}.archive"));
    let archive_path = scratch.join(format!(
        "{}-{file_label}-{archive_name}",
        std::process::id()
    ));
    fs::write(&archive_path, &bytes)
        .with_context(|| format!("write artifact {}", archive_path.display()))?;
    Ok(archive_path)
}

/// One fetched, digest- and size-verified channel artifact ready to install.
#[derive(Debug)]
pub struct PreparedChannelArtifact {
    pub entry: ChannelEntry,
    pub archive: PathBuf,
}

/// Resolve one app's manifest entry on a channel, fetch its artifact and verify
/// its digest and size before any file is installed.
pub(super) fn prepare_channel_install(
    channel_name: &str,
    app: &str,
    platform: &str,
    scratch: &Path,
) -> anyhow::Result<PreparedChannelArtifact> {
    let config = load_channels(&channels_file())?;
    let channel = config.channels.get(channel_name).ok_or_else(|| {
        anyhow!(
            "channel `{channel_name}` is not configured; run `warp-installer channel set <name> <repo>` first"
        )
    })?;
    prepare_channel_install_with(channel, channel_name, app, platform, scratch)
}

/// Resolve one app entry using a channel configuration the caller already
/// holds, fetch the artifact and verify its digest and size.
pub(super) fn prepare_channel_install_with(
    channel: &ChannelConfig,
    channel_name: &str,
    app: &str,
    platform: &str,
    scratch: &Path,
) -> anyhow::Result<PreparedChannelArtifact> {
    ensure_channel_platform(channel, channel_name, platform)?;
    let remote = OpenChannel::open(channel, true, false)?;
    let manifest = remote
        .manifest
        .clone()
        .ok_or_else(|| anyhow!("channel `{channel_name}` has no manifest"))?;
    manifest.validate()?;
    let entry = manifest.entry(app, platform).cloned().ok_or_else(|| {
        anyhow!("channel `{channel_name}` has no {platform} artifact for `{app}`")
    })?;
    let archive = fetch_verified_archive(&remote, app, &entry, scratch)?;
    Ok(PreparedChannelArtifact { entry, archive })
}

/// Resolve one plugin's manifest entry on a channel, fetch its artifact and
/// verify its digest and size before any file is installed.
pub fn prepare_channel_plugin_install(
    channel_name: &str,
    plugin_id: &str,
    platform: &str,
    scratch: &Path,
) -> anyhow::Result<PreparedChannelArtifact> {
    let config = load_channels(&channels_file())?;
    let channel = config.channels.get(channel_name).ok_or_else(|| {
        anyhow!(
            "channel `{channel_name}` is not configured; run `warp-installer channel set <name> <repo>` first"
        )
    })?;
    prepare_channel_plugin_install_with(channel, channel_name, plugin_id, platform, scratch)
}

/// Resolve one plugin entry using a channel configuration the caller already
/// holds, fetch its artifact and verify its digest and size.
pub(super) fn prepare_channel_plugin_install_with(
    channel: &ChannelConfig,
    channel_name: &str,
    plugin_id: &str,
    platform: &str,
    scratch: &Path,
) -> anyhow::Result<PreparedChannelArtifact> {
    ensure_channel_platform(channel, channel_name, platform)?;
    let remote = OpenChannel::open(channel, true, false)?;
    let manifest = remote
        .manifest
        .clone()
        .ok_or_else(|| anyhow!("channel `{channel_name}` has no manifest"))?;
    manifest.validate()?;
    let entry = manifest
        .plugin_entry(plugin_id, platform)
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "channel `{channel_name}` has no {platform} plugin artifact for `plugin:{plugin_id}`"
            )
        })?;
    validate_plugin_entry(plugin_id, &entry)?;
    let archive = fetch_verified_plugin_archive(&remote, plugin_id, &entry, scratch)?;
    Ok(PreparedChannelArtifact { entry, archive })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    fn spawn_sleep(path: &Path) -> std::process::Child {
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

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = git_command(dir, args).output().expect("git");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        support::text_of(&output.stdout)
    }

    fn init_bare(path: &Path) {
        let output = Command::new("git")
            .args(["init", "--quiet", "--bare", "-b", "main"])
            .arg(path)
            .output()
            .expect("git init");
        assert!(output.status.success());
    }

    fn init_repo(path: &Path) {
        fs::create_dir_all(path).expect("mkdir");
        let output = Command::new("git")
            .args(["init", "--quiet", "-b", "main"])
            .arg(path)
            .output()
            .expect("git init");
        assert!(output.status.success());
        git(path, &["config", "user.email", "test@example.com"]);
        git(path, &["config", "user.name", "Test"]);
    }

    fn commit_all(path: &Path, message: &str) {
        git(path, &["add", "."]);
        git(path, &["commit", "--quiet", "-m", message]);
    }

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, text).expect("write");
    }

    fn executable(path: &Path, text: &str) {
        write(path, text);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mut permissions = fs::metadata(path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(path, permissions).expect("chmod");
        }
    }

    struct EngineFixture {
        _tmp: tempfile::TempDir,
        suite: PathBuf,
        app: PathBuf,
        remote: PathBuf,
    }

    fn draft_fixture() -> EngineFixture {
        let tmp = tempfile::tempdir().expect("tempdir");
        let suite = tmp.path().join("suite");
        let app = suite.join("apps/demo");
        write(
            &suite.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = [\"apps/demo\"]\n",
        );
        write(
            &suite.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\n[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n",
        );
        write(
            &app.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[[bin]]\nname = \"demo\"\npath = \"src/main.rs\"\n",
        );
        write(
            &app.join("src/main.rs"),
            "fn main() { println!(\"demo v1\"); }\n",
        );
        write(
            &app.join("app.toml"),
            "[app]\npackage = \"demo\"\ndisplay_name = \"Demo\"\nicon_prefix = \"demo\"\n",
        );
        write(&app.join("version.toml"), "version = \"0.1.0\"\n");
        write(
            &app.join("packaging/linux/demo.desktop"),
            "[Desktop Entry]\nType=Application\nName=Demo\nExec=__WARP_SUITE_BIN__/demo\nIcon=demo\n",
        );
        write(&app.join("packaging/linux/icons/demo-16.png"), "png16");
        init_repo(&app);
        commit_all(&app, "initial");
        let output = Command::new("cargo")
            .args(["generate-lockfile", "--quiet"])
            .current_dir(&suite)
            .output()
            .expect("generate lockfile");
        assert!(
            output.status.success(),
            "cargo generate-lockfile: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let remote = tmp.path().join("channel.git");
        init_bare(&remote);
        EngineFixture {
            _tmp: tmp,
            suite,
            app,
            remote,
        }
    }

    fn remote_tag_count(remote: &Path, app: &str, platform: &str) -> usize {
        let output = Command::new("git")
            .args(["ls-remote", "--tags"])
            .arg(remote)
            .output()
            .expect("ls-remote");
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.contains(&format!("refs/tags/artifacts/{app}/{platform}/")))
            .count()
    }

    #[test]
    fn channel_config_round_trips_and_requires_explicit_choice() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("channels.json");
        let mut answer = |_: &str| Ok("https://example.test/channel.git".to_string());
        let (name, channel) = resolve_channel(&path, None, true, &mut answer).expect("first run");
        assert_eq!(name, "default");
        assert_eq!(channel.repo, "https://example.test/channel.git");
        assert_eq!(channel.platforms, vec![host_platform().to_string()]);
        let loaded = load_channels(&path).expect("load");
        assert_eq!(loaded.channels.len(), 1);
        assert_eq!(loaded.default.as_deref(), Some("default"));
        let explicit = vec!["windows-x64".to_string()];
        set_channel(
            &path,
            "second",
            "https://example.test/other.git",
            Some("release"),
            Some(&explicit),
            true,
        )
        .expect("set");
        let (name, channel) = resolve_channel(&path, None, true, &mut answer).expect("default");
        assert_eq!(name, "second");
        assert_eq!(channel.branch, "release");
        assert_eq!(channel.platforms, explicit);
        set_channel(
            &path,
            "second",
            "https://example.test/moved.git",
            None,
            None,
            false,
        )
        .expect("update repo");
        let (_, channel) = resolve_channel(&path, Some("second"), true, &mut answer).expect("get");
        assert_eq!(channel.repo, "https://example.test/moved.git");
        assert_eq!(channel.branch, "release");
        assert_eq!(channel.platforms, explicit);
    }

    #[test]
    fn channel_platform_policy_refuses_another_host() {
        let other = if host_platform() == "linux-x64" {
            "windows-x64"
        } else {
            "linux-x64"
        };
        let config = ChannelConfig {
            repo: "https://example.test/team.git".to_string(),
            branch: "main".to_string(),
            platforms: vec![other.to_string()],
        };
        assert!(!config.allows_platform(host_platform()));
        let error = ensure_channel_platform(&config, "team", host_platform())
            .expect_err("platform mismatch")
            .to_string();
        assert!(error.contains(other), "{error}");
        assert!(error.contains(host_platform()), "{error}");
        let unrestricted = ChannelConfig {
            platforms: Vec::new(),
            ..config
        };
        assert!(unrestricted.allows_platform(host_platform()));
    }

    #[test]
    fn legacy_channel_files_without_platforms_stay_unrestricted() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("channels.json");
        write(
            &path,
            "{\"schema_version\":1,\"default\":\"old\",\"channels\":{\
             \"old\":{\"repo\":\"https://example.test/old.git\",\"branch\":\"main\"}}}\n",
        );
        let config = load_channels(&path).expect("load");
        let channel = config.channels.get("old").expect("old");
        assert!(channel.platforms.is_empty());
        assert!(channel.allows_platform("linux-x64"));
        assert!(channel.allows_platform("windows-x64"));
    }

    #[test]
    fn artifacts_are_fetched_by_tag_and_verified_by_the_caller() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let remote = tmp.path().join("remote.git");
        init_bare(&remote);
        let config = ChannelConfig {
            repo: remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        let producer_dir = tmp.path().join("producer");
        init_repo(&producer_dir);
        let archive = tmp.path().join("artifact.bin");
        fs::write(&archive, b"hello artifact").expect("write");
        let digest = format!("sha256:{}", sha256_hex(b"hello artifact"));
        let tag = artifact_tag("warp-demo", "linux-x64", &digest);
        let repo = OpenChannel::open(&config, false, true).expect("open producer");
        repo.push_artifact(&archive, "artifact.bin", &tag, "artifact")
            .expect("push");
        let entry = ChannelEntry {
            version: "1.0.0".into(),
            commit: "abc".into(),
            kit: String::new(),
            fingerprint: "fp".into(),
            format: "zip".into(),
            archive: "artifact.bin".into(),
            digest: digest.clone(),
            size: 14,
            tag: tag.clone(),
            retained_tags: vec![tag.clone()],
            source_available: true,
            display_name: "Demo".into(),
            name: String::new(),
            gui_bin: "demo".into(),
            bins: vec!["demo".into()],
            requires: Vec::new(),
            executable: None,
        };
        let mut manifest = ChannelManifest::default();
        manifest
            .apps
            .entry("warp-demo".to_string())
            .or_default()
            .insert("linux-x64".into(), entry.clone());
        repo.write_manifest(&manifest).expect("write");
        assert!(repo.commit_and_push_manifest("initial").expect("push"));

        let client = OpenChannel::open(&config, true, false).expect("client");
        assert!(client.manifest().entry("warp-demo", "linux-x64").is_some());
        let fetched = client.fetch_artifact(&entry).expect("fetch");
        assert_eq!(fetched, b"hello artifact");
    }

    #[test]
    fn publish_builds_only_changes_and_update_skips_installed_digests() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        let publish_options = PublishOptions::default();

        let dry_publish = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                dry_run: true,
                ..PublishOptions::default()
            },
        )
        .expect("dry publish");
        assert_eq!(dry_publish.built, vec!["demo".to_string()]);
        assert_eq!(remote_tag_count(&fixture.remote, "demo", "linux-x64"), 0);

        let first = publish(&config, "test", &suite, &publish_options).expect("publish 1");
        assert!(first.failed.is_empty(), "{:?}", first.failed);
        assert_eq!(first.built, vec!["demo".to_string()]);
        assert_eq!(remote_tag_count(&fixture.remote, "demo", "linux-x64"), 1);

        let second = publish(&config, "test", &suite, &publish_options).expect("publish 2");
        assert_eq!(second.reused, vec!["demo".to_string()]);
        assert!(second.built.is_empty());
        assert_eq!(remote_tag_count(&fixture.remote, "demo", "linux-x64"), 1);

        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        let update_options = UpdateOptions::default();
        // An install made outside the channel is left alone until --adopt.
        executable(&context.roots.bin_root.join("demo"), "unmanaged");
        let mut registry_file = registry::AppsFile::default();
        registry_file.set("demo", context.roots.bin_root.join("demo"));
        registry::write_at(&context.registry_path, &registry_file).expect("registry");
        let unmanaged = update(
            &config,
            "test",
            &update_options,
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("update skip");
        assert_eq!(unmanaged.skipped, vec!["demo".to_string()]);
        assert!(
            install::load_state(&context.state_path)
                .expect("state")
                .apps
                .is_empty()
        );
        let adopted = update(
            &config,
            "test",
            &UpdateOptions {
                adopt: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("adopt");
        assert_eq!(adopted.installed, vec!["demo".to_string()]);
        assert!(adopted.failed.is_empty(), "{:?}", adopted.failed);
        let state = install::load_state(&context.state_path).expect("state");
        let installed = state.apps.get("demo").expect("installed demo");
        assert!(installed.executable.is_file());
        assert!(context.roots.bin_root.join("demo").is_file());
        assert!(
            context
                .roots
                .data_root
                .join("applications/demo.desktop")
                .is_file()
        );

        let repeat = update(
            &config,
            "test",
            &update_options,
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("update 2");
        assert_eq!(repeat.skipped, vec!["demo".to_string()]);
        assert!(repeat.installed.is_empty() && repeat.updated.is_empty());

        for version in 2..=4 {
            write(
                &fixture.app.join("src/main.rs"),
                &format!("fn main() {{ println!(\"demo v{version}\"); }}\n"),
            );
            commit_all(&fixture.app, &format!("change {version}"));
            let update_suite = Suite::load(&fixture.suite).expect("reload suite");
            let published =
                publish(&config, "test", &update_suite, &publish_options).expect("publish change");
            assert_eq!(published.built, vec!["demo".to_string()], "{:?}", published);
        }
        assert_eq!(remote_tag_count(&fixture.remote, "demo", "linux-x64"), 3);

        let only_missing = update(
            &config,
            "test",
            &UpdateOptions {
                only_missing: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("only missing");
        assert_eq!(only_missing.skipped, vec!["demo".to_string()]);
        let still_old = install::load_state(&context.state_path).expect("state");
        assert_eq!(
            still_old.apps.get("demo").expect("demo").digest,
            installed.digest
        );

        let dry_update = update(
            &config,
            "test",
            &UpdateOptions {
                dry_run: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("dry update");
        assert_eq!(dry_update.updated, vec!["demo".to_string()]);
        assert_eq!(
            install::load_state(&context.state_path)
                .expect("state")
                .apps
                .get("demo")
                .expect("demo")
                .digest,
            installed.digest
        );

        #[cfg(target_os = "linux")]
        let mut running_demo = {
            use std::os::unix::fs::PermissionsExt as _;
            let dir = fixture._tmp.path().join("running-demo");
            fs::create_dir_all(&dir).expect("mkdir running demo");
            let path = dir.join("demo");
            fs::copy("/bin/sleep", &path).expect("copy sleep");
            let mut permissions = fs::metadata(&path).expect("metadata").permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&path, permissions).expect("chmod");
            spawn_sleep(&path)
        };
        #[cfg(target_os = "linux")]
        {
            let target = context.roots.bin_root.join("demo");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while running::find(std::slice::from_ref(&target)).is_empty()
                && std::time::Instant::now() < deadline
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let mut decline = |_: &str| Ok(false);
            let error = update(
                &config,
                "test",
                &update_options,
                &context,
                &mut ClosePrompt::Ask(&mut decline),
            )
            .expect_err("declined update");
            assert!(error.to_string().contains("left running"), "{error}");
            assert_eq!(
                install::load_state(&context.state_path)
                    .expect("state")
                    .apps
                    .get("demo")
                    .expect("demo")
                    .digest,
                installed.digest,
                "a declined update must leave the installed digest alone"
            );
        }
        let mut approve = |_: &str| Ok(true);
        let updated = update(
            &config,
            "test",
            &update_options,
            &context,
            &mut ClosePrompt::Ask(&mut approve),
        )
        .expect("update final");
        assert_eq!(updated.updated, vec!["demo".to_string()]);
        #[cfg(target_os = "linux")]
        {
            let target = context.roots.bin_root.join("demo");
            assert!(
                !running::find(std::slice::from_ref(&target))
                    .iter()
                    .any(|process| process.pid == running_demo.id()),
                "the approved update must close the running app"
            );
            let _ = running_demo.wait();
        }
        let new_state = install::load_state(&context.state_path).expect("state");
        assert_ne!(
            new_state.apps.get("demo").expect("demo").digest,
            installed.digest
        );
        let final_digest = new_state.apps.get("demo").expect("demo").digest.clone();

        // A missing checkout must not trigger a build or drop the last usable
        // artifact; the manifest marks the source unavailable until it returns.
        let parked = fixture._tmp.path().join("demo-parked");
        fs::rename(&fixture.app, &parked).expect("park checkout");
        let missing_suite = Suite::load(&fixture.suite).expect("load suite without checkout");
        let missing = publish(&config, "test", &missing_suite, &publish_options)
            .expect("publish with missing source");
        assert!(missing.built.is_empty());
        assert!(missing.failed.is_empty());
        assert!(missing.unavailable.contains(&"demo".to_string()));
        let remote = OpenChannel::open(&config, true, false).expect("open channel");
        let manifest = remote.manifest.as_ref().expect("manifest");
        let entry = manifest.entry("demo", "linux-x64").expect("entry");
        assert!(!entry.source_available);
        assert_eq!(entry.digest, final_digest);
    }

    #[test]
    fn retiring_a_package_keeps_a_tombstone_and_republish_restores_it() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        let first = publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        assert_eq!(first.built, vec!["demo".to_string()]);

        let id = PackageId::app("demo").expect("demo id");
        let retire_options = PublishOptions {
            retire: vec!["app:demo".to_string()],
            ..PublishOptions::default()
        };
        let dry_retire = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                dry_run: true,
                ..retire_options.clone()
            },
        )
        .expect("dry retire");
        assert_eq!(dry_retire.retired, vec!["app:demo".to_string()]);
        assert!(dry_retire.built.is_empty());
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(remote.manifest().entry("demo", platform).is_some());
        assert!(remote.manifest().retired_entry(&id, platform).is_none());

        let retired = publish(&config, "test", &suite, &retire_options).expect("retire");
        assert_eq!(retired.retired, vec!["app:demo".to_string()]);
        assert!(retired.built.is_empty());
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        let manifest = remote.manifest();
        assert!(manifest.entry("demo", platform).is_none());
        let tombstone = manifest.retired_entry(&id, platform).expect("tombstone");
        assert_eq!(tombstone.display_name, "Demo");
        assert_eq!(tombstone.version, "0.1.0");
        assert!(!tombstone.tag.is_empty());
        assert_eq!(tombstone.retained_tags, vec![tombstone.tag.clone()]);
        assert_eq!(
            manifest.retired_packages(platform).expect("retired ids"),
            vec![id.clone()]
        );
        // The artifact is kept; retirement is not an artifact prune.
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 1);

        // Older readers ignore the new top-level section entirely.
        #[derive(serde::Deserialize)]
        struct LegacyManifest {
            schema_version: u32,
            #[serde(default)]
            apps: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
        }
        let text = serde_json::to_string(&manifest).expect("serialize manifest");
        let legacy: LegacyManifest = serde_json::from_str(&text).expect("old client parses");
        assert_eq!(legacy.schema_version, 1);
        assert!(legacy.apps.is_empty());

        let again = publish(&config, "test", &suite, &retire_options).expect("retire again");
        assert!(again.retired.is_empty());
        let conflict = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                apps: vec!["demo".to_string()],
                retire: vec!["app:demo".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect_err("retire and publish conflict");
        assert!(
            format!("{conflict:#}").contains("cannot retire `app:demo` while publishing"),
            "{conflict:#}"
        );

        let restored =
            publish(&config, "test", &suite, &PublishOptions::default()).expect("publish restored");
        assert_eq!(restored.retired, Vec::<String>::new());
        assert_eq!(restored.reused, vec!["demo".to_string()]);
        assert!(restored.built.is_empty());
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        let manifest = remote.manifest();
        assert!(manifest.entry("demo", platform).is_some());
        assert!(manifest.retired_entry(&id, platform).is_none());
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 1);
    }

    #[test]
    fn full_publish_retires_packages_removed_from_the_suite_configuration() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        publish(&config, "test", &suite, &PublishOptions::default()).expect("first publish");

        // A configured package that cannot build is marked unavailable, not
        // retired: only a package removed from the configuration is withdrawn.
        write(
            &fixture.app.join("src/main.rs"),
            "fn main() { println!(\"local work\"); }\n",
        );
        let unavailable = publish(&config, "test", &suite, &PublishOptions::default())
            .expect("publish dirty source");
        assert!(unavailable.retired.is_empty());
        assert!(unavailable.unavailable.contains(&"demo".to_string()));
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        let manifest = remote.manifest();
        assert!(manifest.entry("demo", platform).is_some());
        assert!(
            manifest
                .retired_entry(&PackageId::app("demo").expect("demo id"), platform)
                .is_none()
        );

        commit_all(&fixture.app, "clean source again");
        write(
            &fixture.suite.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\n[kits]\ntag = \"\"\n",
        );
        let without_demo = Suite::load(&fixture.suite).expect("load suite without demo");
        let dry = publish(
            &config,
            "test",
            &without_demo,
            &PublishOptions {
                dry_run: true,
                ..PublishOptions::default()
            },
        )
        .expect("dry reconcile");
        assert_eq!(dry.retired, vec!["app:demo".to_string()]);
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(remote.manifest().entry("demo", platform).is_some());

        let retired =
            publish(&config, "test", &without_demo, &PublishOptions::default()).expect("reconcile");
        assert_eq!(retired.retired, vec!["app:demo".to_string()]);
        assert!(retired.built.is_empty());
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        let manifest = remote.manifest();
        assert!(manifest.entry("demo", platform).is_none());
        assert!(
            manifest
                .retired_entry(&PackageId::app("demo").expect("demo id"), platform)
                .is_some()
        );
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 1);
    }

    #[test]
    fn update_removes_installed_packages_retired_by_the_channel() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        let installed = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("install");
        assert_eq!(installed.installed, vec!["demo".to_string()]);
        let target = context.roots.bin_root.join("demo");
        assert!(target.is_file());

        let retired = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                retire: vec!["app:demo".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect("retire");
        assert_eq!(retired.retired, vec!["app:demo".to_string()]);

        let dry = update(
            &config,
            "test",
            &UpdateOptions {
                dry_run: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("dry update");
        assert_eq!(dry.retired, vec!["app:demo".to_string()]);
        assert!(target.is_file(), "a dry run must not remove the package");
        let id = PackageId::app("demo").expect("demo id");
        let packages = install::package_registry_for(&context.state_path);
        assert!(packages.load().expect("registry").installed(&id).is_some());

        let only_missing = update(
            &config,
            "test",
            &UpdateOptions {
                only_missing: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("only-missing update");
        assert!(only_missing.retired.is_empty());
        assert!(only_missing.skipped.contains(&"app:demo".to_string()));
        assert!(target.is_file(), "--only-missing must not remove packages");

        let removed = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("retiring update");
        assert_eq!(removed.retired, vec!["app:demo".to_string()]);
        assert!(!target.exists());
        assert!(packages.load().expect("registry").installed(&id).is_none());
        assert!(
            !install::load_state(&context.state_path)
                .expect("state")
                .apps
                .contains_key("demo")
        );

        let repeat = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("repeat update");
        assert!(repeat.retired.is_empty());
    }

    #[test]
    fn update_leaves_a_retired_install_from_another_source_in_place() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("install from channel");
        let id = PackageId::app("demo").expect("demo id");
        let packages = install::package_registry_for(&context.state_path);
        let mut record = packages
            .load()
            .expect("registry")
            .installed(&id)
            .expect("installed demo")
            .clone();
        record.source = PackageSource::LocalBuild {
            payload_root: fixture._tmp.path().join("local-payload"),
        };
        packages
            .update(|file| {
                file.insert(record.clone())?;
                Ok(())
            })
            .expect("re-source the install as local-build");
        publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                retire: vec!["app:demo".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect("retire in channel");

        let target = context.roots.bin_root.join("demo");
        let result = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("update");
        assert!(result.retired.is_empty());
        assert!(result.skipped.contains(&"app:demo".to_string()));
        assert!(target.is_file(), "a local install must not be removed");
        assert!(matches!(
            packages
                .load()
                .expect("registry")
                .installed(&id)
                .expect("still installed")
                .source,
            PackageSource::LocalBuild { .. }
        ));
    }

    #[test]
    fn update_refuses_a_retirement_needed_by_another_install_before_changing_anything() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("install from channel");
        let packages = install::package_registry_for(&context.state_path);
        let blocker_id = PackageId::plugin("blocker").expect("blocker id");
        let mut blocker = PackageRecord::new(
            blocker_id.clone(),
            "Blocker",
            "1.0.0",
            platform,
            PackageSource::LocalPlugin {
                folder: fixture._tmp.path().join("blocker-source"),
            },
        );
        blocker
            .requires
            .push(PackageId::app("demo").expect("demo id"));
        packages
            .update(|file| {
                file.insert(blocker.clone())?;
                Ok(())
            })
            .expect("insert a local dependent");
        publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                retire: vec!["app:demo".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect("retire in channel");

        let error = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect_err("dependent blocks retirement");
        let message = format!("{error:#}");
        assert!(message.contains("required by plugin:blocker"), "{message}");
        assert!(context.roots.bin_root.join("demo").is_file());
        let file = packages.load().expect("registry");
        assert!(
            file.installed(&PackageId::app("demo").expect("demo id"))
                .is_some()
        );
        assert!(file.installed(&blocker_id).is_some());
    }

    #[test]
    fn update_removes_a_retired_plugin_before_its_retired_app_dependency() {
        let fixture = draft_fixture();
        write(
            &fixture.suite.join("plugins/demo-tools/plugin.json"),
            r#"{"schema_version":1,"id":"demo-tools","name":"Demo Tools","version":"1.0.0","requires":["app:demo"]}"#,
        );
        write(
            &fixture.suite.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\n[apps.demo]\nrepo = \"example/demo\"\ntag = \"v0.1.0\"\n\
             \n[plugins.demo-tools]\npath = \"plugins/demo-tools\"\nrequires = [\"app:demo\"]\n",
        );
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        let published =
            publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        assert!(
            published.built.contains(&"demo".to_string())
                && published.built.contains(&"plugin:demo-tools".to_string()),
            "{published:?}"
        );

        let combined = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                apps: vec!["demo".to_string()],
                retire: vec!["plugin:demo-tools".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect("publish an app and retire a plugin together");
        assert!(
            combined.reused.contains(&"demo".to_string()),
            "{combined:?}"
        );
        assert!(
            combined.retired.contains(&"plugin:demo-tools".to_string()),
            "{combined:?}"
        );
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(
            remote
                .manifest()
                .retired_entry(
                    &PackageId::plugin("demo-tools").expect("plugin id"),
                    platform
                )
                .is_some()
        );
        let restored = publish(&config, "test", &suite, &PublishOptions::default())
            .expect("restore the still-configured plugin");
        assert!(
            restored.reused.contains(&"plugin:demo-tools".to_string()),
            "{restored:?}"
        );
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(
            remote
                .manifest()
                .plugin_entry("demo-tools", platform)
                .is_some()
        );
        assert!(
            remote
                .manifest()
                .retired_entry(
                    &PackageId::plugin("demo-tools").expect("plugin id"),
                    platform
                )
                .is_none()
        );

        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        let installed = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("install app and plugin");
        assert_eq!(
            installed.installed,
            vec!["demo".to_string(), "plugin:demo-tools".to_string()]
        );
        let app_target = context.roots.bin_root.join("demo");
        let plugin_dir = context.roots.station_plugins.join("demo-tools");
        assert!(app_target.is_file());
        assert!(plugin_dir.join("plugin.json").is_file());

        let blocked = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                retire: vec!["app:demo".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect_err("retiring a required app");
        assert!(
            format!("{blocked:#}").contains("requires retired package `app:demo`"),
            "{blocked:#}"
        );
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(
            remote.manifest().entry("demo", platform).is_some(),
            "a refused retirement must leave the manifest unchanged"
        );

        let retired = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                retire: vec!["app:demo".to_string(), "plugin:demo-tools".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect("retire app and plugin");
        assert!(
            retired.retired.contains(&"app:demo".to_string())
                && retired.retired.contains(&"plugin:demo-tools".to_string()),
            "{retired:?}"
        );

        let still_blocked = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                plugins: vec!["demo-tools".to_string()],
                ..PublishOptions::default()
            },
        )
        .expect_err("republishing a plugin whose app is still retired");
        assert!(
            format!("{still_blocked:#}").contains("requires retired package `app:demo`"),
            "{still_blocked:#}"
        );
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        assert!(remote.manifest().entry("demo-tools", platform).is_none());

        let dry = update(
            &config,
            "test",
            &UpdateOptions {
                dry_run: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("dry update");
        assert!(
            dry.retired.contains(&"app:demo".to_string())
                && dry.retired.contains(&"plugin:demo-tools".to_string()),
            "{dry:?}"
        );
        assert!(app_target.is_file() && plugin_dir.join("plugin.json").is_file());

        let removed = update(
            &config,
            "test",
            &UpdateOptions {
                apps: vec!["demo".to_string()],
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("retiring update");
        assert!(
            removed.retired.contains(&"app:demo".to_string())
                && removed.retired.contains(&"plugin:demo-tools".to_string()),
            "{removed:?}"
        );
        assert!(!app_target.exists());
        assert!(!plugin_dir.exists());
        let registry = install::package_registry_for(&context.state_path);
        let file = registry.load().expect("registry");
        assert!(
            file.installed(&PackageId::app("demo").expect("app id"))
                .is_none()
        );
        assert!(
            file.installed(&PackageId::plugin("demo-tools").expect("plugin id"))
                .is_none()
        );
        assert!(
            !install::load_state(&context.state_path)
                .expect("state")
                .plugins
                .contains_key("demo-tools")
        );
    }

    fn write_local_payload(suite: &Path, platform: &str) -> PathBuf {
        let name = if platform == "windows-x64" {
            "demo-0.1.0-windows-x64"
        } else {
            "demo-0.1.0-linux"
        };
        let payload = suite.join("dist").join(platform).join("demo").join(name);
        if platform == "windows-x64" {
            write(&payload.join("demo.exe"), "demo binary");
        } else {
            executable(&payload.join("bin/demo"), "demo binary");
        }
        payload
    }

    #[test]
    fn local_publish_packages_existing_payloads_without_syncing_or_building() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let platform = host_platform();
        let payload = write_local_payload(&fixture.suite, platform);
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![platform.to_string()],
        };
        let local = PublishOptions {
            local: true,
            ..PublishOptions::default()
        };

        let dry_publish = publish(
            &config,
            "test",
            &suite,
            &PublishOptions {
                local: true,
                dry_run: true,
                ..PublishOptions::default()
            },
        )
        .expect("dry local publish");
        assert_eq!(dry_publish.built, vec!["demo".to_string()]);
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 0);

        // A local build usually comes from a dirty checkout; it must still be
        // publishable without the clean-main rule that guards source builds.
        write(
            &fixture.app.join("src/main.rs"),
            "fn main() { println!(\"local work\"); }\n",
        );

        let first = publish(&config, "test", &suite, &local).expect("first local publish");
        assert!(first.failed.is_empty(), "{:?}", first.failed);
        assert_eq!(first.built, vec!["demo".to_string()]);
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 1);

        let client = OpenChannel::open(&config, true, false).expect("client");
        let entry = client
            .manifest()
            .entry("demo", platform)
            .cloned()
            .expect("entry");
        let digest = install::digest_of_payload(&payload).expect("payload digest");
        let fingerprint = build::fingerprint_local_payload(
            suite.app("demo").expect("demo app"),
            "0.1.0",
            &digest,
        )
        .expect("local fingerprint");
        assert_eq!(entry.version, "0.1.0");
        assert_eq!(entry.fingerprint, fingerprint.value);
        assert!(entry.source_available);
        let fetched = client.fetch_artifact(&entry).expect("fetch");
        assert_eq!(format!("sha256:{}", sha256_hex(&fetched)), entry.digest);
        assert_eq!(entry.size, fetched.len() as u64);

        let second = publish(&config, "test", &suite, &local).expect("second local publish");
        assert_eq!(second.reused, vec!["demo".to_string()]);
        assert!(second.built.is_empty());
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 1);

        // Rebuilding the payload at the same version publishes a new artifact.
        if platform == "windows-x64" {
            write(&payload.join("demo.exe"), "demo binary v2");
        } else {
            executable(&payload.join("bin/demo"), "demo binary v2");
        }
        let third = publish(&config, "test", &suite, &local).expect("third local publish");
        assert_eq!(third.built, vec!["demo".to_string()]);
        assert_eq!(remote_tag_count(&fixture.remote, "demo", platform), 2);
    }

    #[test]
    fn update_syncs_the_package_registry_and_refuses_mode_conflicts() {
        let fixture = draft_fixture();
        let suite = Suite::load(&fixture.suite).expect("load suite");
        let config = ChannelConfig {
            repo: fixture.remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        let published =
            publish(&config, "test", &suite, &PublishOptions::default()).expect("publish");
        assert_eq!(published.built, vec!["demo".to_string()]);

        let context = UpdateContext {
            registry_path: fixture._tmp.path().join("registry/apps.json"),
            state_path: fixture._tmp.path().join("state.json"),
            roots: InstallRoots {
                windows_prefix: fixture._tmp.path().join("prefix"),
                bin_root: fixture._tmp.path().join("bin"),
                data_root: fixture._tmp.path().join("share"),
                appdata: fixture._tmp.path().join("appdata"),
                station_plugins: fixture._tmp.path().join("station-plugins"),
            },
        };
        let packages = install::package_registry_for(&context.state_path);

        let dry = update(
            &config,
            "test",
            &UpdateOptions {
                dry_run: true,
                ..UpdateOptions::default()
            },
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("dry update");
        assert_eq!(dry.installed, vec!["demo".to_string()]);
        assert!(
            !packages.path().exists(),
            "a dry-run update must not write the package registry"
        );

        let installed = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect("update");
        assert_eq!(installed.installed, vec!["demo".to_string()]);
        let file = packages.load().expect("package registry");
        let id = PackageId::app("demo").expect("demo id");
        let record = file.installed(&id).expect("demo package record");
        assert_eq!(
            record.source,
            PackageSource::Channel {
                channel: "test".to_string()
            }
        );
        assert_eq!(record.version, "0.1.0");
        assert_eq!(record.executable, Some(context.roots.bin_root.join("demo")));
        assert!(
            record.files.contains(&context.roots.bin_root.join("demo")),
            "{record:?}"
        );

        let mut local_state = install::ChannelState::default();
        local_state.apps.insert(
            "demo".to_string(),
            install::InstalledApp {
                channel: "local".to_string(),
                platform: host_platform().to_string(),
                version: "0.1.0".to_string(),
                commit: "abc".to_string(),
                digest: "sha256:00".to_string(),
                format: "dir".to_string(),
                mode: "local".to_string(),
                executable: context.roots.bin_root.join("demo"),
                files: vec![context.roots.bin_root.join("demo")],
            },
        );
        install::save_state(&context.state_path, &local_state).expect("save local state");
        let error = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect_err("local mode conflict");
        let message = format!("{error:#}");
        assert!(message.contains("local build for `demo`"), "{message}");
        assert!(message.contains("uninstall --app demo"), "{message}");

        let bundle_state = install::BundleInstallState {
            bundle: Some(fixture._tmp.path().join("bundle")),
            ..install::BundleInstallState::default()
        };
        install::save_bundle_state(
            &install::bundle_state_for(&context.state_path),
            &bundle_state,
        )
        .expect("save bundle state");
        let error = update(
            &config,
            "test",
            &UpdateOptions::default(),
            &context,
            &mut ClosePrompt::Yes,
        )
        .expect_err("bundle mode conflict");
        let message = format!("{error:#}");
        assert!(message.contains("combined suite bundle"), "{message}");
        assert!(message.contains("uninstall --bundle"), "{message}");
    }

    fn plugin_only_fixture() -> (tempfile::TempDir, Suite, ChannelConfig) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let suite_root = tmp.path().join("suite");
        write(
            &suite_root.join("Cargo.toml"),
            "[workspace]\nresolver = \"3\"\nmembers = []\n",
        );
        write(
            &suite_root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n\
             [plugins.pomodoro]\npath = \"plugins/pomodoro\"\nrequires = [\"app:base\"]\n",
        );
        write(
            &suite_root.join("plugins/pomodoro/plugin.json"),
            r#"{"schema_version":1,"id":"pomodoro","name":"Pomodoro","version":"1.0.0","requires":["app:base"]}"#,
        );
        let remote = tmp.path().join("channel.git");
        init_bare(&remote);
        let config = ChannelConfig {
            repo: remote.to_string_lossy().to_string(),
            branch: "main".to_string(),
            platforms: vec![host_platform().to_string()],
        };
        let suite = Suite::load(&suite_root).expect("load suite");
        (tmp, suite, config)
    }

    #[test]
    fn full_publish_retires_plugins_removed_from_the_suite_configuration() {
        let (_tmp, suite, config) = plugin_only_fixture();
        let platform = host_platform();
        let published =
            publish(&config, "test", &suite, &PublishOptions::default()).expect("publish plugin");
        assert_eq!(published.built, vec!["plugin:pomodoro".to_string()]);

        write(
            &suite.root.join("suite.toml"),
            "[suite]\nversion = \"0.1.0\"\n",
        );
        let without_plugin = Suite::load(&suite.root).expect("load suite without plugin");
        let retired = publish(&config, "test", &without_plugin, &PublishOptions::default())
            .expect("retire plugin");
        assert_eq!(retired.retired, vec!["plugin:pomodoro".to_string()]);
        let remote = OpenChannel::open(&config, true, false).expect("channel");
        let manifest = remote.manifest();
        assert!(manifest.plugin_entry("pomodoro", platform).is_none());
        let tombstone = manifest
            .retired_entry(&PackageId::plugin("pomodoro").expect("plugin id"), platform)
            .expect("plugin tombstone");
        assert_eq!(tombstone.name, "Pomodoro");
        assert!(!tombstone.tag.is_empty());
    }

    #[test]
    fn plugin_channel_entries_are_optional_and_artifacts_are_verified() {
        let (tmp, suite, config) = plugin_only_fixture();
        let platform = host_platform();
        let summary =
            publish(&config, "test", &suite, &PublishOptions::default()).expect("publish plugin");
        assert!(summary.failed.is_empty(), "{:?}", summary.failed);
        assert_eq!(summary.built, vec!["plugin:pomodoro".to_string()]);

        let remote = OpenChannel::open(&config, true, false).expect("open channel");
        let manifest = remote.manifest();
        let entry = manifest
            .plugin_entry("pomodoro", platform)
            .expect("plugin entry");
        assert_eq!(entry.version, "1.0.0");
        assert_eq!(entry.display_name, "Pomodoro");
        assert_eq!(entry.name, "Pomodoro");
        assert_eq!(
            entry.requires,
            vec![PackageId::app("base").expect("app id")]
        );
        assert_eq!(entry.executable, None);
        assert!(
            entry
                .tag
                .starts_with(&format!("artifacts/plugins/pomodoro/{platform}/"))
        );
        assert!(entry.digest.starts_with("sha256:"));
        assert!(entry.size > 0);
        assert_eq!(entry.retained_tags, vec![entry.tag.clone()]);
        let original = entry.clone();

        // Old manifests without a `plugins` section still load, and old clients
        // that only know `apps` ignore the new section.
        let legacy_manifest: ChannelManifest =
            serde_json::from_str(r#"{"schema_version":1,"apps":{}}"#).expect("legacy manifest");
        assert!(legacy_manifest.plugins.is_empty());
        assert!(legacy_manifest.retired.is_empty());
        assert!(
            !serde_json::to_string(&ChannelManifest::default())
                .expect("app-only manifest")
                .contains("\"plugins\"")
        );
        assert!(
            !serde_json::to_string(&ChannelManifest::default())
                .expect("app-only manifest")
                .contains("\"retired\"")
        );
        #[derive(serde::Deserialize)]
        struct LegacyManifest {
            schema_version: u32,
            #[serde(default)]
            apps: BTreeMap<String, serde_json::Value>,
        }
        let text = serde_json::to_string(&manifest).expect("serialize manifest");
        let legacy: LegacyManifest = serde_json::from_str(&text).expect("old client parses");
        assert_eq!(legacy.schema_version, 1);
        assert!(legacy.apps.is_empty());

        let scratch = tmp.path().join("scratch");
        fs::create_dir_all(&scratch).expect("create scratch");
        let prepared =
            prepare_channel_plugin_install_with(&config, "test", "pomodoro", platform, &scratch)
                .expect("prepare plugin artifact");
        assert_eq!(prepared.entry.tag, original.tag);
        assert!(prepared.archive.is_file());
        assert!(fs::metadata(&prepared.archive).expect("stat").len() > 0);

        let rewrite = |mutate: &dyn Fn(&mut ChannelEntry)| {
            let producer = OpenChannel::open(&config, false, true).expect("producer");
            let mut manifest = producer.manifest();
            let entry = manifest
                .plugins
                .get_mut("pomodoro")
                .and_then(|platforms| platforms.get_mut(platform))
                .expect("plugin entry");
            mutate(entry);
            producer.write_manifest(&manifest).expect("write manifest");
            producer
                .commit_and_push_manifest("test tamper")
                .expect("push manifest");
        };

        rewrite(&|entry| entry.digest = format!("sha256:{}", "0".repeat(64)));
        let error =
            prepare_channel_plugin_install_with(&config, "test", "pomodoro", platform, &scratch)
                .expect_err("digest mismatch");
        assert!(
            format!("{error:#}").contains("digest mismatch"),
            "{error:#}"
        );

        rewrite(&|entry| {
            entry.digest = original.digest.clone();
            entry.size = original.size + 1;
        });
        let error =
            prepare_channel_plugin_install_with(&config, "test", "pomodoro", platform, &scratch)
                .expect_err("size mismatch");
        assert!(format!("{error:#}").contains("size mismatch"), "{error:#}");

        rewrite(&|entry| {
            entry.size = original.size;
            entry.tag = format!("artifacts/plugins/pomodoro/{platform}/missing");
        });
        let error =
            prepare_channel_plugin_install_with(&config, "test", "pomodoro", platform, &scratch)
                .expect_err("missing artifact tag");
        assert!(
            format!("{error:#}").contains("fetch artifact tag"),
            "{error:#}"
        );
    }
}
