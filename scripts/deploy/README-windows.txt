warp-suite for Windows
======================

This bundle contains seven warp-suite desktop apps:

  apps\warp-station\warp-station.exe
  apps\warp-agent\warp-agent.exe
  apps\warp-flow\warp-flow.exe
  apps\warp-notes\warp-notes.exe
  apps\warp-pomodoro\warp-pomodoro.exe
  apps\warp-snapit\warp-snapit.exe
  apps\warp-scribe\warp-scribe.exe       GUI app: tray, overlay, main window

Warp Scribe also ships its console client next to the GUI:

  apps\warp-scribe\warp-scribe-cli.exe   console client (no Start Menu shortcut)

The bundle root carries the warp-suite helper:

  warp-suite.exe      registers where the suite apps live

The apps find each other through the app registry
%USERPROFILE%\.warp\apps.json. The helper is the only writer of that file.

Install
-------

Double-click install.cmd. It installs for the current user under

  %LOCALAPPDATA%\Programs\warp-suite

and adds a "warp-suite" folder to the Start Menu with one shortcut per GUI
app, including Warp Scribe (which uses warp-scribe.exe, not the CLI). It also
installs warp-suite.exe in that folder and runs
`warp-suite.exe register --bundle <folder>` so every installed app is in
%USERPROFILE%\.warp\apps.json. No administrator rights are needed.

Warp Scribe creates its own settings and history under
%USERPROFILE%\.warp\scribe on first run. It never imports old omarchy-scribe
data. The fcitx5 addon and Hyprland Right Alt snippet are Linux-only and are
not in this Windows bundle.

Portable use
------------

You can also run the .exe files directly from the extracted folder without
installing anything. Keep each app in its own folder; Warp SnapIt expects its
settings\snapit folder next to warp-snapit.exe. Warp Scribe's GUI and console
client sit together in apps\warp-scribe, so for example:

  apps\warp-scribe\warp-scribe.exe
  apps\warp-scribe\warp-scribe-cli.exe --version
  apps\warp-scribe\warp-scribe-cli.exe doctor

Keep warp-suite.exe at the extracted folder's root beside apps\. When an app
needs to launch a sibling it asks that bundled helper to ensure the registry,
or run

  warp-suite.exe register --bundle <extracted folder>

yourself; the registry then points at the portable copies. Without the helper
the apps cannot create or repair their registry entries, so sibling launches
only work while an existing entry is valid.

Uninstall
---------

Double-click uninstall.cmd. It removes exactly the files the installer wrote.
User data under %USERPROFILE%\.warp is left alone, including the app registry
%USERPROFILE%\.warp\apps.json; the next install or helper run updates it.

Unsigned builds
---------------

Unless a release notes otherwise, the executables are not code-signed and
Windows SmartScreen may warn when you first run them.

Requirements
------------

Windows 10 or 11, x64 for the existing suite apps. Warp Scribe's Windows slice
targets Windows 11 x64; ARM64 is not supported.
