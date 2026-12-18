#Requires -Version 5.1
<#
.SYNOPSIS
    Builds the Windows deliverables for every app under apps\ into dist\windows.

.DESCRIPTION
    The only Windows build path: local runs and the suite-release workflow both
    call this script. It builds the suite helper and stages it at
    dist\windows\warp-suite.exe, then per app builds the package's release
    binaries, stages every bin target (plus any packaging\windows\settings
    seed) under dist\windows\<app>, writes the portable zip, and - when the
    app ships an Inno Setup script - compiles <app>-<version>-setup-x64.exe.

.PARAMETER Version
    Cross-check for the version in version.toml. A mismatch stops the build;
    the file is the source for the artifact and installer version.

.PARAMETER App
    Build only these apps (directory names under apps\). Repeatable.

.PARAMETER NoPackage
    Build and stage, but do not compile installers.

.PARAMETER DryRun
    Print the commands instead of running the build and packaging steps.
#>
param(
    [string]$Version,
    [string[]]$App,
    [switch]$NoPackage,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
$dist = Join-Path $root 'dist\windows'

$versionPy = Join-Path $here '..\meta\version.py'
$manifest = Join-Path $here '..\meta\manifest.py'

# Windows installs Python as `python`, `python3` or the `py` launcher depending
# on how it was set up, so resolve an interpreter that can import tomllib
# (3.11+) instead of assuming `python3`. Everything below runs through it.
$python = $null
foreach ($candidate in @(
        [pscustomobject]@{ Exe = 'python3'; Args = @() },
        [pscustomobject]@{ Exe = 'python'; Args = @() },
        [pscustomobject]@{ Exe = 'py'; Args = @('-3') })) {
    $command = Get-Command $candidate.Exe -ErrorAction SilentlyContinue
    if (-not $command) { continue }
    $probe = @($candidate.Args) + @('-c', 'import tomllib')
    try {
        & $command.Source @probe 2>$null
        $ok = $LASTEXITCODE -eq 0
    } catch {
        $ok = $false
    }
    if ($ok) {
        $python = [pscustomobject]@{ Exe = $command.Source; Args = @($candidate.Args) }
        break
    }
}
if (-not $python) {
    throw 'python 3.11+ is required (version.py, manifest.py) and was not found on PATH'
}

# A native command writing to stderr is a terminating error under
# $ErrorActionPreference = 'Stop' in Windows PowerShell 5.1, which would hide
# the message. Capture stderr as text and report the exit code ourselves.
function Invoke-Python {
    param([string[]]$Arguments)
    $commandArgs = @($python.Args) + @($Arguments)
    $previous = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $lines = @(& $python.Exe @commandArgs 2>&1 | ForEach-Object { "$_" })
        $code = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $previous
    }
    [pscustomobject]@{ Code = $code; Lines = $lines }
}

function Read-VersionFacts {
    $result = Invoke-Python @($versionPy, 'show', '--json')
    if ($result.Code -ne 0) {
        throw "version.py show --json failed (exit $($result.Code)): $($result.Lines -join ' ')"
    }
    try {
        return ($result.Lines -join "`n" | ConvertFrom-Json)
    } catch {
        throw "version.py show --json returned invalid JSON: $($_.Exception.Message)"
    }
}

$facts = Read-VersionFacts
if ($Version -and $Version -ne $facts.version) {
    throw "version mismatch: -Version $Version but version.toml says $($facts.version)"
}
$Version = $facts.version

$env:WARP_SUITE_VERSION = $Version
$env:WARP_SUITE_COMMIT = $facts.commit
$env:WARP_SUITE_CHANNEL = $facts.channel
$env:WARP_SUITE_RELEASED = $facts.released

