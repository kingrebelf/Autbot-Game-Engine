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
# Cameras are given in the home planet's site frame (x east, z south of the
# spawn site, in metres) or as body + latitude/longitude + altitude. They were
# chosen for the default star system with seed 1337 and planet_radius 320000;
# with another seed or radius the same numbers show different terrain.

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
# scene   scene file to load first ('' = the bare default star system)
# cam     x, z, height above ground (m), yaw (deg), pitch (deg), in the site frame of the
#         home planet Terra. Height above 2 m flies; 2 m or less stands on the ground
#         in walk mode.
# orbit   instead of cam: body, latitude, longitude, altitude above ground (m), yaw, pitch
# time    time of day at the home site, in hours
# preset  optional quality preset for this shot
# hud     draw the HUD
# set     optional settings applied for this shot only
$shots = @(
    @{ name = 'hero';           scene = 'scenes\showcase.json';       cam = @(0, 0, 250, 320, -8);              time = 9.0;  set = @{ weather = 'fair' } },
    @{ name = 'forest_floor';   scene = '';                             cam = @(-150, 120, 1.7, 220, 4);        time = 11.0; set = @{ weather = 'fair' } },
    @{ name = 'golden_hour';    scene = '';                             cam = @(1484, 2825, 2, 245, 8);       time = 17.0 },
    @{ name = 'meadow';         scene = '';                             cam = @(2972, -1355, 2, 180, -5);     time = 10.0; set = @{ weather = 'fair' } },
    @{ name = 'aerial';         scene = '';                             cam = @(0, 0, 700, 230, -18);         time = 12.0; set = @{ weather = 'fair' } },
    @{ name = 'low_orbit';      scene = 'scenes\showcase.json';       cam = @(0, 0, 60000, 60, -20);          time = 10.0; set = @{ weather = 'fair' } },
    @{ name = 'globe';          scene = '';                             orbit = @('Terra', 15, 200, 430000, 0, -89);            time = 11.0; set = @{ weather = 'fair' } },
    @{ name = 'moon';           scene = '';                             orbit = @('Selene', 10, 290, 20000, 60, -28);           time = 11.0 },
    @{ name = 'desert_planet';  scene = '';                             orbit = @('Rust', 0, 0, 3, 90, 3);                   time = 12.0 },
    @{ name = 'hud';            scene = '';                             cam = @(599, 149, 2, 250, 6);         time = 12.0; hud = $true },
    @{ name = 'preset_low';     scene = '';                             cam = @(0, 0, 300, 230, -12);         time = 12.0; preset = 'low'; set = @{ weather = 'fair' } },
    @{ name = 'preset_extreme'; scene = '';                             cam = @(0, 0, 300, 230, -12);         time = 12.0; preset = 'extreme'; set = @{ weather = 'fair' } },
    @{ name = 'camp';           scene = 'scenes\vertical_slice.json';   cam = @(28, -24, 2, 7, 1);            time = 8.2 },
    @{ name = 'species';        scene = 'scenes\species_lineup.json';   cam = @(-600, -822, 14, 0, 0);        time = 11.0 },
    @{ name = 'village';        scene = 'examples\village_meadow.json'; cam = @(1494, 2887, 12, -8, -10);     time = 15.0 },
    @{ name = 'gltf_import';    scene = 'examples\gltf_import.json';    cam = @(2970, -1323, 2, 5, 3);        time = 10.0 },
    @{ name = 'custom_planet';  scene = 'examples\aqua_planet.json';    orbit = @('Aqua', 10, 20, 450000, 0, -89);           time = 12.0 }
)

if ($List) {
    $shots | ForEach-Object { $at = if ($_.orbit) { 'orbit=' + ($_.orbit -join ',') } else { 'cam=' + ($_.cam -join ',') }; '{0,-15} scene={1,-30} {2} time={3}' -f $_.name, $_.scene, $at, $_.time }
    exit 0
}
# powershell -File passes "a,b" as one string, so split it here
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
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

    # universe = @{} is the built-in star system; it also resets the day counter, so moons are where they were last time.
    $emptyScene = @{ universe = @{}; entities = @(); terrain_edits = @(); scripts = @() }
    $currentScene = $null
    foreach ($s in $shots) {
        # Loading a scene at run time applies its settings, so the order is: scene, then preset, then per-shot settings.
        if ($s.scene -ne $currentScene) {
            if ($s.scene) { Invoke-Autbot 'load_scene' @{ path = (Join-Path $root $s.scene) } | Out-Null }
            else { Invoke-Autbot 'load_scene' @{ scene = $emptyScene } | Out-Null }
            $currentScene = $s.scene
        }
        # The console command takes every preset name; the set_settings tool does not accept "extreme".
        $p = $Preset; if ($s.preset) { $p = $s.preset }
        Invoke-Autbot 'command' @{ line = "preset $p" } | Out-Null
        $settings = @{ time_of_day = [double]$s.time; time_scale = 0 }
        if ($s.set) { foreach ($k in $s.set.Keys) { $settings[$k] = $s.set[$k] } }
        Invoke-Autbot 'set_settings' $settings | Out-Null

        if ($s.orbit) {
            $o = $s.orbit
            $mode = 'fly'; if ([double]$o[3] -le 2) { $mode = 'walk' }
            Invoke-Autbot 'set_camera' @{ body = [string]$o[0]; lat = [double]$o[1]; lon = [double]$o[2]; alt = [double]$o[3]; yaw = [double]$o[4]; pitch = [double]$o[5]; mode = $mode } | Out-Null
        } else {
            $x = [double]$s.cam[0]; $z = [double]$s.cam[1]; $h = [double]$s.cam[2]
            # body is named every time: an earlier shot may have left the player on a moon
            $ground = (Invoke-Autbot 'query_terrain' @{ body = 'Terra'; x = $x; z = $z })[0].height
            $mode = 'walk'; if ($h -gt 2) { $mode = 'fly' }
            Invoke-Autbot 'set_camera' @{ body = 'Terra'; x = $x; y = ($ground + $h); z = $z; yaw = [double]$s.cam[3]; pitch = [double]$s.cam[4]; mode = $mode } | Out-Null
        }
        # Let the player settle on the ground, and the automatic exposure and temporal anti-aliasing catch up.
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
        Write-Host ("  {0,-15} {1,6:N0} KB  {2}" -f $s.name, ((Get-Item $dest).Length / 1KB), $dest)
    }
    try { Invoke-Autbot 'command' @{ line = 'quit' } | Out-Null } catch { }
    $proc.WaitForExit(5000) | Out-Null
} finally {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
Write-Host "done: $($shots.Count) image(s) in $outDir"
