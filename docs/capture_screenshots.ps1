# Regenerates every image in docs\images\ from fixed cameras, with one command:
#
#   powershell -ExecutionPolicy Bypass -File docs\capture_screenshots.ps1
#
# It starts its own headless engine on a private port, takes each shot through
# the JSON-RPC API, converts it to JPEG (or keeps PNG), and stops the engine it
# started. It never talks to an engine it did not start: if the port is already
# in use the script refuses to run.
#
# Options
#   -Exe path        engine binary (default: target\release\autbot.exe, else autbot.exe)
#   -Port 7790       private port for the capture engine
#   -Preset high     quality preset for all shots that do not name their own
#   -Width / -Height image size (default 1920 x 1080)
#   -Format jpg|png  jpg (default, quality 90, about 0.4 to 1 MB each) or lossless png (3 to 5 MB each)
#   -Quality 90      JPEG quality
#   -Only name,...   capture only the named shots
#   -List            print the shot list and exit
#
# UPDATE-AFTER-MERGE: the shot list below uses flat-world coordinates (x, z,
# height above ground, yaw, pitch) and the methods load_scene, set_settings,
# query_terrain, set_camera, wait and screenshot. When the planet, lighting,
# vegetation and performance branches are merged, re-check the cameras (the
# default spawn, the meadow at 920,20 and the scene files may have moved), the
# preset names, and that these methods still exist with the same parameters.

param(
    [string]$Exe = '',
    [int]$Port = 7790,
    [string]$Preset = 'high',
    [int]$Width = 1920,
    [int]$Height = 1080,
    [ValidateSet('jpg', 'png')][string]$Format = 'jpg',
    [int]$Quality = 90,
    [string[]]$Only = @(),
    [switch]$List
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$outDir = Join-Path $root 'docs\images'

# ---------------------------------------------------------------- shot list
# name    file name without extension
# scene   scene file to load first ('' = the bare procedural world)
# cam     x, z, height above ground (m), yaw (deg), pitch (deg)
#         height above 2 m flies; 2 m or less stands on the ground in walk mode
# time    time of day in hours
# preset  optional quality preset for this shot
# hud     draw the HUD
# set     optional settings applied for this shot only
$shots = @(
    @{ name = 'hero';          scene = '';                             cam = @(0, 0, 400, 30, -20);     time = 12.0 },
    @{ name = 'forest_floor';  scene = '';                             cam = @(200, 300, 2, 40, 5);     time = 12.0 },
    @{ name = 'golden_hour';   scene = '';                             cam = @(200, 300, 2, 250, 8);    time = 18.6 },
    @{ name = 'meadow';        scene = '';                             cam = @(0, 0, 60, 30, -8);       time = 9.0 },
    @{ name = 'lake';          scene = '';                             cam = @(920, 140, 50, 0, -12);   time = 10.0 },
    @{ name = 'camp';          scene = 'scenes\vertical_slice.json';   cam = @(28, -24, 2, 7, 1);       time = 8.2 },
    @{ name = 'hud';           scene = 'scenes\vertical_slice.json';   cam = @(10, -20, 3, 150, 0);     time = 12.0; hud = $true },
    @{ name = 'village';       scene = 'examples\village_meadow.json'; cam = @(926, 62, 8, -8, -8);     time = 15.0 },
    @{ name = 'gltf_import';   scene = 'examples\gltf_import.json';    cam = @(918, 52, 2, 5, 3);       time = 16.5 },
    @{ name = 'preset_low';    scene = '';                             cam = @(0, 0, 150, 30, -12);     time = 12.0; preset = 'low' },
    @{ name = 'preset_ultra';  scene = '';                             cam = @(0, 0, 150, 30, -12);     time = 12.0; preset = 'ultra' }
)

if ($List) {
    $shots | ForEach-Object { '{0,-14} scene={1,-30} cam={2} time={3}' -f $_.name, $_.scene, ($_.cam -join ','), $_.time }
    exit 0
}
if ($Only.Count -gt 0) { $shots = @($shots | Where-Object { $Only -contains $_.name }) }
if ($shots.Count -eq 0) { throw 'No shots selected.' }

# ---------------------------------------------------------------- engine
if (-not $Exe) {
    $candidates = @((Join-Path $root 'target\release\autbot.exe'), (Join-Path $root 'autbot.exe'))
    $Exe = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $Exe) { throw 'autbot.exe not found. Build it (cargo build --release) or pass -Exe.' }
}
$Exe = (Resolve-Path $Exe).Path

