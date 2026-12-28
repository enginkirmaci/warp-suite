warp-suite for Windows
======================

This bundle contains the warp-suite desktop apps:

  apps\warp-station\warp-station.exe
  apps\warp-agent\warp-agent.exe
  apps\warp-flow\warp-flow.exe
  apps\warp-notes\warp-notes.exe
  apps\warp-snapit\warp-snapit.exe
  apps\warp-scribe\warp-scribe.exe       GUI app: tray, overlay, main window

The console companions ship next to their GUI apps (no Start Menu shortcut):

  apps\warp-agent\warp-agent-cli.exe     console client
  apps\warp-flow\warp-flow-cli.exe       console client
  apps\warp-scribe\warp-scribe-cli.exe   console client

The bundle root carries the warp-installer engine:

  warp-installer.exe  owns installation, the app registry and the file record

A `warp-suite.exe` copy is kept beside it only as a compatibility alias for
app releases built before the rename. Use `warp-installer.exe`.

The apps find each other through the app registry
%USERPROFILE%\.warp\apps.json. warp-installer is the only writer of that file.

Install
-------

Double-click install.cmd. It runs the bundled engine:

  warp-installer.exe install --bundle <this folder>

It installs for the current user under

  %LOCALAPPDATA%\Programs\warp-suite

and adds a "warp-suite" folder to the Start Menu with one shortcut per GUI
app, including Warp Scribe (which uses warp-scribe.exe, not the CLI). Pass
--no-shortcut to the install command to skip creating shortcuts. It also
installs warp-installer.exe (and the compatibility `warp-suite.exe`) in that
folder and registers the installed apps in
%USERPROFILE%\.warp\apps.json. The installed file list is kept in
%USERPROFILE%\.warp\bundle-install.json. No administrator rights are needed.

If suite apps or their console clients (`warp-agent-cli.exe`,
`warp-flow-cli.exe`, `warp-scribe-cli.exe`, ...) are running from the files
being replaced or removed, install, update and uninstall list them and ask
before closing them. Answering no stops before anything is changed. Run the
engine with `--yes` to let it close them without asking, which is also
required when it runs without a console.

Warp Scribe creates its own settings and history under
%USERPROFILE%\.warp\scribe on first run. It never imports old omarchy-scribe
data. The fcitx5 addon and Hyprland Right Alt snippet are Linux-only and are
not in this Windows bundle.

Portable use
------------

You can also run the .exe files directly from the extracted folder without
installing anything. Keep each app in its own folder; Warp SnapIt expects its
settings\snapit folder next to warp-snapit.exe. Each app's console client sits
beside its GUI app, so for example (Warp Scribe):

  apps\warp-scribe\warp-scribe.exe
  apps\warp-scribe\warp-scribe-cli.exe --version
  apps\warp-scribe\warp-scribe-cli.exe doctor

Keep warp-installer.exe at the extracted folder's root beside apps\. When an app
needs to launch a sibling it asks that bundled engine to ensure the registry,
or run

  warp-installer.exe register --bundle <extracted folder>

yourself; the registry then points at the portable copies. Without warp-installer
the apps cannot create or repair their registry entries, so sibling launches
only work while an existing entry is valid.

Uninstall
---------

Double-click uninstall.cmd. It runs:

  warp-installer.exe uninstall --bundle

It removes the files and Start Menu shortcuts recorded by the last
install and removes the app-registry entries that point at those installed
copies. User data under %USERPROFILE%\.warp is left alone. If the extracted
folder has been deleted, run the installed helper instead:

  %LOCALAPPDATA%\Programs\warp-suite\warp-installer.exe uninstall --bundle

Windows cannot remove a running executable, so that last form leaves the
installed warp-installer.exe behind; delete it after the command exits.

Team-channel updates are a separate install method: `warp-installer update` uses
the internal channel. Choose one method for a given app; a combined-bundle
app is not treated as channel-managed unless it is adopted.

Unsigned builds
---------------

Unless a release notes otherwise, the executables are not code-signed and
Windows SmartScreen may warn when you first run them.

Requirements
------------

Windows 10 or 11, x64 for the existing suite apps. Warp Scribe's Windows slice
targets Windows 11 x64; ARM64 is not supported.
