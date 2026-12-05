# Example: add a new planet with its own terrain recipe, give it a moon,
# scatter boulders on it and save the result as a scene.
#
# This is the script that produced examples\aqua_planet.json. It uses the
# universe and procgen tools: define_body, query_terrain (by latitude and
# longitude), find_sites, scatter, screenshot (from orbit) and save_scene.
#
# 1. Start the engine:   autbot.exe headless          (or with a window)
# 2. Run:                powershell -ExecutionPolicy Bypass -File examples\define_planet.ps1
#
# Options: -Port 7777   engine port
#          -Out path    where to write the scene (default examples\aqua_planet.json)
#          -Shots dir   also save three screenshots (globe, low orbit, ground) into this folder

param(
    [int]$Port = 7777,
    [string]$Out = '',
    [string]$Shots = ''
)

$ErrorActionPreference = 'Stop'
if (-not $Out) { $Out = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'aqua_planet.json' }

function Invoke-Autbot([string]$Method, $Params = @{}) {
    $body = @{ method = $Method; params = $Params } | ConvertTo-Json -Depth 12 -Compress
    $r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/rpc" -Method Post -Body $body -ContentType 'application/json'
    if (-not $r.ok) { throw "$Method failed: $($r.error)" }
    return $r.result
}

# --- 1. start from the default star system and an empty scene ----------------
# "universe = @{}" means the built-in system: the star Helion, Terra, Selene, Rust.
Invoke-Autbot 'load_scene' @{ scene = @{ universe = @{}; entities = @(); terrain_edits = @(); scripts = @() } } | Out-Null

# --- 2. the terrain recipe ---------------------------------------------------
# Height = base + the layers in order. Heights are metres above the planet's
# datum radius; everything below sea_level is ocean.
#   shelf        broad swells: most of the planet ends up below sea level
#   island_mask  adds no height; it is 0..1 and says where islands may rise
#   peaks        ridged mountains, multiplied by the mask
#   hills, detail  small relief everywhere
$recipe = @{
    base      = -120
    sea_level = 0
    layers    = @(
        @{ name = 'shelf';       noise = 'fbm';     wavelength = 60000; octaves = 4; seed = 7;  amplitude = 260 },
        @{ name = 'island_mask'; noise = 'fbm';     wavelength = 18000; octaves = 3; seed = 11; op = 'mask'; remap = 'smoothstep'; lo = 0.0; hi = 0.45 },
        @{ name = 'peaks';       noise = 'ridged';  wavelength = 5000;  octaves = 6; seed = 23; amplitude = 550; mask = 'island_mask' },
        @{ name = 'hills';       noise = 'erosion'; wavelength = 600;   octaves = 5; seed = 31; amplitude = 35 },
        @{ name = 'detail';      noise = 'fbm';     wavelength = 40;    octaves = 3; seed = 41; amplitude = 1.0 }
    )
}

# --- 3. the planet and its moon ----------------------------------------------
# preset = 'archipelago' supplies the biome rules (forest, tree line, snow);
# the terrain recipe above replaces that preset's terrain.
$aqua = Invoke-Autbot 'define_body' @{
    name = 'Aqua'; kind = 'planet'; parent = 'Helion'
    radius = 150000; surface_gravity = 6.0
    orbit = @{ semi_major_axis = 2.0e10; mean_anomaly = 300 }
    preset = 'archipelago'; terrain = $recipe
    atmosphere = 1.0; seed = 99; spawn = @(10, 20)
}
Invoke-Autbot 'define_body' @{
    name = 'Pebble'; kind = 'moon'; parent = 'Aqua'
    radius = 20000; surface_gravity = 0.8
    orbit = @{ semi_major_axis = 1200000; inclination = 10 }
    preset = 'moon'; atmosphere = 0; seed = 5
} | Out-Null
Write-Host ("defined {0}: radius {1:N0} km, gravity {2} m/s2, sea level {3} m" -f $aqua.name, ($aqua.radius / 1000), $aqua.surface_gravity, $aqua.sea_level_in_effect)

# --- 4. survey the whole planet on a latitude/longitude grid -----------------
$grid = @()
for ($lat = -80; $lat -le 80; $lat += 8) { for ($lon = -180; $lon -lt 180; $lon += 8) { $grid += , @($lat, $lon) } }
$survey = Invoke-Autbot 'query_terrain' @{ body = 'Aqua'; latlon = $grid }
$land = @($survey | Where-Object { -not $_.underwater }).Count
$top = ($survey | Measure-Object -Property height -Maximum).Maximum
Write-Host ("survey: {0} points, {1:P0} land, highest {2:N0} m" -f $survey.Count, ($land / $survey.Count), $top)
$survey | Group-Object biome | Sort-Object Count -Descending | ForEach-Object { Write-Host ("  {0,-18} {1}" -f $_.Name, $_.Count) }

# --- 5. go there, pick a flat site and scatter boulders by rule ---------------
Invoke-Autbot 'command' @{ line = 'goto Aqua' } | Out-Null
$sites = (Invoke-Autbot 'find_sites' @{ radius = 20000; count = 1; max_slope_deg = 6; clear_radius = 20 }).sites
if ($sites.Count -eq 0) { throw 'find_sites found no flat dry ground within 20 km of the spawn site.' }
$s = $sites[0]
$placed = Invoke-Autbot 'scatter' @{
    mesh = 'tree:boulder'; count = 30; x = $s.x; z = $s.z; radius = 60; seed = 3
    rule = @{ max_slope_deg = 20; spacing = 6; scale = @(0.6, 1.8) }
    entity = @{ tags = @('scatter_demo') }
}
Write-Host ("site at x {0:N0}, z {1:N0}, height {2:N0} m; scattered {3} boulders" -f $s.x, $s.z, $s.height, $placed.placed)
Invoke-Autbot 'set_camera' @{ x = $s.x; z = ($s.z + 40); yaw = 0; pitch = 0; mode = 'walk' } | Out-Null

# --- 6. optional pictures ----------------------------------------------------
if ($Shots) {
    $dir = (New-Item -ItemType Directory -Force -Path $Shots).FullName
    Invoke-Autbot 'screenshot' @{ body = 'Aqua'; lat = 10; lon = 20; alt = 450000; pitch = -89; time_of_day = 12; path = (Join-Path $dir 'aqua_globe.png') } | Out-Null
    Invoke-Autbot 'screenshot' @{ body = 'Aqua'; lat = 10; lon = 20; alt = 30000; yaw = 0; pitch = -30; path = (Join-Path $dir 'aqua_orbit.png') } | Out-Null
    Invoke-Autbot 'screenshot' @{ x = $s.x; z = ($s.z + 40); yaw = 0; pitch = 0; path = (Join-Path $dir 'aqua_ground.png') } | Out-Null
    Write-Host "screenshots saved in $dir"
}

# --- 7. save: the scene's "universe" block now contains Aqua and Pebble ------
# As in build_village.ps1 the settings block is dropped, so the scene keeps the
# quality settings of whoever loads it.
$scene = Invoke-Autbot 'get_scene'
$scene.PSObject.Properties.Remove('settings')
$json = $scene | ConvertTo-Json -Depth 16
[System.IO.File]::WriteAllText($Out, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "saved to $Out"
Write-Host "visit it:  autbot.exe --scene examples\aqua_planet.json     then try the console commands: orbit, goto Pebble, goto Terra"