# The suite is ONE cargo workspace (root Cargo.toml): apps/ subdirectories are
# no longer package roots, and apps/warp-station is not even a crate directory
# (its crates live in crates/). Drive the loop off apps.toml instead, which
# carries the cargo package name per app.
$manifestList = Invoke-Python @($manifest, 'list')
if ($manifestList.Code -ne 0 -or $manifestList.Lines.Count -eq 0) {
    throw "manifest.py list failed (exit $($manifestList.Code)): $($manifestList.Lines -join ' ')"
}
$appNames = @($manifestList.Lines)
if ($App) {
    $appNames = @($appNames | Where-Object { $App -contains $_ })
    if ($appNames.Count -eq 0) { throw "no app matched: $($App -join ', ')" }
}

$sha = 'unknown'
if (Test-Path (Join-Path $root '.git')) {
    try {
        $sha = (& git -C $root rev-parse HEAD 2>$null)
        $dirty = (& git -C $root status --porcelain 2>$null)
        if ($dirty) { $sha = "$sha-dirty" }
    } catch { }
}

New-Item -ItemType Directory -Force -Path $dist | Out-Null
$released = if ($env:WARP_SUITE_RELEASED) { $env:WARP_SUITE_RELEASED } else { 'not released' }
$revisions = @(
    "suite $Version commit $env:WARP_SUITE_COMMIT channel $env:WARP_SUITE_CHANNEL released $released"
)

# The suite helper belongs to every Windows build, even a -App subset: the
# bundle installer and the local installer use it to register apps. Stage it
# at the suite root of dist\windows for the combined bundle and local install.
$helper = Join-Path $dist 'warp-suite.exe'
$helperMeta = & cargo metadata --no-deps --format-version 1 --manifest-path (Join-Path $root 'Cargo.toml') | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or -not $helperMeta) { throw "cargo metadata failed at $root" }
if ($DryRun) {
    Write-Host "+ cargo build --release -p warp-suite-cli (at $root)"
    Write-Host "+ stage $($helperMeta.target_directory)\release\warp-suite.exe -> $helper"
} else {
    Push-Location $root
    try {
        # No --locked here: a linked app build extends the kit-only lockfile.
        & cargo build --release -p warp-suite-cli
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed for warp-suite-cli' }
    } finally {
        Pop-Location
    }
    $helperSource = Join-Path $helperMeta.target_directory 'release\warp-suite.exe'
    if (-not (Test-Path -LiteralPath $helperSource -PathType Leaf)) {
        throw "release exe not found: $helperSource"
    }
    Copy-Item -LiteralPath $helperSource -Destination $helper -Force
    Write-Host "helper: $helper"
}

