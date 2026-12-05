# Generates examples\assets\cottage.gltf: a small gabled cottage built from
# code, with no external tools and no downloaded assets.
#
#   powershell -ExecutionPolicy Bypass -File examples\assets\make_cottage.ps1
#
# The file is a self-contained glTF 2.0 document (geometry embedded as base64).
# It has three primitives (walls, roof, trim), each with its own base colour,
# which is exactly what the engine's importer reads: positions, normals,
# optional vertex colours and the material base colour. Textures are ignored.
# The model's origin is the centre of the floor, so it sits on the ground with
# snap_to_ground and position[1] = 0.

$ErrorActionPreference = 'Stop'
$out = Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Path) 'cottage.gltf'

function New-Part { return @{ pos = New-Object 'System.Collections.Generic.List[single]'; nrm = New-Object 'System.Collections.Generic.List[single]' } }

# Add one flat triangle. $hint is any direction pointing out of the model on
# that side; the triangle is wound counter-clockwise as seen from there.
function Add-Tri($part, [double[]]$a, [double[]]$b, [double[]]$c, [double[]]$hint) {
    $ux = $b[0] - $a[0]; $uy = $b[1] - $a[1]; $uz = $b[2] - $a[2]
    $vx = $c[0] - $a[0]; $vy = $c[1] - $a[1]; $vz = $c[2] - $a[2]
    $nx = $uy * $vz - $uz * $vy; $ny = $uz * $vx - $ux * $vz; $nz = $ux * $vy - $uy * $vx
    if (($nx * $hint[0] + $ny * $hint[1] + $nz * $hint[2]) -lt 0) {
        $t = $b; $b = $c; $c = $t
        $nx = -$nx; $ny = -$ny; $nz = -$nz
    }
    $len = [math]::Sqrt($nx * $nx + $ny * $ny + $nz * $nz)
    foreach ($p in $a, $b, $c) {
        foreach ($k in 0..2) { $part.pos.Add([single]$p[$k]) }
        $part.nrm.Add([single]($nx / $len)); $part.nrm.Add([single]($ny / $len)); $part.nrm.Add([single]($nz / $len))
    }
}

function Add-Quad($part, $a, $b, $c, $d, $hint) {
    Add-Tri $part $a $b $c $hint
    Add-Tri $part $a $c $d $hint
}

# Axis-aligned box from min corner to max corner, all six faces.
function Add-Box($part, [double[]]$lo, [double[]]$hi) {
    $x0 = $lo[0]; $y0 = $lo[1]; $z0 = $lo[2]; $x1 = $hi[0]; $y1 = $hi[1]; $z1 = $hi[2]
    Add-Quad $part @($x0, $y0, $z0) @($x0, $y1, $z0) @($x0, $y1, $z1) @($x0, $y0, $z1) @(-1, 0, 0)
    Add-Quad $part @($x1, $y0, $z0) @($x1, $y1, $z0) @($x1, $y1, $z1) @($x1, $y0, $z1) @(1, 0, 0)
    Add-Quad $part @($x0, $y0, $z0) @($x1, $y0, $z0) @($x1, $y0, $z1) @($x0, $y0, $z1) @(0, -1, 0)
    Add-Quad $part @($x0, $y1, $z0) @($x1, $y1, $z0) @($x1, $y1, $z1) @($x0, $y1, $z1) @(0, 1, 0)
    Add-Quad $part @($x0, $y0, $z0) @($x1, $y0, $z0) @($x1, $y1, $z0) @($x0, $y1, $z0) @(0, 0, -1)
    Add-Quad $part @($x0, $y0, $z1) @($x1, $y0, $z1) @($x1, $y1, $z1) @($x0, $y1, $z1) @(0, 0, 1)
}

# ---- dimensions (metres): 6 wide (x), 5 deep (z), walls 2.8 high, ridge at 4.9
$w = 3.0; $d = 2.5; $wall = 2.8; $ridge = 4.9; $eave = 0.45

$walls = New-Part
$roof = New-Part
$trim = New-Part

# walls
Add-Box $walls @(-$w, 0, -$d) @($w, $wall, $d)
# gable ends (triangles above the short walls)
Add-Tri $walls @(-$w, $wall, -$d) @($w, $wall, -$d) @(0, $ridge, -$d) @(0, 0, -1)
Add-Tri $walls @(-$w, $wall, $d) @($w, $wall, $d) @(0, $ridge, $d) @(0, 0, 1)

