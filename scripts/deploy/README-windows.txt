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

Install
-------

Double-click install.cmd. It installs for the current user under

  %LOCALAPPDATA%\Programs\warp-suite

and adds a "warp-suite" folder to the Start Menu with one shortcut per GUI
app, including Warp Scribe (which uses warp-scribe.exe, not the CLI). No
administrator rights are needed.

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

Uninstall
---------

Double-click uninstall.cmd. It removes exactly the files the installer wrote.
User data under %USERPROFILE%\.warp is left alone.

Unsigned builds
---------------

Unless a release notes otherwise, the executables are not code-signed and
Windows SmartScreen may warn when you first run them.

Requirements
------------

Windows 10 or 11, x64 for the existing suite apps. Warp Scribe's Windows slice
targets Windows 11 x64; ARM64 is not supported.
