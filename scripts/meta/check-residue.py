#!/usr/bin/env python3
"""Check that the old DevTools name and migration compatibility code stay gone.

Run from anywhere: python3 scripts/meta/check-residue.py

The suite and its linked apps are current-only: the old DevTools brand name is
gone, as are the path/layout migrations, legacy importers and pre-versioning
import paths. The generic "devtools-style" logging wording is allowed.

Historical records under plans/, tasks/, docs/adr/ and docs/ideas/ are not
scanned; they are kept as history. The scan covers the suite and any linked
apps under apps/.
"""

from __future__ import annotations

import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
APPS = ROOT / "apps"

SKIP_DIRS = {
    ".git",
    "target",
    ".build",
    "dist",
    "out",
    "node_modules",
    "vendor",
    ".scratch",
    "plans",
    "tasks",
    "__pycache__",
}

SKIP_REL_PREFIXES = ("docs/adr/", "docs/ideas/")

SKIP_FILES = {
    "Cargo.lock",
    "scripts/meta/check-residue.py",
}

TEXT_SUFFIXES = {
    ".cmd",
    ".desktop",
    ".iss",
    ".json",
    ".md",
    ".ps1",
    ".py",
    ".rs",
    ".sh",
    ".toml",
    ".txt",
    ".yaml",
    ".yml",
}

OLD_NAME = re.compile(r"(?i)devtools")
ALLOWED_STYLE = re.compile(r"(?i)devtools-style")

MIGRATION = re.compile(
    r"\b(?:adopt_legacy\w*|adopt_log_files|adopt_notes_at|adopt_notes_store|"
    r"ensure_version|import_excluded|import_legacy\w*|import_layout|"
    r"import_settings|import_ui|legacy_dir|legacy_harness_id|legacy_notes_dir|"
    r"legacy_snapit\w*|mark_notes_store_adopted|migrate_harnesses|"
    r"migrate_legacy\w*|needs_import|notes_store_adopted|parse_legacy_models|"
    r"rename_legacy_keys|retire_legacy|legacy_is_separate|strip_bom|"
    r"sync_legacy_executables)\b"
)


def linked_repos() -> list[Path]:
    if not APPS.is_dir():
        return []
    return sorted(p for p in APPS.iterdir() if p.is_dir())


def skipped(rel: Path) -> bool:
    return any(rel.as_posix().startswith(prefix) for prefix in SKIP_REL_PREFIXES)


def scan_repo(repo: Path) -> list[str]:
    problems: list[str] = []
    for current, dirs, files in os.walk(repo):
        dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
        for name in files:
            path = Path(current) / name
            rel = path.relative_to(repo)
            if rel.as_posix() in SKIP_FILES or skipped(rel):
                continue
            if path.suffix.lower() not in TEXT_SUFFIXES:
                continue
            try:
                text = path.read_text(encoding="utf-8", errors="replace")
            except OSError:
                continue
            for number, line in enumerate(text.splitlines(), 1):
                what: list[str] = []
                without_style = ALLOWED_STYLE.sub("", line)
                if OLD_NAME.search(without_style):
                    what.append("old DevTools name")
                if MIGRATION.search(line):
                    what.append("migration/importer symbol")
                if what:
                    location = path.relative_to(ROOT).as_posix()
                    problems.append(f"{location}:{number}: {', '.join(what)}: {line.strip()}")
    return problems


def main() -> int:
    repos = [ROOT, *linked_repos()]
    problems: list[str] = []
    for repo in repos:
        problems.extend(scan_repo(repo))

    if problems:
        print("\n".join(problems), file=sys.stderr)
        print(f"\n{len(problems)} naming/migration residue problem(s)", file=sys.stderr)
        return 1

    apps = len(repos) - 1
    scope = f"the suite and {apps} linked app(s)" if apps else "the suite alone"
    print(f"naming/migration residue ok ({scope})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
