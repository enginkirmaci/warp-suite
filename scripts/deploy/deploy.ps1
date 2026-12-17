#Requires -Version 5.1
<#
.SYNOPSIS
    Installs or removes the suite's Windows apps.

.DESCRIPTION
    -Local installs a portable copy of what scripts\build\build.ps1 produced
    (%LOCALAPPDATA%\Programs\<app> plus a Start Menu shortcut), installs the
    warp-suite helper at %LOCALAPPDATA%\Programs\warp-suite\warp-suite.exe and
    runs `warp-suite set APP PATH` for each installed app so the registry
    (~/.warp/apps.json) points at the local copies.

    -Release downloads the single warp-suite Windows ZIP and runs its
    bundle-install.ps1.

    -Uninstall removes the recorded portable files and the old Inno
    uninstallers.
#>
param(
    [switch]$Local,
    [string]$Bundle,
    [switch]$Release,
    [string]$Tag = 'latest',
    [string[]]$App,
    [switch]$Uninstall,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
# the GitHub slug releases live under: derived from origin, WARP_SUITE_REPO
# overrides, and the historical default stands in for anything undecidable
if ($env:WARP_SUITE_REPO) {
    $repo = $env:WARP_SUITE_REPO
} else {
    $url = & git -C $root remote get-url origin 2>$null
    $repo = if ($url -match 'github\.com[:/](.+?)(\.git)?$') { $Matches[1] } else { 'enginkirmaci/warp-suite' }
}
$programs = Join-Path $env:LOCALAPPDATA 'Programs'
$helperDir = Join-Path $programs 'warp-suite'
$helperExe = Join-Path $helperDir 'warp-suite.exe'
$stateDir = Join-Path $env:LOCALAPPDATA 'warp-suite'
$record = Join-Path $stateDir 'installed.txt'
$startMenu = [Environment]::GetFolderPath('Programs')

$modes = @(@($Local.IsPresent, [bool]$Bundle, $Release.IsPresent, $Uninstall.IsPresent) |
    Where-Object { $_ })
if ($modes.Count -ne 1) {
    throw 'pick exactly one of -Local, -Bundle <dir>, -Release, -Uninstall'
}

function Record-Path {
    param([string]$Path)
    Add-Content -Path $record -Value $Path
}

function Find-GuiExe {
    param([string]$Directory, [string]$App)
    # The app-named exe is the GUI when an app ships a console client beside
    # it (Warp Scribe: warp-scribe.exe and warp-scribe-cli.exe).
    $named = Join-Path $Directory "$App.exe"
    if (Test-Path -LiteralPath $named -PathType Leaf) { return $named }
    $exes = @(Get-ChildItem -LiteralPath $Directory -Filter *.exe -File |
        Sort-Object Name)
    $gui = $exes | Where-Object { $_.Name -notmatch '-cli\.exe$' } |
        Select-Object -First 1
    if ($gui) { return $gui.FullName }
    if ($exes.Count -gt 0) { return $exes[0].FullName }
    return $null
}

function Install-Portable {
    param([string]$Source)
    $dirs = @()
    if (Test-Path -LiteralPath $Source) {
        $dirs = @(Get-ChildItem -LiteralPath $Source -Directory |
            Where-Object { -not $script:App -or $script:App -contains $_.Name } |
            Sort-Object Name)
    }
    if ($dirs.Count -eq 0) {
        if ($DryRun) {
            Write-Host "+ install $Source -> $programs"
            Write-Host "+ copy $Source\warp-suite.exe -> $helperExe"
            Write-Host "+ $helperExe set <app> <installed exe> (one pair per installed app)"
            return
        }
        throw "no staged app under $Source"
    }
    $sourceHelper = Join-Path $Source 'warp-suite.exe'
    if (-not $DryRun -and -not (Test-Path -LiteralPath $sourceHelper -PathType Leaf)) {
        throw "missing suite helper: $sourceHelper (run scripts\build\build.ps1)"
    }
    if (-not $DryRun) {
        New-Item -ItemType Directory -Force -Path $stateDir, $helperDir | Out-Null
        Copy-Item -LiteralPath $sourceHelper -Destination $helperExe -Force
        Record-Path $helperExe
    }
    if ($DryRun) {
        Write-Host "+ install $Source -> $programs"
        Write-Host "+ copy $sourceHelper -> $helperExe"
    }

    $setArgs = @('set')
    foreach ($d in $dirs) {
        $target = Join-Path $programs $d.Name
        $sourceExe = Find-GuiExe -Directory $d.FullName -App $d.Name
        if (-not $sourceExe) { throw "no exe in $($d.FullName)" }
        $exe = Join-Path $target (Split-Path -Leaf $sourceExe)
        if ($DryRun) {
            Write-Host "+ copy $($d.FullName)\* -> $target"
            Write-Host "+ $helperExe set $($d.Name) $exe"
            continue
        }
        New-Item -ItemType Directory -Force -Path $target | Out-Null
        Copy-Item (Join-Path $d.FullName '*') $target -Recurse -Force
        Get-ChildItem $target -Recurse -File | ForEach-Object { Record-Path $_.FullName }

        if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "no exe in $target" }
        $lnkPath = Join-Path $startMenu "$($d.Name).lnk"
        $shell = New-Object -ComObject WScript.Shell
        $lnk = $shell.CreateShortcut($lnkPath)
        $lnk.TargetPath = $exe
        $lnk.WorkingDirectory = $target
        $lnk.Save()
        Record-Path $lnkPath
        $setArgs += @($d.Name, $exe)
        Write-Host "installed $($d.Name) -> $target"
    }

    if ($DryRun -or $setArgs.Count -le 2) { return }
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $registration = @(& $helperExe @setArgs 2>&1 | ForEach-Object { "$_" })
        $registrationCode = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    if ($registrationCode -ne 0) {
        throw "warp-suite set failed (exit $registrationCode): $($registration -join ' ')"
    }
    Write-Host ($registration -join "`n")
}

