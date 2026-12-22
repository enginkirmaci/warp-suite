//! Version and build facts shared by the engine and the binaries it builds.

use anyhow::{Context, bail};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use super::support::{output_of, text_of};

/// What a release build stamps into its binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildFacts {
    pub version: String,
    pub commit: String,
    pub channel: String,
    pub released: String,
}

/// Read the `version` value from the repository's `version.toml`.
pub fn read_version(root: &Path) -> anyhow::Result<String> {
    let path = root.join("version.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let version = value
        .get("version")
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| anyhow::anyhow!("{} has no version string", path.display()))?;
    validate_version(version)?;
    Ok(version.to_string())
}

fn validate_version(version: &str) -> anyhow::Result<()> {
    let core = version.split('-').next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|part| part.parse::<u64>().is_err()) {
        bail!("version {version:?} is not MAJOR.MINOR.PATCH");
    }
    Ok(())
}

/// The kit line's version and its per-crate versions, from `version.toml`'s
/// `[kit]` tables. The suite line above them is the combined release's
/// version and is deliberately not used for a kit snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitFacts {
    pub version: String,
    pub crates: BTreeMap<String, String>,
}

pub fn read_kit_facts(root: &Path) -> anyhow::Result<KitFacts> {
    let path = root.join("version.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    let kit = value
        .get("kit")
        .ok_or_else(|| anyhow::anyhow!("{} has no [kit] table", path.display()))?;
    let version = kit
        .get("version")
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| anyhow::anyhow!("{} has no [kit].version", path.display()))?;
    validate_version(version)?;
    let mut crates = BTreeMap::new();
    if let Some(table) = kit.get("crates").and_then(toml::Value::as_table) {
        for (name, value) in table {
            let Some(crate_version) = value.as_str().map(str::trim) else {
                bail!("{} [kit.crates].{name} is not a string", path.display());
            };
            validate_version(crate_version)?;
            crates.insert(name.clone(), crate_version.to_string());
        }
    }
    if crates.is_empty() {
        bail!("{} [kit.crates] is empty", path.display());
    }
    Ok(KitFacts {
        version: version.to_string(),
        crates,
    })
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = output_of(
        {
            let mut command = Command::new("git");
            command.arg("-C").arg(root).args(args);
            command
        },
        "git",
    )
    .ok()?;
    output
        .status
        .success()
        .then(|| text_of(&output.stdout))
        .filter(|text| !text.is_empty())
}

/// The same rules as the app repositories' `scripts/version.py`: a clean tag
/// at HEAD is stable (or a pre-release channel), anything else is dev.
pub fn git_facts(root: &Path, version: &str) -> BuildFacts {
    let Some(mut commit) = git(root, &["rev-parse", "--short=7", "HEAD"]) else {
        return BuildFacts {
            version: version.to_string(),
            commit: "unknown".to_string(),
            channel: "dev".to_string(),
            released: String::new(),
        };
    };
    let dirty = git(root, &["status", "--porcelain", "--untracked-files=normal"]);
    if dirty.is_some() {
        commit.push_str("-dirty");
    }
    let tags = git(root, &["tag", "--points-at", "HEAD", "--list", "v*"]).unwrap_or_default();
    let github_ref = std::env::var("GITHUB_REF").unwrap_or_default();
    let tagged = tags
        .split_whitespace()
        .any(|tag| tag == format!("v{version}"))
        || github_ref == format!("refs/tags/v{version}");
    if tagged {
        let pre = version.split_once('-').map(|(_, pre)| pre);
        let channel = match pre {
            None => "stable",
            Some(pre) => ["alpha", "beta", "rc"]
                .into_iter()
                .find(|name| pre.contains(name))
                .unwrap_or("pre"),
        };
        let released = git(root, &["log", "-1", "--format=%cs"]).unwrap_or_default();
        BuildFacts {
            version: version.to_string(),
            commit,
            channel: channel.to_string(),
            released,
        }
    } else {
        BuildFacts {
            version: version.to_string(),
            commit,
            channel: "dev".to_string(),
            released: String::new(),
        }
    }
}

/// Facts for the repository that owns the package being built.
pub fn facts_for(root: &Path) -> anyhow::Result<BuildFacts> {
    let version = read_version(root)?;
    Ok(git_facts(root, &version))
}

/// Apply the facts as the `WARP_SUITE_*` environment the build kit reads.
pub fn apply_to(command: &mut Command, facts: &BuildFacts) {
    command
        .env("WARP_SUITE_VERSION", &facts.version)
        .env("WARP_SUITE_COMMIT", &facts.commit)
        .env("WARP_SUITE_CHANNEL", &facts.channel)
        .env("WARP_SUITE_RELEASED", &facts.released);
}
