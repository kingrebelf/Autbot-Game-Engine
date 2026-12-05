# Install a .rhai file as a named global script in a running engine.
#
#   powershell -ExecutionPolicy Bypass -File examples\install_script.ps1 -File examples\day_night_timelapse.rhai
#
#   -Name    script name (default: the file name without extension)
#   -Port    engine port (default 7777)
#   -Remove  remove the script instead of installing it
#   -ToScene write a scene file that contains only this script, for the
#            console command "load <file>", instead of contacting the engine

param(
    [Parameter(Mandatory = $true)][string]$File,
    [string]$Name = '',
    [int]$Port = 7777,
    [switch]$Remove,
    [string]$ToScene = ''
)

$ErrorActionPreference = 'Stop'
if (-not $Name) { $Name = [System.IO.Path]::GetFileNameWithoutExtension($File) }
$source = [System.IO.File]::ReadAllText((Resolve-Path $File)) -replace "`r`n", "`n"

if ($ToScene) {
    $scene = @{ engine = 'autbot'; scripts = @(@{ name = $Name; source = $source }) }
    $json = $scene | ConvertTo-Json -Depth 6
    [System.IO.File]::WriteAllText($ToScene, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "wrote $ToScene"
    exit 0
}

if ($Remove) { $source = '' }
$body = @{ method = 'set_script'; params = @{ name = $Name; source = $source } } | ConvertTo-Json -Depth 6 -Compress
$r = Invoke-RestMethod -Uri "http://127.0.0.1:$Port/rpc" -Method Post -Body $body -ContentType 'application/json'
if (-not $r.ok) { throw "set_script failed: $($r.error)" }
Write-Host ("global scripts now installed: " + (($r.result.scripts) -join ', '))
Write-Host "script errors, if any, appear in the console log (autbot.exe call console_log)"
