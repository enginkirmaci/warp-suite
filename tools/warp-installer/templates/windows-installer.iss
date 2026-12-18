; Shared Inno Setup shell for warp-suite apps.
;
; The warp-suite engine fills @APP_KEY@, @APP_GUID@, @DISPLAY_NAME@, @GUI_EXE@,
; @ICON_FILE@ and @EXTRA_CODE@, then invokes iscc with MyAppVersion,
; MySourceDir and MyOutputDir. Do not copy this file into an app repository;
; app-specific installer values live in app.toml (windows_app_id and optional
; windows_installer_code).

[Setup]
AppId={{@APP_GUID@}
AppName=@DISPLAY_NAME@
AppVersion={#MyAppVersion}
AppPublisher=Engin Kirmaci
DefaultDirName={localappdata}\Programs\@DISPLAY_NAME@
DefaultGroupName=@DISPLAY_NAME@
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#MyOutputDir}
OutputBaseFilename=@APP_KEY@-{#MyAppVersion}-setup-x64
SetupIconFile=@ICON_FILE@
UninstallDisplayIcon={app}\@GUI_EXE@
Compression=lzma2
SolidCompression=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Install the whole canonical payload (every bin target, settings seeds, extra
; assets and notices), not a hand-maintained subset.
Source: "{#MySourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\@DISPLAY_NAME@\@DISPLAY_NAME@"; Filename: "{app}\@GUI_EXE@"
Name: "{autodesktop}\@DISPLAY_NAME@"; Filename: "{app}\@GUI_EXE@"; Tasks: desktopicon

[Run]
Filename: "{app}\@GUI_EXE@"; Description: "{cm:LaunchProgram,@DISPLAY_NAME@}"; Flags: nowait postinstall skipifsilent

@EXTRA_CODE@
