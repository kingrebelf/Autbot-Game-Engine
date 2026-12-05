# Example: an automated play-test, the way an agent would do it.
#
# Drives the player with the same inputs a person uses (walk, run, jump),
# lets the simulation run, then checks the result and takes a screenshot.
# Exit code 0 means every check passed.
#
# 1. Start the engine:  autbot.exe headless          (or with a window)
# 2. Run:               powershell -ExecutionPolicy Bypass -File examples\agent_playtest.ps1
#
# Options: -Port 7777, -Scene examples\village_meadow.json (loaded first when given),
#          -Shot path.png (where to save the final screenshot)

param(
    [int]$Port = 7777,
    [string]$Scene = '',
    [string]$Shot = ''
)

$ErrorActionPreference = 'Stop'
$script:failed = 0

function Invoke-Autbot([string]$Method, $Params = @{}) {
    $body = @{ method = $Method; params = $Params } | ConvertTo-Json -Depth 12 -Compress
    $r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/rpc" -Method Post -Body $body -ContentType 'application/json'
    if (-not $r.ok) { throw "$Method failed: $($r.error)" }
    return $r.result
}

function Assert-That([bool]$Condition, [string]$What) {
    if ($Condition) { Write-Host "  PASS  $What" -ForegroundColor Green }
    else { Write-Host "  FAIL  $What" -ForegroundColor Red; $script:failed++ }
}

function Get-Distance($a, $b) {
    return [math]::Sqrt([math]::Pow($a[0] - $b[0], 2) + [math]::Pow($a[2] - $b[2], 2))
}

if ($Scene) {
    $r = Invoke-Autbot 'load_scene' @{ path = $Scene }
    Write-Host "loaded $Scene ($($r.entities) entities)"
}

# Start from wherever the scene put the player, standing on the ground, in walk mode.
$start = (Invoke-Autbot 'get_state').player
Invoke-Autbot 'set_camera' @{ x = $start.position[0]; z = $start.position[2]; mode = 'walk'; pitch = 0 } | Out-Null
Invoke-Autbot 'set_input' @{} | Out-Null
Invoke-Autbot 'wait' @{ seconds = 0.5 } | Out-Null

Write-Host "1. standing still"
$s0 = Invoke-Autbot 'get_state'
Assert-That ($s0.player.on_ground) 'player is on the ground'
Assert-That ([math]::Abs($s0.player.position[1] - $s0.ground_height) -lt 0.1) 'feet are at terrain height'

Write-Host "2. walk forward for 3 seconds (walk speed is 4 m/s)"
Invoke-Autbot 'set_input' @{ forward = 1 } | Out-Null
Invoke-Autbot 'wait' @{ seconds = 3 } | Out-Null
$s1 = Invoke-Autbot 'get_state'
$walked = Get-Distance $s0.player.position $s1.player.position
Assert-That ($walked -gt 6 -and $walked -lt 14) ("walked {0:N1} m (expected about 12; less if something was in the way)" -f $walked)

Write-Host "3. run for 3 seconds (run speed is 9 m/s)"
Invoke-Autbot 'set_input' @{ forward = 1; run = $true } | Out-Null
Invoke-Autbot 'wait' @{ seconds = 3 } | Out-Null
$s2 = Invoke-Autbot 'get_state'
$ran = Get-Distance $s1.player.position $s2.player.position
Assert-That ($ran -gt $walked) ("ran {0:N1} m, further than the walk" -f $ran)

Write-Host "4. jump"
Invoke-Autbot 'set_input' @{ jump = $true } | Out-Null
Invoke-Autbot 'wait' @{ seconds = 0.25 } | Out-Null
$s3 = Invoke-Autbot 'get_state'
Assert-That (-not $s3.player.on_ground) 'player left the ground'
Invoke-Autbot 'set_input' @{} | Out-Null
Invoke-Autbot 'wait' @{ seconds = 1.5 } | Out-Null
$s4 = Invoke-Autbot 'get_state'
Assert-That ($s4.player.on_ground) 'player landed again'

Write-Host "5. no script errors in the console"
$log = Invoke-Autbot 'console_log' @{ lines = 100 }
$errors = @($log | Where-Object { $_ -match 'error' })
Assert-That ($errors.Count -eq 0) "console has $($errors.Count) error line(s)"
$errors | ForEach-Object { Write-Host "        $_" }

Write-Host "6. screenshot of where the player ended up"
$params = @{ width = 1280; height = 720; hud = $true }
if ($Shot) { $params.path = $Shot }
$shotResult = Invoke-Autbot 'screenshot' $params
Assert-That (Test-Path -LiteralPath $shotResult.path) "screenshot saved to $($shotResult.path)"

Write-Host ""
if ($script:failed -eq 0) { Write-Host "play-test passed" -ForegroundColor Green; exit 0 }
Write-Host "play-test failed: $($script:failed) check(s)" -ForegroundColor Red
exit 1