# roof: two slabs with an overhang; the ridge runs along z
$slope = ($ridge - $wall) / $w
$ex = $w + $eave
$ey = $wall - $slope * $eave
$ez = $d + $eave
$th = 0.14
foreach ($s in -1, 1) {
    # top surface
    Add-Quad $roof @(($s * $ex), $ey, -$ez) @(0, $ridge, -$ez) @(0, $ridge, $ez) @(($s * $ex), $ey, $ez) @($s, 2, 0)
    # underside, so the overhang is solid when seen from below
    Add-Quad $roof @(($s * $ex), ($ey - $th), -$ez) @(0, ($ridge - $th), -$ez) @(0, ($ridge - $th), $ez) @(($s * $ex), ($ey - $th), $ez) @((-$s), -2, 0)
    # eave edge
    Add-Quad $roof @(($s * $ex), $ey, -$ez) @(($s * $ex), $ey, $ez) @(($s * $ex), ($ey - $th), $ez) @(($s * $ex), ($ey - $th), -$ez) @($s, 0, 0)
    # gable edges
    foreach ($z in - $ez, $ez) {
        Add-Quad $roof @(($s * $ex), $ey, $z) @(0, $ridge, $z) @(0, ($ridge - $th), $z) @(($s * $ex), ($ey - $th), $z) @(0, 0, $z)
    }
}

# trim: door, two windows, chimney
Add-Box $trim @(-0.55, 0, $d) @(0.55, 2.0, ($d + 0.06))
Add-Box $trim @(-2.3, 1.1, $d) @(-1.3, 2.0, ($d + 0.05))
Add-Box $trim @(1.3, 1.1, $d) @(2.3, 2.0, ($d + 0.05))
Add-Box $trim @(1.2, 3.2, -1.4) @(1.9, 5.5, -0.7)

# ---- pack into one buffer: for each part, positions then normals
$parts = @(
    @{ name = 'walls'; data = $walls; color = @(0.72, 0.66, 0.55, 1.0) },
    @{ name = 'roof';  data = $roof;  color = @(0.42, 0.16, 0.10, 1.0) },
    @{ name = 'trim';  data = $trim;  color = @(0.20, 0.13, 0.09, 1.0) }
)
$bytes = New-Object 'System.Collections.Generic.List[byte]'
$views = @(); $accessors = @(); $materials = @(); $primitives = @()
$tris = 0
foreach ($p in $parts) {
    $pos = $p.data.pos.ToArray(); $nrm = $p.data.nrm.ToArray()
    $count = $pos.Length / 3
    $tris += $count / 3
    $min = @([single]::MaxValue, [single]::MaxValue, [single]::MaxValue)
    $max = @([single]::MinValue, [single]::MinValue, [single]::MinValue)
    for ($i = 0; $i -lt $pos.Length; $i++) {
        $k = $i % 3
        if ($pos[$i] -lt $min[$k]) { $min[$k] = $pos[$i] }
        if ($pos[$i] -gt $max[$k]) { $max[$k] = $pos[$i] }
    }
    foreach ($arr in $pos, $nrm) {
        $raw = New-Object byte[] ($arr.Length * 4)
        [System.Buffer]::BlockCopy($arr, 0, $raw, 0, $raw.Length)
        $views += @{ buffer = 0; byteOffset = $bytes.Count; byteLength = $raw.Length; target = 34962 }
        $bytes.AddRange($raw)
    }
    $vi = $views.Count - 2
    $accessors += @{ bufferView = $vi; componentType = 5126; count = $count; type = 'VEC3'; min = @([double]$min[0], [double]$min[1], [double]$min[2]); max = @([double]$max[0], [double]$max[1], [double]$max[2]) }
    $accessors += @{ bufferView = ($vi + 1); componentType = 5126; count = $count; type = 'VEC3' }
    $materials += @{ name = $p.name; pbrMetallicRoughness = @{ baseColorFactor = $p.color; metallicFactor = 0.0; roughnessFactor = 0.9 } }
    $primitives += @{ attributes = @{ POSITION = ($accessors.Count - 2); NORMAL = ($accessors.Count - 1) }; material = ($materials.Count - 1); mode = 4 }
}

$gltf = [ordered]@{
    asset       = @{ version = '2.0'; generator = 'Autbot Engine examples/assets/make_cottage.ps1' }
    scene       = 0
    scenes      = @(@{ nodes = @(0) })
    nodes       = @(@{ name = 'cottage'; mesh = 0 })
    meshes      = @(@{ name = 'cottage'; primitives = $primitives })
    materials   = $materials
    accessors   = $accessors
    bufferViews = $views
    buffers     = @(@{ byteLength = $bytes.Count; uri = 'data:application/octet-stream;base64,' + [Convert]::ToBase64String($bytes.ToArray()) })
}
$json = $gltf | ConvertTo-Json -Depth 10 -Compress
[System.IO.File]::WriteAllText($out, $json + "`n", (New-Object System.Text.UTF8Encoding($false)))
Write-Host "wrote $out ($tris triangles, $([math]::Round((Get-Item $out).Length / 1KB, 1)) KB)"
