<#
.SYNOPSIS
Builds Aladdin's Windows installer, Aladdin-Setup-<version>.exe.

.DESCRIPTION
1. Compiles the release tools: aladdin and bevy_mcp.
2. Stages the engine source (without .git, build folders or Bevy's example
   assets) and the tools.
3. Compiles the installer with Inno Setup, installing Inno Setup with winget
   first if it is missing.

Run from anywhere:
    powershell -ExecutionPolicy Bypass -File installer\build.ps1

.PARAMETER OutputDir
Where the installer is written. Defaults to installer\out.
#>
param(
    [string]$OutputDir = (Join-Path $PSScriptRoot 'out')
)

$ErrorActionPreference = 'Stop'
$engine = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$staging = Join-Path $PSScriptRoot 'staging'
$release = Join-Path $engine 'target\release'

# As many compile jobs as the free memory holds (2 GB each, 2 GB kept back).
$freeGB = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
$jobs = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, [Math]::Floor(($freeGB - 2) / 2)))

Write-Host "Compiling the tools with $jobs jobs ($([Math]::Round($freeGB, 1)) GB free)..."
Push-Location $engine
try {
    cargo build --release --jobs $jobs -p aladdin -p bevy_mcp
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$tools = 'aladdin.exe', 'bevy_mcp.exe'
Write-Host 'Staging the engine source...'
if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
New-Item -ItemType Directory -Force -Path "$staging\bin" | Out-Null
# Directory names excluded everywhere (.git, any build folder), plus full paths:
# Bevy's example assets, and this script's own output.
robocopy $engine "$staging\engine" /E /XD .git target (Join-Path $engine 'assets') $staging $OutputDir /XF *.bundle /NFL /NDL /NJH /NJS /NP | Out-Null
if ($LASTEXITCODE -ge 8) { throw "copying the engine source failed (robocopy $LASTEXITCODE)" }
foreach ($tool in $tools) { Copy-Item (Join-Path $release $tool) "$staging\bin" }
Copy-Item (Join-Path $PSScriptRoot 'NOTICE.txt') $staging

$version = (Select-String -Path (Join-Path $engine 'tools\aladdin\Cargo.toml') -Pattern '^version = "([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$rustVersion = (& (Join-Path $release 'aladdin.exe') rust-version).Trim()

$candidates = @(
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
)
$iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) {
    Write-Host 'Inno Setup is not installed; installing it with winget...'
    winget install --id JRSoftware.InnoSetup -e
    $iscc = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 was not found after installing it' }
}

Write-Host "Compiling Aladdin $version (games build with Rust $rustVersion)..."
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
& $iscc "/DAppVersion=$version" "/DRustVersion=$rustVersion" "/DStaging=$staging" "/DOutputDir=$OutputDir" (Join-Path $PSScriptRoot 'aladdin.iss')
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)" }

Write-Host "Done: $OutputDir\Aladdin-Setup-$version.exe"
