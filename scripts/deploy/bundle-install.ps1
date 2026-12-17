<#
.SYNOPSIS
    Installs the warp-suite Windows bundle for the current user.

.DESCRIPTION
    Copies the bundled apps under %LOCALAPPDATA%\Programs\warp-suite, creates
    a Start Menu folder with one shortcut per GUI app (Warp Station, Warp
    Agent, Warp Flow, Warp Notes, Warp Pomodoro, Warp SnapIt and Warp Scribe),
    and records every path it wrote so bundle-uninstall.ps1 can remove exactly
    those files. Warp Scribe's console client ships beside its GUI as
    warp-scribe-cli.exe and gets no Start Menu shortcut.

    No administrator rights are needed.

.PARAMETER Prefix
    Install the binaries here instead of
    %LOCALAPPDATA%\Programs\warp-suite.
#>
param(
    [string]$Prefix = (Join-Path $env:LOCALAPPDATA 'Programs\warp-suite')
)

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$appsRoot = Join-Path $here 'apps'
$stateDir = Join-Path $env:LOCALAPPDATA 'warp-suite'
$record = Join-Path $stateDir 'installed.txt'
$menuDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\warp-suite'

if (-not (Test-Path $appsRoot)) {
    throw "not a warp-suite bundle (no apps directory): $here"
}

$apps = @(
    @{ Name = 'Warp Station';  Exe = 'warp-station\warp-station.exe' },
    @{ Name = 'Warp Agent';    Exe = 'warp-agent\warp-agent.exe' },
    @{ Name = 'Warp Flow';     Exe = 'warp-flow\warp-flow.exe' },
    @{ Name = 'Warp Notes';    Exe = 'warp-notes\warp-notes.exe' },
    @{ Name = 'Warp Pomodoro'; Exe = 'warp-pomodoro\warp-pomodoro.exe' },
    @{ Name = 'Warp SnapIt';   Exe = 'warp-snapit\warp-snapit.exe' },
    @{ Name = 'Warp Scribe';   Exe = 'warp-scribe\warp-scribe.exe' }
)

New-Item -ItemType Directory -Force -Path $Prefix, $stateDir, $menuDir | Out-Null
Get-ChildItem -Path $appsRoot -Directory | ForEach-Object {
    Copy-Item -Path $_.FullName -Destination $Prefix -Recurse -Force
}

$shell = New-Object -ComObject WScript.Shell
$paths = New-Object System.Collections.Generic.List[string]
$shortcutCount = 0
foreach ($app in $apps) {
    $exe = Join-Path $Prefix $app.Exe
    if (-not (Test-Path $exe)) {
        Write-Warning "missing $($app.Exe); skipping shortcut"
        continue
    }
    $link = Join-Path $menuDir "$($app.Name).lnk"
    $shortcut = $shell.CreateShortcut($link)
    $shortcut.TargetPath = $exe
    $shortcut.WorkingDirectory = Split-Path -Parent $exe
    $shortcut.Description = 'warp-suite'
    $shortcut.Save()
    $paths.Add($link)
    $shortcutCount++
}

Get-ChildItem -Path $Prefix -Recurse -File | ForEach-Object { $paths.Add($_.FullName) }
$paths | Sort-Object -Unique | Set-Content -Path $record -Encoding UTF8

Write-Host "installed $($paths.Count) files under $Prefix ($shortcutCount Start Menu shortcuts)"
Write-Host "Start Menu folder: $menuDir"
Write-Host "Warp Scribe console client: $Prefix\warp-scribe\warp-scribe-cli.exe"
Write-Host "uninstall with bundle-uninstall.ps1 or uninstall.cmd"
