# Example: build a small village on a flattened meadow through the agent API.
#
# This is the script that produced examples\village_meadow.json. It shows the
# usual agent workflow: survey the terrain, flatten a site, place entities,
# save the scene. Every call is a plain HTTP POST, so the same steps work from
# any language or from the MCP tools of the same names.
#
# 1. Start the engine:        autbot.exe            (or: autbot.exe headless)
# 2. Run this script:         powershell -ExecutionPolicy Bypass -File examples\build_village.ps1
#
# Options: -Port 7777        engine port
#          -X 1484 -Z 2825   centre of the village, in metres east and south of the
#                            home planet's spawn site (the "site frame")
#          -Find             ignore -X/-Z and let the engine pick the flattest open
#                            site within 4 km of the player (the find_sites tool)
#          -Out path         where to write the scene (default examples\village_meadow.json)

param(
    [int]$Port = 7777,
    [double]$X = 1484,
    [double]$Z = 2825,
    [switch]$Find,
    [string]$Out = ''
)

$ErrorActionPreference = 'Stop'
if (-not $Out) { $Out = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'village_meadow.json' }

function Invoke-Autbot([string]$Method, $Params = @{}) {
    $body = @{ method = $Method; params = $Params } | ConvertTo-Json -Depth 12 -Compress
    $r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/rpc" -Method Post -Body $body -ContentType 'application/json'
    if (-not $r.ok) { throw "$Method failed: $($r.error)" }
    return $r.result
}

function Add-Entity($Fields) {
    return (Invoke-Autbot 'spawn' $Fields).id
}

# --- 1. survey: is the site dry, open and reasonably flat? -------------------
if ($Find) {
    $found = Invoke-Autbot 'find_sites' @{ radius = 4000; count = 1; max_slope_deg = 4; max_forest = 0.15; clear_radius = 45 }
    if ($found.sites.Count -eq 0) { throw 'find_sites found no flat open ground within 4 km. Move the player and try again.' }
    $X = $found.sites[0].x
    $Z = $found.sites[0].z
}
$site = (Invoke-Autbot 'query_terrain' @{ x = $X; z = $Z })[0]
Write-Host ("site {0},{1}: height {2:N1} m, slope {3:N1} deg, forest {4:N2}, biome {5}" -f $X, $Z, $site.height, $site.slope_deg, $site.forest_density, $site.biome)
if ($site.underwater) { throw 'The site is under water. Pick another -X / -Z.' }

# --- 2. start from an empty scene, then flatten and clear the site ----------
Invoke-Autbot 'load_scene' @{ scene = @{ entities = @(); terrain_edits = @(); scripts = @() } } | Out-Null
Invoke-Autbot 'edit_terrain' @{ kind = 'flatten'; x = $X; z = $Z; radius = 42; falloff = 18; height = $site.height } | Out-Null

# --- 3. the well in the middle ----------------------------------------------
$stone = @(0.45, 0.44, 0.42)
$wood  = @(0.24, 0.15, 0.09)
Add-Entity @{ name = 'well'; mesh = 'cylinder'; position = @($X, 0.5, $Z); scale = @(2.4, 1.0, 2.4); color = $stone; snap_to_ground = $true; tags = @('village', 'well') } | Out-Null
foreach ($side in -1, 1) {
    Add-Entity @{ name = 'well_post'; mesh = 'cylinder'; position = @(($X + $side * 1.0), 1.7, $Z); scale = @(0.16, 2.4, 0.16); color = $wood; snap_to_ground = $true; collider = $false; tags = @('village', 'well') } | Out-Null
}
Add-Entity @{ name = 'well_roof'; mesh = 'cone'; position = @($X, 3.4, $Z); scale = @(3.2, 1.2, 3.2); color = @(0.33, 0.12, 0.08); snap_to_ground = $true; collider = $false; tags = @('village', 'well') } | Out-Null

