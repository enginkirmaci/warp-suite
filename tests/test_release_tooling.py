#!/usr/bin/env python3
"""Fixture tests for the suite release tooling (T36/T37).

Run from the repository root:

    python3 -m unittest discover -s tests -p 'test_*.py'

Every test builds a throwaway suite tree under a temporary directory: the real
scripts are copied in, `cargo` is a shim that records arguments and prints
fixture metadata, and the addon payload is a fixture hook. Nothing touches the
real checkout, the user's HOME, or any system fcitx5 directory.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def write(path: Path, text: str, mode: int = 0o644) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    path.chmod(mode)


def copy_script(rel: str, root: Path) -> Path:
    dest = root / rel
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / rel, dest)
    dest.chmod(dest.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return dest


def run(cmd: list[str], cwd: Path, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        cmd,
        cwd=cwd,
        env=env,
        text=True,
        capture_output=True,
        check=False,
    )


def windows_powershell() -> str | None:
    if os.name != "nt":
        return None
    return shutil.which("powershell.exe") or shutil.which("powershell")


def tree_hashes(root: Path) -> dict[str, str]:
    hashes: dict[str, str] = {}
    if not root.exists():
        return hashes
    for path in sorted(root.rglob("*")):
        if path.is_file() or path.is_symlink():
            rel = path.relative_to(root).as_posix()
            hashes[rel] = hashlib.sha256(path.read_bytes()).hexdigest()
    return hashes


# ---------------------------------------------------------------------------
# manifest.py


class ManifestTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="suite-manifest-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        copy_script("scripts/meta/manifest.py", self.tmp)
        write(
            self.tmp / "suite.toml",
            '[suite]\nversion = "0.1.0"\n\n[apps.demo]\nrepo = "example/demo"\ntag = "v1.0.0"\n',
        )
        write(
            self.tmp / "apps/demo/app.toml",
            '[app]\npackage = "demo-pkg"\ngui_bin = "demo-gui"\nlinux_extra_build = "scripts/hook"\n'
            'windows_skip = true\nlinux_skip = false\nicon_prefix = "demoicon"\n',
        )

    def manifest(self, *args: str) -> subprocess.CompletedProcess[str]:
        return run([sys.executable, str(self.tmp / "scripts/meta/manifest.py"), *args], self.tmp)

    def test_reads_optional_knobs_and_bools(self) -> None:
        cases = {
            "package": "demo-pkg",
            "gui_bin": "demo-gui",
            "linux_extra_build": "scripts/hook",
            "windows_skip": "true",
            "linux_skip": "false",
        }
        for key, expected in cases.items():
            with self.subTest(key=key):
                result = self.manifest("get", "demo", key)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout.strip(), expected)

    def test_missing_key_uses_default_only_when_asked(self) -> None:
        result = self.manifest("get", "demo", "scalable_svg", "--default", "")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "\n")

        result = self.manifest("get", "demo", "scalable_svg", "--default", "packaging/linux/icons/demoicon.svg")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "packaging/linux/icons/demoicon.svg")

        result = self.manifest("get", "demo", "scalable_svg")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has no app.scalable_svg", result.stderr)

    def test_unknown_app_is_an_error(self) -> None:
        result = self.manifest("get", "missing", "package", "--default", "")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has no [apps.missing]", result.stderr)


# ---------------------------------------------------------------------------
# build.sh fixture


class BuildFixture:
    def __init__(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="suite-build-"))
        copy_script("scripts/build/build.sh", self.root)
        copy_script("scripts/meta/manifest.py", self.root)
        copy_script("scripts/deploy/bundle-install.sh", self.root)
        write(self.root / "version.toml", 'version = "0.1.0"\n')
        write(
            self.root / "scripts/meta/version.py",
            "#!/usr/bin/env python3\n"
            "import json, sys, tomllib\n"
            "from pathlib import Path\n"
            "root = Path(__file__).resolve().parent.parent.parent\n"
            "version = tomllib.loads((root / 'version.toml').read_text())['version']\n"
            "print(json.dumps({'version': version, 'commit': 'abc1234', 'channel': 'dev', 'released': ''}))\n",
            0o755,
        )
        self.bin = self.root / "bin"
        self.bin.mkdir()
        write(
            self.bin / "cargo",
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            'printf "%s\\n" "$*" >> "$FIXTURE_CARGO_LOG"\n'
            'if [ "${1:-}" = "metadata" ]; then\n'
            '    cat "$FIXTURE_CARGO_METADATA"\n'
            "    exit 0\n"
            "fi\n"
            'if [ "${1:-}" = "build" ]; then exit 0; fi\n'
            "exit 2\n",
            0o755,
        )
        self.cargo_log = self.root / "cargo.log"
        self.hook_log = self.root / "hook.log"
        self.metadata = {"packages": [], "target_directory": str(self.root / "target")}
        self.apps: list[str] = []
        (self.root / "target/release").mkdir(parents=True)
        write(self.root / "target/release/warp-suite", "#!/bin/sh\necho warp-suite\n", 0o755)

    def add_app(
        self,
        name: str,
        package: str,
        bins: list[str],
        *,
        gui_bin: str | None = None,
        icon_prefix: str | None = None,
        hook: str | None = None,
        hook_body: str | None = None,
        share: dict[str, str] | None = None,
        linux_skip: bool = False,
    ) -> Path:
        app_dir = self.root / "apps" / name
        app_dir.mkdir(parents=True)
        icon_prefix = icon_prefix or name.replace("-", "")
        lines = ["[app]", f'package = "{package}"']
        if gui_bin is not None:
            lines.append(f'gui_bin = "{gui_bin}"')
        if icon_prefix is not None:
            lines.append(f'icon_prefix = "{icon_prefix}"')
        lines.append(f'scalable_svg = "packaging/linux/icons/{icon_prefix}.svg"')
        if hook is not None:
            lines.append(f'linux_extra_build = "{hook}"')
        if linux_skip:
            lines.append("linux_skip = true")
        write(app_dir / "app.toml", "\n".join(lines) + "\n")
        write(
            app_dir / f"packaging/linux/{name}.desktop",
            "[Desktop Entry]\nType=Application\n"
            f"Name={name}\nExec=__WARP_SUITE_BIN__/{name}\n"
            f"Icon={icon_prefix}\nTerminal=false\n",
        )
        write(app_dir / f"packaging/linux/icons/{icon_prefix}-16.png", "png16")
        write(app_dir / f"packaging/linux/icons/{icon_prefix}-32.png", "png32")
        write(app_dir / f"packaging/linux/icons/{icon_prefix}.svg", "<svg/>")
        write(app_dir / "LICENSE", "fixture licence\n")
        if share:
            for rel, content in share.items():
                write(app_dir / "share" / rel, content)
        if hook is not None:
            script = hook_body or (
                "#!/usr/bin/env bash\n"
                "set -euo pipefail\n"
                '[ "$#" -eq 1 ] || { echo "hook: expected bundle root" >&2; exit 2; }\n'
                'bundle="$1"\n'
                '[ -d "$bundle" ] || { echo "hook: bundle root missing" >&2; exit 3; }\n'
                'printf "%s\\n" "$bundle" >> "$FIXTURE_HOOK_LOG"\n'
                'mkdir -p "$bundle/share/fixture/fcitx5"\n'
                'printf "library\\n" > "$bundle/share/fixture/fcitx5/libfixture.so"\n'
                'printf "conf\\n" > "$bundle/share/fixture/fcitx5/fixture.conf"\n'
                'printf "MIT notice\\n" > "$bundle/share/fixture/LICENSE"\n'
            )
            write(app_dir / hook, script, 0o755)
        for binary in bins:
            write(self.root / f"target/release/{binary}", f"#!/bin/sh\necho {binary}\n", 0o755)
        self.metadata["packages"].append(
            {"name": package, "targets": [{"name": b, "kind": ["bin"]} for b in bins]}
        )
        self.apps.append(name)
        return app_dir

    def write_suite(self) -> None:
        sections = []
        for app in self.apps:
            sections.append(f'[apps.{app}]\nrepo = "example/{app}"\ntag = "v1.0.0"\n')
        write(
            self.root / "suite.toml",
            '[suite]\nversion = "0.1.0"\n\n[kits]\ntag = "kits-v0.0.1"\n\n'
            + "\n".join(sections),
        )
        write(self.root / "metadata.json", json.dumps(self.metadata))

    def env(self) -> dict[str, str]:
        env = os.environ.copy()
        env["PATH"] = f"{self.bin}:{env['PATH']}"
        env["FIXTURE_CARGO_LOG"] = str(self.cargo_log)
        env["FIXTURE_CARGO_METADATA"] = str(self.root / "metadata.json")
        env["FIXTURE_HOOK_LOG"] = str(self.hook_log)
        return env

    def build(self, *apps: str, no_tar: bool = True) -> subprocess.CompletedProcess[str]:
        self.write_suite()
        cmd = ["bash", str(self.root / "scripts/build/build.sh")]
        for app in apps:
            cmd += ["--app", app]
        if no_tar:
            cmd.append("--no-tar")
        return run(cmd, self.root, self.env())

    def bundle(self, version: str = "0.1.0") -> Path:
        return self.root / "dist/linux" / f"warp-suite-{version}-linux"


class BuildScriptTest(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture = BuildFixture()
        self.addCleanup(shutil.rmtree, self.fixture.root, ignore_errors=True)

    def test_stages_every_bin_share_payload_hook_and_gui_exec(self) -> None:
        fx = self.fixture
        fx.add_app(
            "app-new",
            "fixture-pkg",
            ["fixture-cli", "fixture-gui"],
            gui_bin="fixture-gui",
            icon_prefix="fixtureicon",
            hook="scripts/hook.sh",
            share={"fixture/data.txt": "static payload\n"},
        )
        fx.add_app("app-old", "fixture-old", ["fixture-old"], icon_prefix="fixtureold")
        fx.add_app("app-skip", "fixture-skip", ["fixture-skip"], linux_skip=True)

        result = fx.build("app-new", "app-old", "app-skip")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("skipped on Linux", result.stdout)

        bundle = fx.bundle()
        # Every bin target is staged, not just the first.
        for binary in ("fixture-gui", "fixture-cli", "fixture-old"):
            path = bundle / "bin" / binary
            self.assertTrue(path.is_file(), path)
            self.assertTrue(os.access(path, os.X_OK), path)
        self.assertFalse((bundle / "bin/fixture-skip").exists())
        helper = bundle / "bin/warp-suite"
        self.assertTrue(helper.is_file(), helper)
        self.assertTrue(os.access(helper, os.X_OK), helper)

        # gui_bin, not the first bin, appears in the desktop entry Exec=.
        new_desktop = (bundle / "applications/app-new.desktop").read_text()
        self.assertIn("Exec=__WARP_SUITE_BIN__/fixture-gui\n", new_desktop)
        old_desktop = (bundle / "applications/app-old.desktop").read_text()
        self.assertIn("Exec=__WARP_SUITE_BIN__/fixture-old\n", old_desktop)

        # Static share/ payload and hook output both land in bundle/share/.
        self.assertEqual((bundle / "share/fixture/data.txt").read_text(), "static payload\n")
        self.assertTrue((bundle / "share/fixture/fcitx5/libfixture.so").is_file())
        self.assertTrue((bundle / "share/fixture/fcitx5/fixture.conf").is_file())
        self.assertTrue((bundle / "share/fixture/LICENSE").is_file())
        hook_calls = fx.hook_log.read_text().splitlines()
        self.assertEqual(hook_calls, [str(bundle.resolve())])

        # Icons and the installer are present; skipped apps do not build.
        self.assertTrue((bundle / "icons/hicolor/16x16/apps/fixtureicon.png").is_file())
        self.assertTrue((bundle / "icons/hicolor/scalable/apps/fixtureicon.svg").is_file())
        self.assertTrue((bundle / "icons/hicolor/32x32/apps/fixtureold.png").is_file())
        self.assertTrue(os.access(bundle / "bundle-install.sh", os.X_OK))
        self.assertNotIn("fixture-skip", fx.cargo_log.read_text())
        revisions = (bundle / "REVISIONS.txt").read_text()
        self.assertIn("app-new ", revisions)
        self.assertIn("app-old ", revisions)
        self.assertNotIn("app-skip", revisions)

    def test_helper_is_built_and_staged_for_an_app_subset(self) -> None:
        fx = self.fixture
        fx.add_app("app-new", "fixture-pkg", ["fixture-gui"], gui_bin="fixture-gui")
        fx.add_app("app-old", "fixture-old", ["fixture-old"])

        result = fx.build("app-old")
        self.assertEqual(result.returncode, 0, result.stderr)

        bundle = fx.bundle()
        self.assertTrue((bundle / "bin/fixture-old").is_file())
        self.assertFalse((bundle / "bin/fixture-gui").exists())
        helper = bundle / "bin/warp-suite"
        self.assertTrue(helper.is_file(), helper)
        self.assertTrue(os.access(helper, os.X_OK), helper)
        log = fx.cargo_log.read_text()
        self.assertIn("build --release -p warp-suite-cli", log)
        self.assertNotIn("fixture-pkg", log)

    def test_missing_hook_is_a_named_failure(self) -> None:
        fx = self.fixture
        app_dir = fx.add_app(
            "app-new", "fixture-pkg", ["fixture-gui"], gui_bin="fixture-gui", hook="scripts/missing.sh"
        )
        (app_dir / "scripts/missing.sh").unlink(missing_ok=True)
        result = fx.build("app-new")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("linux_extra_build hook 'scripts/missing.sh' is missing or not executable", result.stderr)

    def test_failing_hook_message_is_propagated(self) -> None:
        fx = self.fixture
        fx.add_app(
            "app-new",
            "fixture-pkg",
            ["fixture-gui"],
            gui_bin="fixture-gui",
            hook="scripts/hook.sh",
            hook_body='#!/usr/bin/env bash\necho "hook: missing dependency: cmake" >&2\nexit 1\n',
        )
        result = fx.build("app-new")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing dependency: cmake", result.stderr)

    def test_gui_bin_must_be_a_bin_target(self) -> None:
        fx = self.fixture
        fx.add_app("app-new", "fixture-pkg", ["fixture-gui"], gui_bin="not-a-bin")
        result = fx.build("app-new")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("gui_bin 'not-a-bin' is not a bin target", result.stderr)

    def test_no_bin_target_fails(self) -> None:
        fx = self.fixture
        fx.add_app("app-new", "fixture-pkg", [])
        result = fx.build("app-new")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("has no bin target", result.stderr)


@unittest.skipUnless(
    os.name == "posix" and shutil.which("pwsh"),
    "build.ps1 execution needs PowerShell (pwsh) on this host",
)
class PowerShellBuildSkipTest(unittest.TestCase):
    """Runs build.ps1 -DryRun with a fixture app that sets windows_skip."""

    def setUp(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="suite-build-ps-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        copy_script("scripts/build/build.ps1", self.root)
        copy_script("scripts/meta/manifest.py", self.root)
        write(
            self.root / "scripts/meta/version.py",
            "#!/usr/bin/env python3\n"
            "import json\n"
            "print(json.dumps({'version': '0.1.0', 'commit': 'abc1234', "
            "'channel': 'dev', 'released': ''}))\n",
            0o755,
        )
        write(
            self.root / "suite.toml",
            '[suite]\nversion = "0.1.0"\n\n[kits]\ntag = "kits-v0.0.1"\n\n'
            '[apps.app-linux]\nrepo = "example/app-linux"\ntag = "v1.0.0"\n\n'
            '[apps.app-normal]\nrepo = "example/app-normal"\ntag = "v1.0.0"\n',
        )
        write(
            self.root / "apps/app-linux/app.toml",
            '[app]\npackage = "app-linux"\nwindows_skip = true\nicon_prefix = "applinux"\n',
        )
        write(
            self.root / "apps/app-normal/app.toml",
            '[app]\npackage = "app-normal"\nicon_prefix = "appnormal"\n',
        )
        write(self.root / "Cargo.toml", "# fixture\n")
        bin_dir = self.root / "winbin"
        bin_dir.mkdir()
        write(
            bin_dir / "cargo",
            "#!/usr/bin/env python3\n"
            "import json, sys\n"
            "if 'metadata' in sys.argv:\n"
            "    print(json.dumps({'target_directory': str(__import__('pathlib').Path(__file__)"
            ".resolve().parent.parent / 'target'), 'packages': [\n"
            "        {'name': 'app-normal', 'targets': [{'name': 'app-normal', 'kind': ['bin']}]},\n"
            "        {'name': 'app-linux', 'targets': [{'name': 'app-linux', 'kind': ['bin']}]},\n"
            "    ]}))\n",
            0o755,
        )
        self.env = os.environ.copy()
        self.env["PATH"] = f"{bin_dir}:{self.env['PATH']}"

    def run_ps1(self, app: str) -> subprocess.CompletedProcess[str]:
        return run(
            [
                "pwsh",
                "-NoLogo",
                "-NoProfile",
                "-File",
                str(self.root / "scripts/build/build.ps1"),
                "-App",
                app,
                "-DryRun",
            ],
            self.root,
            self.env,
        )

    def test_windows_skip_skips_only_the_declared_app(self) -> None:
        skipped = self.run_ps1("app-linux")
        self.assertEqual(skipped.returncode, 0, skipped.stderr)
        self.assertIn("skipped on Windows (windows_skip = true)", skipped.stdout)
        self.assertNotIn("cargo build --release -p app-linux", skipped.stdout)
        self.assertIn("+ cargo build --release -p warp-suite-cli", skipped.stdout)

        normal = self.run_ps1("app-normal")
        self.assertEqual(normal.returncode, 0, normal.stderr)
        self.assertNotIn("skipped on Windows", normal.stdout)
        self.assertIn("+ cargo build --release -p app-normal", normal.stdout)


# ---------------------------------------------------------------------------
# suite-assemble.sh + bundle-install.sh fixture


def add_tar(path: Path, top: str, files: dict[str, tuple[str, int]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as tar:
        for rel, (content, mode) in files.items():
            info = tarfile.TarInfo(f"{top}/{rel}")
            data = content.encode("utf-8")
            info.size = len(data)
            info.mode = mode
            tar.addfile(info, __import__("io").BytesIO(data))


def add_zip(path: Path, files: dict[str, str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, "w") as archive:
        for rel, content in files.items():
            archive.writestr(rel, content)


FAKE_HELPER = """#!/usr/bin/env bash
# Stand-in for the real warp-suite helper in the release-tooling fixtures:
# scans the bundle for suite apps and writes ~/.warp/apps.json.
set -euo pipefail
[ "${1:-}" = "register" ] || { echo "fixture helper: expected register" >&2; exit 2; }
shift
bundle=""
while [ $# -gt 0 ]; do
    case "$1" in
        --bundle) bundle="${2:?--bundle needs a value}"; shift 2 ;;
        *) echo "fixture helper: unknown arg: $1" >&2; exit 2 ;;
    esac
