# Autbot Engine - setup check for Windows.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1           check only
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Build    check, then build after you confirm
#
# This script never downloads or installs a tool. When something is missing it
# prints the exact command or web page you need and stops. With -Build it asks
# for confirmation, runs "cargo build --release" (cargo fetches the Rust crates
# listed in Cargo.lock from crates.io on the first build) and copies the result
# to autbot.exe next to play.bat.

param(
    [switch]$Build,
    [switch]$Yes
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

$script:missing = 0

function Write-Ok($text)   { Write-Host "  [ok]      $text" -ForegroundColor Green }
function Write-Miss($text) { Write-Host "  [missing] $text" -ForegroundColor Red; $script:missing++ }
function Write-Note($text) { Write-Host "            $text" }

function Find-Tool($name) {
    $cmd = Get-Command $name -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $inCargo = Join-Path $env:USERPROFILE ".cargo\bin\$name.exe"
    if (Test-Path $inCargo) { return $inCargo }
    return $null
}

Write-Host ""
Write-Host "Autbot Engine setup check" -ForegroundColor Cyan
Write-Host "folder: $root"
Write-Host ""

# ---------------------------------------------------------------- prebuilt exe
Write-Host "1. Prebuilt engine"
$exe = Join-Path $root 'autbot.exe'
if (Test-Path $exe) {
    Write-Ok "autbot.exe is present. You can play now: double-click "Play Autbot.bat"."
    Write-Note "The steps below matter only if you want to build from source."
} else {
    Write-Note "autbot.exe is not in this folder. Either download a release build and"
    Write-Note "put autbot.exe here, or build it from source (steps 2 to 4)."
}
Write-Host ""

# ---------------------------------------------------------------- rust
Write-Host "2. Rust toolchain (rustup, cargo, rustc)"
$cargo = Find-Tool 'cargo'
$rustc = Find-Tool 'rustc'
$rustup = Find-Tool 'rustup'
if ($cargo -and $rustc) {
    $ver = (& $rustc --version) 2>$null
    Write-Ok "$ver"
    $m = [regex]::Match("$ver", 'rustc (\d+)\.(\d+)')
    if ($m.Success) {
        $major = [int]$m.Groups[1].Value
        $minor = [int]$m.Groups[2].Value
        if ($major -eq 1 -and $minor -lt 88) {
            Write-Miss "Rust 1.88 or newer is needed. Update with:  rustup update stable"
        }
    }
    $hostLine = (& $rustc -vV | Select-String '^host:').ToString()
    if ($hostLine -match 'windows-msvc') {
        Write-Ok "$hostLine"
    } else {
        Write-Miss "$hostLine  (the MSVC host is the supported one on Windows)"
        Write-Note "Switch with:  rustup default stable-x86_64-pc-windows-msvc"
    }
} else {
    Write-Miss "Rust is not installed (cargo / rustc not found)."
    Write-Note "Install rustup, then open a new terminal and run this script again:"
    Write-Note "    winget install --id Rustlang.Rustup -e"
    Write-Note "or download rustup-init.exe from https://rustup.rs and run it."
    Write-Note "Accept the default: stable toolchain, host x86_64-pc-windows-msvc."
}
Write-Host ""

# ---------------------------------------------------------------- msvc
Write-Host "3. Microsoft C++ build tools (linker and Windows SDK)"
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vcPath = $null
if (Test-Path $vswhere) {
    $vcPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
}
if ($vcPath) {
    Write-Ok "C++ build tools found: $vcPath"
} else {
    Write-Miss "Visual Studio C++ build tools were not found."
    Write-Note "Install 'Build Tools for Visual Studio' with the workload"
    Write-Note "'Desktop development with C++' (MSVC x64/x86 build tools + Windows SDK):"
    Write-Note "    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override `"--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive`""
    Write-Note "or download it from https://visualstudio.microsoft.com/visual-cpp-build-tools/"
    Write-Note "and tick 'Desktop development with C++' in the installer."
}
Write-Host ""

# ---------------------------------------------------------------- gpu
Write-Host "4. Graphics card"
try {
    $gpus = Get-CimInstance Win32_VideoController | Where-Object { $_.Name }
    foreach ($g in $gpus) {
        Write-Ok ("{0}  (driver {1})" -f $g.Name, $g.DriverVersion)
    }
    Write-Note "The engine needs a DirectX 12 or Vulkan capable GPU with current drivers."
    Write-Note "See docs\TROUBLESHOOTING.md if the window stays black or does not open."
} catch {
    Write-Note "Could not query the graphics card. This does not block the build."
}
Write-Host ""

# ---------------------------------------------------------------- result
if ($script:missing -gt 0) {
    Write-Host "$($script:missing) item(s) need attention. Nothing was installed or changed." -ForegroundColor Yellow
    Write-Host "Follow the instructions above, open a new terminal, and run this script again."
    exit 1
}

Write-Host "Everything needed to build from source is present." -ForegroundColor Green

if (-not $Build) {
    Write-Host ""
    Write-Host "To build now, run:"
    Write-Host "    powershell -ExecutionPolicy Bypass -File install.ps1 -Build"
    Write-Host "or by hand:"
    Write-Host "    cargo build --release"
    Write-Host "    copy target\release\autbot.exe autbot.exe"
    exit 0
}

Write-Host ""
Write-Host "Build step: 'cargo build --release' in $root"
Write-Host "On the first run cargo downloads the Rust crates listed in Cargo.lock from crates.io"
Write-Host "(about 300 packages) and compiles them. Expect a few minutes and roughly 1 GB in target\."
if (-not $Yes) {
    $answer = Read-Host "Continue? (y/N)"
    if ($answer -notmatch '^(y|yes)$') {
        Write-Host "Cancelled. Nothing was built."
        exit 0
    }
}

& $cargo build --release
if ($LASTEXITCODE -ne 0) {
    Write-Host "Build failed. See docs\BUILDING.md and docs\TROUBLESHOOTING.md." -ForegroundColor Red
    exit $LASTEXITCODE
}

$built = Join-Path $root 'target\release\autbot.exe'
Copy-Item $built $exe -Force
Write-Host ""
Write-Host "Built $built" -ForegroundColor Green
Write-Host "Copied to $exe"
Write-Host "Double-click play.bat to play."