# --- 4. six cottages in a ring, each facing the well ------------------------
$wallColors = @(@(0.62, 0.55, 0.42), @(0.55, 0.50, 0.44), @(0.66, 0.60, 0.50))
$ring = 24.0
for ($i = 0; $i -lt 6; $i++) {
    $a = [math]::PI * 2.0 * $i / 6.0 + 0.3
    $hx = $X + $ring * [math]::Cos($a)
    $hz = $Z + $ring * [math]::Sin($a)
    # Entity yaw turns the local +Z axis towards (sin yaw, cos yaw). Point it at the well.
    $yaw = [math]::Atan2(-[math]::Cos($a), -[math]::Sin($a)) * 180.0 / [math]::PI
    $fx = -[math]::Cos($a)
    $fz = -[math]::Sin($a)
    $tags = @('village', 'cottage')
    Add-Entity @{ name = "cottage_$i"; mesh = 'cube'; position = @($hx, 1.5, $hz); rotation = @($yaw, 0, 0); scale = @(6.0, 3.0, 5.0); color = $wallColors[$i % 3]; snap_to_ground = $true; tags = $tags } | Out-Null
    # A cube rolled 45 degrees is a diamond prism; its top half makes a gable roof.
    Add-Entity @{ name = "roof_$i"; mesh = 'cube'; position = @($hx, 3.0, $hz); rotation = @($yaw, 0, 45); scale = @(4.6, 4.6, 4.9); color = @(0.36, 0.14, 0.09); snap_to_ground = $true; collider = $false; tags = $tags } | Out-Null
    Add-Entity @{ name = "door_$i"; mesh = 'cube'; position = @(($hx + $fx * 2.5), 1.0, ($hz + $fz * 2.5)); rotation = @($yaw, 0, 0); scale = @(1.0, 2.0, 0.12); color = @(0.16, 0.10, 0.06); snap_to_ground = $true; collider = $false; tags = $tags } | Out-Null
}

# --- 5. lantern posts between the cottages; the lamps flicker with a script --
$flicker = 'fn update(dt) { let f = 0.5 + 0.5 * sin(time() * 9.0 + ID.to_float() * 1.7); set_color(ID, 1.0, 0.55 + 0.15 * f, 0.22); }'
for ($i = 0; $i -lt 6; $i++) {
    $a = [math]::PI * 2.0 * ($i + 0.5) / 6.0 + 0.3
    $lx = $X + 13.0 * [math]::Cos($a)
    $lz = $Z + 13.0 * [math]::Sin($a)
    Add-Entity @{ name = "lamp_post_$i"; mesh = 'cylinder'; position = @($lx, 1.3, $lz); scale = @(0.14, 2.6, 0.14); color = $wood; snap_to_ground = $true; tags = @('village') } | Out-Null
    Add-Entity @{ name = "lamp_$i"; mesh = 'sphere'; position = @($lx, 2.75, $lz); scale = @(0.4, 0.4, 0.4); color = @(1.0, 0.6, 0.22); emissive = 5.0; snap_to_ground = $true; collider = $false; script = $flicker; tags = @('village', 'lantern') } | Out-Null
}

# --- 6. a few planted trees and boulders at the edge of the clearing --------
$plants = @(
    @{ mesh = 'tree:birch'; a = 0.9;  r = 36; s = 1.1 },
    @{ mesh = 'tree:birch'; a = 2.2;  r = 38; s = 0.9 },
    @{ mesh = 'tree:oak';   a = 3.6;  r = 37; s = 1.2 },
    @{ mesh = 'tree:birch'; a = 5.1;  r = 35; s = 1.0 },
    @{ mesh = 'tree:rock';  a = 1.5;  r = 31; s = 1.4 },
    @{ mesh = 'tree:rock';  a = 4.3;  r = 33; s = 0.9 }
)
foreach ($p in $plants) {
    $px = $X + $p.r * [math]::Cos($p.a)
    $pz = $Z + $p.r * [math]::Sin($p.a)
    Add-Entity @{ mesh = $p.mesh; position = @($px, 0, $pz); scale = @($p.s, $p.s, $p.s); rotation = @(($p.a * 57.0), 0, 0); snap_to_ground = $true; tags = @('village', 'planted') } | Out-Null
}

# --- 7. put the player at the edge, looking at the well, and save -----------
Invoke-Autbot 'set_camera' @{ x = ($X + 6); z = ($Z + 40); mode = 'walk'; look_at = @($X, ($site.height + 2.5), $Z) } | Out-Null

# save_scene writes every setting too, and loading a scene from the console
# or with load_scene replaces the current settings with the scene's. This
# example should keep whatever quality the user runs, so it takes the scene
# with get_scene and drops the settings block. The "universe" block (the
# default star system) stays: it marks the positions as planet coordinates.
$scene = Invoke-Autbot 'get_scene'
$scene.PSObject.Properties.Remove('settings')
$json = $scene | ConvertTo-Json -Depth 12
[System.IO.File]::WriteAllText($Out, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))

$count = (Invoke-Autbot 'list_entities' @{ tag = 'village' }).Count
Write-Host "village built: $count entities, saved to $Out"
Write-Host "look at it:    autbot.exe --scene examples\village_meadow.json"