done
[ -n "$bundle" ] || bundle="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$HOME/.warp"
python3 - "$bundle" "$HOME/.warp/apps.json" <<'PY'
import json, os, sys
bundle, registry = sys.argv[1], sys.argv[2]
apps = {}
for app in ("warp-station", "warp-agent", "warp-flow", "warp-notes", "warp-pomodoro", "warp-snapit", "warp-scribe"):
    for candidate in (
        os.path.join(bundle, app),
        os.path.join(bundle, "bin", app),
        os.path.join(bundle, "apps", app, app),
        os.path.join(bundle, app, app),
    ):
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            apps[app] = candidate
            break
if not apps:
    sys.exit("fixture helper: no suite apps found")
with open(registry, "w", encoding="utf-8") as handle:
    json.dump({"schema_version": 1, "apps": dict(sorted(apps.items()))}, handle, indent=2)
    handle.write("\\n")
print("registered", len(apps), "app(s) from", bundle)
PY
"""


class AssembleFixture:
    def __init__(self) -> None:
        self.root = Path(tempfile.mkdtemp(prefix="suite-assemble-"))
        copy_script("scripts/build/suite-assemble.sh", self.root)
        copy_script("scripts/meta/manifest.py", self.root)
        copy_script("scripts/deploy/bundle-install.sh", self.root)
        for rel in (
            "scripts/deploy/bundle-install.ps1",
            "scripts/deploy/bundle-uninstall.ps1",
            "scripts/deploy/install.cmd",
            "scripts/deploy/uninstall.cmd",
            "scripts/deploy/README-windows.txt",
        ):
            dest = self.root / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / rel, dest)
        write(
            self.root / "suite.toml",
            '[suite]\nversion = "0.9.0"\n\n[kits]\ntag = "kits-v0.0.1"\n\n'
            '[apps.warp-notes]\nrepo = "example/warp-notes"\ntag = "v1.1.0"\n\n'
            '[apps.warp-pomodoro]\nrepo = "example/warp-pomodoro"\ntag = "v1.0.0"\n',
        )
        self.artifacts = self.root / "artifacts"
        self.out = self.root / "out"
        self.helper = self.artifacts / "helper"
        write(self.helper / "warp-suite", FAKE_HELPER, 0o755)
        write(self.helper / "warp-suite.exe", "MZ fixture helper\n")
        new_files = {
            "bin/warp-notes": ("#!/bin/sh\necho new\n", 0o755),
            "bin/warp-notes-cli": ("#!/bin/sh\necho new-cli\n", 0o755),
            "applications/warp-notes.desktop": (
                "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-notes\n",
                0o644,
            ),
            "icons/hicolor/16x16/apps/new.png": ("newpng", 0o644),
            "share/fixture/fcitx5/libfixture.so": ("library", 0o644),
            "share/fixture/fcitx5/fixture.conf": ("conf", 0o644),
            "share/fixture/LICENSE": ("MIT licence\n", 0o644),
            "share/fixture/NOTICE": ("MIT notice\n", 0o644),
        }
        old_files = {
            "bin/warp-pomodoro": ("#!/bin/sh\necho old\n", 0o755),
            "applications/warp-pomodoro.desktop": (
                "[Desktop Entry]\nExec=__WARP_SUITE_BIN__/warp-pomodoro\n",
                0o644,
            ),
            "icons/hicolor/16x16/apps/old.png": ("oldpng", 0o644),
        }
        add_tar(
            self.artifacts / "warp-notes/warp-notes-1.1.0-linux.tar.gz",
            "warp-notes-1.1.0-linux",
            new_files,
        )
        add_tar(
            self.artifacts / "warp-pomodoro/warp-pomodoro-1.0.0-linux.tar.gz",
            "warp-pomodoro-1.0.0-linux",
            old_files,
        )
        add_zip(
            self.artifacts / "warp-pomodoro/warp-pomodoro-1.0.0-windows-x64.zip",
            {"warp-pomodoro.exe": "exe"},
        )

    def assemble(self, *extra: str) -> subprocess.CompletedProcess[str]:
        return run(
            [
                "bash",
                str(self.root / "scripts/build/suite-assemble.sh"),
                "--version",
                "0.9.0",
                "--artifacts",
                str(self.artifacts),
                "--out",
                str(self.out),
                *extra,
            ],
            self.root,
        )

    def linux(self) -> Path:
        return self.out / "linux/warp-suite-0.9.0-linux"


class AssembleTest(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture = AssembleFixture()
        self.addCleanup(shutil.rmtree, self.fixture.root, ignore_errors=True)

    def test_merges_share_payloads_and_keeps_existing_layout(self) -> None:
        result = self.fixture.assemble()
        self.assertEqual(result.returncode, 0, result.stderr)
        linux = self.fixture.linux()

        # Existing artifacts keep their bin/applications/icons layout.
        self.assertTrue((linux / "bin/warp-pomodoro").is_file())
        self.assertTrue((linux / "bin/warp-notes").is_file())
        self.assertTrue((linux / "bin/warp-notes-cli").is_file())
        self.assertTrue((linux / "bin/warp-suite").is_file())
        self.assertTrue(os.access(linux / "bin/warp-suite", os.X_OK))
        self.assertTrue((linux / "applications/warp-notes.desktop").is_file())
        self.assertTrue((linux / "applications/warp-pomodoro.desktop").is_file())
        self.assertTrue((linux / "icons/hicolor/16x16/apps/new.png").is_file())
        self.assertTrue((linux / "icons/hicolor/16x16/apps/old.png").is_file())

        # The new app's share/ subtree, including its licence, is merged in.
        self.assertEqual(
            (linux / "share/fixture/fcitx5/libfixture.so").read_text(),
            "library",
        )
        self.assertEqual((linux / "share/fixture/fcitx5/fixture.conf").read_text(), "conf")
        self.assertEqual((linux / "share/fixture/LICENSE").read_text(), "MIT licence\n")
        self.assertEqual((linux / "share/fixture/NOTICE").read_text(), "MIT notice\n")

        # Combined REVISIONS semantics are unchanged.
        self.assertEqual(
            (linux / "REVISIONS.txt").read_text().splitlines(),
            [
                "suite 0.9.0 commit unknown channel dev",
                "kits kits-v0.0.1",
                "app warp-notes v1.1.0",
                "app warp-pomodoro v1.0.0",
            ],
        )
        self.assertTrue(os.access(linux / "bundle-install.sh", os.X_OK))
        self.assertTrue((self.fixture.out / "linux/warp-suite-0.9.0-linux.tar.gz").is_file())
        sums = (self.fixture.out / "SHA256SUMS").read_text()
        self.assertIn("linux/warp-suite-0.9.0-linux.tar.gz", sums)
        self.assertIn("windows/warp-suite-0.9.0-windows-x64.zip", sums)
        check = run(["sha256sum", "-c", "SHA256SUMS"], self.fixture.out)
        self.assertEqual(check.returncode, 0, check.stdout + check.stderr)

        # Windows merge still carries the app zip and the combined revisions.
        windows_zip = self.fixture.out / "windows/warp-suite-0.9.0-windows-x64.zip"
        with zipfile.ZipFile(windows_zip) as archive:
            names = archive.namelist()
            self.assertIn("warp-suite-0.9.0-windows-x64/apps/warp-pomodoro/warp-pomodoro.exe", names)
            self.assertIn("warp-suite-0.9.0-windows-x64/warp-suite.exe", names)
            self.assertIn("warp-suite-0.9.0-windows-x64/REVISIONS.txt", names)

    def test_missing_app_release_asset_fails(self) -> None:
        shutil.rmtree(self.fixture.artifacts / "warp-pomodoro")
        result = self.fixture.assemble()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing downloaded release", result.stderr)

    def test_linux_helper_is_required(self) -> None:
        (self.fixture.artifacts / "helper/warp-suite").unlink()
        result = self.fixture.assemble()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing Linux helper", result.stderr)

    def test_windows_helper_is_required_when_windows_assets_exist(self) -> None:
        (self.fixture.artifacts / "helper/warp-suite.exe").unlink()
        result = self.fixture.assemble()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing Windows helper", result.stderr)

    def test_explicit_helper_paths_are_used(self) -> None:
        moved = self.fixture.root / "custom-helpers"
        moved.mkdir()
        linux_helper = moved / "linux-helper"
        windows_helper = moved / "windows-helper.exe"
        shutil.move(str(self.fixture.artifacts / "helper/warp-suite"), str(linux_helper))
        shutil.move(str(self.fixture.artifacts / "helper/warp-suite.exe"), str(windows_helper))

        result = self.fixture.assemble(
            "--helper-linux",
            str(linux_helper),
            "--helper-windows",
            str(windows_helper),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.fixture.linux() / "bin/warp-suite").is_file())
        windows_zip = self.fixture.out / "windows/warp-suite-0.9.0-windows-x64.zip"
        with zipfile.ZipFile(windows_zip) as archive:
            self.assertIn("warp-suite-0.9.0-windows-x64/warp-suite.exe", archive.namelist())


class InstallerTest(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture = AssembleFixture()
        self.addCleanup(shutil.rmtree, self.fixture.root, ignore_errors=True)
        result = self.fixture.assemble()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.bundle = self.fixture.linux()
        self.home = self.fixture.root / "home"
        self.data_home = self.home / "xdg-data"
        self.data_home.mkdir(parents=True)
        write(self.home / ".warp/scribe/settings.json", '{"schema_version":1}\n')
        write(self.data_home / "fixture/user-note.txt", "keep me\n")
        self.env = os.environ.copy()
        self.env["HOME"] = str(self.home)
        self.env["XDG_DATA_HOME"] = str(self.data_home)
        self.env["XDG_CONFIG_HOME"] = str(self.home / "xdg-config")
        self.env.pop("WARP_SUITE_BIN", None)
        self.env.pop("XDG_BIN_HOME", None)
        self.record = self.data_home / "warp-suite/installed.txt"
        self.registry = self.home / ".warp/apps.json"

    def install(self, *args: str) -> subprocess.CompletedProcess[str]:
        return run(["bash", str(self.bundle / "bundle-install.sh"), *args], self.fixture.root, self.env)

    def test_double_install_records_payload_then_uninstall_is_exact(self) -> None:
        first = self.install()
        self.assertEqual(first.returncode, 0, first.stderr)
        bin_root = self.home / ".local/bin"
        for name in ("warp-notes", "warp-notes-cli", "warp-pomodoro", "warp-suite"):
            path = bin_root / name
            self.assertTrue(path.is_file(), path)
            self.assertTrue(os.access(path, os.X_OK), path)
        desktop = (self.data_home / "applications/warp-notes.desktop").read_text()
        self.assertIn(f"Exec={bin_root}/warp-notes", desktop)
        self.assertTrue((self.data_home / "icons/hicolor/16x16/apps/new.png").is_file())
        payload = self.data_home / "fixture"
        self.assertEqual((payload / "fcitx5/libfixture.so").read_text(), "library")
        self.assertEqual((payload / "fcitx5/fixture.conf").read_text(), "conf")
        self.assertEqual((payload / "LICENSE").read_text(), "MIT licence\n")
        self.assertEqual((payload / "NOTICE").read_text(), "MIT notice\n")

        registry = json.loads(self.registry.read_text())
        self.assertEqual(registry["schema_version"], 1)
        self.assertEqual(
            registry["apps"],
            {
                "warp-notes": str(bin_root / "warp-notes"),
                "warp-pomodoro": str(bin_root / "warp-pomodoro"),
            },
        )

        recorded = self.record.read_text().splitlines()
        self.assertEqual(len(recorded), len(set(recorded)))
        for line in recorded:
            self.assertTrue(Path(line).is_file(), line)
            self.assertTrue(line.startswith(str(self.home)), line)
            self.assertFalse(line.startswith("/usr"), line)
        self.assertIn(str(payload / "LICENSE"), recorded)
        self.assertIn(str(payload / "fcitx5/fixture.conf"), recorded)
        self.assertNotIn(str(self.registry), recorded)
        self.assertEqual(len(recorded), 12)

        hashes_before = tree_hashes(self.home)
        second = self.install()
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(self.record.read_text().splitlines(), recorded)
        self.assertEqual(tree_hashes(self.home), hashes_before)

        uninstall = self.install("--uninstall")
        self.assertEqual(uninstall.returncode, 0, uninstall.stderr)
        for line in recorded:
            self.assertFalse(Path(line).exists(), line)
        self.assertFalse(self.record.exists())
        self.assertFalse((payload / "fcitx5").exists())
        # The unrecorded user file and the ~/.warp data are preserved; the
        # registry is not uninstalled yet.
        self.assertEqual((payload / "user-note.txt").read_text(), "keep me\n")
        self.assertEqual(
            (self.home / ".warp/scribe/settings.json").read_text(), '{"schema_version":1}\n'
        )
        self.assertTrue(self.registry.is_file())
        self.assertEqual(json.loads(self.registry.read_text())["apps"]["warp-notes"], str(bin_root / "warp-notes"))

    def test_uninstall_without_record_is_a_noop(self) -> None:
        result = self.install("--uninstall")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("nothing recorded", result.stdout)

    def test_missing_helper_fails_install_before_recording(self) -> None:
        (self.bundle / "bin/warp-suite").unlink()
        result = self.install()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("bundle has no helper", result.stderr)
        self.assertFalse(self.record.exists())
        self.assertFalse(self.registry.exists())


# ---------------------------------------------------------------------------
# Windows-only checks for build.ps1 (multi-bin staging) and bundle-install.ps1


@unittest.skipUnless(windows_powershell(), "needs Windows PowerShell on Windows")
class WindowsBuildTest(unittest.TestCase):
    """Runs the real build.ps1 staging path with a fake cargo and fake exes."""

    def setUp(self) -> None:
        self.ps = windows_powershell()
        self.root = Path(tempfile.mkdtemp(prefix="suite-build-ps-real-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        copy_script("scripts/build/build.ps1", self.root)
        copy_script("scripts/meta/manifest.py", self.root)
        write(self.root / "version.toml", 'version = "0.1.0"\n')
        write(self.root / "Cargo.toml", "# fixture\n")
        write(
            self.root / "scripts/meta/version.py",
            "import json\n"
            "print(json.dumps({'version': '0.1.0', 'commit': 'abc1234', 'channel': 'dev', 'released': ''}))\n",
        )
        write(
            self.root / "suite.toml",
            '[suite]\nversion = "0.1.0"\n\n[kits]\ntag = "kits-v0.0.1"\n\n'
            '[apps.scribe-demo]\nrepo = "example/scribe-demo"\ntag = "v1.0.0"\n\n'
            '[apps.old-app]\nrepo = "example/old-app"\ntag = "v1.0.0"\n',
        )
        write(
            self.root / "apps/scribe-demo/app.toml",
            '[app]\npackage = "scribe-demo"\ngui_bin = "scribe-demo"\nicon_prefix = "scribedemo"\n',
        )
        write(
            self.root / "apps/old-app/app.toml",
            '[app]\npackage = "old-app"\nicon_prefix = "oldapp"\n',
        )
        write(
            self.root / "apps/scribe-demo/packaging/windows/settings/demo/settings.json",
            '{"seed": true}\n',
        )
        self.target = self.root / ".build/target"
        (self.target / "release").mkdir(parents=True)
        for exe in ("scribe-demo.exe", "scribe-demo-cli.exe", "old-app.exe", "warp-suite.exe"):
            (self.target / "release" / exe).write_bytes(b"MZ fake " + exe.encode())
        metadata = {
            "target_directory": str(self.target),
            "packages": [
                {
                    "name": "scribe-demo",
                    "targets": [
                        {"name": "scribe-demo", "kind": ["bin"]},
                        {"name": "scribe-demo-cli", "kind": ["bin"]},
                    ],
                },
                {"name": "old-app", "targets": [{"name": "old-app", "kind": ["bin"]}]},
            ],
        }
        self.metadata = self.root / "metadata.json"
        write(self.metadata, json.dumps(metadata))
        bin_dir = self.root / "fakebin"
        bin_dir.mkdir()
        write(
            bin_dir / "cargo.cmd",
            '@echo off\r\n'
            'if "%~1"=="metadata" (\r\n'
            '  type "%FAKE_CARGO_METADATA%"\r\n'
            "  exit /b 0\r\n"
            ")\r\n"
            'if "%~1"=="build" exit /b 0\r\n'
            "exit /b 2\r\n",
        )
        self.env = os.environ.copy()
        self.env["PATH"] = f"{bin_dir}{os.pathsep}{self.env['PATH']}"
        self.env["FAKE_CARGO_METADATA"] = str(self.metadata)

    def run_ps1(self, *args: str) -> subprocess.CompletedProcess[str]:
        return run(
            [
                self.ps,
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(self.root / "scripts/build/build.ps1"),
                *args,
            ],
            self.root,
            self.env,
        )

    def test_stages_every_bin_target_and_keeps_existing_apps(self) -> None:
        result = self.run_ps1()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        dist = self.root / "dist/windows"

        stage = dist / "scribe-demo"
        self.assertEqual(
            sorted(p.relative_to(stage).as_posix() for p in stage.rglob("*") if p.is_file()),
            ["scribe-demo-cli.exe", "scribe-demo.exe", "settings/demo/settings.json"],
        )
        with zipfile.ZipFile(dist / "scribe-demo-0.1.0-windows-portable.zip") as archive:
            self.assertEqual(
                sorted(name.replace("\\", "/") for name in archive.namelist()),
                ["scribe-demo-cli.exe", "scribe-demo.exe", "settings/demo/settings.json"],
            )
        self.assertEqual(
            sorted(p.name for p in (dist / "old-app").iterdir()),
            ["old-app.exe"],
        )
        with zipfile.ZipFile(dist / "old-app-0.1.0-windows-portable.zip") as archive:
            self.assertEqual([name.replace("\\", "/") for name in archive.namelist()], ["old-app.exe"])
        revisions = (dist / "REVISIONS.txt").read_text()
        self.assertIn("scribe-demo ", revisions)
        self.assertIn("old-app ", revisions)
        self.assertTrue((dist / "warp-suite.exe").is_file())

    def test_dry_run_lists_every_bin_and_missing_bin_fails(self) -> None:
        dry = self.run_ps1("-DryRun", "-App", "scribe-demo")
        self.assertEqual(dry.returncode, 0, dry.stdout + dry.stderr)
        self.assertIn("+ stage ", dry.stdout)
        self.assertIn("\\release\\scribe-demo.exe ->", dry.stdout)
        self.assertIn("\\release\\scribe-demo-cli.exe ->", dry.stdout)
        self.assertIn("+ cargo build --release -p warp-suite-cli", dry.stdout)
        self.assertIn("\\release\\warp-suite.exe ->", dry.stdout)

        (self.target / "release/scribe-demo-cli.exe").unlink()
        missing = self.run_ps1("-App", "scribe-demo")
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("release exe not found", missing.stdout + missing.stderr)


@unittest.skipUnless(windows_powershell(), "needs Windows PowerShell on Windows")
class WindowsBundleInstallTest(unittest.TestCase):
    def setUp(self) -> None:
        self.ps = windows_powershell()
        self.root = Path(tempfile.mkdtemp(prefix="suite-winbundle-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        self.bundle = self.root / "bundle"
        for name in ("bundle-install.ps1", "bundle-uninstall.ps1"):
            dest = self.bundle / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / "scripts/deploy" / name, dest)
        for app, exe in (
            ("warp-station", "warp-station.exe"),
            ("warp-agent", "warp-agent.exe"),
            ("warp-flow", "warp-flow.exe"),
            ("warp-notes", "warp-notes.exe"),
            ("warp-pomodoro", "warp-pomodoro.exe"),
            ("warp-snapit", "warp-snapit.exe"),
            ("warp-scribe", "warp-scribe.exe"),
        ):
            write(self.bundle / "apps" / app / exe, f"fake {app} gui\n")
        write(self.bundle / "apps/warp-scribe/warp-scribe-cli.exe", "fake scribe cli\n")
        write(self.bundle / "apps/warp-scribe/LICENSE", "MIT fixture\n")
        self.local = self.root / "localappdata"
        self.roaming = self.root / "appdata"
        self.userprofile = self.root / "userprofile"
        write(self.userprofile / ".warp/scribe/settings.json", '{"schema_version":1}\n')
        self.env = os.environ.copy()
        self.env["LOCALAPPDATA"] = str(self.local)
        self.env["APPDATA"] = str(self.roaming)
        self.env["USERPROFILE"] = str(self.userprofile)
        self.prefix = self.local / "Programs/warp-suite"
        self.menu = self.roaming / "Microsoft/Windows/Start Menu/Programs/warp-suite"
        self.record = self.local / "warp-suite/installed.txt"
        self.registry = self.userprofile / ".warp/apps.json"
        self.compile_helper()

    def compile_helper(self) -> None:
        # bundle-install.ps1 executes the bundled helper, so the fixture needs
        # a real Windows executable rather than a text stand-in. Compile a
        # tiny helper with the framework compiler bundled with PowerShell.
        code = r"""
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
class Program {
    static int Main(string[] args) {
        string bundle = null;
        for (int i = 0; i < args.Length - 1; i++) {
            if (args[i] == "--bundle") { bundle = args[i + 1]; }
        }
        if (bundle == null) { bundle = Directory.GetCurrentDirectory(); }
        string[] apps = {
            "warp-station", "warp-agent", "warp-flow", "warp-notes",
            "warp-pomodoro", "warp-snapit", "warp-scribe"
        };
        List<string> entries = new List<string>();
        foreach (string app in apps) {
            string path = Path.Combine(bundle, app, app + ".exe");
            if (File.Exists(path)) {
                string escaped = path.Replace("\\", "\\\\").Replace("\"", "\\\"");
                entries.Add("    \"" + app + "\": \"" + escaped + "\"");
            }
        }
        if (entries.Count == 0) {
            Console.Error.WriteLine("no suite apps found");
            return 1;
        }
        string home = Environment.GetEnvironmentVariable("USERPROFILE");
        string dir = Path.Combine(home, ".warp");
        Directory.CreateDirectory(dir);
        string text = "{\n  \"schema_version\": 1,\n  \"apps\": {\n"
            + String.Join(",\n", entries.ToArray()) + "\n  }\n}\n";
        File.WriteAllText(Path.Combine(dir, "apps.json"), text);
        Console.WriteLine("registered " + entries.Count + " app(s)");
        return 0;
    }
}
"""
        script = (
            "$code = @'\n" + code + "\n'@\n"
            "Add-Type -TypeDefinition $code -OutputType ConsoleApplication "
            "-OutputAssembly $env:WARP_HELPER_OUT"
        )
        env = self.env.copy()
        env["WARP_HELPER_OUT"] = str(self.bundle / "warp-suite.exe")
        result = run(
            [self.ps, "-NoLogo", "-NoProfile", "-Command", script],
            self.root,
            env,
        )
        if result.returncode != 0:
            self.fail(
                "could not compile the fixture helper: "
                f"{result.stdout} {result.stderr}"
            )

    def run_ps1(self, name: str) -> subprocess.CompletedProcess[str]:
        return run(
            [
                self.ps,
                "-NoLogo",
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(self.bundle / name),
            ],
            self.root,
            self.env,
        )

    def shortcut_target(self, link: Path) -> str:
        script = (
            "$shell = New-Object -ComObject WScript.Shell; "
            "$shortcut = $shell.CreateShortcut($env:WARP_TEST_LINK); "
            "[Console]::Out.Write($shortcut.TargetPath)"
        )
        env = self.env.copy()
        env["WARP_TEST_LINK"] = str(link)
        result = run([self.ps, "-NoLogo", "-NoProfile", "-Command", script], self.root, env)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout.strip()

    def test_install_records_both_scribe_exes_and_uninstall_is_exact(self) -> None:
        installed = self.run_ps1("bundle-install.ps1")
        self.assertEqual(installed.returncode, 0, installed.stdout + installed.stderr)
        scribe = self.prefix / "warp-scribe"
        self.assertTrue((scribe / "warp-scribe.exe").is_file())
        self.assertTrue((scribe / "warp-scribe-cli.exe").is_file())
        self.assertTrue((scribe / "LICENSE").is_file())
        self.assertTrue((self.prefix / "warp-suite.exe").is_file())
        self.assertEqual(
            self.shortcut_target(self.menu / "Warp Scribe.lnk"),
            str(scribe / "warp-scribe.exe"),
        )
        recorded = self.record.read_text(encoding="utf-8-sig").splitlines()
        for required in (
            str(scribe / "warp-scribe.exe"),
            str(scribe / "warp-scribe-cli.exe"),
            str(self.prefix / "warp-suite.exe"),
            str(self.menu / "Warp Scribe.lnk"),
        ):
            self.assertIn(required, recorded)
        self.assertIn(str(self.menu / "Warp Flow.lnk"), recorded)
        # 10 copied files (6 single-exe apps, Scribe GUI+CLI+LICENSE, helper)
        # + 7 shortcuts.
        self.assertEqual(len(recorded), 17)
        self.assertEqual(len(recorded), len(set(recorded)))
        self.assertIn("installed 17 files", installed.stdout)
        self.assertIn("7 Start Menu shortcuts", installed.stdout)

        registry = json.loads(self.registry.read_text())
        self.assertEqual(registry["schema_version"], 1)
        for app in (
            "warp-station",
            "warp-agent",
            "warp-flow",
            "warp-notes",
            "warp-pomodoro",
            "warp-snapit",
            "warp-scribe",
        ):
            self.assertEqual(
                registry["apps"][app],
                str(self.prefix / app / f"{app}.exe"),
            )
        self.assertNotIn(str(self.registry), recorded)

        removed = self.run_ps1("bundle-uninstall.ps1")
        self.assertEqual(removed.returncode, 0, removed.stdout + removed.stderr)
        for line in recorded:
            self.assertFalse(Path(line).exists(), line)
        self.assertFalse(self.prefix.exists())
        self.assertFalse(self.menu.exists())
        self.assertFalse(self.record.exists())
        self.assertEqual(
            (self.userprofile / ".warp/scribe/settings.json").read_text(),
            '{"schema_version":1}\n',
        )
        self.assertTrue(self.registry.is_file())


if __name__ == "__main__":
    unittest.main()