function Install-Release {
    $api = "https://api.github.com/repos/$repo/releases"
    $url = if ($Tag -eq 'latest') { "$api/latest" } else { "$api/tags/$Tag" }
    if ($DryRun) { Write-Host "+ download release assets from $url"; return }

    $rel = Invoke-RestMethod -Uri $url -Headers @{ 'User-Agent' = 'warp-suite-deploy' }
    $bundle = @($rel.assets | Where-Object { $_.name -like 'warp-suite-*-windows-x64.zip' }) |
        Select-Object -First 1
    if (-not $bundle) { throw "no combined Windows bundle on $url" }

    $tmp = Join-Path $env:TEMP ("warp-suite-" + [guid]::NewGuid())
    New-Item -ItemType Directory -Force -Path $tmp | Out-Null
    $zip = Join-Path $tmp $bundle.name
    Invoke-WebRequest -Uri $bundle.browser_download_url -OutFile $zip
    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $top = Get-ChildItem $tmp -Directory | Select-Object -First 1
    if (-not $top) { throw "empty suite bundle: $($bundle.name)" }
    $installer = Join-Path $top.FullName 'bundle-install.ps1'
    if (-not (Test-Path $installer)) { throw "no bundle-install.ps1 in $($bundle.name)" }
    & $installer
}

function Uninstall-All {
    if (Test-Path $record) {
        foreach ($path in Get-Content $record) {
            if (-not $path) { continue }
            if ($DryRun) { Write-Host "+ remove $path"; continue }
            if (Test-Path $path) { Remove-Item $path -Recurse -Force }
        }
        if (-not $DryRun) { Remove-Item $record -Force }
    } else {
        Write-Host "nothing recorded in $record"
    }

    $uninstallRoot = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'
    $entries = @()
    if (Test-Path $uninstallRoot) {
        $entries = @(Get-ChildItem $uninstallRoot | ForEach-Object { Get-ItemProperty $_.PSPath } |
            Where-Object { $_.DisplayName -like 'Warp *' -and $_.UninstallString })
    }
    foreach ($entry in $entries) {
        $exe = $entry.UninstallString.Trim('"')
        if ($DryRun) { Write-Host "+ $exe /VERYSILENT"; continue }
        Write-Host "uninstalling $($entry.DisplayName)"
        Start-Process $exe -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
    }
}

if ($Local) {
    $buildArgs = @{}
    if ($script:App) { $buildArgs['App'] = $script:App }
    if ($DryRun) { $buildArgs['DryRun'] = $true }
    & (Join-Path $here '..\build\build.ps1') @buildArgs
    Install-Portable (Join-Path $root 'dist\windows')
} elseif ($Bundle) {
    if (-not (Test-Path $Bundle)) { throw "no such bundle: $Bundle" }
    $installer = Join-Path $Bundle 'bundle-install.ps1'
    if (Test-Path $installer) {
        if ($DryRun) { Write-Host "+ $installer" } else { & $installer }
    } else {
        Install-Portable $Bundle
    }
} elseif ($Release) {
    Install-Release
} else {
    Uninstall-All
}
