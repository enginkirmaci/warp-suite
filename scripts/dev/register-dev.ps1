#Requires -Version 5.1
<#
.SYNOPSIS
    Builds the warp-suite helper and registers the shared build target's suite
    apps.

.DESCRIPTION
    Builds `warp-suite-cli` with cargo and runs `warp-suite register --bundle`
    on the flat target directory (.build\target\debug, or .build\target\release
    with -Release), so the apps launch the binaries you just built. Build the
    apps first (for example `cargo build -p warp-agent`); this only builds the
    helper and registers whatever suite apps are already in the target
    directory. CARGO_TARGET_DIR overrides .build\target.

.PARAMETER Release
    Build and register the release profile instead of debug.

.PARAMETER DryRun
    Print the commands instead of running them.
#>
param(
    [switch]$Release,
    [switch]$DryRun
)
$ErrorActionPreference = 'Stop'

$here = $PSScriptRoot
$root = Split-Path -Parent (Split-Path -Parent $here)
$profile = if ($Release) { 'release' } else { 'debug' }
$targetDir = if ($env:CARGO_TARGET_DIR) {
    if ([System.IO.Path]::IsPathRooted($env:CARGO_TARGET_DIR)) {
        $env:CARGO_TARGET_DIR
    } else {
        Join-Path $root $env:CARGO_TARGET_DIR
    }
} else {
    Join-Path $root '.build\target'
}
$profileDir = Join-Path $targetDir $profile
$helper = Join-Path $profileDir 'warp-suite.exe'
$cargoArgs = @('build')
if ($Release) { $cargoArgs += '--release' }
$cargoArgs += @('-p', 'warp-suite-cli')

if ($DryRun) {
    Write-Host "+ cargo $($cargoArgs -join ' ') (at $root)"
    Write-Host "+ $helper register --bundle $profileDir"
    exit 0
}

Push-Location $root
try {
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed for warp-suite-cli' }
} finally {
    Pop-Location
}
if (-not (Test-Path -LiteralPath $helper -PathType Leaf)) {
    throw "helper not found: $helper"
}

$previous = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
try {
    $lines = @(& $helper register --bundle $profileDir 2>&1 | ForEach-Object { "$_" })
    $code = $LASTEXITCODE
} finally {
    $ErrorActionPreference = $previous
}
if ($code -ne 0) {
    throw "warp-suite register failed (exit $code): $($lines -join ' ')"
}
Write-Host ($lines -join "`n")
