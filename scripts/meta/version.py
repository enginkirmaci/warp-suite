#!/usr/bin/env python3
"""The suite's one version writer.

`version.toml` is the source of truth for three independent lines:

  version              the suite line; the combined release tag is v<version>
  [kit] version        the kit line; the tag is kits-v<version>
  [kit.crates]         one version per warpui-kit-* crate
  [engine] version     the warp-installer engine's own line

`suite.toml` mirrors the suite line in `[suite].version`; this script keeps it
in step on every suite bump (and `sync`), and `check` fails when it drifts.
The other lines never touch it.

Every commit bumps the suite PATCH through the pre-commit hook. The kit crates,
the kit line and the engine move only when the thing they describe moves:
`bump-kit` bumps the crates changed since the last kits-v tag plus the kit line,
`bump-engine` moves the engine line by hand, and the derived `Cargo.toml`
version lines are written only by `sync`/`bump-kit`/`bump-engine`. The root
`Cargo.toml` carries no version at all, so an ordinary commit rewrites this
file alone and no app's build fingerprint changes.

Usage:
  version.py show [--json] [--next]     print the version facts
  version.py bump {patch|minor|major}   change the suite line (stages)
  version.py bump-kit [patch|minor|major] [--crate NAME]... [--dry-run] [--no-stage]
                                        release the kit line: bump the changed
                                        crates plus the line, refresh Cargo.lock
  version.py bump-engine {patch|minor|major}
                                        change the engine line (stages)
  version.py sync                       rewrite kit/engine manifest versions and
                                        Cargo.lock from version.toml
  version.py check [--history]          fail when a derived copy drifts
  version.py pre-commit [--dry-run]     the hook: bump the suite PATCH and stage
  version.py install-hooks              point core.hooksPath at .githooks
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import tomllib
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
VERSION_FILE = ROOT / "version.toml"
CARGO_FILE = ROOT / "Cargo.toml"
LOCK_FILE = ROOT / "Cargo.lock"
SUITE_FILE = ROOT / "suite.toml"
KITS_DIR = ROOT / "kits"
ENGINE_MANIFEST = ROOT / "tools" / "warp-installer" / "Cargo.toml"
HOOKS_DIR = ".githooks"

KIT_PREFIX = "warpui-kit-"
ENGINE_PACKAGE = "warp-installer"

SEMVER = re.compile(
    r"^(?P<major>\d+)\.(?P<minor>\d+)\.(?P<patch>\d+)"
    r"(?:-(?P<pre>[0-9A-Za-z.-]+))?$"
)


# --------------------------------------------------------------------------- #
# small helpers


def fail(message: str) -> "NoReturn":
    raise SystemExit(f"version: {message}")


def git(*args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args],
        cwd=ROOT,
        text=True,
        capture_output=True,
        check=check,
    )


def in_git() -> bool:
    return git("rev-parse", "--git-dir", check=False).returncode == 0


def semver(value: str) -> tuple[int, int, int]:
    match = SEMVER.match(value)
    if match is None:
        fail(f"{value!r} is not MAJOR.MINOR.PATCH")
    return tuple(int(match.group(k)) for k in ("major", "minor", "patch"))


def read_facts() -> dict:
    """The suite, kit and engine lines, validated."""

    if not VERSION_FILE.is_file():
        fail(f"{VERSION_FILE} is missing")
    data = tomllib.loads(VERSION_FILE.read_text(encoding="utf-8"))
    version = str(data.get("version", "")).strip()
    if not SEMVER.match(version):
        fail(f"version.toml version {version!r} is not MAJOR.MINOR.PATCH")

    kit = data.get("kit", {})
    kit_version = str(kit.get("version", "")).strip()
    if not SEMVER.match(kit_version):
        fail(f"version.toml [kit].version {kit_version!r} is not MAJOR.MINOR.PATCH")
    crates = kit.get("crates", {})
    if not isinstance(crates, dict) or not crates:
        fail("version.toml [kit.crates] must name at least one warpui-kit-* crate")
    crate_versions: dict[str, str] = {}
    for name, value in crates.items():
        if not name.startswith(KIT_PREFIX):
            fail(f"version.toml [kit.crates] {name} is not a {KIT_PREFIX}* crate")
        text = str(value).strip()
        if not SEMVER.match(text):
            fail(f"version.toml [kit.crates].{name} {text!r} is not MAJOR.MINOR.PATCH")
        crate_versions[name] = text

    engine = data.get("engine", {})
    engine_version = str(engine.get("version", "")).strip()
    if not SEMVER.match(engine_version):
        fail(
            f"version.toml [engine].version {engine_version!r} is not MAJOR.MINOR.PATCH"
        )

    return {
        "version": version,
        "kit": {"version": kit_version, "crates": crate_versions},
        "engine": {"version": engine_version},
    }


@contextmanager
def version_lock():
    """Hold an exclusive lock while a writer reads and rewrites version.toml."""

    fh = open(VERSION_FILE, "r+", encoding="utf-8")
    try:
        try:
            import fcntl

            fcntl.flock(fh.fileno(), fcntl.LOCK_EX)
            unlock = lambda: fcntl.flock(fh.fileno(), fcntl.LOCK_UN)
        except ImportError:  # Windows: one byte is enough, every writer agrees
            import msvcrt

            fh.seek(0)
            msvcrt.locking(fh.fileno(), msvcrt.LK_LOCK, 1)

            def unlock():
                fh.seek(0)
                msvcrt.locking(fh.fileno(), msvcrt.LK_UNLCK, 1)

        try:
            yield fh
        finally:
            unlock()
    finally:
        fh.close()


def write_version_text(text: str, version: str) -> str:
    """Replace the top-level `version` line, before any table header."""

    lines = text.splitlines(keepends=True)
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("["):
            break
        if not re.match(r"^\s*version\s*=", line):
            continue
        lines[index] = re.sub(
            r'(?m)^(\s*version\s*=\s*")[^"]*(")',
            rf"\g<1>{version}\2",
            line,
            count=1,
        )
        return "".join(lines)
    fail("version.toml has no top-level `version = ` line")


def write_table_values(
    raw: str, table: str, values: dict[str, str], label: str = "version.toml"
) -> str:
    """Replace named string values inside one exact `[table]` section."""

    lines = raw.splitlines(keepends=True)
    section: str | None = None
    found: set[str] = set()
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            section = stripped[1:-1].strip()
            continue
        if section != table:
            continue
        body = line.rstrip("\r\n")
        ending = line[len(body):]
        match = re.match(r'^(\s*)([A-Za-z0-9_-]+)(\s*=\s*)"[^"]*"(.*)$', body)
        if match is None or match.group(2) not in values:
            continue
        key = match.group(2)
        lines[index] = (
            f'{match.group(1)}{key}{match.group(3)}"{values[key]}"{match.group(4)}{ending}'
        )
        found.add(key)
    missing = sorted(set(values) - found)
    if missing:
        fail(f"{label} [{table}] has no {', '.join(missing)}")
    return "".join(lines)


def sync_suite_line(version: str) -> bool:
    """Mirror the suite line into `suite.toml [suite].version`.

    Returns True when the file changed. `suite.toml` is the pin table the
    release workflow and `warp-installer suite assemble` read, so the mirror
    keeps the tag, the workflow check and the engine in agreement with
    `version.toml`.
    """

    if not SUITE_FILE.is_file():
        return False
    raw = SUITE_FILE.read_text(encoding="utf-8")
    updated = write_table_values(raw, "suite", {"version": version}, label="suite.toml")
    if updated == raw:
        return False
    SUITE_FILE.write_text(updated, encoding="utf-8")
    return True


def mutate_version(change):
    """Read the version under the lock, let `change` return the new raw text."""

    with version_lock() as fh:
        raw = fh.read()
        new_raw = change(raw)
        fh.seek(0)
        fh.truncate()
        fh.write(new_raw)
        fh.flush()
        os.fsync(fh.fileno())


def bump_semver(version: str, kind: str) -> str:
    match = SEMVER.match(version)
    assert match is not None
    major, minor, patch = (int(match.group(k)) for k in ("major", "minor", "patch"))
    pre = match.group("pre")
    if pre:
        fail(f"cannot bump {version}: drop the pre-release suffix first")
    if kind == "patch":
        patch += 1
    elif kind == "minor":
        minor += 1
        patch = 0
    elif kind == "major":
        major += 1
        minor = 0
        patch = 0
    else:
        fail(f"unknown bump kind {kind!r}")
    return f"{major}.{minor}.{patch}"


# --------------------------------------------------------------------------- #
# git facts


def git_facts(version: str) -> dict:
    if not in_git():
        return {"commit": "unknown", "channel": "dev", "released": ""}

    head = git("rev-parse", "--short=7", "HEAD").stdout.strip()
    dirty = any(
        line and not line.endswith(" version.toml")
        for line in git("status", "--porcelain", "--untracked-files=normal").stdout.splitlines()
    )
    if dirty:
        head = f"{head}-dirty"

    tags = git("tag", "--points-at", "HEAD", "--list", "v*").stdout.split()
    # CI may check a tag out without fetching every tag ref; the dispatch ref
    # identifies the same tag.
    tagged = f"v{version}" in tags or os.environ.get("GITHUB_REF") == f"refs/tags/v{version}"
    if tagged:
        pre = SEMVER.match(version).group("pre") if SEMVER.match(version) else None
        if pre:
            channel = next((name for name in ("alpha", "beta", "rc") if name in pre), "pre")
        else:
            channel = "stable"
        released = git("log", "-1", "--format=%cs", "HEAD").stdout.strip()
    else:
        channel = "dev"
        released = ""
    return {"commit": head, "channel": channel, "released": released}


def facts(version: str | None = None) -> dict:
    data = read_facts()
    if version is None:
        version = data["version"]
    return {"version": version, **git_facts(version)}


# --------------------------------------------------------------------------- #
# Cargo sync


def find_cargo() -> str:
    cargo = shutil.which("cargo")
    if cargo:
        return cargo
    local = Path.home() / ".cargo" / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    if local.is_file():
        return str(local)
    fail("cargo is not on PATH; a version bump must refresh Cargo.lock")


def write_manifest_version(path: Path, version: str) -> None:
    """Write one literal `[package] version` line. Nothing else in the file."""

    text = path.read_text(encoding="utf-8")
    lines = text.splitlines(keepends=True)
    section: str | None = None
    for index, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            section = stripped[1:-1].strip()
            continue
        if section != "package":
            continue
        if re.match(r"^version(?:\.workspace)?\s*=", stripped):
            indent = line[: len(line) - len(line.lstrip())]
            lines[index] = f'{indent}version = "{version}"\n'
            path.write_text("".join(lines), encoding="utf-8")
            return
    fail(f"{path.relative_to(ROOT)}: [package] has no version line")


def kit_manifests(data: dict) -> dict[str, Path]:
    """The manifest for every crate named in [kit.crates], checked to exist."""

    manifests: dict[str, Path] = {}
    for name in data["kit"]["crates"]:
        directory = KITS_DIR / name
        manifest = directory / "Cargo.toml"
        if not manifest.is_file():
            fail(f"{manifest.relative_to(ROOT)} is missing for [kit.crates].{name}")
        manifests[name] = manifest
    return manifests


def write_derived_manifests(data: dict) -> list[Path]:
    """Write every literal manifest version from version.toml, and refresh the lock."""

    touched: list[Path] = []
    for name, manifest in kit_manifests(data).items():
        write_manifest_version(manifest, data["kit"]["crates"][name])
        touched.append(manifest)
    if not ENGINE_MANIFEST.is_file():
        fail(f"{ENGINE_MANIFEST.relative_to(ROOT)} is missing")
    write_manifest_version(ENGINE_MANIFEST, data["engine"]["version"])
    touched.append(ENGINE_MANIFEST)
    refresh_lock()
    return touched


def refresh_lock() -> None:
    cargo = find_cargo()
    for extra in (["--offline"], []):
        run = subprocess.run(
            [cargo, "update", "--workspace", *extra],
            cwd=ROOT,
            text=True,
            capture_output=True,
        )
        if run.returncode == 0:
            break
    else:
        fail(f"cargo update --workspace failed:\n{run.stderr.strip()}")

    check_locked()


def check_locked() -> dict:
    cargo = find_cargo()
    run = subprocess.run(
        [cargo, "metadata", "--no-deps", "--format-version", "1"],
        cwd=ROOT,
        text=True,
        capture_output=True,
    )
    if run.returncode != 0:
        fail(f"Cargo.lock is stale; run `cargo update --workspace`:\n{run.stderr.strip()}")
    return json.loads(run.stdout)


def stage(paths: list[Path]) -> None:
    if not in_git():
        return
    relative = [str(path.relative_to(ROOT)) for path in paths]
    run = git("add", "--", *relative, check=False)
    if run.returncode != 0:
        fail(f"git add failed: {run.stderr.strip()}")


# --------------------------------------------------------------------------- #
# kit helpers


def kits_tag() -> str | None:
    """The newest kits-v tag reachable from HEAD, if the checkout has one."""

    if not in_git():
        return None
    run = git(
        "describe", "--tags", "--match", "kits-v*", "--abbrev=0", check=False
    )
    tag = run.stdout.strip()
    return tag or None


def crates_changed_since(tag: str | None) -> list[str]:
    """The kit crates whose directory differs from `tag` (all of them without one)."""

    names = sorted(read_facts()["kit"]["crates"])
    if tag is None:
        return names
    changed = []
    for name in names:
        run = git("diff", "--quiet", tag, "--", f"kits/{name}", check=False)
        if run.returncode != 0:
            changed.append(name)
    return changed


def tag_line_version(tag: str) -> str | None:
    match = re.match(r"^kits-v(.+)$", tag.strip())
    if match is None:
        return None
    candidate = match.group(1)
    return candidate if SEMVER.match(candidate) else None


# --------------------------------------------------------------------------- #
# commands


def cmd_show(argv: list[str]) -> int:
    as_json = "--json" in argv
    next_only = "--next" in argv
    data = read_facts()
    version = data["version"]
    if next_only:
        version = bump_semver(version, "patch")
    facts_out = facts(version)
    if next_only:
        print(facts_out["version"])
        return 0
    if as_json:
        facts_out["kit"] = data["kit"]
        facts_out["engine"] = data["engine"]
        print(json.dumps(facts_out, sort_keys=True))
    else:
        changed = facts_out["commit"]
        released = f" · released {facts_out['released']}" if facts_out["released"] else ""
        print(f"{facts_out['version']} · {facts_out['channel']} · {changed}{released}")
    return 0


def cmd_bump(argv: list[str]) -> int:
    if not argv or argv[0] not in {"patch", "minor", "major"}:
        fail("usage: version.py bump {patch|minor|major}")
    kind = argv[0]
    no_stage = "--no-stage" in argv
    old = read_facts()["version"]
    new = bump_semver(old, kind)
    mutate_version(lambda raw: write_version_text(raw, new))
    suite_changed = sync_suite_line(new)
    if not no_stage:
        stage([VERSION_FILE, *([SUITE_FILE] if suite_changed else [])])
    print(f"version: {old} -> {new}")
    return 0


def cmd_bump_kit(argv: list[str]) -> int:
    kind = "patch"
    crates: list[str] = []
    dry_run = False
    no_stage = False
    index = 0
    while index < len(argv):
        arg = argv[index]
        if arg in {"patch", "minor", "major"}:
            kind = arg
        elif arg == "--crate":
            index += 1
            if index >= len(argv):
                fail("--crate needs a crate name")
            crates.append(argv[index])
        elif arg == "--dry-run":
            dry_run = True
        elif arg == "--no-stage":
            no_stage = True
        else:
            fail(f"unknown option {arg!r} for bump-kit")
        index += 1

    data = read_facts()
    known = set(data["kit"]["crates"])
    explicit = bool(crates)
    if explicit:
        unknown = sorted(set(crates) - known)
        if unknown:
            fail(f"unknown kit crate(s) {', '.join(unknown)}; known: {', '.join(sorted(known))}")
        targets = sorted(set(crates))
        reason = "named on the command line"
    else:
        last_tag = kits_tag()
        targets = crates_changed_since(last_tag)
        reason = f"changed since {last_tag}" if last_tag else "no kits-v tag yet"
        if not targets:
            fail(
                f"no kit crate changed since {last_tag}; edit a kit or name one with --crate"
            )

    kit_version = bump_semver(data["kit"]["version"], kind)
    crate_versions = dict(data["kit"]["crates"])
    changes = []
    for name in targets:
        current = crate_versions[name]
        crate_versions[name] = bump_semver(current, kind)
        changes.append(f"{name} {current} -> {crate_versions[name]}")

    if dry_run:
        print(
            f"version: would release kit {data['kit']['version']} -> {kit_version} "
            f"({kind}, {reason})"
        )
        for change in changes:
            print(f"version:   {change}")
        return 0

    def rewrite(raw: str) -> str:
        raw = write_table_values(raw, "kit", {"version": kit_version})
        return write_table_values(raw, "kit.crates", crate_versions)

    mutate_version(rewrite)
    touched = [VERSION_FILE]
    manifests = kit_manifests(data)
    for name in targets:
        write_manifest_version(manifests[name], crate_versions[name])
        touched.append(manifests[name])
    refresh_lock()
    touched.append(LOCK_FILE)
    if not no_stage:
        stage(touched)
    print(
        f"version: kit {data['kit']['version']} -> {kit_version} "
        f"({reason})"
    )
    for change in changes:
        print(f"version:   {change}")
    print(
        "version: next: commit, then "
        f'`git tag -a kits-v{kit_version} -m "warpui-kits {kit_version}"` '
        f"and `git push origin main kits-v{kit_version}`"
    )
    return 0


def cmd_bump_engine(argv: list[str]) -> int:
    positional = [arg for arg in argv if arg in {"patch", "minor", "major"}]
    unknown = [arg for arg in argv if arg not in {"patch", "minor", "major"}]
    if unknown:
        fail(f"unknown option {unknown[0]!r} for bump-engine")
    kind = positional[0] if positional else "patch"
    data = read_facts()
    old = data["engine"]["version"]
    new = bump_semver(old, kind)
    mutate_version(lambda raw: write_table_values(raw, "engine", {"version": new}))
    write_manifest_version(ENGINE_MANIFEST, new)
    refresh_lock()
    stage([VERSION_FILE, ENGINE_MANIFEST, LOCK_FILE])
    print(f"version: engine {old} -> {new}")
    return 0


def cmd_sync(argv: list[str]) -> int:
    if argv:
        fail("usage: version.py sync")
    data = read_facts()
    touched = write_derived_manifests(data)
    suite_changed = sync_suite_line(data["version"])
    stage([VERSION_FILE, *([SUITE_FILE] if suite_changed else []), *touched, LOCK_FILE])
    print(
        f"version: suite {data['version']}, kit {data['kit']['version']}, "
        f"engine {data['engine']['version']} synced"
    )
    return 0


def cmd_pre_commit(argv: list[str]) -> int:
    dry_run = "--dry-run" in argv
    if os.environ.get("WARP_VERSION_SKIP") == "1":
        print("version: skipped (WARP_VERSION_SKIP=1)")
        return 0
    current = read_facts()["version"]
    new = bump_semver(current, "patch")
    if dry_run:
        print(f"version: {current} -> {new}; would stage version.toml and suite.toml")
        return 0
    mutate_version(lambda raw: write_version_text(raw, new))
    suite_changed = sync_suite_line(new)
    stage([VERSION_FILE, *([SUITE_FILE] if suite_changed else [])])
    print(f"version: {current} -> {new}")
    return 0


def workspace_manifest_version() -> str | None:
    """The version under `[workspace.package]`, which must stay absent."""

    text = CARGO_FILE.read_text(encoding="utf-8")
    section: str | None = None
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            section = stripped[1:-1].strip()
            continue
        if section == "workspace.package" and re.match(r"^version\s*=", stripped):
            return stripped.split("=", 1)[1].strip().strip('"')
    return None


def package_version_is_literal(manifest: Path) -> bool:
    text = manifest.read_text(encoding="utf-8")
    section: str | None = None
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            if section == "package":
                return False
            section = stripped[1:-1].strip()
            continue
        if section != "package":
            continue
        if re.match(r'^version\s*=\s*"', stripped):
            return True
        if re.match(r"^version(?:\.workspace)?\s*=", stripped):
            return False
    return False


def workspace_version_errors(data: dict) -> list[str]:
    errors: list[str] = []
    metadata = check_locked()
    members = set(metadata.get("workspace_members", []))
    packages = {
        package["name"]: package
        for package in metadata.get("packages", [])
        if package.get("id") in members
    }

    for name, expected in sorted(data["kit"]["crates"].items()):
        package = packages.get(name)
        if package is None:
            errors.append(
                f"version.toml [kit.crates] names {name}, which is not a workspace member"
            )
            continue
        if package.get("version") != expected:
            errors.append(
                f"{package['manifest_path']}: {name} is {package['version']}, "
                f"version.toml [kit.crates] is {expected}"
            )
        manifest = Path(package["manifest_path"])
        if not package_version_is_literal(manifest):
            errors.append(
                f"{manifest.relative_to(ROOT)}: literal version required; "
                "version.workspace = true would drag the suite line into the kit"
            )

    engine = packages.get(ENGINE_PACKAGE)
    if engine is None:
        errors.append(f"{ENGINE_PACKAGE} is not a workspace member")
    else:
        expected = data["engine"]["version"]
        if engine.get("version") != expected:
            errors.append(
                f"{engine['manifest_path']}: {ENGINE_PACKAGE} is {engine['version']}, "
                f"version.toml [engine] is {expected}"
            )
        if not package_version_is_literal(ENGINE_MANIFEST):
            errors.append(f"{ENGINE_MANIFEST.relative_to(ROOT)}: literal version required")

    for package in packages.values():
        name = str(package.get("name", ""))
        if not name.startswith(KIT_PREFIX) or name in data["kit"]["crates"]:
            continue
        errors.append(
            f"version.toml [kit.crates] is missing {name} "
            f"({Path(package['manifest_path']).relative_to(ROOT)})"
        )
    return errors


def kit_pin_error(data: dict) -> str | None:
    """The published kit tag must never run ahead of the working kit line."""

    if not SUITE_FILE.is_file():
        return None
    suite = tomllib.loads(SUITE_FILE.read_text(encoding="utf-8"))
    tag = str(suite.get("kits", {}).get("tag", "")).strip()
    if not tag:
        return None
    tag_version = tag_line_version(tag)
    if tag_version is None:
        return f"suite.toml [kits].tag {tag!r} is not kits-v<MAJOR.MINOR.PATCH>"
    if semver(tag_version) > semver(data["kit"]["version"]):
        return (
            f"suite.toml [kits].tag is {tag}, but version.toml [kit].version is "
            f"{data['kit']['version']}; the published pin runs ahead of the working line"
        )
    return None


def suite_pin_error(data: dict) -> str | None:
    """`suite.toml [suite].version` must mirror the suite line in version.toml."""

    if not SUITE_FILE.is_file():
        return "suite.toml is missing"
    suite = tomllib.loads(SUITE_FILE.read_text(encoding="utf-8"))
    pinned = str(suite.get("suite", {}).get("version", "")).strip()
    if not pinned:
        return "suite.toml [suite].version is missing"
    if pinned != data["version"]:
        return (
            f"suite.toml [suite].version is {pinned}, version.toml is "
            f"{data['version']}; the suite line mirror drifted"
        )
    return None


def layout_errors() -> list[str]:
    """Every second place that used to carry a hand-written version."""

    errors: list[str] = []

    workflow = ROOT / ".github/workflows/suite-release.yml"
    if workflow.is_file():
        workflow_text = workflow.read_text(encoding="utf-8")
        if re.search(r"(?m)^\s*default:\s*'0\.\d+\.\d+'", workflow_text):
            errors.append(f"{workflow.relative_to(ROOT)}: hardcoded version default")

    return errors


def history_errors() -> list[str]:
    if not in_git():
        fail("check --history needs a git checkout")
    added = git("log", "--diff-filter=A", "--format=%H", "--", "version.toml").stdout.split()
    if not added:
        fail("version.toml is not committed yet")
    first = added[-1]
    commits = git("rev-list", "--reverse", f"{first}..HEAD").stdout.split()
    errors: list[str] = []
    previous = read_version_at(first)
    for commit in commits:
        current = read_version_at(commit)
        prev_match = SEMVER.match(previous["version"])
        cur_match = SEMVER.match(current["version"])
        if prev_match is None or cur_match is None:
            errors.append(f"{commit[:7]}: version is not MAJOR.MINOR.PATCH")
            previous = current
            continue
        expected_patch = int(prev_match.group("patch")) + 1
        if int(cur_match.group("patch")) != expected_patch:
            errors.append(
                f"{commit[:7]}: patch {cur_match.group('patch')}, expected {expected_patch} "
                f"(parent {previous['version']})"
            )
        prev_line = tuple(int(prev_match.group(k)) for k in ("major", "minor"))
        cur_line = tuple(int(cur_match.group(k)) for k in ("major", "minor"))
        if cur_line < prev_line:
            errors.append(
                f"{commit[:7]}: {current['version']} moves behind {previous['version']}"
            )
        previous = current
    return errors


def read_version_at(commit: str) -> dict:
    run = git("show", f"{commit}:version.toml", check=False)
    if run.returncode != 0:
        fail(f"{commit[:7]} has no version.toml")
    data = tomllib.loads(run.stdout)
    return {"version": str(data["version"]).strip()}


def cmd_check(argv: list[str]) -> int:
    data = read_facts()
    errors: list[str] = []

    workspace_version = workspace_manifest_version()
    if workspace_version is not None:
        errors.append(
            f"Cargo.toml [workspace.package] carries version {workspace_version}; "
            "remove it so a version bump never rewrites the workspace manifest"
        )

    pin_error = kit_pin_error(data)
    if pin_error:
        errors.append(pin_error)

    suite_error = suite_pin_error(data)
    if suite_error:
        errors.append(suite_error)

    errors.extend(workspace_version_errors(data))
    errors.extend(layout_errors())

    if "--history" in argv:
        errors.extend(history_errors())

    if errors:
        for error in errors:
            print(f"version: {error}", file=sys.stderr)
        return 1
    print(
        f"version: suite {data['version']}, kit {data['kit']['version']} "
        f"({len(data['kit']['crates'])} crates), engine {data['engine']['version']} "
        "is consistent"
    )
    return 0


def cmd_install_hooks(argv: list[str]) -> int:
    if argv:
        fail("usage: version.py install-hooks")
    if not in_git():
        fail("not a git checkout")
    hook = ROOT / HOOKS_DIR / "pre-commit"
    if not hook.is_file():
        fail(f"{hook.relative_to(ROOT)} is missing")
    hook.chmod(0o755)
    git("config", "core.hooksPath", HOOKS_DIR)
    print(f"version: core.hooksPath -> {HOOKS_DIR}")
    return 0


COMMANDS = {
    "show": cmd_show,
    "bump": cmd_bump,
    "bump-kit": cmd_bump_kit,
    "bump-engine": cmd_bump_engine,
    "sync": cmd_sync,
    "check": cmd_check,
    "pre-commit": cmd_pre_commit,
    "install-hooks": cmd_install_hooks,
}


def main(argv: list[str]) -> int:
    if not argv or argv[0] not in COMMANDS:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    return COMMANDS[argv[0]](argv[1:])


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