foreach ($name in $appNames) {
    $dir = Get-Item (Join-Path (Join-Path $root 'apps') $name)
    # The cargo package name; defaults to the app name.
    $package = $null
    $packageResult = Invoke-Python @($manifest, 'get', $name, 'package')
    if ($packageResult.Code -eq 0) { $package = $packageResult.Lines | Select-Object -Last 1 }
    if (-not $package) { $package = $name }
    Write-Host "== $name"

    # Linux-only apps can declare windows_skip = true in app.toml until their
    # Windows slice exists. This never affects the Linux build.
    $skipResult = Invoke-Python @($manifest, 'get', $name, 'windows_skip', '--default', 'false')
    $skipValue = if ($skipResult.Code -eq 0) {
        "$($skipResult.Lines | Select-Object -Last 1)".Trim().ToLowerInvariant()
    } else {
        'false'
    }
    if ($skipValue -eq 'true') {
        Write-Host '   skipped on Windows (windows_skip = true)'
        continue
    }

    $meta = & cargo metadata --no-deps --format-version 1 --manifest-path (Join-Path $root 'Cargo.toml') | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or -not $meta) { throw "cargo metadata failed at $root" }

    $pkg = $meta.packages | Where-Object { $_.name -eq $package } | Select-Object -First 1
    if (-not $pkg) { throw "$name (package $package) is not a workspace member" }
    $bins = @($pkg.targets | Where-Object { $_.kind -contains 'bin' } | ForEach-Object { $_.name })
    if ($bins.Count -eq 0) { throw "$name has no bin target" }
    # Stage every bin target, not just the package-named or first one: a
    # multi-bin app (Warp Scribe: GUI + console client) ships all of them.

    $stage = Join-Path $dist $name
    $zip = Join-Path $dist "$name-$Version-windows-portable.zip"
    $iss = Join-Path $dir.FullName "packaging\windows\$name.iss"
    $hasInstaller = (Test-Path $iss) -and -not $NoPackage

    if ($DryRun) {
        Write-Host "+ cargo build --release -p $package (at $root)"
        foreach ($bin in $bins) {
            Write-Host "+ stage $($meta.target_directory)\release\${bin}.exe -> $stage"
        }
        Write-Host "+ Compress-Archive $stage\* -> $zip"
        if ($hasInstaller) {
            Write-Host "+ iscc /DMyAppVersion=$Version /DMySourceDir=$stage /DMyOutputDir=$dist $iss"
        }
        $revisions += "$name $sha"
        continue
    }

    Push-Location $root
    try {
        # No --locked here: a linked app build extends the kit-only lockfile.
        & cargo build --release -p $package
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $package" }
    } finally {
        Pop-Location
    }

    $exes = @()
    foreach ($bin in $bins) {
        $exe = Join-Path $meta.target_directory "release\${bin}.exe"
        if (-not (Test-Path $exe)) { throw "release exe not found: $exe" }
        $exes += $exe
    }

    New-Item -ItemType Directory -Force -Path $stage | Out-Null
    Get-ChildItem $stage -Force | Remove-Item -Recurse -Force
    foreach ($exe in $exes) {
        Copy-Item $exe $stage
    }
    $extra = Join-Path $dir.FullName 'packaging\windows\settings'
    if (Test-Path $extra) { Copy-Item $extra $stage -Recurse }
    # Preserve licence/provenance notices beside the executables. Apps that
    # carry notices at their repository root get them staged generically;
    # Warp Scribe's notices are required, never silently optional.
    foreach ($notice in @('LICENSE', 'NOTICE')) {
        $noticePath = Join-Path $dir.FullName $notice
        if (Test-Path -LiteralPath $noticePath -PathType Leaf) {
            Copy-Item -LiteralPath $noticePath -Destination $stage
        } elseif ($name -eq 'warp-scribe') {
            throw "required notice missing for ${name}: $noticePath"
        }
    }
    # if ($name -eq 'warp-scribe') {
    #     foreach ($payload in @(
    #             @{ Source = 'packaging\windows\warp-scribe.ico'; Name = 'warp-scribe.ico' },
    #             @{ Source = 'packaging\windows\README.txt'; Name = 'README.txt' }
    #         )) {
    #         $payloadPath = Join-Path $dir.FullName $payload.Source
    #         if (-not (Test-Path -LiteralPath $payloadPath -PathType Leaf)) {
    #             throw "required Windows payload missing for ${name}: $payloadPath"
    #         }
    #         Copy-Item -LiteralPath $payloadPath -Destination (Join-Path $stage $payload.Name)
    #     }
    # }

    Remove-Item $zip -ErrorAction SilentlyContinue
    Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
    Write-Host "portable: $zip"

    if ($hasInstaller) {
        if (-not (Get-Command iscc -ErrorAction SilentlyContinue)) {
            throw 'iscc not found - install Inno Setup 6 or pass -NoPackage'
        }
        & iscc "/DMyAppVersion=$Version" "/DMySourceDir=$stage" "/DMyOutputDir=$dist" $iss
        if ($LASTEXITCODE -ne 0) { throw "iscc failed with exit code $LASTEXITCODE" }
    }

    $revisions += "$name $sha"
}

if (-not $DryRun) {
    $revisions | Set-Content (Join-Path $dist 'REVISIONS.txt')
    Write-Host "staged in $dist"
}