function Test-Port {
    $c = New-Object System.Net.Sockets.TcpClient
    try { $c.Connect('127.0.0.1', $Port); return $true } catch { return $false } finally { $c.Close() }
}

function Invoke-Autbot([string]$Method, $Params = @{}) {
    $body = @{ method = $Method; params = $Params } | ConvertTo-Json -Depth 12 -Compress
    $r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/rpc" -Method Post -Body $body -ContentType 'application/json'
    if (-not $r.ok) { throw "$Method failed: $($r.error)" }
    return $r.result
}

function Convert-ToJpeg([string]$Png, [string]$Jpg) {
    Add-Type -AssemblyName System.Drawing
    $img = [System.Drawing.Image]::FromFile($Png)
    try {
        $codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
        $ep = New-Object System.Drawing.Imaging.EncoderParameters(1)
        $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]$Quality)
        $img.Save($Jpg, $codec, $ep)
    } finally { $img.Dispose() }
}

if (Test-Port) { throw "Port $Port is already in use. Pass a free -Port; this script only uses an engine it starts itself." }

New-Item -ItemType Directory -Force $outDir | Out-Null
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("autbot_docshots_" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force $tmp | Out-Null

Write-Host "starting $Exe headless on port $Port ($Width x $Height, preset $Preset)"
$proc = Start-Process -FilePath $Exe -ArgumentList @('headless', '--port', $Port, '--size', "${Width}x${Height}") -WorkingDirectory $root -WindowStyle Hidden -PassThru
try {
    $ready = $false
    for ($i = 0; $i -lt 240; $i++) {
        if ($proc.HasExited) { throw "The engine exited during start-up (exit code $($proc.ExitCode)). Run '$Exe headless --port $Port' by hand to see why." }
        if (Test-Port) { $ready = $true; break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $ready) { throw 'The engine did not start within 60 seconds.' }
    $gpu = (Invoke-Autbot 'get_state').gpu
    Write-Host "engine ready on $gpu"

    $emptyScene = @{ entities = @(); terrain_edits = @(); scripts = @() }
    $currentScene = $null
    foreach ($s in $shots) {
        # A scene's settings replace the preset, so the order is: scene, then preset, then per-shot settings.
        if ($s.scene -ne $currentScene) {
            if ($s.scene) { Invoke-Autbot 'load_scene' @{ path = (Join-Path $root $s.scene) } | Out-Null }
            else { Invoke-Autbot 'load_scene' @{ scene = $emptyScene } | Out-Null }
            $currentScene = $s.scene
        }
        $settings = @{ preset = $Preset; time_of_day = [double]$s.time; time_scale = 0 }
        if ($s.preset) { $settings.preset = $s.preset }
        if ($s.set) { foreach ($k in $s.set.Keys) { $settings[$k] = $s.set[$k] } }
        Invoke-Autbot 'set_settings' $settings | Out-Null

        $x = [double]$s.cam[0]; $z = [double]$s.cam[1]; $h = [double]$s.cam[2]
        $ground = (Invoke-Autbot 'query_terrain' @{ x = $x; z = $z })[0].height
        $mode = 'walk'; if ($h -gt 2) { $mode = 'fly' }
        Invoke-Autbot 'set_camera' @{ x = $x; y = ($ground + $h); z = $z; yaw = [double]$s.cam[3]; pitch = [double]$s.cam[4]; mode = $mode } | Out-Null
        # Let the player settle on the ground and the eye adaptation catch up.
        Invoke-Autbot 'wait' @{ seconds = 3 } | Out-Null

        $png = Join-Path $tmp ($s.name + '.png')
        Invoke-Autbot 'screenshot' @{ width = $Width; height = $Height; path = $png; hud = [bool]$s.hud; settle_seconds = 120 } | Out-Null
        if ($Format -eq 'jpg') {
            $dest = Join-Path $outDir ($s.name + '.jpg')
            Convert-ToJpeg $png $dest
        } else {
            $dest = Join-Path $outDir ($s.name + '.png')
            Copy-Item $png $dest -Force
        }
        Write-Host ("  {0,-14} {1,6:N0} KB  {2}" -f $s.name, ((Get-Item $dest).Length / 1KB), $dest)
    }
    try { Invoke-Autbot 'command' @{ line = 'quit' } | Out-Null } catch { }
    $proc.WaitForExit(5000) | Out-Null
} finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
Write-Host "done: $($shots.Count) image(s) in $outDir"
