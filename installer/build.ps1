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

# Every step prints a timestamped header saying what it does and, when it ends,
# how long it took, so the output reads on its own (GitHub keeps it as the
# run's build log). Progress bars are extra and only show in a live terminal.
$script:buildStart = Get-Date
$script:stepStart = $null
$script:stepName = ''
function Note([string]$Text) {
    Write-Host ("  {0:HH:mm:ss}  {1}" -f (Get-Date), $Text)
}
function End-Step {
    if ($script:stepStart) {
        Note ("finished '{0}' in {1:mm\:ss}" -f $script:stepName, ((Get-Date) - $script:stepStart))
    }
}
function Step([int]$Number, [string]$Text, [string]$Why) {
    End-Step
    $script:stepStart = Get-Date
    $script:stepName = $Text
    Write-Progress -Id 0 -Activity 'Building the Aladdin installer' -Status "Step $Number of 4: $Text" `
        -PercentComplete ([int](100 * ($Number - 1) / 4))
    Write-Host ''
    Write-Host ("[{0}/4] {1:HH:mm:ss}  {2}" -f $Number, (Get-Date), $Text) -ForegroundColor Cyan
    if ($Why) { Note $Why }
}

$engine = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$staging = Join-Path $PSScriptRoot 'staging'
$release = Join-Path $engine 'target\release'

# As many compile jobs as the free memory holds (2 GB each, 2 GB kept back).
$freeGB = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
$jobs = [Math]::Max(1, [Math]::Min([Environment]::ProcessorCount, [Math]::Floor(($freeGB - 2) / 2)))
Write-Host "Building the Aladdin installer from $engine"
Note "PowerShell $($PSVersionTable.PSVersion), $([Environment]::ProcessorCount) CPU threads, $([Math]::Round($freeGB, 1)) GB RAM free"
Note "rust: $(& rustc --version)"

Step 1 'Compiling the aladdin and bevy_mcp tools (release)' `
    "cargo prints one 'Compiling <crate>' line per crate; $jobs jobs at once (2 GB of RAM each). A first build takes several minutes."
Push-Location $engine
try {
    cargo build --release --jobs $jobs -p aladdin -p bevy_mcp
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$tools = 'aladdin.exe', 'bevy_mcp.exe'
Step 2 'Copying the engine source into the installer folder' `
    "from $engine to $staging\engine, leaving out .git, build folders and Bevy's example assets"
if (Test-Path $staging) { Remove-Item -Recurse -Force $staging }
New-Item -ItemType Directory -Force -Path "$staging\bin" | Out-Null
# Directory names excluded everywhere (.git, any build folder), plus full paths:
# Bevy's example assets, and this script's own output. /XJ skips symbolic links
# (examples/wasm/assets points at the excluded assets folder).
$copyArgs = @($engine, "$staging\engine", '/E', '/XD', '.git', 'target', (Join-Path $engine 'assets'), $staging, $OutputDir,
    '/XF', '*.bundle', '/XJ', '/NDL', '/NJH', '/NJS', '/NP', '/NC', '/NS', '/R:2', '/W:1')
# A dry run (/L) counts the files first, so the copy can show a progress bar.
Note 'counting the files to copy...'
$total = @(robocopy @copyArgs /L | Where-Object { $_.Trim() }).Count
Note "$total files to copy"
$copied = 0
robocopy @copyArgs | Where-Object { $_.Trim() } | ForEach-Object {
    $copied++
    if ($copied % 25 -eq 0 -or $copied -eq $total) {
        $percent = if ($total) { [Math]::Min(100, [int](100 * $copied / $total)) } else { 0 }
        Write-Progress -Id 1 -ParentId 0 -Activity 'Copying the engine source' `
            -Status "$copied of $total files ($percent%)" -PercentComplete $percent
    }
}
if ($LASTEXITCODE -ge 8) { throw "copying the engine source failed (robocopy $LASTEXITCODE)" }
Write-Progress -Id 1 -Activity 'Copying the engine source' -Completed
Note "copied $copied files"
foreach ($tool in $tools) {
    Copy-Item (Join-Path $release $tool) "$staging\bin"
    Note "copied $tool to $staging\bin"
}
Copy-Item (Join-Path $PSScriptRoot 'NOTICE.txt') $staging

$version = (Select-String -Path (Join-Path $engine 'tools\aladdin\Cargo.toml') -Pattern '^version = "([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$rustVersion = (& (Join-Path $release 'aladdin.exe') rust-version).Trim()
Note "Aladdin version $version; games will build with Rust $rustVersion"

Step 3 'Finding Inno Setup' 'the program that turns the copied files into Aladdin-Setup.exe'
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
Note "using $iscc"

Step 4 "Packing Aladdin $version into the installer" `
    'Inno Setup lists every file it compresses, then the total; compressing the engine source takes a few minutes'
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
& $iscc "/DAppVersion=$version" "/DRustVersion=$rustVersion" "/DStaging=$staging" "/DOutputDir=$OutputDir" (Join-Path $PSScriptRoot 'aladdin.iss')
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed ($LASTEXITCODE)" }

End-Step
Write-Progress -Id 0 -Activity 'Building the Aladdin installer' -Completed
$exe = Get-Item "$OutputDir\Aladdin-Setup-$version.exe"
Note ("installer size: {0:N0} MB" -f ($exe.Length / 1MB))
Note ("whole build took {0:hh\:mm\:ss}" -f ((Get-Date) - $script:buildStart))
Write-Host ''
Write-Host "Done: $OutputDir\Aladdin-Setup-$version.exe" -ForegroundColor Green
