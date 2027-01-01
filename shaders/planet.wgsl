// ---------------------------------------------------------------------------
// Planet support, appended to common.wgsl for every shader module.
//
//  - Bodies (planets/moons) with their terrain recipes, as a uniform block.
//  - Fixed-point world positions (WPos) and 3D lattice noise that is exact at
//    any planet radius. Twin of src/procgen.rs: keep the two in step.
//  - The terrain recipe interpreter, stamps, forest density.
//  - Cube-sphere node maths shared by terrain, water and grass.
//
// Frames: "render" space is a camera-relative tangent frame of the body the
// camera is on (+Y is up at the camera, to within a fraction of a degree).
// "Body" space is fixed to a body (origin at its centre, +Y = north pole).
// ---------------------------------------------------------------------------

struct Body {
    center: vec4f,   // xyz centre, camera-relative, render frame; w = datum radius (m)
    rot0: vec4f,     // columns of the body -> render rotation; rot0.w = sea level
    rot1: vec4f,     // rot1.w = seed (bits)
    rot2: vec4f,     // rot2.w = polar climate offset (m)
    cam_i: vec4i,    // camera position in body space, integer metres; w = flags (1 water, 2 vegetation, 4 atmosphere)
    cam_f: vec4f,    // fraction of the camera position; w = base terrain height
    layers: vec4u,   // x first layer, y layer count, z forest k | n << 16, w conifer k | n << 16
    biome0: vec4f,   // forest lo, forest hi, treeline lo, treeline hi
    biome1: vec4f,   // conifer lo, conifer hi, snow lo, snow hi
    tint_a: vec4f,   // surface colours of bodies without vegetation; w = grass height dial (flora, 1 by default)
    tint_b: vec4f,   // bodies with a climate: xyz the showcase's home site; w = 0 the planet's climate, 1 showcase everywhere, 2 showcase round home (+ 4 x far noise kn), 3 home forest (+ 4 x its climate), Climate::gpu_showcase
    clim: vec4f,     // x: 1 = biomes placed by climate; y: temperature lost per metre of height; z, w: temperature and moisture noise k | n << 16 (bits)
    az0: vec4f,      // azonal biome rows 0..3 on this body (0 off, 1 by rule, 2 everywhere), see biomes.rs AZONAL
    az1: vec4f,      // rows 4..7
    az2: vec4f,      // row 8
    shape0: vec4f,   // terrain shape field (shape.rs): x: 1 = on; y: flatness; z: cliffiness; w: slope cap (tangent)
    shape1: vec4f,   // x: kappa of the slope cap (0 = no cap); y: flatness noise k | n << 16 (bits); z: 1 = shape_lut is this body's
};

struct Layer {
    u: vec4u,        // noise | remap << 8 | op << 16 | (mask + 1) << 24 | shape class << 28, k, n, octaves
    v: vec4f,        // amplitude (blend: strength), lo, hi, power
    w: vec4f,        // bias, mask_bias, mask_scale, target
    x: vec4f,        // blend_lo, blend_hi, seed (bits), slope potential per metre of amplitude
};

// One quadtree node of a cube-sphere face.
struct Node {
    center_rel: vec3f,  // node centre on the datum sphere, camera-relative, render frame
    half: f32,          // half size in face (u,v) units
    uv0: vec2f,         // face coordinates of the centre, in [-1,1]
    morph_start: f32,
    morph_end: f32,
    pos_i: vec3i,       // node centre in body space, integer metres
    info: u32,          // face | body << 4 | level << 8 | has_water << 31
    pos_f: vec3f,       // fraction of the node centre
    cell: f32,          // grid cell size in metres
};

struct Planets {
    bodies: array<Body, 8>,
    layers: array<Layer, 96>,
    grass: Node,        // reference point of the grass lattice (the camera's cell)
    grass_cell: vec4i,  // camera cell x, y on its face; w = face
    // biome table per body: 64 climate cells (temperature across, moisture down) and 9 azonal rows, 5 values each
    lut: array<vec4f, 3504>,
    // per-biome terrain shape of the body the camera is on: one entry per climate cell, 16-bit fixed point (4096 = 1):
    // x: relief | ruggedness << 16, y: mountains | valleys << 16, z: flatness | cliffiness << 16, w: slope cap
    shape_lut: array<vec4u, 64>,
};

struct StampGpu { ci: vec4i, cf: vec4f, p: vec4f }; // centre (int, body index), (fraction, radius), (height, kind, falloff, _)

// Terrain edits, cirque lakes and volcanoes, and the edits' hash grid, in one buffer of vec4u (stamp_grid.rs, which
// writes it and has the twins of edit_key, stamp_slot and edit_iter):
//   [0] edits, lakes, volcanoes, table mask   [1] table start, index start, first word of the big list, its length
//   [2] the grid levels that hold edits (bit l)
//   then records of 3 vec4u (StampGpu): lakes in 0..256, volcanoes in 256..512, edit k at STAMP_SPECIALS + k;
//   then the hash table of the cells of all three grids (64 m, 1024 m, 16 km), one vec4u per slot: key low, key high | 1 << 31
//   (0 = empty), first index word, count;
//   then the index words (4 per vec4u): each cell's edits, ascending, then the big list.
//   Behind the edits, the road ends and the big list there is room for a few more (stamp_grid::GpuTail).
@group(0) @binding(1) var<storage, read> stamp_buf: array<vec4u>;
const STAMP_HEAD: u32 = 3u;
const STAMP_SPECIALS: u32 = 512u;
const STAMP_VOLC0: u32 = 256u;
const STAMP_NONE: u32 = 0xffffffffu;

fn stamp_at(k: u32) -> StampGpu {
    let o = STAMP_HEAD + 3u * k;
    return StampGpu(bitcast<vec4i>(stamp_buf[o]), bitcast<vec4f>(stamp_buf[o + 1u]), bitcast<vec4f>(stamp_buf[o + 2u]));
}
fn edit_at(k: u32) -> StampGpu { return stamp_at(STAMP_SPECIALS + k); }
fn stamp_word(w: u32) -> u32 { return stamp_buf[stamp_buf[1].y + (w >> 2u)][w & 3u]; }

// Where a cell's key starts looking in the table. Twin of stamp_grid::slot_hash.
fn stamp_slot(lo: u32, hi: u32) -> u32 {
    var h = (lo * 0x9e3779b1u) ^ ((hi + 0x7f4a7c15u) * 0x85ebca77u);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    return h ^ (h >> 16u);
}

// The key of the cell of grid `level` (0: 64 m cells, 1: 1024 m, 2: 16 km) holding p on GPU body b. Twin of stamp_grid::cell_key.
fn edit_key(b: u32, p: WPos, level: u32) -> vec2u {
    let c = bitcast<vec3u>(p.i >> vec3u(6u + 4u * level)) & vec3u(0x7ffffu);
    return vec2u(c.x | (c.y << 19u), (c.y >> 13u) | (c.z << 6u) | (level << 25u) | (b << 28u) | 0x80000000u);
}

// The run of edits (first index word, end) listed in the cell with key k; empty if none.
fn edit_run(k: vec2u) -> vec2u {
    let mask = stamp_buf[0].w;
    let at = stamp_buf[1].x;
    var s = stamp_slot(k.x, k.y) & mask;
    // (the table is at most half full, so an empty slot ends the probe)
    for (var n = 0u; n <= mask; n++) {
        let e = stamp_buf[at + s];
        if ((e.y & 0x80000000u) == 0u) { break; }
        if (e.x == k.x && e.y == k.y) { return vec2u(e.z, e.z + e.w); }
        s = (s + 1u) & mask;
    }
    return vec2u(0u);
}

// The edits that may reach p on GPU body b, in the order they were made: the runs of p's cells in the three grids
// merged with the list of big edits (edit_next). The others cannot change anything at p. A grid without edits is
// not looked up. Twin of stamp_grid::Stamps::near.
// (four named runs, not an array: FXC, the DX12 shader compiler, cannot write a dynamically indexed local array)
struct EditIter { r0: vec2u, r1: vec2u, r2: vec2u, r3: vec2u };
fn edit_iter(b: u32, p: WPos) -> EditIter {
    var it = EditIter(vec2u(0u), vec2u(0u), vec2u(0u), vec2u(0u));
    if (stamp_buf[0].x == 0u) { return it; }
    let h1 = stamp_buf[1];
    let levels = stamp_buf[2].x;
    if ((levels & 1u) != 0u) { it.r0 = edit_run(edit_key(b, p, 0u)); }
    if ((levels & 2u) != 0u) { it.r1 = edit_run(edit_key(b, p, 1u)); }
    if ((levels & 4u) != 0u) { it.r2 = edit_run(edit_key(b, p, 2u)); }
    it.r3 = vec2u(h1.z, h1.z + h1.w);
    return it;
}
// The edit index a run points at, or STAMP_NONE when it is used up.
fn edit_head(r: vec2u) -> u32 {
    if (r.x < r.y) { return stamp_word(r.x); }
    return STAMP_NONE;
}
// The next edit's index (edit_at), or STAMP_NONE.
fn edit_next(it: ptr<function, EditIter>) -> u32 {
    let k0 = edit_head((*it).r0);
    let k1 = edit_head((*it).r1);
    let k2 = edit_head((*it).r2);
    let k3 = edit_head((*it).r3);
    let k = min(min(k0, k1), min(k2, k3));
    if (k == STAMP_NONE) { return k; }
    if (k == k0) { (*it).r0.x += 1u; } else if (k == k1) { (*it).r1.x += 1u; } else if (k == k2) { (*it).r2.x += 1u; } else { (*it).r3.x += 1u; }
    return k;
}
@group(0) @binding(9) var<uniform> PL: Planets;
// Variants inside the biomes (biomes.rs `Pole`, `vary_rows`): per body and table cell 7 values, see biome_sample.
struct BiomeVary { rows: array<vec4f, 4088> };
@group(0) @binding(12) var<uniform> BV: BiomeVary;
// The Earth map (src/earth.rs): per pixel of a 4096 x 2048 latitude/longitude grid, elevation + 11000 m,
// temperature, moisture and relief (0..65535). Read only on bodies with flag 8 (their recipe has earth layers).
// On a planet simulated from its seed (flag 16, src/geomap.rs) its own map instead, 4096 x 4096: that, and under it
// the rivers and lakes.
@group(0) @binding(13) var earth_map: texture_2d<u32>;

// ----------------------------------------------------------------- positions

struct WPos { i: vec3i, f: vec3f };

fn wpos_add(p: WPos, d: vec3f) -> WPos {
    let t = p.f + d;
    let fl = floor(t);
    return WPos(p.i + vec3i(fl), t - fl);
}

fn body_rot(b: u32) -> mat3x3f {
    return mat3x3f(PL.bodies[b].rot0.xyz, PL.bodies[b].rot1.xyz, PL.bodies[b].rot2.xyz);
}

// Body-space position of a camera-relative render-frame point. Use this for
// any world-anchored noise: it does not move when the camera does.
fn wpos_from_rel(b: u32, rel: vec3f) -> WPos {
    let t = PL.bodies[b].cam_f.xyz + rel * body_rot(b);
    let fl = floor(t);
    return WPos(PL.bodies[b].cam_i.xyz + vec3i(fl), t - fl);
}

// Up vector (render frame) and altitude above the datum for a camera-relative
// point, on the body the camera is on.
fn local_up(rel: vec3f) -> vec3f { return normalize(rel - G.planet.xyz); }
fn altitude(rel: vec3f) -> f32 { return length(rel - G.planet.xyz) - G.planet.w; }

// Rotate v by the smallest rotation that takes +Y to `up` (and back).
fn align_from_y(v: vec3f, up: vec3f) -> vec3f {
    let a = vec3f(up.z, 0.0, -up.x);
    return v * up.y + cross(a, v) + a * (dot(a, v) / (1.0 + max(up.y, -0.999)));
}
fn align_to_y(v: vec3f, up: vec3f) -> vec3f {
    let a = vec3f(-up.z, 0.0, up.x);
    return v * up.y + cross(a, v) + a * (dot(a, v) / (1.0 + max(up.y, -0.999)));
}

fn tangent_x(up: vec3f) -> vec3f {
    let a = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(up.y) < 0.9);
    return normalize(cross(a, up));
}

// ----------------------------------------------------------------- noise

fn hash3(c: vec3i, s: u32) -> u32 {
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u) ^ (bitcast<u32>(c.z) * 0xcb1ab31fu) ^ (s * 0x9e3779b1u);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    h ^= h >> 15u;
    return h;
}

fn hashf3(c: vec3i, s: u32) -> f32 {
    return f32(hash3(c, s) >> 8u) * (1.0 / 16777216.0);
}

struct Lattice { c: vec3i, f: vec3f };

// Cell and in-cell fraction of p on a lattice of wavelength 2^n / k metres.
fn lattice(p: WPos, k: i32, n: u32, shift: vec3i) -> Lattice {
    let fk = p.f * f32(k);
    let fi = floor(fk);
    let a = p.i * k + vec3i(fi) + shift;
    let mask = (1i << n) - 1i;
    return Lattice(a >> vec3u(n), (vec3f(a & vec3i(mask)) + (fk - fi)) * (1.0 / f32(1u << n)));
}

struct Corners { a: vec4f, b: vec4f };   // v000 v100 v010 v110 | v001 v101 v011 v111

fn hash_fin(h_in: vec4u) -> vec4f {
    var h = h_in;
    h ^= h >> vec4u(15u);
    h *= 0x2c1b3c6du;
    h ^= h >> vec4u(12u);
    h *= 0x297a2d39u;
    h ^= h >> vec4u(15u);
    return vec4f(h >> vec4u(8u)) * (1.0 / 16777216.0) * 2.0 - 1.0;
}

// The eight corner values of a lattice cell: the same numbers as hashf3 * 2 - 1 on each corner
// ((c + 1) * K = c * K + K in wrapping arithmetic, so the multiplies are shared).
fn noise_corners(c: vec3i, s: u32) -> Corners {
    let u = bitcast<vec3u>(c);
    let x0 = u.x * 0x8da6b343u;
    let x1 = x0 + 0x8da6b343u;
    let y0 = (u.y * 0xd8163841u) ^ (s * 0x9e3779b1u);
    let y1 = (u.y * 0xd8163841u + 0xd8163841u) ^ (s * 0x9e3779b1u);
    let z0 = u.z * 0xcb1ab31fu;
    let z1 = z0 + 0xcb1ab31fu;
    let q = vec4u(x0 ^ y0, x1 ^ y0, x0 ^ y1, x1 ^ y1);
    return Corners(hash_fin(q ^ vec4u(z0)), hash_fin(q ^ vec4u(z1)));
}

// 3D value noise with analytic derivatives on given corners: (value in [-1,1], gradient per cell).
fn noise_at(q: Corners, f: vec3f) -> vec4f {
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let x00 = q.a.x + (q.a.y - q.a.x) * u.x;
    let x10 = q.a.z + (q.a.w - q.a.z) * u.x;
    let x01 = q.b.x + (q.b.y - q.b.x) * u.x;
    let x11 = q.b.z + (q.b.w - q.b.z) * u.x;
    let y0 = x00 + (x10 - x00) * u.y;
    let y1 = x01 + (x11 - x01) * u.y;
    let v = y0 + (y1 - y0) * u.z;
    let ax = (q.a.y - q.a.x) + ((q.a.w - q.a.z) - (q.a.y - q.a.x)) * u.y;
    let bx = (q.b.y - q.b.x) + ((q.b.w - q.b.z) - (q.b.y - q.b.x)) * u.y;
    let dx = du.x * (ax + (bx - ax) * u.z);
    let ay = x10 - x00;
    let dy = du.y * (ay + ((x11 - x01) - ay) * u.z);
    let dz = du.z * (y1 - y0);
    return vec4f(v, dx, dy, dz);
}

// 3D value noise with analytic derivatives: (value in [-1,1], gradient per cell).
fn vnoise3_raw(p: WPos, k: i32, n: u32, s: u32, shift: vec3i) -> vec4f {
    let l = lattice(p, k, n, shift);
    return noise_at(noise_corners(l.c, s), l.f);
}

fn vnoise3(p: WPos, k: i32, n: u32, s: u32) -> vec4f {
    return vnoise3_raw(p, k, n, s, vec3i(0));
}

// Detail limit for the current shader invocation: noise octaves with a
// wavelength below this many metres are faded out (0 = full detail). The
// terrain vertex shader sets it from the distance to the camera, so far
// terrain does not pay for (or alias on) detail its grid cannot show.
var<private> g_lmin: f32 = 0.0;
// at most this many octaves per terrain layer (2 = the broad shape of the land only, see BodyData::height_macro)
var<private> g_octcap: u32 = 99u;

fn octave_weight(k: i32, n: u32, o: u32) -> f32 {
    if (g_lmin <= 0.0) { return 1.0; }
    let wl = exp2(f32(n) - f32(o)) / f32(k);
    return clamp(wl / g_lmin - 1.0, 0.0, 1.0);
}

fn noise_octave(p: WPos, k: i32, n: u32, o: u32, s: u32) -> vec4f {
    var ko = k;
    var no = 0u;
    if (n >= o) { no = n - o; } else { ko = k << (o - n); }
    let unit = (1i << no) >> 4u;
    let shift = vec3i(unit * i32((o * 6u) & 15u), unit * i32((o * 11u) & 15u), unit * i32((o * 13u) & 15u));
    return vnoise3_raw(p, ko, no, s + o, shift);
}

fn fbm3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        a += b * w * noise_octave(p, k, n, o, s).x;
        b *= 0.5;
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

// The green strip along a brook, 0..1: the flat ground a hand to three metres over its water, in patches that close up towards
// it. `up_by`: height over the water, `arid`: of the biome. Twin of brook_verge in forest.rs.
fn brook_verge(p: WPos, up_by: f32, slope: f32, arid: f32) -> f32 {
    let band = smoothstep(0.30, 0.60, up_by) * (1.0 - smoothstep(2.2, 3.6, up_by)) * (1.0 - smoothstep(0.08, 0.18, slope));
    if (band <= 0.0) { return 0.0; }
    let close = 1.0 - smoothstep(0.5, 2.0, up_by);
    return band * smoothstep(-0.25, 0.20, fbm3(p, 1, 2u, 2u, 0x7c1u) + 0.30 * close - 0.25 * smoothstep(0.4, 0.8, arid));
}

// The hummocks of a bog, a stride across: value and slope. Asked by the ground and by the grass.
fn hummocks(wp: WPos) -> vec4f { return vnoise3(wp, 1, 0u, 0x842u); }

// Where the pools of a marsh or bog lie (x: water from 0.80 - 0.5 * BiomeSample::e.z on) and how far they are grown over with
// sedge (y, 0 to 1). `patch_n`, `var2`: the ground's two slow noises, 0 to 1. Asked by the ground and by the grass.
fn pool_field(wp: WPos, patch_n: f32, var2: f32) -> vec2f {
    let low1 = vnoise3(wp, 1, 9u, 0x745u).x;
    let low2 = vnoise3(wp, 1, 7u, 0x746u).x;
    let vein = 1.0 - smoothstep(0.02, 0.16, abs(vnoise3(wp, 1, 8u, 0x747u).x + 0.22 * low2));
    return vec2f(patch_n * 0.50 + var2 * 0.40 + 0.34 * low1 + 0.10 * low2 + 0.20 * vein - 0.13, smoothstep(-0.35, 0.35, low2 + 0.5 * low1));
}

// fbm3 with its gradient per metre: (value, d/dx, d/dy, d/dz). Twin of fbm3g in procgen.rs.
fn fbm3g(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> vec4f {
    var a = vec4f(0.0);
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        var ko = k;
        var no = 0u;
        if (n >= o) { no = n - o; } else { ko = k << (o - n); }
        let sc = f32(ko) / f32(1u << no);
        a += b * w * noise_octave(p, k, n, o, s) * vec4f(1.0, sc, sc, sc);
        b *= 0.5;
    }
    return a * (2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves)))));
}

fn ridged3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        a += b * w * (1.0 - 2.0 * abs(noise_octave(p, k, n, o, s).x));
        b *= 0.5;
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

// (and the slope it gives, per metre along the ground, in g_erog: see erosion3g in procgen.rs; the gullies run down it)
var<private> g_erog: vec3f = vec3f(0.0);
fn erosion3(p: WPos, k: i32, n: u32, octaves: u32, s: u32, up: vec3f) -> f32 {
    var a = 0.0;
    var b = 1.0;
    var d = vec3f(0.0);
    var gm = vec3f(0.0);
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let nz = noise_octave(p, k, n, o, s) * w;
        let g = nz.yzw;
        d += g - up * dot(g, up);
        let dm = 1.0 + dot(d, d);
        a += b * nz.x / dm;
        var ko = k;
        var no = 0u;
        if (n >= o) { no = n - o; } else { ko = k << (o - n); }
        // (octaves 256 m and wider only: the gullies follow the slope of the hills, not of every knoll)
        let wl = f32(1u << no) / f32(ko);
        gm += g * (b * f32(wl >= 256.0) / (wl * dm));
        b *= 0.5;
    }
    g_erog = gm - up * dot(gm, up);
    return a;
}

// Alpine ranges, 0..1: a ridged multifractal on a warped domain. Twin of alpine3 in procgen.rs.
fn alpine3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    let wl = exp2(f32(n)) / f32(k);
    let wv = vnoise3(p, k, n + 1u, s ^ 0xa1e5u);
    let q = wpos_add(p, wv.yzw * (wl * 0.30));
    var a = 0.0;
    var b = 0.5;
    var wgt = 1.0;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let x = noise_octave(q, k, n, o, s).x;
        var r = 1.0 - min(abs(x), 1.0);
        r = r * r * wgt;
        // (rock breaks at every size: from the fourth octave on a high face keeps its ribs, clefts and ledges)
        wgt = clamp(r * 2.0, 0.0, 1.0);
        a += b * w * r;
        if (o >= 3u) { wgt = max(wgt, 0.70 * smoothstep(0.10, 0.35, a)); }
        b *= 0.5;
    }
    return a * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

// How rugged a region is, and from it where the mountains are alpine ranges and where the land has crags.
// Twins of rugged_region, alpine_region and crag_region in procgen.rs.
fn rugged_region(p: WPos, s: u32) -> f32 {
    return 0.34 - 2.4 * abs(vnoise3(p, 1, 16u, s ^ RUGGED_SEED).x);
}
const RUGGED_SEED: u32 = 0x2dfc51u;
const ALPINE_JOIN: f32 = 2.6;
fn alpine_region(r: f32) -> f32 { return smoothstep(-0.24, 0.0, r); }
fn crag_region(r: f32) -> f32 { return smoothstep(0.10, 0.34, r); }
fn belt_core(r: f32) -> f32 { return smoothstep(-0.10, 0.25, r); }
// Rivers rise in the ranges: towards the axis of a belt a river's cut no longer holds the range down, so the range
// stands over the valley and the river comes out of it. 1 outside a belt, 0 on its axis. Twin of belt_source in procgen.rs.
fn belt_source(r: f32) -> f32 { return 1.0 - smoothstep(-0.05, 0.24, r); }
fn belt_crest(r: f32) -> f32 { let t = clamp((r + 0.10) / 0.44, 0.0, 1.0); return t * t * (3.0 - 2.0 * t); }

// Crags, 0..1: outcrops, tors and cliff bands (the layer loop applies crag_region). Twin of crag3 in procgen.rs.
fn crag3(p: WPos, k: i32, n: u32, s: u32) -> f32 {
    let w0 = octave_weight(k, n, 2u);
    if (w0 <= 0.0) { return 0.0; }
    let m = smoothstep(-0.15, 0.35, vnoise3(p, 1, 10u, s ^ 0xc4abu).x);
    if (m <= 0.0) { return 0.0; }
    let b = noise_octave(p, k, n, 0u, s).x + 0.45 * noise_octave(p, k, n, 1u, s).x + 0.22 * noise_octave(p, k, n, 2u, s).x;
    let th = 0.50 - 0.22 * m;
    let t1 = 0.72 * smoothstep(th, th + 0.07, b) + 0.28 * smoothstep(th - 0.11, th + 0.01, b);
    if (t1 <= 0.0) { return 0.0; }
    let t2 = smoothstep(th + 0.24, th + 0.30, b);
    let top = 0.10 * noise_octave(p, k, n, 3u, s).x * octave_weight(k, n, 3u);
    return w0 * m * (t1 * (0.55 + top) + 0.40 * t2);
}

// Broken crests: notches, cols and gully cuts in the upper part of the mountains, with a tooth here and there between
// them, so that a range seen from far off stands against the sky with a ragged line, not a smooth one. Grows with the
// height the mountains have here (`mtn`): none below 300 m of it, whole from 1100 m; and only on land (`above`, the
// height above the sea): none below 100 m, whole from 400 m. The cuts are V-shaped grooves along the zero lines of
// four octaves (2048 m down to 256 m), -2.5..0.8 times a fifth of the mountains' height (at most CREST_DEPTH). Each
// part fades out with distance by its own width, as the noise octaves do (g_lmin), so the line keeps the notches the
// grid can show and nothing pops between levels of detail. Applied after the layers on bodies with alpine ranges,
// scaled by crest_k. Twin of crest_breakup in procgen.rs.
const CREST_SEED: u32 = 0x5c3e7u;
const CREST_DEPTH: f32 = 450.0;
// (800 m halved per octave, as in crest_breakup)
const CREST_W4: f32 = 50.0;
const CREST_W5: f32 = 25.0;
const CREST_HORN: f32 = 900.0;
fn crest_fade(w: f32) -> f32 {
    if (g_lmin <= 0.0) { return 1.0; }
    return clamp(w / g_lmin - 1.0, 0.0, 1.0);
}
fn crest_breakup(p: WPos, s: u32, mtn: f32, above: f32) -> f32 {
    let high = smoothstep(100.0, 400.0, above);
    let w = smoothstep(300.0, 1100.0, mtn) * high;
    let wh = smoothstep(120.0, 450.0, mtn) * high;
    if (wh <= 0.0) { return 0.0; }
    var sharp = 0.0;
    var v = 0.0;
    var x1 = 0.0;
    for (var o = 0u; o < 4u; o++) {
        let f = crest_fade(800.0 * exp2(-f32(o)));
        if (f <= 0.0) { break; }
        let x = noise_octave(p, 1, 11u, o, s ^ CREST_SEED).x;
        let c = max(1.0 - 2.6 * abs(x), 0.0);
        v -= f * c * c * (1.0 - 0.25 * f32(o));
        // (the teeth stand between the 1024 m cuts, where that octave is furthest above them)
        if (o == 1u) { let t = max(x, 0.0); v += f * 0.8 * t * t; x1 += f * x; }
        if (o == 2u) { x1 += f * x; }
        if (o == 3u) { x1 += f * 0.6 * x; }
        if (o >= 2u) { let r = 1.0 - min(2.2 * abs(x), 1.0); sharp += f * (80.0 + 40.0 * f32(o)) * (r * r - 0.25); }
    }
    let d = min(0.2 * mtn, CREST_DEPTH) * w * v;
    // (horns: see procgen.rs)
    let e = max(above + d - 600.0, 0.0);
    let t = e / (e + 500.0);
    return d + wh * t * (CREST_HORN * t * (smoothstep(-0.9, 0.8, x1) - 0.35) + sharp);
}
// How much of the broken crests a body has (0: none): the relief and mountain_height knobs, in 256ths in bits 8..23 of
// its flags; none under a slope cap or in the broad shape of the land. (d = k * crest_breakup(p, seed, mtn / k, (h - sea) / k))
fn crest_k(b: u32) -> f32 {
    let sc = PL.bodies[b].shape0;
    if (g_octcap < 3u || (sc.x != 0.0 && sc.w < 15.9)) { return 0.0; }
    return f32((body_flags(b) >> 8u) & 0xffffu) * (1.0 / 256.0);
}

fn craters3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 1.0;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        var ko = k;
        var no = 0u;
        if (n >= o) { no = n - o; } else { ko = k << (o - n); }
        let l = lattice(p, ko, no, vec3i(0));
        let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
        var best = 9.0;
        for (var dz = 0; dz < 2; dz++) {
            for (var dy = 0; dy < 2; dy++) {
                for (var dx = 0; dx < 2; dx++) {
                    let off = base + vec3i(dx, dy, dz);
                    let h = hash3(l.c + off, s + o);
                    let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.5 / 1023.0) + 0.25;
                    let r = 0.16 + 0.26 * f32(h >> 30u) * (1.0 / 3.0);
                    best = min(best, length(vec3f(off) + jit - l.f) / r);
                }
            }
        }
        let bowl = select(0.0, best * best - 1.0, best < 1.0);
        let rim = 0.3 * (1.0 - smoothstep(1.0, 1.5, best)) * smoothstep(0.7, 1.0, best);
        a += b * w * (bowl + rim);
        b *= 0.5;
    }
    return a;
}

// 3D cellular noise: (distance to the nearest feature point, cell id 0..1).
fn cellular3(p: WPos, k: i32, n: u32, s: u32) -> vec2f {
    let l = lattice(p, k, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var best = 9.0;
    var id = 0.0;
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let off = base + vec3i(dx, dy, dz);
                let h = hash3(l.c + off, s);
                let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15;
                let d = length(vec3f(off) + jit - l.f);
                if (d < best) { best = d; id = f32(h >> 24u) / 255.0; }
            }
        }
    }
    return vec2f(best, id);
}

// ----------------------------------------------------------------- terrain recipes

fn body_sea(b: u32) -> f32 { return PL.bodies[b].rot0.w; }
fn body_seed(b: u32) -> u32 { return bitcast<u32>(PL.bodies[b].rot1.w); }
fn body_flags(b: u32) -> u32 { return u32(PL.bodies[b].cam_i.w); }
fn earth_on(b: u32) -> bool { return (body_flags(b) & 8u) != 0u; }

// ----------------------------------------------------------------- the Earth map (twin of src/earth.rs)

fn earth_texel(c: vec2i) -> vec4f {
    let t = textureLoad(earth_map, c, 0);
    return vec4f(f32(t.x) - 11000.0, vec3f(t.yzw) / 65535.0);
}

// (elevation m, temperature, moisture, relief) at a direction of body space, bilinear. Twin of earth::sample.
fn earth_sample(up: vec3f) -> vec4f {
    let lat = asin(clamp(up.y, -1.0, 1.0));
    let lon = atan2(-up.z, up.x);
    let x = (lon * (1.0 / 6.2831855) + 0.5) * 4096.0 - 0.5;
    let y = (0.5 - lat * 0.31830987) * 2048.0 - 0.5;
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let xi0 = ((i32(x0) % 4096) + 4096) % 4096;
    let xi1 = (xi0 + 1) % 4096;
    let yi0 = clamp(i32(y0), 0, 2047);
    let yi1 = clamp(i32(y0) + 1, 0, 2047);
    let top = mix(earth_texel(vec2i(xi0, yi0)), earth_texel(vec2i(xi1, yi0)), fx);
    let bot = mix(earth_texel(vec2i(xi0, yi1)), earth_texel(vec2i(xi1, yi1)), fx);
    return mix(top, bot, fy);
}

// Keeps the map's coasts (see earth::coast): the change to the height.
fn earth_coast(e: f32, h: f32, sea: f32, band: f32) -> f32 {
    let up = smoothstep(band, band * 2.0, e);
    let down = smoothstep(band, band * 2.0, -e);
    return max((sea + 2.0) - h, 0.0) * up - max(h - (sea - 2.0), 0.0) * down;
}

// Temperature and moisture of an Earth body (see earth::earth_tm).
fn earth_tm(e: vec4f, alt: f32, d1: f32, d2: f32, d3: f32) -> vec2f {
    return vec2f(e.y - (alt - max(e.x, 0.0)) * (1.0 / 8500.0) + 0.018 * d3 + 0.012 * d1, e.z + 0.018 * d2 - 0.012 * d3);
}

// ----------------------------------------------------------------- a simulated planet's map (twin of src/geomap.rs)

// Compiled in with the shape field (SHAPE_CODE): frames with a simulated planet are drawn with those pipelines, and no
// other planet pays for it. (The gully bake, which has no second set, has it on: see renderer::GEO_OFF.)
const GEO_CODE: bool = SHAPE_CODE;
fn geo_on(b: u32) -> bool { return GEO_CODE && (body_flags(b) & 16u) != 0u; }

// What the map says about a place (GeoAt in geomap.rs, without what only the CPU asks for).
struct GeoAt {
    e: vec4f,       // height above the sea (m), temperature, moisture, relief
    g: vec3f,       // the slope of that height, metres a metre along the ground
    open: f32,      // 0 on a valley's floor and in a lake, 1 away from them
    d: f32,         // metres to the nearest river's line
    reach: f32,     // how far its valley may reach
    hw: f32,        // half its width
    vw: f32,        // and what its valley is made for
    lv: f32,        // its level above the sea
    fall: f32,      // metres it falls a metre
    bank: f32,      // 0 where its banks are steep, 1 where they are flat
    rapid: f32,     // how much of a brook's run from one pool down to the next is here
    nick: f32,      // how far the crest of a brook's bank stands back or juts out
    slump: f32,     // and how much of the bank has slumped
    steps: f32,     // and how much it runs in such steps at all
    lake: f32,      // how much of a lake is here
    lake_lv: f32,
};
// half the width a river must have to show on the grid drawn here (0: draw it as it is); the terrain and the water set it alike
var<private> g_geo_wide: f32 = 0.0;
// which way the river runs there (body space), for the water's shader
var<private> g_geo_flow: vec3f = vec3f(0.0);
// (and how steeply, metres for each metre: both for the look of the water alone)
var<private> g_geo_fall: f32 = 0.0;

fn geo_wide(rel: vec3f) -> f32 { return max(length(rel) - 150.0, 0.0) * (0.5 / 128.0); }

fn geo_angle(t: f32) -> f32 {
    let s = t * t;
    return (512.0 / 0.7854096) * t * (0.999866 + s * (-0.3302995 + s * (0.180141 + s * (-0.085133 + s * 0.0208351))));
}
// (whole cells, the rest): the angle whose tangent is a / b
fn geo_octant(a: f32, b: f32) -> vec2f {
    if (a <= b) { return vec2f(0.0, geo_angle(a / max(b, 1e-20))); }
    return vec2f(1024.0, -geo_angle(b / a));
}
fn geo_w(f: f32, k: i32) -> f32 {
    let t = f - 0.5;
    if (k == 0) { return 0.75 - t * t; }
    let u = 0.5 + f32(k) * t;
    return 0.5 * u * u;
}
// (the slope of geo_w)
fn geo_dw(f: f32, k: i32) -> f32 { return select(select(f, f - 1.0, k < 0), 1.0 - 2.0 * f, k == 0); }
fn geo_cell(c: vec2i) -> vec2i { return vec2i(((c.x % 4096) + 4096) % 4096, clamp(c.y, 0, 2047)); }

// (the neighbour downstream: E NE N NW W SW S SE)
fn geo_down(t: u32) -> vec2i {
    let way = i32(t & 7u);
    return vec2i(select(select(-1, 0, way == 2 || way == 6), 1, way <= 1 || way == 7), select(select(-1, 0, way == 0 || way == 4), 1, way >= 5));
}
// where in the cell `o` its river's node lies, in cells from the point
fn geo_node(o: vec2i, t: u32, f: vec2f) -> vec2f {
    return vec2f(o) + vec2f(f32((t >> 4u) & 63u), f32(t >> 10u)) / 63.0 - f;
}

fn geo_at(b: u32, p: WPos, up: vec3f, water: bool) -> GeoAt {
    // (the angles of an anchor near by, the same for all who ask, and the way from it: see geomap::cell_at)
    let r0 = sqrt(up.x * up.x + up.z * up.z);
    let ai = ((p.i + 32) >> vec3u(6u)) << vec3u(6u);
    let af = vec3f(ai);
    let ad = vec3f(p.i - ai) + p.f;
    let au = normalize(af);
    var ox = geo_octant(abs(au.z), abs(au.x));
    if (au.x < 0.0) { ox = vec2f(2048.0 - ox.x, -ox.y); }
    if (au.z > 0.0) { ox = -ox; }
    var oy = geo_octant(abs(au.y), sqrt(au.x * au.x + au.z * au.z));
    if (au.y > 0.0) { oy = -oy; }
    let ro = max(sqrt(af.x * af.x + af.z * af.z), 1.0);
    let ax = (ad.x * af.z - ad.z * af.x) / ro;
    let ao = (ad.x * af.x + ad.z * af.z) / ro + ax * ax / (2.0 * ro);
    let off = vec2f(ox.y + 651.8986 * (ax / (ro + ao)), oy.y - 651.8986 * ((ad.y * ro - ao * af.y) / (af.y * af.y + ro * ro + ad.y * af.y + ao * ro)));
    let f0 = floor(off);
    var c = vec2i(2048, 1024) + vec2i(vec2f(ox.x, oy.x)) + vec2i(f0);
    var f = off - f0;
    let my = 3.14159265 * PL.bodies[b].center.w / 2048.0;
    let r = max(r0, 0.02);
    let mx = my * r;
    let east = vec3f(up.z, 0.0, -up.x) / r;
    let north = vec3f(-up.y * up.x / r, r, -up.y * up.z / r);
    // (three curls that bend the grid's lines, see PlanetMap::at)
    let wn = i32(round(log2(my)));
    let unit = exp2(f32(wn));
    let sd = body_seed(b) ^ 0x6e0bu;
    var g = vnoise3(p, 1, u32(max(wn + 2, 1)), sd).yzw * 0.30;
    if (water) { g += vnoise3(p, 1, u32(max(wn, 1)), sd).yzw * 0.085 + vnoise3(p, 1, u32(max(wn - 2, 1)), sd).yzw * 0.020; }
    else { g += vnoise3(p, 1, u32(max(wn, 1)), sd).yzw * 0.085; }
    let w = vec2f(dot(g, north), -dot(g, east)) * unit;
    f += vec2f(w.x / mx, -w.y / my);
    let fl = floor(f);
    c += vec2i(fl);
    f -= fl;
    var o: GeoAt;
    o.e = vec4f(0.0);
    var sl = vec2f(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var k = -1; k <= 1; k++) {
            let t = earth_texel(geo_cell(c + vec2i(k, j)));
            o.e += geo_w(f.x, k) * geo_w(f.y, j) * t;
            sl += vec2f(geo_dw(f.x, k) * geo_w(f.y, j), geo_w(f.x, k) * geo_dw(f.y, j)) * t.x;
        }
    }
    o.g = east * (sl.x / mx) - north * (sl.y / my);
    o.open = 1.0;
    o.d = 1e30;
    o.reach = 0.0;
    o.hw = 0.0;
    o.vw = 0.0;
    o.lv = 0.0;
    o.fall = 0.0;
    o.bank = 0.5;
    o.rapid = 0.0;
    o.nick = 0.0;
    o.slump = 0.0;
    o.steps = 0.0;
    o.lake = 0.0;
    o.lake_lv = 0.0;
    g_geo_flow = vec3f(0.0);
    g_geo_fall = 0.0;
    if (!water) { return o; }
    o.reach = 0.75 * min(mx, my);
    var lk = vec2f(0.0);
    var s = 0.0;
    var slope = 0.0;
    var best = 1e30;
    for (var j = -1; j <= 1; j++) {
        for (var k = -1; k <= 1; k++) {
            let t = textureLoad(earth_map, geo_cell(c + vec2i(k, j)) + vec2i(0, 2048), 0);
            if (t.w > 0u) {
                let q = geo_w(f.x, k) * geo_w(f.y, j);
                lk += vec2f(q, q * f32(t.w - 1u) * 0.125);
            }
            if ((t.y & 8u) == 0u) { continue; }
            let nb = geo_down(t.y);
            let t2 = textureLoad(earth_map, geo_cell(c + vec2i(k, j) + nb) + vec2i(0, 2048), 0);
            let a = geo_node(vec2i(k, j), t.y, f) * vec2f(mx, my);
            let ab = geo_node(vec2i(k, j) + nb, t2.y, f) * vec2f(mx, my) - a;
            let l2 = max(dot(ab, ab), 1.0);
            let u = clamp(-dot(a, ab) / l2, 0.0, 1.0);
            let e = a + ab * u;
            let d2 = dot(e, e);
            let l0 = f32(t.x) * 0.125;
            let l1 = f32(t2.x) * 0.125;
            let h0 = f32(t.z) * 0.03125;
            let h1 = select(h0, f32(t2.z) * 0.03125, (t2.y & 8u) != 0u);
            let gw = 1.0 / ((d2 + 625.0) * (d2 + 625.0));
            s += gw;
            o.lv += gw * mix(l0, l1, u);
            o.hw += gw * mix(h0, h1, u);
            slope += gw * max(l0 - l1, 0.0) / sqrt(l2);
            if (d2 < best) {
                best = d2;
                let l = sqrt(l2);
                o.fall = max(l0 - l1, 0.0) / l;
            }
            // (weighed as the level is: that of the nearest reach alone jumped where two reaches meet, and the white water
            // ended there along the edge of a triangle)
            g_geo_flow += (east * ab.x - north * ab.y) * (gw / sqrt(l2));
        }
    }
    if (s > 0.0) {
        o.lv /= s;
        slope /= s;
        g_geo_flow /= s;
        g_geo_fall = slope;
        o.hw = o.hw / s;
        o.d = sqrt(best);
        // (seen from afar: a river narrower than the grid is drawn as wide as the grid can hold, and one much narrower not at all)
        if (g_geo_wide > 0.0) {
            if (o.hw < 0.12 * g_geo_wide) { o.d = 1e30; }
            o.hw = max(o.hw, g_geo_wide * smoothstep(0.12, 0.3, o.hw / g_geo_wide));
        }
        o.vw = min(o.hw, 0.25 * o.reach);
        o.hw = o.vw;
        // The water alone has a last, small bend: no reach of a brook is straight, wide or steep for long. The land keeps its
        // place. (A loop of its own, by the water only: few places ask for it.)
        if (o.d < max(60.0, 1.6 * o.vw + 4.0)) {
            let bend = vnoise3(p, 1, u32(max(wn - 4, 1)), sd);
            let aside = vec2f(dot(bend.yzw, north), dot(bend.yzw, east)) * (0.004 * unit);
            var near = 1e30;
            var side = 0.0;
            var sum = 0.0;
            for (var j = -1; j <= 1; j++) {
                for (var k = -1; k <= 1; k++) {
                    let t = textureLoad(earth_map, geo_cell(c + vec2i(k, j)) + vec2i(0, 2048), 0);
                    if ((t.y & 8u) == 0u) { continue; }
                    let nb = geo_down(t.y);
                    let t2 = textureLoad(earth_map, geo_cell(c + vec2i(k, j) + nb) + vec2i(0, 2048), 0);
                    let a = geo_node(vec2i(k, j), t.y, f) * vec2f(mx, my) - aside;
                    let ab = geo_node(vec2i(k, j) + nb, t2.y, f) * vec2f(mx, my) - aside - a;
                    let l2 = max(dot(ab, ab), 1.0);
                    let e = a + ab * clamp(-dot(a, ab) / l2, 0.0, 1.0);
                    let d2 = dot(e, e);
                    near = min(near, d2);
                    let q = 1.0 / ((d2 + 16.0) * (d2 + 16.0));
                    sum += q;
                    side += q * (a.x * ab.y - a.y * ab.x) / sqrt(l2 * (d2 + 1.0));
                }
            }
            // (never narrower than the ground's mesh can hold)
            // (nor is a brook as wide, or its bank as steep, for ten metres together)
            let little = 1.0 - smoothstep(4.0, 9.0, o.vw);
            var uneven = 0.0;
            if (little > 0.0) { uneven = little * vnoise3(p, 1, 3u, sd).x; }
            o.hw = max(o.hw * (0.78 + 0.32 * bend.x) * (1.0 + 0.35 * uneven), 1.3);
            // (the water cuts into one bank and lays a bar of gravel on the other)
            o.bank = clamp(0.5 + 0.8 * bend.y * (side / max(sum, 1e-30)), 0.0, 1.0);
            o.d = mix(sqrt(near), o.d, smoothstep(20.0, 60.0, o.d));
            o.bank = clamp(o.bank + 1.4 * uneven, 0.0, 1.0);
            // (and every dozen metres a bar of gravel runs out flat into the water)
            var bar = 0.0;
            if (little > 0.0) { bar = little * smoothstep(0.14, 0.36, vnoise3(p, 1, 3u, body_seed(b) ^ 0x6e0cu).x); }
            o.bank = max(o.bank, 0.85 * bar);
            let loose = little * (1.0 - smoothstep(o.hw, o.hw + 4.0, o.d)) * (1.0 - smoothstep(0.5, 2.0, g_geo_wide));
            // (stride by stride the crest is bitten into, and pieces have slid down half way)
            let close = little * (1.0 - smoothstep(0.5, 2.0, g_geo_wide));
            if (close > 0.0 && o.d > o.hw - 0.5 && o.d < o.hw + 8.0) {
                let ns = body_seed(b) ^ 0x6e0cu;
                let a = vnoise3(p, 1, 2u, ns).x;
                o.nick = close * (0.75 * a + 0.40 * vnoise3(p, 1, 1u, ns).x);
                o.slump = close * smoothstep(0.02, 0.22, a);
            }
            // a brook runs in steps, pool by pool (see PlanetMap::at); from afar its slope is even
            let small = (1.0 - smoothstep(4.0, 9.0, o.vw)) * (1.0 - smoothstep(o.hw + 0.3, o.hw + 2.0, o.d)) * (1.0 - smoothstep(0.5, 2.0, g_geo_wide));
            var rag = 0.0;
            if (max(small, loose) > 0.0) { rag = vnoise3(p, 1, 2u, sd).x; }
            if (small > 0.0) {
                let hill = smoothstep(0.04, 0.14, slope);
                let u = o.lv / 0.45 + (0.4 * rag + 0.3 * (o.bank - 0.5)) * (1.0 - 0.85 * hill);
                let run = u - floor(u);
                let lip = mix(0.72, 0.10, hill);
                let lv = 0.45 * (floor(u) + 0.36 + smoothstep(lip, 1.0, run));
                let on = small * smoothstep(1.0, 3.0, o.lv);
                o.rapid = on * smoothstep(max(lip, 0.45), max(lip, 0.45) + 0.10, run) * (1.0 - smoothstep(0.94, 1.0, run));
                o.lv = mix(o.lv, lv, on);
                o.steps = on;
            }
            o.d = max(o.d + loose * clamp(1.5 * rag + 0.8 * bar, -1.0, 1.0) * min(min(0.6 * o.hw, 1.2), o.hw - 1.05) * smoothstep(0.0, 0.8 * o.hw, o.d), 0.0);
        }
        o.open = smoothstep(1.6 * o.vw + 4.0, o.reach, sqrt(best));
    }
    if (lk.x > 0.0) {
        o.lake = lk.x;
        o.lake_lv = lk.y / lk.x;
        o.open *= 1.0 - smoothstep(0.0, 0.5, lk.x);
    }
    return o;
}

// (twins of geomap::low and geomap::damp)
fn geo_low(e: f32) -> f32 { return mix(0.12, 1.0, smoothstep(0.0, 70.0, abs(e))); }
fn geo_damp(open: f32, m: f32) -> f32 { return m + max(0.75 - m, 0.0) * 0.55 * (1.0 - smoothstep(0.05, 0.45, open)); }

// How the rivers and lakes cut the ground: (the share cut, the height left, the level of the water). Twin of geomap::cut.
fn geo_cut(g: GeoAt, h: f32, sea: f32, ks: f32, kv: f32) -> vec3f {
    var o = vec3f(0.0, h, sea);
    if (g.d < g.reach) {
        let lv = sea + g.lv * ks;
        let depth = min(0.2 * g.hw + mix(0.25, 0.6, smoothstep(1.0, 8.0, g.hw)), 6.0) * (1.0 - 0.25 * g.rapid);
        let fp = 1.6 * g.vw + 4.0;
        let wall = min(30.0 + 2.2 * max(h - lv - 1.0, 0.0), g.reach - fp);
        let t = kv * (1.0 - smoothstep(fp, fp + wall, g.d)) * (1.0 - g.lake) * smoothstep(-3.0, 0.5, g.e.x);
        let bed = 1.0 - smoothstep(0.4 * g.hw, g.hw, g.d);
        let run = clamp((g.d - 0.85 * g.hw) / ((mix(g.hw + 1.9, fp, g.bank) - 0.85 * g.hw) * (1.0 + g.nick)), 0.0, 1.0);
        let dry = 1.0 - run;
        let shelf = 0.46 * smoothstep(0.0, 0.34, run) + 0.54 * smoothstep(0.62, 1.0, run);
        let rise = mix(1.0 - dry * dry, shelf, g.slump * (1.0 - 0.7 * g.bank));
        o = vec3f(t, mix(h, lv + rise - depth * bed, t), sea + g.lv * ks * t);
    }
    if (g.lake > 0.0) {
        let lv = g.lake_lv * ks;
        let rim = max(o.y, sea + lv + 1.0 - 30.0 * g.lake);
        o = vec3f(max(o.x, smoothstep(0.0, 0.3, g.lake)), mix(o.y, rim, smoothstep(0.0, 0.04, g.lake)), max(o.z, sea + lv * smoothstep(0.0, 0.02, g.lake)));
    }
    return o;
}

// How rugged a region is, by its map (procgen::geo_rugged).
fn geo_rugged(relief: f32) -> f32 { return (relief - 0.5) * 0.9; }

// ----------------------------------------------------------------- rivers
// Twin of the river code in procgen.rs (see there): keep the numbers the same.

// The water level at the terrain point evaluated last (terrain_layers, terrain_height3 and all that call
// them): the sea level, or the level of the river that runs there. Compare heights with this, not with body_sea.
var<private> g_wl: f32 = 0.0;
// how much the place is canyon country (cliffiness from 2 to 3), set with the shape field (shape_wl)
var<private> g_mesa: f32 = 0.0;
// in canyon country: how far down into a canyon the point is (0 on the tableland, 1 on the floor) and whether it
// is on one of the walls (set by shape_extra)
var<private> g_cany: f32 = 0.0;
var<private> g_wall: f32 = 0.0;
// (ground agent) an erg here (its dune share, 0..1) and how much of a dune the point is on, 0..1 (shape_extra)
var<private> g_erg: vec2f = vec2f(0.0);
// (ground agent) karst here (0..1) and how much of it is warm (tower) karst, 0..1 (shape_extra)
var<private> g_karst: vec2f = vec2f(0.0);
// (ground agent) Set from a terrain node's info (bit 30 clear, see Terrain::node_bounds): no karst can reach the node.
var<private> g_karst_off: bool = false;
// Which way and how fast (0..1) that river runs there, body space; zero away from rivers.
var<private> g_rflow: vec3f = vec3f(0.0);
// Set by a shader that wants g_rflow (the water): the others skip the work for it.
var<private> g_flow_on: bool = false;
// Set from a terrain node's info (bit 14, BodyData::river_clear): no river layer changes anything on
// the node, so they are skipped there.
var<private> g_river_off: bool = false;
// Set from a terrain node's info (bit 13, BodyData::mountain_clear): no alpine range and no crag on the node.
var<private> g_mtn_off: bool = false;
// How much of an alpine range the terrain point evaluated last is (0..1), for the far look of the ground.
var<private> g_alp: f32 = 0.0;

const RIVER_GMIN: f32 = 1.2e-4;
const RIVER_BANK: f32 = 1.2;

// Pipeline-overridable switches. The renderer builds lean terrain and water pipelines with them off and draws
// with those the nodes that need none of it (bits 3 and 7 of a node's info, set on the CPU: no tributary, no
// waterfall step, no volcano can reach the node; see Terrain::variant). A switch that is off takes its code out of the shader, which an
// ordinary branch does not: the code a shader holds costs even where it does not run.
override TRIB_CODE: bool = true;
override STEP_CODE: bool = true;
// (the terrain's pipelines without the volcanoes are built from modules with VOLC_CODE made a constant,
// renderer::VOLC_OFF; the water's lean one sets it off as an override. The ergs' dunes are behind it too.)
override VOLC_CODE: bool = true;
// (ground agent) The karst's code (shape_extra, the cenotes' water in terrain.wgsl) is only in the terrain pipelines for
// the nodes karst can reach (Renderer::p_terrain_karst): compiled into the full one it cost about 1 ms even where no
// karst was drawn (even as an override that was off, so it is a const the karst modules replace,
// renderer::KARST_OFF). Everywhere else (the water's bed, the other terrain pipelines) the ground is without it.
const KARST_CODE: bool = false;
// (and the river deltas and their plumes go with them: a node near a delta takes the full pipeline, see delta.rs)
override DELTA_CODE: bool = true;

// Waterfalls: in the hills a river runs level for a stretch, then drops 7 m (times the relief) at once. Returns
// (the rise with the steps, the plunge pool below a drop 0..1, the drop itself 0..1). Twin of river_steps in procgen.rs.
fn river_steps(rise: f32, ks: f32) -> vec3f {
    if (!STEP_CODE) { return vec3f(rise, vec2f()); }
    let u = rise / (7.0 * ks);
    let f = u - floor(u);
    let on = smoothstep(10.0 * ks, 24.0 * ks, rise);
    let stepped = 7.0 * ks * (floor(u) + smoothstep(0.985, 1.0, f));
    let pool = smoothstep(0.86, 0.94, f) * (1.0 - smoothstep(0.978, 0.986, f));
    let fall = smoothstep(0.982, 0.988, f) * (1.0 - smoothstep(0.997, 1.0, f));
    return vec3f(rise + (stepped - rise) * on, pool * on, fall * on);
}

// How much of a waterfall's drop the place river_cut saw last is (0..1, times the river's share there).
var<private> g_rfall: f32 = 0.0;
// and of the plunge pool below one
var<private> g_rpool: f32 = 0.0;

// How far from its line a river layer changes the ground at a place (m), or 0 where it changes nothing.
// Twin of river_reach in procgen.rs.
fn river_reach(l: Layer, sea: f32, land: f32, h: f32, mf: f32) -> f32 {
    let ks = l.x.x;
    let x = max(land + l.w.w - sea, 0.0);
    let w = sea + river_steps(x * x / (x + 4.0 * ks), ks).x;
    if (mf <= 0.0 || l.v.x <= 0.0 || h <= sea - ks || w - h >= 12.0 * ks) {
        return 0.0;
    }
    return l.v.y * 4.25 + 3.0 + l.v.z * clamp(0.4 + max(h - w, 0.0) / (60.0 * ks), 1.0, 4.0);
}

// -1..1 along the river found last: where it narrows and where it pools.
var<private> g_rvar: f32 = 0.0;

// The river's line with its bends: m1, m2, m3 = the three bend noises (512, 256 and 128 m) at the place.
// Returns (metres to the line, the gradient across it). Twin of river_bend in procgen.rs.
fn river_bend(nz: vec4f, m1: vec4f, m2: vec4f, m3: vec4f, up: vec3f) -> vec4f {
    let gt = nz.yzw - up * dot(nz.yzw, up);
    let gm0 = max(length(gt), RIVER_GMIN);
    let nv = nz.x + gm0 * (300.0 * m1.x + 160.0 * m2.x + 45.0 * m3.x);
    let gb = m1.yzw * (300.0 / 512.0) + m2.yzw * (160.0 / 256.0) + m3.yzw * (45.0 / 128.0);
    let gv = gt + gm0 * (gb - up * dot(gb, up));
    g_rvar = m3.x;
    return vec4f(abs(nv) / max(min(length(gv), 3.0 * gm0), RIVER_GMIN), gv * sign(nv));
}

// The cut of a river layer d metres from its line: (share of the pull, the level pulled to, the water
// level, how far the river is above the sea). Twin of river_cut in procgen.rs.
fn river_cut(l: Layer, sea: f32, land: f32, h: f32, d: f32, rvar: f32, mf: f32) -> vec4f {
    let ks = l.x.x;
    let x = max(land + l.w.w - sea, 0.0);
    let r0 = x * x / (x + 4.0 * ks);
    let st = river_steps(r0, ks);
    let rise = st.x;
    let w = sea + rise;
    let sz = 1.0 - 0.65 * smoothstep(8.0 * ks, 110.0 * ks, r0);
    let wc = l.v.y * sz * (1.0 + 0.7 * rvar);
    let depth = min(l.w.x * (0.5 + 0.5 * sz) * (1.0 - 0.4 * rvar), 0.23 * wc * ks) + 1.6 * ks * st.y;
    let bank = min(RIVER_BANK, 0.11 * wc) * ks;
    let fp = wc * 2.5 + 3.0;
    let hw = l.v.z * clamp(0.4 + max(h - w, 0.0) / (60.0 * ks), 1.0, 4.0);
    let t = clamp((1.0 - smoothstep(fp, fp + hw, d)) * clamp(mf, 0.0, 1.0) * l.v.x * smoothstep(sea - ks, sea + 2.5 * ks, h) * (1.0 - smoothstep(0.0, 12.0 * ks, w - h)), 0.0, 1.0);
    let wcl = max(wc, 0.6 * g_lmin);
    let tgt = w + bank - (bank + depth) * (1.0 - smoothstep(0.15 * wcl, wcl, d));
    g_rfall = st.z * t;
    g_rpool = st.y * t;
    return vec4f(t, tgt, sea + rise * t, rise);
}

// River deltas (see src/delta.rs, the twin): where a river meets the sea on some coasts it fans out into
// branching channels with low bars between them. How much of the fan the terrain point evaluated last is (0..1:
// the ground and the plants read it), and how much silt the water carries there (0..1, the plume out to sea).
var<private> g_delta: f32 = 0.0;
var<private> g_plume: f32 = 0.0;
// where in the plume: its place along the coast (m) and how far out (u, see delta_reach), for the water's streaks
var<private> g_plume_c: vec2f = vec2f(0.0);
// Set by the water's colour pass: the plume reaches further out than the fan, and only the water needs it.
var<private> g_plume_on: bool = false;
// Set from a terrain node's info (bit 16, BodyData::delta_clear): no delta on the node.
var<private> g_delta_off: bool = false;

// g_delta as the ground and the plants take it at the final height h: layers after the rivers (volcanoes) can
// raise the ground far above where the fan lay. Twin of the end of BodyData::height_river.
fn delta_ground(b: u32, h: f32) -> f32 {
    return g_delta * (1.0 - smoothstep(5.0, 12.0, h - body_sea(b)));
}

// Is there a delta here: (share 0..1, widest half width m, how far along the fan 0 apex .. 1 front). Twin of delta_reach.
fn delta_reach(l: Layer, sea: f32, land: f32, h: f32, mf: f32, p: WPos, seed: u32, umax: f32) -> vec3f {
    let ks = l.x.x;
    let u0 = (sea + 5.0 * ks - land) / (12.6 * ks);
    // (a lake's fan, on its own shore, from where the ground stands above the water to where the lake bed lies 5 ks under it.
    // `lb`: how big the lake is likely to be, see delta.rs: where the broad land is low, 8 to 24 ks above the water.
    // A big lake's fan begins up to 5 ks above the water and is up to 855 m wide (under 880 m: delta_cut tells a lake's fan by it)
    let lk = u0 < -0.05;
    let lb = 1.0 - smoothstep(8.0, 24.0, (land - sea) / ks);
    let u = select(u0, (sea + (2.5 + 2.5 * lb) * ks - h) / ((7.5 + 2.5 * lb) * ks), lk);
    // (a sea's fan is as wide as it is long, or nearly: 0.9 to 2.7 km on either side of the line at its widest; a lake's
    // 150 to 450 m, or to 855 m on a big lake)
    var wk = 1.8;
    if (lk) {
        wk = 0.3 + 0.27 * lb;
    }
    if (!DELTA_CODE || g_delta_off || mf <= 0.0 || l.v.x <= 0.0 || u < -0.05 || u > umax) {
        return vec3f(0.0, 0.0, u);
    }
    let r = vnoise3(p, 1, 15u, seed ^ 0xde17u).x;
    let pres = smoothstep(-0.05, 0.1, r) * min(mf, 1.0) * min(l.v.x, 1.0);
    return vec3f(pres, (500.0 + 1000.0 * smoothstep(0.1, 0.5, r)) * wk, u);
}

// The delta at a place: (share of the blend, the height it pulls to, the plume's place along the coast, the silt
// plume). Twin of delta_cut (the detail limit is g_lmin).
fn delta_cut(l: Layer, sea: f32, h: f32, side: f32, sd0: f32, pres: f32, wm: f32, u: f32, p: WPos, seed: u32) -> vec4f {
    let ks = l.x.x;
    let o1 = vnoise3(p, 1, 10u, seed ^ 0xde21u).x;
    let o2 = vnoise3(p, 1, 8u, seed ^ 0xde22u).x;
    // (only the water's colour pass wants the plume: g_plume_on)
    var ap = sd0;
    var plume = pres * f32(g_plume_on);
    if (g_plume_on) {
        let drift = clamp(2.0 * vnoise3(p, 1, 14u, seed ^ 0xde28u).x, -1.0, 1.0);
        let off = max(u - 0.6, 0.0);
        // (the plume keeps its width from before the sea's fans were widened, see delta.rs)
        var wp = wm;
        if (wm >= 880.0) { wp = wm / 1.8; }
        ap = sd0 - drift * wp * 1.2 * off;
        plume *= (1.0 - smoothstep(0.45, 1.0, abs(ap) / (wp * (0.35 + 0.8 * off)) + 0.25 * o2)) * smoothstep(0.2, 0.5, u) * (1.0 - smoothstep(0.9, 1.5, u + 0.2 * o1)) * (1.0 - 0.75 * f32(wm < 880.0));
    }
    if (abs(side) > 1.0e8) {
        return vec4f(0.0, h, ap, plume);
    }
    let w = max(wm * (0.04 + 0.96 * smoothstep(-0.02, 0.8, u)) * (1.0 + 0.3 * (0.6 * o1 + 0.4 * o2)), 1.0);
    let sm = sd0 + (side - sd0) * (1.0 - 0.88 * smoothstep(0.0, 0.3, u)) + w * 0.5 * o1 * smoothstep(0.1, 0.5, u);
    let b1 = vnoise3(p, 1, 7u, seed ^ 0xde25u).x;
    let fan = (1.0 - smoothstep(0.65, 1.0, abs(sm) / w + 0.15 * o2 + 0.1 * b1)) * smoothstep(-0.05, 0.1, u) * (1.0 - smoothstep(0.8, 1.05, u + 0.3 * (o1 - o2) + 0.12 * b1)) * pres * (1.0 - smoothstep(0.7, 1.0, (abs(sd0) + (0.24 + 0.2 * o1 + 0.1 * b1) * wm) / (1.32 * wm + 45.0))) * (1.0 - smoothstep(4.0 * ks, 10.0 * ks, h - sea));
    if (fan <= 0.0) {
        return vec4f(0.0, h, ap, plume);
    }
    let c = sm / w + 0.1 * smoothstep(0.1, 0.4, u) * vnoise3(p, 1, 10u, seed ^ 0xde23u).x;
    let g = vnoise3(p, 1, 13u, seed ^ 0xde24u).x;
    var dmin = 9.0;
    for (var leaf = 0u; leaf < 8u; leaf++) {
        var cc = 0.0;
        var half = 0.42;
        for (var lvl = 0u; lvl < 3u; lvl++) {
            let id = (1u << lvl) + (leaf >> (3u - lvl));
            let hs = fract(f32(id) * 0.618034 + g * 3.7);
            let u0 = 0.1 + 0.2 * f32(lvl) + 0.15 * hs;
            var open = smoothstep(u0, u0 + 0.3, u);
            if (lvl > 0u && hs > 0.8) { open = 0.0; }
            if (((leaf >> (2u - lvl)) & 1u) == 1u) { cc += half * (0.55 + 0.9 * hs) * open; } else { cc -= half * (1.45 - 0.9 * hs) * open; }
            half *= 0.5;
        }
        dmin = min(dmin, abs(c - cc));
    }
    let dm = dmin * w;
    let b2 = vnoise3(p, 1, 5u, seed ^ 0xde26u).x;
    let wch = (2.2 * l.v.y + 30.0) * (1.0 - 0.45 * smoothstep(0.1, 0.9, u)) * (0.8 + 0.3 * b1);
    let wcl = max(wch, 0.6 * g_lmin);
    let ch = 1.0 - smoothstep(0.4 * wcl, wcl, dm + 0.2 * wcl * b2);
    let levee = smoothstep(wcl, 1.5 * wcl, dm) * (1.0 - smoothstep(1.5 * wcl, 4.0 * wcl, dm));
    let old = vnoise_d(vec2f(c * 7.0 + 0.6 * b1 + 1.2 * o2, u * 2.6 + 0.2 * b1), seed ^ 0xde27u).x;
    let lag = smoothstep(0.35, 0.6, old + 0.2 * b2) * (1.0 - ch) * smoothstep(0.15, 0.35, u);
    let bar = sea + ks * (0.55 + 0.2 * b1 + 0.12 * b2 - 0.35 * clamp(u, 0.0, 1.0) + 0.3 * levee - 1.5 * lag + 0.45 * f32(wm < 880.0));
    let tgt = bar + (sea - 1.8 * ks - bar) * ch;
    return vec4f(fan, tgt, ap, plume);
}

// Tributaries: a second network of lines that joins a river from one side (see river_trib in procgen.rs, its twin).
// `side`: the signed distance to the river (1e9 with its sign where it is far), `sd0` the same without the bends.
// Returns the distance to the tributary's line as river_cut takes it, or 1e30.
// How far the camera is from the point being worked out (m), for the tributaries: 0 (the default, and on the CPU)
// works them out everywhere. The terrain and the water set it, so only the land near the camera pays for them: they
// narrow and fill in from 1.1 km out and are gone by 1.5 km (the far terrain shows only the main rivers).
var<private> g_tribd: f32 = 0.0;
// Set from a terrain node's info (bit 3, BodyData::river_flags): no tributary in reach on the node.
var<private> g_trib_off: bool = false;
fn trib_near() -> f32 {
    if (!TRIB_CODE || g_trib_off) { return 0.0; }
    return 1.0 - smoothstep(1100.0, 1500.0, g_tribd);
}

fn river_trib(p: WPos, up: vec3f, k: i32, n: u32, seed: u32, rv: f32, side: f32, sd0: f32, sel: f32, wj: f32, up_r0: f32) -> f32 {
    if (!TRIB_CODE) { return 1e30; }
    let up_r = up_r0 * trib_near();
    if (rv <= 0.0 || abs(sd0) > 900.0 || up_r <= 0.0) { return 1e30; }
    let allow = smoothstep(-wj, 0.0, side * select(-1.0, 1.0, sel >= 0.0)) * (1.0 - smoothstep(550.0, 900.0, abs(sd0))) * smoothstep(0.45, 0.60, abs(sel)) * up_r;
    if (allow <= 0.0) { return 1e30; }
    let nt = fbm3g(p, k, n - 1u, 1u, seed ^ 0x3b1du);
    let dt = abs(nt.x) / max(length(nt.yzw - up * dot(nt.yzw, up)), RIVER_GMIN) * 1.8 + (1.0 - allow) * 1.2 * rv;
    if (dt > rv) { return 1e30; }
    g_tribg = nt.yzw;
    return dt;
}
// Which side of a river its tributaries come from (twin of river_sel in procgen.rs). gt: the river noise's gradient
// along the ground.
// Where a river has tributaries: in the hills (twin of river_upland in procgen.rs).
fn river_upland(rise: f32, ks: f32) -> f32 { return smoothstep(8.0 * ks, 16.0 * ks, rise); }
fn river_sel(gt: vec3f, gm0: f32) -> f32 { return dot(gt, vec3f(0.48, 0.6, 0.64)) / gm0; }
// the gradient of the tributary's noise where river_trib found one (which way it runs)
var<private> g_tribg: vec3f = vec3f(0.0);

// What the layer loop hands to the shape field. Twin of Sums in src/shape.rs (see there).
struct LayerSums {
    h: f32, hr: f32,                       // the height; the height without the blend layers (river cuts)
    mtn: f32, rug: f32, carve: f32,        // what the mountain, rugged and carved-valley layers added, as left in h ...
    mtn_r: f32, rug_r: f32, carve_r: f32,  // ... and in full, as in hr
    tc: f32,                               // the share of h that is the river cuts' target level
    pm: f32, pr: f32,                      // slope potential of the mountain and rugged layers
    pbw: f32, pbt: f32, pc: f32,           // and of the river cuts and carved valleys
};

// The slope of the broad land at p (metres per metre, body space): the layers before layer `upto` that
// make it (wide, added, without a mask). Rivers run down it. Only asked for where a river's water is.
fn broad_slope(first: u32, upto: u32, p: WPos) -> vec3f {
    var gl = vec3f(0.0);
    for (var j = 0u; j < upto; j++) {
        let l = PL.layers[first + j];
        if ((l.u.x & 0xff0000ffu) != 0u || ((l.u.x >> 16u) & 0xffu) != 0u || ((l.u.x >> 24u) & 0xfu) != 0u) { continue; }
        let remap = (l.u.x >> 8u) & 0xffu;
        let vg = fbm3g(p, i32(l.u.y), l.u.z, min(l.u.w, g_octcap), bitcast<u32>(l.x.z));
        var dv = l.v.x;
        if (remap == 1u) { let u = clamp((vg.x - l.v.y) / (l.v.z - l.v.y), 0.0, 1.0); dv *= 6.0 * u * (1.0 - u) / (l.v.z - l.v.y); }
        else if (remap == 2u) { dv *= 0.5; }
        gl += dv * vg.yzw;
    }
    return gl;
}

// ----------------------------------------------------------------- gullies
// Gullies that drain as a network: four orders from 128 m apart to 16 m, each a phasor stripe noise across the
// slope of the ground as it stands with the orders before it, so a finer gully turns down the wall of a coarser one
// and ends in its bed. See src/gully.rs. Returns the metres each order adds (h) and how much of each order's bed the
// place is (bed, 0..1, for the ground's colour). `g`: the slope of the hill layers so far over the relief (erosion3g).
// Twin of gully::gully. The terrain's vertex shader does not hold it: it reads the orders baked per node
// (gully_bake.wgsl, GULLY_INLINE off in its modules); everything else works them out here.
const GULLY_SEED: u32 = 0x6a11e5u;
// (made `const GULLY_INLINE: bool = false;` in the modules of the terrain and the water by renderer::module_planet:
// a const, not an override, so that the code is not there at all)
const GULLY_INLINE: bool = true;
struct GullyOut { h: vec4f, bed: vec4f };
// (how much of a gully's bed the place is, 0..1, for the ground's colour: set by the terrain's vertex; GPU only)
var<private> g_gbed: f32 = 0.0;
// (g_gully_defer, set by the gully bake: terrain_layers then leaves the gullies out and keeps the slope they need,
// g_gully_g; in the modules without GULLY_INLINE it always does. Either way it keeps their share g_gully_k)
var<private> g_gully_defer: bool = false;
var<private> g_gully_g: vec3f = vec3f(0.0);
var<private> g_gully_k: f32 = 0.0;
// (no gullies under a slope cap, which could not hold them: as for the broken crests, see crest_k)
fn gully_on(b: u32) -> bool {
    let sc = PL.bodies[b].shape0;
    return !(sc.x != 0.0 && sc.w < 15.9);
}
// (how much of each order is drawn: those under twice the detail limit fade out)
fn gully_fade() -> vec4f {
    if (g_lmin <= 0.0) { return vec4f(1.0); }
    return clamp(vec4f(128.0, 64.0, 32.0, 16.0) / g_lmin - 2.0, vec4f(0.0), vec4f(1.0));
}
fn gully_bed(r: f32, st: f32) -> f32 { return (1.0 - smoothstep(0.35, 0.75, r)) * smoothstep(0.01, 0.04, st); }
// (the face's two axes without indexing a vector by a variable, which a GPU may do through memory: face j's axes
// are the two after it, (j+1)%3 and (j+2)%3)
fn gully_ax(v: vec3f, j: u32) -> f32 { return select(select(v.z, v.y, j == 1u), v.x, j == 0u); }
fn gully_uv(v: vec3f, j: u32) -> vec2f { return select(select(v.xy, v.zx, j == 1u), v.yz, j == 0u); }
fn gully_uvi(v: vec3i, j: u32) -> vec2i { return select(select(v.xy, v.zx, j == 1u), v.yz, j == 0u); }
fn gully(p: WPos, up: vec3f, g: vec3f, seed: u32) -> GullyOut {
    let s = length(g);
    // (none on level ground; full from a slope of one in ten, and no deeper past one in five)
    let st = smoothstep(0.02, 0.1, s) * min(s, 0.2);
    if (st <= 0.0) {
        return GullyOut();
    }
    let ax = abs(up);
    let mx = max(max(ax.x, ax.y), ax.z);
    let rr = length(vec3f(p.i));
    var sum = 0.0;
    var dh = vec4f(0.0);
    var bd: vec4f;
    for (var j = 0u; j < 3u; j++) {
        let wj = smoothstep(-300.0, 0.0, (gully_ax(ax, j) - mx) * rr);
        if (wj <= 0.0) {
            continue;
        }
        var gg = gully_uv(g, j);
        var qo = 1.0;
        for (var o = 0u; o < 4u; o++) {
            let n = 7u - o;
            let cs = f32(1u << n);
            let lt = lattice(p, 1, n, vec3i(0));
            let c = gully_uvi(lt.c, j);
            let f = gully_uv(lt.f, j);
            // across the slope as it stands now (the coarser orders included)
            let dir = vec2f(-gg.y, gg.x) / max(length(gg), 1e-4);
            let u = f * f * (3.0 - 2.0 * f);
            var acc = vec2f(0.0);
            for (var k = 0; k < 4; k++) {
                let ci = k & 1;
                let cj = k >> 1u;
                let w = select(1.0 - u.x, u.x, ci == 1) * select(1.0 - u.y, u.y, cj == 1);
                let ph = f32(hash3(vec3i(c.x + ci, c.y + cj, i32(j)), seed + o) >> 8u) * (1.0 / 16777216.0);
                let t = 6.2831853 * (dot(f - vec2f(f32(ci), f32(cj)), dir) + ph);
                // (and its own strength: some gullies die out, so they do not run on side by side like a comb)
                let am = 0.25 + 1.5 * min(fract(ph * 7.0), 0.5);
                acc += (w * am) * vec2f(cos(t), sin(t));
            }
            let m = max(length(acc), 0.5);
            // (a narrow bed and broad round ribs: the root of the wave, from 0 in the bed to 1 on the rib)
            let r = sqrt(0.5 + 0.5 * acc.x / m + 0.08);
            bd[o] = max(bd[o], gully_bed(r, st) * qo);
            // (depth: a sixth of the spacing on a slope of one in five, each order 0.6 of the one before)
            let d = 0.5 * cs * st * qo;
            qo *= 0.6;
            dh[o] += wj * d * (2.0 * r - 1.3);
            // (the next order runs down the slope with this one in it)
            gg += dir * (-6.2831853 * d * acc.y / (m * cs * 2.0 * r));
        }
        sum += wj;
    }
    return GullyOut(dh / sum, bd);
}

// The spurs and valleys of a mountain the planet map lifts: see src/gully.rs. Twin of gully::ribs.
const RIB_SEED: u32 = 5u;
fn ribs(p: WPos, up: vec3f, g: vec3f, seed: u32) -> f32 {
    let run = smoothstep(0.02, 0.10, length(g));
    if (run <= 0.0) { return 0.0; }
    let ax = abs(up);
    let mx = max(max(ax.x, ax.y), ax.z);
    let rr = length(vec3f(p.i));
    var sum = 0.0;
    var h = 0.0;
    for (var j = 0u; j < 3u; j++) {
        let wj = smoothstep(-300.0, 0.0, (gully_ax(ax, j) - mx) * rr);
        if (wj <= 0.0) { continue; }
        var gg = gully_uv(g, j);
        var q = 1.0;
        for (var o = 0u; o < 4u; o++) {
            let n = 10u - o;
            let cs = f32(1u << n);
            let fd = crest_fade(cs);
            if (fd <= 0.0) { break; }
            let lt = lattice(p, 1, n, vec3i(0));
            let c = gully_uvi(lt.c, j);
            let f = gully_uv(lt.f, j);
            let dir = vec2f(-gg.y, gg.x) / max(length(gg), 1e-4);
            let u = f * f * (3.0 - 2.0 * f);
            var acc = vec2f(0.0);
            for (var k = 0; k < 4; k++) {
                let ci = k & 1;
                let cj = k >> 1u;
                let w = select(1.0 - u.x, u.x, ci == 1) * select(1.0 - u.y, u.y, cj == 1);
                let ph = f32(hash3(vec3i(c.x + ci, c.y + cj, i32(j)), seed + o) >> 8u) * (1.0 / 16777216.0);
                let t = 6.2831853 * (dot(f - vec2f(f32(ci), f32(cj)), dir) + ph);
                let am = 0.4 + 1.2 * min(fract(ph * 7.0), 0.5);
                acc += (w * am) * vec2f(cos(t), sin(t));
            }
            let al = length(acc);
            let k = min(al / 0.35, 1.0);
            // (atan2 of nothing is not defined)
            let ph = select(0.0, atan2(acc.y, acc.x), al > 1e-6);
            h += fd * wj * q * k * (1.0 - 0.63661977 * abs(ph));
            gg -= dir * (0.45 * length(gg) * k * acc.y / max(al, 1e-6));
            q *= 0.55;
        }
        sum += wj;
    }
    return run * h / sum;
}
// The shape of the mountains the planet map lifts, and how much of it a place has. Twins of procgen::range_shape and
// procgen::range_share.
fn range_shape(p0: WPos, up: vec3f, s: u32, mtn: f32, above: f32, g: vec3f) -> f32 {
    let m = max(mtn, 0.0);
    let q = m / (1.0 + m / 600.0);
    let gl = length(g);
    let j = smoothstep(0.03, 0.12, gl) * smoothstep(260.0, 420.0, above);
    var jag = 0.0;
    var bend = vec3f(0.0);
    if (j > 0.0) {
        for (var o = 6u; o < 10u; o++) {
            let f = j * crest_fade(800.0 * exp2(-f32(o)));
            if (f <= 0.0) { break; }
            let n = noise_octave(p0, 1, 11u, o, s ^ CREST_SEED);
            jag += f * select(select(select(0.0, 0.8, o == 9u), 1.5, o == 8u), 2.6, o == 7u) * n.x;
            bend += f * select(select(0.0, 0.9, o == 7u), 2.2, o == 6u) * n.yzw;
        }
    }
    let p = wpos_add(p0, bend);
    let d = 175.0 * sqrt(min(gl, 0.35)) * (1.7 - 0.7 * smoothstep(400.0, 900.0, above)) + 0.5 * q;
    var cr = 0.0;
    var x = vec3f(0.0);
    for (var o = 1u; o < 4u; o++) {
        let f = crest_fade(800.0 * exp2(-f32(o)));
        if (f <= 0.0) { break; }
        let v = noise_octave(p, 1, 11u, o, s ^ CREST_SEED).x;
        x = select(x, vec3f(f * v), vec3<bool>(o == 1u, o == 2u, o == 3u));
        cr += f * (0.65 - 0.13 * f32(o)) * (0.58 - min(1.9 * abs(v), 1.0));
    }
    var a = d * ribs(p, up, g, s ^ RIB_SEED) + q * cr;
    let over = max(a - 0.55 * d - 0.3 * q, 0.0);
    a -= 0.5 * over * over / (over + 50.0);
    if (over > 0.0) {
        let k = smoothstep(0.0, 90.0, over);
        let f4 = crest_fade(CREST_W4);
        let f5 = crest_fade(CREST_W5);
        if (f4 > 0.0) { a -= k * f4 * 48.0 * (1.0 - min(2.4 * abs(noise_octave(p, 1, 11u, 4u, s ^ CREST_SEED).x), 1.0)); }
        if (f5 > 0.0) { a -= k * f5 * 26.0 * (1.0 - min(2.4 * abs(noise_octave(p, 1, 11u, 5u, s ^ CREST_SEED).x), 1.0)); }
    }
    var h = a - 0.6 * m;
    let e = max(above + h - 600.0, 0.0);
    let t = e / (e + 500.0);
    h += smoothstep(120.0, 450.0, mtn) * t * t * 200.0 * (smoothstep(-0.9, 0.8, x.x + x.y + 0.6 * x.z) - 0.35);
    h += 0.6 * jag;
    let w = smoothstep(0.06, 0.2, gl);
    g_bench = w * vec2f(smoothstep(-0.7, 0.0, x.z) * bench(above + h, 46.0, 0.6 * x.y), smoothstep(-0.6, 0.1, x.x - x.y) * bench(above + h, 15.0, 1.4 * x.z));
    return h + 0.6 * jag + g_bench.x + g_bench.y;
}
// (what the thick and the thin beds added at the place range_shape saw last)
var<private> g_bench: vec2f = vec2f(0.0);
// Twin of procgen::bench.
fn bench(y: f32, size: f32, dip: f32) -> f32 {
    let v = y / size + dip;
    let u = fract(v + 0.22 * sin(2.3 * v));
    return bench_fade(size) * 0.9 * size * min(0.583 * u, 0.875 * (1.0 - u));
}
// (a bed is about as wide as it is thick; it goes before the grid gets too coarse for it)
fn bench_fade(size: f32) -> f32 { return crest_fade(0.5 * size); }
fn range_share(relief: f32, above: f32, open: f32) -> f32 {
    return smoothstep(0.04, 0.25, relief) * smoothstep(60.0, 300.0, above) * open;
}

// The recipe's layers at p (a point on the datum sphere of body b, in body space) with
// up = normalize(p). Twin of BodyData::height_layers.
// ----------------------------------------------------------------- glaciers
// Glaciers of the alpine ranges: tongues of ice in the valleys and hollows of a range where the air is cold enough,
// widest up in the cirques and cols and narrowing down the valley to a snout, below which the valley floor is
// outwash gravel. Only the colour of the ground: no height changes. A valley is found from the range's own noise
// (the alpine layer's first three octaves, whatever the distance, so nothing pops): how far the place lies below
// the mean of four places 350 m round it. Per vertex: (the ice's margin, over 0 on the ice; how far up the
// glacier, 0 at the snout and 1 where it is all firn, below 0 under the snout; that depth; 1 = on a range at all).
// `alp` = g_alp, `temp` = the climate's temperature (bodies with biomes), `hc` = climate_height, `forest` = the
// biome's woods (-1 without biomes).
const GLAC_SNOUT_T: f32 = 0.32;
const GLAC_FIRN_T: f32 = 0.06;
const GLAC_RING: f32 = 350.0;
const GLAC_WIDE: f32 = 1100.0;
fn glacier_field(b: u32, p: WPos, up: vec3f, alp: f32, temp: f32, hc: f32, slope: f32, forest: f32) -> vec4f {
    let none = vec4f(-1.0, -1.0, 0.0, 0.0);
    if (alp < 0.15 || (body_flags(b) & 2u) == 0u) { return none; }
    // (the snout lies where the place is about as warm as tundra: GLAC_SNOUT_T; all firn from GLAC_FIRN_T, the ice
    // sheet's cold; on a body without biomes, from 350 m below its snow line)
    var z = (GLAC_SNOUT_T - temp) * (1.0 / (GLAC_SNOUT_T - GLAC_FIRN_T));
    if (!biome_mode(b)) {
        let sl = PL.bodies[b].biome1.z;
        z = (hc - (sl - 350.0)) * (1.0 / 350.0);
    }
    if (z < -0.45) { return none; }
    z = min(z, 1.2);
    // the alpine layer
    let first = PL.bodies[b].layers.x;
    let count = PL.bodies[b].layers.y;
    var li = 99u;
    for (var i = 0u; i < count; i++) { if ((PL.layers[first + i].u.x & 0xffu) == 4u) { li = i; break; } }
    if (li == 99u) { return none; }
    let l = PL.layers[first + li];
    let k = i32(l.u.y);
    let n = l.u.z;
    let sd = bitcast<u32>(l.x.z);
    let keep = g_lmin;
    g_lmin = 0.0;
    let t1 = tangent_x(up) * GLAC_RING;
    let t2 = cross(up, tangent_x(up)) * GLAC_RING;
    let ring = alpine3(wpos_add(p, t1), k, n, 3u, sd) + alpine3(wpos_add(p, -t1), k, n, 3u, sd) + alpine3(wpos_add(p, t2), k, n, 3u, sd) + alpine3(wpos_add(p, -t2), k, n, 3u, sd);
    let c0 = alpine3(p, k, n, 3u, sd);
    let u1 = t1 * (GLAC_WIDE / GLAC_RING);
    let u2 = t2 * (GLAC_WIDE / GLAC_RING);
    let wide = alpine3(wpos_add(p, u1), k, n, 3u, sd) + alpine3(wpos_add(p, -u1), k, n, 3u, sd) + alpine3(wpos_add(p, u2), k, n, 3u, sd) + alpine3(wpos_add(p, -u2), k, n, 3u, sd);
    // (less the range's own bulge: the curvature over GLAC_WIDE, scaled to the small ring)
    let d = 0.25 * ring - c0 - (0.25 * wide - c0) * (GLAC_RING * GLAC_RING / (GLAC_WIDE * GLAC_WIDE));
    g_lmin = keep;
    // the depth it needs: little up in the firn, more and more down the valley, so the tongue narrows to its snout
    let need = 0.012 + 0.03 * (1.0 - clamp(z, 0.0, 1.0));
    var f = d - need;
    // none off the strong part of a range, on the cliffs, or among trees
    // (no wall steeper than some 50 degrees holds a sheet of ice: the rock comes through it, raggedly, in terrain.wgsl.
    // And no ice from where the first scattered trees stand)
    f -= 0.3 * (1.0 - smoothstep(0.15, 0.35, alp)) + 0.3 * smoothstep(0.42, 0.62, slope) + 2.5 * max(forest - 0.02, 0.0);
    return vec4f(f, z, d, 1.0);
}

// ----------------------------------------------------------------- cirque lakes (tarns)
// Small round lakes in bowls high in the alpine ranges (see procgen.rs: tarn_cell, tarn_level). The CPU finds those
// near the camera and hands them over after the terrain edits, kind 3 (Terrain::tarns_near): the middle, the radius
// of the water (cf.w) and the level of the water (p.x). tarn_shape and tarn_blend are twins of procgen.rs: keep the
// numbers the same.
struct Tarn { c: WPos, r0: f32, level: f32, d: f32 };

// The lake whose ground reaches p (within 2.6 radii of its middle), r0 = 0 if none.
fn tarn_find(b: u32, p: WPos) -> Tarn {
    var o = Tarn(WPos(vec3i(0), vec3f(0.0)), 0.0, 0.0, 1e30);
    let last = stamp_buf[0].y;
    for (var i = 0u; i < last; i++) {
        let st = stamp_at(i);
        if (st.ci.w != i32(b)) { continue; }
        let d = length(vec3f(p.i - st.ci.xyz) + (p.f - st.cf.xyz));
        if (d < 2.6 * st.cf.w && d < o.d) { o = Tarn(WPos(st.ci.xyz, st.cf.xyz), st.cf.w, st.p.x, d); }
    }
    return o;
}

// (the ground's height, its share of the place, the water's share) at x radii from a tarn's middle
fn tarn_shape(x: f32, r0: f32, level: f32) -> vec3f {
    var t = level + 4.0 * smoothstep(1.0, 1.3, x);
    if (x < 1.0) { t = level - (6.0 + 0.2 * r0) * (1.0 - x * x); }
    return vec3f(t, 1.0 - smoothstep(1.3, 2.6, x), 1.0 - smoothstep(1.15, 1.3, x));
}

fn tarn_blend(s0: LayerSums, t: f32, w: f32) -> LayerSums {
    var s = s0;
    let k = 1.0 - w;
    s.h = s.h * k + w * t;
    s.hr = s.hr * k + w * t;
    s.mtn *= k;
    s.rug *= k;
    s.carve *= k;
    s.mtn_r *= k;
    s.rug_r *= k;
    s.carve_r *= k;
    s.tc *= k;
    s.pm *= k;
    s.pr *= k;
    s.pbw *= k;
    s.pbt *= k;
    s.pc *= k;
    return s;
}

// ----------------------------------------------------------------- volcanoes
// A few cones per planet (BodyData::find_volcanoes): the CPU hands them over after the cirque lakes, with the terrain
// edits (ci, cf: the middle, cf.w: the radius of the foot; p: base, height, kind + 2 if active, crater radius). Twins of
// volcano_profile, volcano_radial, volcano_shape and volcano_lava1 in procgen.rs: keep the numbers the same.
const VOLC_SEED: u32 = 0x5e1c7u;
struct Volc { c: WPos, r: f32, base: f32, h: f32, kind: u32, live: bool, crater: f32 };

fn volc_range() -> vec2u {
    return vec2u(STAMP_VOLC0, STAMP_VOLC0 + stamp_buf[0].z);
}

fn volc_get(i: u32) -> Volc {
    let st = stamp_at(i);
    let k = u32(st.p.z + 0.5);
    return Volc(WPos(st.ci.xyz, st.cf.xyz), st.cf.w, st.p.x, st.p.y, k & 1u, k >= 2u, st.p.w);
}

fn volc_up(v: Volc) -> vec3f { return normalize(vec3f(v.c.i) + v.c.f); }

fn volcano_depth(kind: u32, h: f32) -> f32 { return select(0.06, 0.12, kind == 0u) * h; }

fn volcano_profile(x: f32, kind: u32, h: f32, xr: f32) -> f32 {
    var rim = 0.0;
    var cone = 0.0;
    if (kind == 0u) {
        let ar = 1.0 - min(xr, 1.0);
        rim = h * ar * ar * sqrt(ar);
        let a = 1.0 - min(x, 1.0);
        cone = h * a * a * sqrt(a);
    } else {
        rim = h * (1.0 - smoothstep(0.0, 1.0, xr));
        cone = h * (1.0 - smoothstep(0.0, 1.0, x));
    }
    let e = (x - xr) / (0.3 * xr);
    let lip = 0.015 * h * exp(-e * e);
    if (x < xr) {
        let q = (x / xr) * (x / xr);
        let wall = select(q * q * q * q, q * q, kind == 0u);
        return rim - volcano_depth(kind, h) * (1.0 - wall) + lip;
    }
    return cone + lip;
}

// the bearing of p round the middle c, 0..1 for a turn; -1 at the middle itself
fn volcano_bearing(p: WPos, c: WPos, up: vec3f) -> f32 {
    let d = vec3f(p.i - c.i) + (p.f - c.f);
    let t = d - up * dot(d, up);
    if (length(t) < 1.0) { return -1.0; }
    let e1 = normalize(cross(up, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(up.y) < 0.9)));
    let e2 = cross(up, e1);
    return atan2(dot(t, e2), dot(t, e1)) * (0.5 / 3.14159265) + 0.5;
}

fn volcano_oct(a: f32, m: i32, s: u32) -> f32 {
    let u = a * f32(m);
    let i = floor(u);
    let f = u - i;
    let i0 = ((i32(i) % m) + m) % m;
    let v0 = hashf3(vec3i(i0, 0, 0), s) * 2.0 - 1.0;
    let v1 = hashf3(vec3i((i0 + 1) % m, 0, 0), s) * 2.0 - 1.0;
    return v0 + (v1 - v0) * (f * f * (3.0 - 2.0 * f));
}

fn volcano_radial(p: WPos, c: WPos, up: vec3f, n: u32, s: u32) -> f32 {
    let a = volcano_bearing(p, c, up);
    if (a < 0.0) { return 0.0; }
    return volcano_oct(a, i32(n), s) + 0.5 * volcano_oct(a, 2 * i32(n), s ^ 0x9e37u);
}

fn volcano_n2(a: f32, y: f32, m: i32, s: u32) -> f32 {
    let u = a * f32(m);
    let i = floor(u);
    let f = u - i;
    let i0 = ((i32(i) % m) + m) % m;
    let i1 = (i0 + 1) % m;
    let j = floor(y);
    let g = y - j;
    let j0 = i32(j);
    let v00 = hashf3(vec3i(i0, j0, 0), s) * 2.0 - 1.0;
    let v10 = hashf3(vec3i(i1, j0, 0), s) * 2.0 - 1.0;
    let v01 = hashf3(vec3i(i0, j0 + 1, 0), s) * 2.0 - 1.0;
    let v11 = hashf3(vec3i(i1, j0 + 1, 0), s) * 2.0 - 1.0;
    let fs = f * f * (3.0 - 2.0 * f);
    let gs = g * g * (3.0 - 2.0 * g);
    let a0 = v00 + (v10 - v00) * fs;
    let a1 = v01 + (v11 - v01) * fs;
    return a0 + (a1 - a0) * gs;
}

fn volcano_side(a: f32, s: u32) -> f32 {
    return 0.55 + 0.45 * cos((a - hashf3(vec3i(4, 0, 0), s ^ 0x0du)) * 6.2831853);
}

fn volcano_rib(a: f32, x: f32, s: u32) -> f32 {
    let aw = a + 0.05 * volcano_n2(a, x * 5.0, 9, s ^ 0x3c1u) + 0.015 * volcano_n2(a, x * 12.0, 17, s ^ 0x3c3u) + 0.02 * volcano_oct(a, 23, s ^ 0x3c2u);
    let fine = 1.2 * (abs(volcano_oct(aw, 46, s ^ 0x51u)) - 0.45);
    let midn = volcano_oct(aw, 21, s ^ 0x52u);
    let mid = 1.2 * (abs(midn) - 0.45);
    let wf = 1.0 - smoothstep(0.3, 0.6, x);
    let barr = smoothstep(0.3, 0.7, volcano_oct(aw, 5, s ^ 0x53u)) * smoothstep(0.3, 0.6, x) * (1.0 - smoothstep(0.0, 0.1, abs(midn)));
    let r = 0.6 * volcano_oct(aw, 9, s) + mid + (fine - mid) * wf - 1.6 * barr;
    return r * (0.5 + 0.8 * volcano_side(a, s));
}

// (the height the cinder cones add at bearing a, x foot radii out on a cone of radius r and height h; how much of a
// cone's flank the place is)
fn volcano_cinders(a: f32, x: f32, r: f32, h: f32, s: u32) -> vec2f {
    var o = vec2f(0.0);
    if (x < 0.38 || x >= 0.95) { return o; }
    for (var k = 0; k < 5; k++) {
        let hk = hashf3(vec3i(5, k, 0), s ^ 0xc1du);
        if (hk > 0.8) { continue; }
        let ak = hashf3(vec3i(6, k, 0), s ^ 0xc1du);
        let xk = 0.45 + 0.4 * hashf3(vec3i(7, k, 0), s ^ 0xc1du);
        let rk = r * (0.025 + 0.03 * hk);
        var da = a - ak;
        da -= round(da);
        let dt = da * 6.2831853 * x * r;
        let dx = (x - xk) * r;
        let q = sqrt(dx * dx + dt * dt) / rk;
        if (q < 1.0) {
            let ht = min(rk * 0.4, 0.05 * h);
            o.x += ht * ((1.0 - smoothstep(0.25, 1.0, q)) - 0.45 * (1.0 - smoothstep(0.0, 0.28, q)));
            o.y = max(o.y, 1.0 - smoothstep(0.7, 1.0, q));
        }
    }
    return o;
}

fn volcano_notch(a: f32, s: u32) -> f32 {
    var da = a - hashf3(vec3i(3, 0, 0), s ^ 0x0cu);
    da -= round(da);
    let e = da / 0.03;
    return exp(-e * e);
}

// (the ground's height, its share of the place) at p for volcano v over ground hraw (share 0 beyond its reach)
fn volcano_shape(p: WPos, v: Volc, s0: u32, hraw: f32) -> vec2f {
    let x = length(vec3f(p.i - v.c.i) + (p.f - v.c.f)) / v.r;
    if (x >= 1.25) { return vec2f(0.0); }
    let xr = v.crater / v.r;
    var t = v.base + volcano_profile(x, v.kind, v.h, xr);
    let a = volcano_bearing(p, v.c, volc_up(v));
    if (a >= 0.0) {
        let s = s0 ^ VOLC_SEED;
        let env = smoothstep(1.3 * xr, 2.5 * xr, x) * (1.0 - smoothstep(0.75, 1.0, x));
        if (env > 0.0) {
            t += volcano_rib(a, x, s) * env * v.h * select(0.012, 0.04, v.kind == 0u);
        }
        t += volcano_cinders(a, x, v.r, v.h, s).x;
        let nd = smoothstep(0.5 * xr, xr, x) * (1.0 - smoothstep(xr, 3.0 * xr, x));
        if (nd > 0.0) {
            t -= volcano_notch(a, s) * nd * 0.7 * volcano_depth(v.kind, v.h);
        }
    }
    let keep = smoothstep(0.5, 0.8, x) * smoothstep(-50.0, 250.0, hraw - t);
    return vec2f(t, (1.0 - smoothstep(0.85, 1.25, x)) * (1.0 - keep));
}

fn volcano_lava1(p: WPos, v: Volc, s: u32) -> f32 {
    let x = length(vec3f(p.i - v.c.i) + (p.f - v.c.f)) / v.r;
    if (x >= 1.0) { return 0.0; }
    let tongue = volcano_radial(p, v.c, volc_up(v), 6u, s ^ VOLC_SEED ^ 0x1a7au);
    let ab = select(vec3f(0.25, 0.65, 0.35), vec3f(0.30, 0.55, 0.45), v.kind == 0u);
    return 1.2 * (1.0 - smoothstep(ab.x, ab.y, x - ab.z * max(tongue, 0.0)));
}

// What the volcanoes add to the climate's lava noise at p. Twin of BodyData::volcano_lava.
fn volcano_lava(b: u32, p: WPos) -> f32 {
    let r = volc_range();
    var a = 0.0;
    for (var i = r.x; i < r.y; i++) {
        if (stamp_at(i).ci.w != i32(b)) { continue; }
        a = max(a, volcano_lava1(p, volc_get(i), body_seed(b)));
    }
    return a;
}

// The volcanoes laid over the sums at p (see terrain_layers).
fn volcano_apply(b: u32, p: WPos, s0: LayerSums) -> LayerSums {
    var s = s0;
    let r = volc_range();
    for (var i = r.x; i < r.y; i++) {
        if (stamp_at(i).ci.w != i32(b)) { continue; }
        let g = volcano_shape(p, volc_get(i), body_seed(b), s.h);
        if (g.y > 0.0) {
            s = tarn_blend(s, g.x, g.y);
            g_wl = min(g_wl, g_wl + (g.x - 30.0 - g_wl) * g.y);
        }
    }
    return s;
}

// The recipe's layers at p, with the cirque lakes. Twin of BodyData::height_layers_reg.
fn terrain_layers(b: u32, p: WPos, up: vec3f) -> LayerSums {
    var s = terrain_layers_raw(b, p, up);
    // (nothing to look for off the alpine ranges and the high ground)
    let k = crest_k(b);
    if (k > 0.0 && g_alp > 0.25 && s.h > body_sea(b) + 200.0 * k) {
        let t = tarn_find(b, p);
        if (t.r0 > 0.0) {
            let g = tarn_shape(t.d / t.r0, t.r0, t.level);
            if (g.y > 0.0) { s = tarn_blend(s, g.x, g.y); }
            if (g.z > 0.0) { g_wl += (t.level - g_wl) * g.z; }
        }
    }
    // (the volcanoes: see volcano_shape)
    if (VOLC_CODE && volc_range().y > volc_range().x) { s = volcano_apply(b, p, s); }
    return s;
}

// The recipe's layers at p without the cirque lakes. Twin of BodyData::height_layers_raw.
fn terrain_layers_raw(b: u32, p: WPos, up: vec3f) -> LayerSums {
    var h = PL.bodies[b].cam_f.w;
    var s = LayerSums(0.0, h, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let sea = body_sea(b);
    let first = PL.bodies[b].layers.x;
    let count = PL.bodies[b].layers.y;
    var reg: array<f32, 12>;
    var rugged = -9.0;
    var rcut = 0.0;
    var crest = 0.0;
    var spur = 0.0;
    var em = vec4f(0.0);
    var em_set = false;
    // the slope of the hill layers (erosion3g): the gullies run down it; a body has them if it has rivers (gks: see
    // height_layers_reg)
    var gs = vec3f(0.0);
    var gks = 0.0;
    g_wl = sea;
    g_alp = 0.0;
    g_delta = 0.0;
    g_plume = 0.0;
    g_plume_c = vec2f(0.0);
    g_rflow = vec3f(0.0);
    g_rfall = 0.0;
    g_rpool = 0.0;
    var geo: GeoAt;
    if (geo_on(b)) {
        geo = geo_at(b, p, up, g_octcap >= 3u && !g_river_off);
        em = geo.e;
        em_set = true;
    }
    for (var i = 0u; i < count; i++) {
        let l = PL.layers[first + i];
        let noise = l.u.x & 0xffu;
        let remap = (l.u.x >> 8u) & 0xffu;
        let op = (l.u.x >> 16u) & 0xffu;
        let mask = (l.u.x >> 24u) & 0xfu;
        let lclass = l.u.x >> 28u;
        var mf = 1.0;
        if (mask > 0u) { mf = l.w.y + l.w.z * reg[mask - 1u]; }
        if (mf == 0.0 || (noise == 5u && mf <= 0.0) || (noise == 4u && mf <= -ALPINE_JOIN)) { continue; }
        if (noise >= 6u && !em_set) { em = earth_sample(up); em_set = true; }
        if (noise == 8u) {
            // the Earth's coasts (see height_layers_reg)
            let d = earth_coast(em.x, h, sea, l.v.y) * mf;
            h += d;
            s.hr += d;
            continue;
        }
        if (noise == 4u || noise == 5u) {
            if (g_octcap < 3u || g_mtn_off) { continue; }
            var bl = 1.0;
            if (l.x.y > l.x.x) { bl = smoothstep(sea + l.x.x, sea + l.x.y, h); }
            // (a belt's range crosses lakes and shallow seas: see height_layers_reg)
            if (bl <= 0.0 && (noise == 5u || h <= sea + l.x.x - 0.9 * (l.x.y - l.x.x))) { continue; }
            if (rugged < -8.0) {
                if (geo_on(b)) { rugged = geo_rugged(em.w); } else { rugged = rugged_region(p, body_seed(b)); }
            }
            let core = crag_region(rugged);
            if (noise == 5u) {
                mf = min(mf, 1.0) * bl * core;
                // a slope cap holds the crags down (see height_layers_reg)
                let sc = PL.bodies[b].shape0;
                if (sc.x != 0.0 && sc.w < 15.9) { mf = min(mf, sc.w * 4.0 / max(abs(l.v.x), 0.001)); }
            } else {
                // (joined along the belt's axis, highest there, open where a river runs: see height_layers_reg)
                let sc = PL.bodies[b].shape0;
                let bc = belt_core(rugged);
                var jn = ALPINE_JOIN;
                var rc = rcut * belt_source(rugged);
                crest = belt_crest(rugged);
                if (sc.x != 0.0 && sc.w < 15.9) { jn = 0.0; rc = 0.0; crest = 0.0; }
                else if (l.x.y > l.x.x) { bl = smoothstep(sea + l.x.x, sea + l.x.y, h + 0.9 * (l.x.y - l.x.x) * bc * smoothstep(sea - 0.2 * (l.x.y - l.x.x), sea, s.hr - s.mtn_r - s.rug_r - s.carve_r)); }
                spur = bc * sign(crest);
                mf = clamp(mf + jn * bc, 0.0, 1.0) * bl * alpine_region(rugged) * (0.62 + 0.38 * bc) * (1.0 - rc);
                g_alp = mf;
            }
            if (mf <= 0.0) { continue; }
        }
        if (GEO_CODE && noise == 9u) {
            // a simulated planet's rivers and lakes (see height_layers_raw)
            reg[i] = 0.0;
            gks = l.x.x;
            if (g_octcap < 3u || g_river_off) { continue; }
            let c = geo_cut(geo, h, sea, l.x.x, l.v.x);
            if (c.x > 0.0 || c.y != h) {
                h = c.y;
                rcut = c.x;
                let keep = 1.0 - c.x;
                s.mtn *= keep;
                s.rug *= keep;
                s.carve *= keep;
                s.tc = s.tc * keep + c.x * c.y;
                s.pbw += l.x.w;
                s.pbt += l.x.w * c.y;
                g_wl = c.z;
                g_rfall = max(smoothstep(0.06, 0.15, g_geo_fall) * (1.0 - 0.8 * geo.steps), 0.75 * geo.rapid * smoothstep(0.008, 0.04, g_geo_fall)) * c.x;
                if (g_flow_on) { g_rflow = g_geo_flow * (clamp(0.2 + 60.0 * g_geo_fall, 0.0, 1.0) * c.x * (1.0 - geo.lake)); }
            }
            reg[i] = c.x;
            continue;
        }
        let k = i32(l.u.y);
        let n = l.u.z;
        let oct = min(l.u.w, g_octcap);
        let sd = bitcast<u32>(l.x.z);
        if (op == 3u) {
            // a river: a blend whose share and target come from the distance to the river's line
            reg[i] = 0.0;
            if (gks == 0.0) { gks = l.x.x; }
            if (g_octcap < 3u || g_river_off) { continue; }
            // (most places are settled early: nothing to change here, or the line too far off even with
            // the bends still to come, which move it by at most 300, 160 and 45 m)
            let land = s.hr - s.mtn_r - s.rug_r - s.carve_r;
            // (a delta at the river's mouth reaches out into the sea, and its plume further, see delta_reach)
            let dl = delta_reach(l, sea, land, h, mf, p, sd, select(1.1, 1.8, g_plume_on));
            var rv = river_reach(l, sea, land, h, mf);
            if (DELTA_CODE && dl.x > 0.0) { rv = max(rv, 0.44 * dl.y + 160.0); }
            if (rv <= 0.0) { continue; }
            // (the river's line, stage by stage; where it is out of reach, which side of it this is, for the tributaries)
            let nz = fbm3g(p, k, n, oct, sd);
            let gtn = nz.yzw - up * dot(nz.yzw, up);
            let gm0 = max(length(gtn), RIVER_GMIN);
            let sd0 = nz.x / gm0;
            var side = 0.0;
            var main = false;
            var rl = vec4f(0.0);
            var rvar = 0.0;
            var nv = nz.x;
            if (abs(nz.x) > gm0 * (3.0 * rv + 505.0)) { side = sign(nv) * 1e9; } else {
                let m1 = vnoise3(p, 1, 9u, sd ^ 0x51edu);
                nv = nz.x + gm0 * 300.0 * m1.x;
                if (abs(nv) > gm0 * (3.0 * rv + 205.0)) { side = sign(nv) * 1e9; } else {
                    let m2 = vnoise3(p, 1, 8u, sd ^ 0x7a3fu);
                    nv += gm0 * 160.0 * m2.x;
                    if (abs(nv) > gm0 * (3.0 * rv + 45.0)) { side = sign(nv) * 1e9; } else {
                        let m3 = vnoise3(p, 1, 7u, sd ^ 0x2c95u);
                        rl = river_bend(nz, m1, m2, m3, up);
                        rvar = g_rvar;
                        side = rl.x * sign(nv + gm0 * 45.0 * m3.x);
                        main = true;
                    }
                }
            }
            let xr = max(land + l.w.w - sea, 0.0);
            let dt = river_trib(p, up, k, n, sd, rv, side, sd0, river_sel(gtn, gm0), l.v.y, river_upland(xr * xr / (xr + 4.0 * l.x.x), l.x.x));
            let h0 = h;
            var tm = 0.0;
            var twl = 0.0;
            var rise = 0.0;
            var fall = vec2f(0.0);
            if (main) {
                let rc = river_cut(l, sea, land, h0, rl.x, rvar, mf);
                let t = rc.x;
                tm = t;
                twl = t;
                rise = rc.w;
                fall = vec2f(g_rfall, g_rpool);
                if (t > 0.0) {
                    if (g_flow_on) {
                        let along = normalize(cross(up, rl.yzw));
                        g_rflow = along * (clamp(dot(along, broad_slope(first, i, p)) * -400.0, -1.0, 1.0) * t);
                    }
                    h = mix(h, rc.y, t);
                    rcut = max(rcut, t);
                    let keep = 1.0 - t;
                    s.mtn *= keep;
                    s.rug *= keep;
                    s.carve *= keep;
                    s.tc = s.tc * keep + t * rc.y;
                    s.pbw += l.x.w;
                    s.pbt += l.x.w * rc.y;
                }
            }
            // (a tributary only ever cuts down, so it opens into the river and does not fill it)
            if (dt < 1e29) {
                let tg = g_tribg;
                let rc = river_cut(l, sea, land, h0, dt, 0.0, mf);
                let te = rc.x * smoothstep(0.0, 0.5, h - rc.y);
                rise = rc.w;
                fall = max(fall, vec2f(g_rfall, g_rpool));
                if (rc.x > twl) {
                    twl = rc.x;
                    if (g_flow_on) {
                        let along = normalize(cross(up, tg - up * dot(tg, up)) + vec3f(1e-6, 0.0, 0.0));
                        g_rflow = along * (clamp(dot(along, broad_slope(first, i, p)) * -400.0, -1.0, 1.0) * rc.x);
                    }
                }
                if (te > 0.0) {
                    h = mix(h, rc.y, te);
                    rcut = max(rcut, te);
                    let keep = 1.0 - te;
                    s.mtn *= keep;
                    s.rug *= keep;
                    s.carve *= keep;
                    s.tc = s.tc * keep + te * rc.y;
                    if (tm <= 0.0) {
                        s.pbw += l.x.w;
                        s.pbt += l.x.w * rc.y;
                    }
                }
                tm = max(tm, te);
            }
            // the delta, over the river's own cut (delta_cut)
            if (DELTA_CODE && dl.x > 0.0) {
                let dc = delta_cut(l, sea, h, side, sd0, dl.x, dl.y, dl.z, p, sd);
                if (dc.x > 0.0) {
                    h = mix(h, dc.y, dc.x);
                    rcut = max(rcut, dc.x);
                    let keep = 1.0 - dc.x;
                    s.mtn *= keep;
                    s.rug *= keep;
                    s.carve *= keep;
                    s.tc = s.tc * keep + dc.x * dc.y;
                    if (tm <= 0.0) {
                        s.pbw += l.x.w;
                        s.pbt += l.x.w * dc.y;
                    }
                    tm = max(tm, dc.x);
                }
                g_delta = max(g_delta, dc.x);
                if (dc.w >= g_plume) {
                    g_plume = dc.w;
                    g_plume_c = vec2f(dc.z, dl.z);
                }
            }
            g_rfall = fall.x;
            g_rpool = fall.y;
            reg[i] = tm;
            if (twl > 0.0) { g_wl = sea + rise * twl; }
            continue;
        }
        var v = 0.0;
        g_erog = vec3f(0.0);
        if (noise == 1u) { v = erosion3(p, k, n, oct, sd, up); }
        else if (noise == 2u) { v = ridged3(p, k, n, oct, sd); }
        else if (noise == 3u) { v = craters3(p, k, n, oct, sd); }
        else if (noise == 4u) { v = alpine3(p, k, n, oct, sd); v = min(v * (1.0 + 0.4 * spur + 0.7 * crest) + 0.22 * crest, 1.93); }
        else if (noise == 5u) { v = crag3(p, k, n, sd); }
        else if (noise == 6u) { v = em.x; }
        else if (noise == 7u) { v = em.w; }
        else if (GEO_CODE && noise == 10u) { v = geo.open * geo_low(geo.e.x); }
        else { v = fbm3(p, k, n, oct, sd); }
        // (the remap's slope, for the gullies' slope: plain and unit remaps only)
        var dr = select(0.0, 1.0, remap == 0u);
        if (remap == 2u) { dr = f32(v * 0.5 + 0.5 > 0.0) * 0.5; }
        if (remap == 1u) { v = smoothstep(l.v.y, l.v.z, v); }
        else if (remap == 2u) { v = max(v * 0.5 + 0.5, 0.0); }
        else if (remap == 3u) { v = 1.0 - smoothstep(l.v.y, l.v.z, abs(v)); }
        if (l.v.w != 1.0) {
            dr *= min(l.v.w * pow(max(v, 0.001), l.v.w - 1.0), 8.0);
            v = pow(max(v, 0.0), l.v.w);
        }
        if (op == 1u) {
            reg[i] = v * mf;
        } else if (op == 2u) {
            reg[i] = v;
            var t = v * mf * l.v.x;
            if (l.x.y > l.x.x) { t *= smoothstep(sea + l.x.x, sea + l.x.y, h); }
            else if (l.x.y < l.x.x) { t *= 1.0 - smoothstep(sea + l.x.y, sea + l.x.x, h); }
            t = clamp(t, 0.0, 1.0);
            let reach = t / max(v, 0.000001) * l.x.w;
            let tgt = sea + l.w.w;
            h = mix(h, sea + l.w.w, t);
            // the cut takes the same share off everything that was there before it
            let keep = 1.0 - t;
            s.mtn *= keep;
            s.rug *= keep;
            s.carve *= keep;
            s.tc = s.tc * keep + t * tgt;
            s.pbw += reach;
            s.pbt += reach * tgt;
        } else {
            reg[i] = v;
            var d = l.v.x * (v + l.w.x) * mf;
            gs += g_erog * (l.v.x * mf * dr);
            // (an alpine range stands in place of a share of the mountains before it)
            // (its valleys go down to the land the mountains stand on, not below it)
            if (noise == 4u) {
                d = (max(l.v.x * (v + l.w.x), (l.w.w - 1.0) * max(s.mtn, 0.0)) - l.w.w * max(s.mtn, 0.0)) * mf;
                // (and never under the sea: land stays land)
                if (l.x.y > l.x.x) { d = max(d, min(sea + 0.6 * l.x.x - h, 0.0)); }
            }
            h += d;
            s.hr += d;
            if (lclass == 1u) {
                s.mtn += d;
                s.mtn_r += d;
                s.pm += abs(l.v.x * mf) * l.x.w;
            } else if (lclass == 2u) {
                s.rug += d;
                s.rug_r += d;
                s.pr += abs(l.v.x * mf) * l.x.w;
            } else if (lclass == 3u) {
                s.carve += d;
                s.carve_r += d;
                s.pc += abs(l.v.x * mf) * l.x.w;
            }
        }
    }
    // the gullies (gully), after the rivers and under their share; not on an alpine range, nor under the sea, nor under
    // a slope cap; scaled by the relief (gks) and counted as rugged ground (see height_layers_raw in procgen.rs)
    g_gully_k = 0.0;
    g_gully_g = vec3f(0.0);
    if (gks > 0.0 && g_octcap >= 3u && gully_on(b)) {
        g_gully_k = gks * (1.0 - rcut) * (1.0 - clamp(g_alp, 0.0, 1.0)) * smoothstep(sea, sea + 60.0 * gks, h);
        g_gully_g = gs / gks;
        if (GULLY_INLINE) {
            if (!g_gully_defer) {
                let gd = dot(gully(p, up, g_gully_g, body_seed(b) ^ GULLY_SEED).h, gully_fade()) * g_gully_k;
                h += gd;
                s.hr += gd;
                s.rug += gd;
                s.rug_r += gd;
            }
        }
    }
    // (the broken crests: see crest_breakup)
    let ck = crest_k(b);
    if (ck > 0.0 && h > sea + 100.0 * ck) {
        let m = s.mtn / ck;
        let above = (h - sea) / ck;
        var share = 0.0;
        var d = 0.0;
        if (geo_on(b)) { share = range_share(geo.e.w, above, geo.open * (1.0 - rcut)); }
        if (share < 1.0 && m > 120.0) { d = (1.0 - share) * crest_breakup(p, body_seed(b), m, above); }
        if (share > 0.0) { d += share * range_shape(p, up, body_seed(b), m, above, geo.g); }
        d *= ck;
        h += d;
        s.hr += d;
        s.mtn += d;
        s.mtn_r += d;
    }
    s.h = h;
    return s;
}

// The height from the layers alone, without the shape field (the climate's rain shadow reads this;
// the field reads the climate). Twin of BodyData::height_layers(..).h.
fn terrain_height_base(b: u32, p: WPos, up: vec3f) -> f32 {
    // (the climate asks this about other places: the river found at the vertex itself is kept)
    let wl = g_wl;
    let fl = g_rflow;
    let fa = vec2f(g_rfall, g_rpool);
    let dp = vec4f(g_delta, g_plume, g_plume_c);
    let h = terrain_layers(b, p, up).h;
    g_delta = dp.x;
    g_plume = dp.y;
    g_plume_c = dp.zw;
    g_wl = wl;
    g_rflow = fl;
    g_rfall = fa.x;
    g_rpool = fa.y;
    return h;
}

// ----------------------------------------------------------------- terrain shape field
// Twin of src/shape.rs (Shape::flat_mul, field_q, field_apply): keep the numbers the same, a test compares them.

// The shape field is compiled in only where a shaped body is in the system: the renderer builds the
// pipelines that read terrain heights twice, and the second set has this constant set to true
// (Renderer::module_shaped). With the field merely present behind a uniform test, every terrain,
// shadow, water and grass vertex of an unshaped planet paid for it (2 ms a frame at High 1440p).
const SHAPE_CODE: bool = false;
fn shape_on(b: u32) -> bool { return SHAPE_CODE && PL.bodies[b].shape0.x != 0.0; }
fn shape_has_lut(b: u32) -> bool { return PL.bodies[b].shape1.z != 0.0; }

// The multipliers of one place (FieldQ in shape.rs); rug and mtn already hold the flatness.
struct ShapeQ { rel: f32, rug: f32, mtn: f32, val: f32, cliff: f32, tcap: f32, f: f32, dune: f32 };
// (ground agent) The karst's share and its towers' (FieldQ::karst, tower) at the place shape_q worked out last: kept
// out of ShapeQ, which every terrain pipeline carries through every vertex (two more fields there cost about 1 ms),
// and only worked out in the karst pipelines (KARST_CODE).
var<private> g_kq: vec2f = vec2f(0.0);

fn shape_cell_a(c: i32) -> vec4f {
    let u = PL.shape_lut[c];
    return vec4f(f32(u.x & 0xffffu), f32(u.x >> 16u), f32(u.y & 0xffffu), f32(u.y >> 16u)) * (1.0 / 4096.0);
}
fn shape_cell_b(c: i32) -> vec4f {
    let u = PL.shape_lut[c];
    return vec4f(f32(u.z & 0xffffu), f32(u.z >> 16u), f32(u.w & 0xffffu), f32(u.w >> 16u)) * (1.0 / 4096.0);
}

// Share of the rugged and mountain layers left by the flatness knob; f = the "level country" noise (0..1).
fn flat_mul(f: f32, flat: f32) -> f32 {
    if (flat >= 1.0) {
        let x = 1.0 - 2.0 * min((flat - 1.0) / 3.0, 1.0);
        let th = 0.5 + 0.6 * x * abs(x);
        // (at 1 itself nothing: the noise goes a little past 1, where the old band from 1.02 lowered the hills)
        return 1.0 - 0.88 * smoothstep(th - 0.08, th + 0.08, f) * min((flat - 1.0) * 8.0, 1.0);
    }
    return 1.0 + 0.8 * (1.0 - flat) * (1.0 - smoothstep(0.42, 0.58, f));
}

// What the multipliers at p are read from: (temperature, moisture, the "level country" noise 0..1); the
// temperature is -1 on a body without per-biome rules. h = the height of the broad land there (shape_land),
// which is what places the biomes for the shape. Twin of Shape::field_cf.
fn shape_cf(b: u32, p: WPos, up: vec3f, h: f32) -> vec3f {
    let s0 = PL.bodies[b].shape0;
    var cf = vec3f(-1.0, 0.0, 0.5);
    if (shape_has_lut(b)) {
        cf = vec3f(climate_point(b, p, up, h).xy, 0.5);
    }
    if (shape_has_lut(b) || s0.y != 1.0 || s0.z > 1.0) {
        let kn = bitcast<u32>(PL.bodies[b].shape1.y);
        cf.z = fbm3(p, i32(kn & 0xffffu), kn >> 16u, 3u, body_seed(b) ^ 0xf1a7u) * 0.5 + 0.5;
    }
    return cf;
}

// The multipliers of a place from its shape_cf.
fn shape_q(b: u32, cf: vec3f) -> ShapeQ {
    let s0 = PL.bodies[b].shape0;
    var a = vec4f(1.0);
    var c = vec4f(s0.yzw, 0.0);
    if (cf.x >= 0.0) {
        let cp = cf.xy;
        let g = f32(BIOME_GRID);
        let x = clamp(cp.x * g - 0.5, 0.0, g - 1.0);
        let y = clamp(cp.y * g - 0.5, 0.0, g - 1.0);
        let x0 = min(i32(floor(x)), BIOME_GRID - 2);
        let y0 = min(i32(floor(y)), BIOME_GRID - 2);
        // (the same ecotone as the biome table: the ground changes where the plants and colours do, and never in a step)
        let fx = smoothstep(0.25, 0.75, x - f32(x0));
        let fy = smoothstep(0.25, 0.75, y - f32(y0));
        let i = y0 * BIOME_GRID + x0;
        a = mix(mix(shape_cell_a(i), shape_cell_a(i + 1), fx), mix(shape_cell_a(i + BIOME_GRID), shape_cell_a(i + BIOME_GRID + 1), fx), fy);
        c = mix(mix(shape_cell_b(i), shape_cell_b(i + 1), fx), mix(shape_cell_b(i + BIOME_GRID), shape_cell_b(i + BIOME_GRID + 1), fx), fy);
    }
    let f = cf.z;
    let fm = flat_mul(f, c.x);
    // (karst: rain soaks into limestone and dissolves it where the ground is not frozen; towers where it is warm too)
    var karst = 0.0;
    var tower = 0.0;
    if (KARST_CODE && cf.x >= 0.0) {
        karst = smoothstep(0.30, 0.50, cf.y) * smoothstep(0.12, 0.25, cf.x);
        tower = karst * smoothstep(0.62, 0.78, cf.x) * smoothstep(0.50, 0.70, cf.y);
    }
    g_kq = vec2f(karst, tower);
    return ShapeQ(a.x, a.y * fm * (1.0 - 0.85 * c.w), a.z * fm, a.w, c.y, c.z, f, c.w);
}

// The broad land without mountains, hills and river cuts.
fn shape_land(s: LayerSums) -> f32 { return s.hr - s.mtn_r - s.rug_r - s.carve_r; }

// The shaped height of a place.
fn shape_apply(b: u32, s: LayerSums, q: ShapeQ) -> f32 {
    let zl = zero_level(b);
    let kappa = PL.bodies[b].shape1.x;
    var mm = q.mtn;
    var mr = q.rug;
    var mv = 1.0;
    let land = shape_land(s);
    if (kappa > 0.0) {
        // slope cap: lower the mountain and rugged layers where they could be steeper than allowed,
        // then make the valley cuts shallower where their walls would still be
        let sc = min(q.tcap / max(kappa * q.rel * (mm * s.pm + mr * s.pr), 0.000001), 1.0);
        mm *= sc;
        mr *= sc;
        let h0 = land + mm * s.mtn_r + mr * s.rug_r + q.val * s.carve_r;
        mv = min(q.tcap / max(kappa * q.rel * q.val * (abs(h0 * s.pbw - s.pbt) + s.pc), 0.000001), 1.0);
    }
    let mc = q.val * mv;
    // u: the share of the river cuts that is taken back (a biome's valley_depth below 1, or the slope cap)
    let u = 1.0 - min(q.val, 1.0) * mv;
    var h = s.h + u * (land - (s.h - s.mtn - s.rug - s.carve - s.tc)) - u * s.tc;
    h += mm * (s.mtn + u * (s.mtn_r - s.mtn)) - s.mtn;
    h += mr * (s.rug + u * (s.rug_r - s.rug)) - s.rug;
    h += mc * (s.carve + u * (s.carve_r - s.carve)) - s.carve;
    h += (q.rel - 1.0) * (h - zl);
    let a0 = h - zl;
    if (q.cliff > 1.0 && a0 > 0.0) {
        // terraces: level benches 70 m apart with a steep riser between; the levels drift with the flatness noise
        // (from 2 to 3 the riser narrows to a scarp with a talus apron, the tops keep a twelfth of their fall,
        // and the flatness noise lifts the land through the levels: mesas on the plains too)
        let k = min((q.cliff - 1.0) * 0.5, 1.0) * smoothstep(4.0, 30.0, a0);
        let m = clamp(q.cliff - 2.0, 0.0, 1.0);
        let wob = (q.f - 0.5) * 60.0;
        let u = (a0 + wob + (q.f - 0.5) * 300.0 * m) * (1.0 / 70.0);
        let fl = floor(u);
        let t = u - fl;
        var r = clamp((t - (0.3 + 0.11 * m)) / (0.4 - 0.22 * m), 0.0, 1.0);
        r = r * (1.0 + m * (r - 1.0));
        let at = (fl + (r * r * (3.0 - 2.0 * r)) * (1.0 - 0.08 * m) + t * (0.08 * m)) * 70.0 - wob;
        h += (at + m * max(a0 * 0.25 - at, 0.0) - a0) * k;
    }
    return h;
}

// A point with its distance along the polar axis shrunk eightfold, for noises stretched along the meridian (the
// linear dunes). Twin of shape::wind_stretch.
fn wind_stretch(p: WPos) -> WPos {
    return WPos(vec3i(p.i.x, p.i.y >> 3u, p.i.z), vec3f(p.f.x, (f32(p.i.y & 7) + p.f.y) * 0.125, p.f.z));
}

// (ground agent) The limestone share of the rock map at a place (rock_kind's second weight). Twin of shape::limestone.
fn limestone(p: WPos, seed: u32) -> f32 {
    let u = vnoise3(p, 1, 15u, seed ^ 0x51u).x + 0.35 * vnoise3(p, 1, 13u, seed ^ 0x52u).x;
    let v = vnoise3(p, 1, 15u, seed ^ 0x53u).x + 0.35 * vnoise3(p, 1, 13u, seed ^ 0x54u).x;
    return smoothstep(-0.05, 0.05, u) * (1.0 - smoothstep(-0.05, 0.05, v));
}

// (ground agent) The nearest karst feature (a doline, a tower) on a lattice of 2^n m cells with one in each cell: (its
// distance in cells, three numbers 0..1 of it). Twin of shape::karst_cell.
fn karst_cell(p: WPos, n: u32, seed: u32) -> vec4f {
    let l = lattice(p, 1, n, vec3i(0));
    let base = vec3i(select(0, -1, l.f.x < 0.5), select(0, -1, l.f.y < 0.5), select(0, -1, l.f.z < 0.5));
    var best = 9.0;
    var bc = l.c;
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let off = base + vec3i(dx, dy, dz);
                let cc = l.c + off;
                let h = hash3(cc, seed);
                let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.5 / 1023.0) + 0.25;
                let d = length(vec3f(off) + jit - l.f);
                if (d < best) {
                    best = d;
                    bc = cc;
                }
            }
        }
    }
    let h = hash3(bc, seed ^ 0x6b1du);
    return vec4f(best, f32(h & 255u) * (1.0 / 255.0), f32((h >> 8u) & 255u) * (1.0 / 255.0), f32((h >> 16u) & 255u) * (1.0 / 255.0));
}

// (ground agent) Karst keeps out of the land round a showcase's or a home forest's home site (tint_b), which stays as
// it was: 0 there, 1 from 17 km out. Twin of Shape::karst_home.
fn karst_home(b: u32, p: WPos) -> f32 {
    let sc = PL.bodies[b].tint_b;
    if (sc.w <= 0.0) { return 1.0; }
    let up = normalize(vec3f(p.i) + p.f);
    return smoothstep(14000.0, 17000.0, length(up - sc.xyz) * PL.bodies[b].center.w);
}

// (ground agent) How much of the karst's relief is kept by the camera's distance: all of it to 4.5 km, none from 9 km,
// for every shader alike (the terrain, the trees, the water), so the trees stay on the ground and the far grids and
// far trees do no karst work at all. GPU only: the CPU keeps the full relief.
fn karst_fade(b: u32, p: WPos) -> f32 {
    let d = length(vec3f(p.i - PL.bodies[b].cam_i.xyz) + (p.f - PL.bodies[b].cam_f.xyz));
    return clamp(f32(8960) / max(d, f32(1)) - f32(1), f32(0), f32(1));
}

// What the field adds that depends on the place itself: the buttes of mesa country (cliffiness above 2) and
// the dunes of the biomes that have them. cut = how far the river cuts lowered the land here (hr - h of the
// sums), h = the height from shape_apply. Twin of Shape::field_extra (see there).
fn shape_extra(b: u32, p: WPos, q: ShapeQ, cut: f32, h: f32) -> f32 {
    var o = h;
    g_cany = f32(0);
    g_wall = f32(0);
    g_erg = vec2f(f32(0));
    g_karst = vec2f(f32(0));
    let a0 = h - zero_level(b);
    let seed = body_seed(b);
    if (q.cliff > 2.0) {
        // (bays, buttresses and steps of the wall: see field_extra in shape.rs)
        let e1 = vnoise3(p, 1, 6u, seed ^ 0xb078u).x;
        let e2 = vnoise3(p, 3, 6u, seed ^ 0xb079u).x;
        let brk = 0.6 * e1 + 0.4 * e2;
        let m0 = min(q.cliff - 2.0, 1.0);
        let m4 = clamp(m0 + 1.2 * m0 * (1.0 - m0) * brk, 0.0, 1.0) * 4.0;
        let m = m0 + ((floor(m4) + smoothstep(0.30, 0.70, m4 - floor(m4))) * 0.25 - m0) * smoothstep(80.0, 160.0, a0);
        let open = smoothstep(4.0, 30.0, a0) * (1.0 - smoothstep(2.0, 12.0, cut));
        let n = fbm3(p, 1, 11u, 3u, seed ^ 0xb077u);
        o += m * open * (18.0 * smoothstep(-0.06, 0.04, n) + 80.0 * smoothstep(0.04, 0.07, n) + 60.0 * smoothstep(0.20, 0.23, n));
        // canyons (see field_extra in shape.rs)
        if (q.tcap >= 15.9) {
            o += m * 120.0 * smoothstep(4.0, 60.0, a0) * (1.0 - smoothstep(2.0, 12.0, cut));
        }
        let deep = m * smoothstep(60.0, 150.0, o - zero_level(b));
        var wv = 0.0;
        if (deep > 0.0 && q.tcap >= 15.9) {
            let c1 = abs(fbm3(p, 1, 13u, 3u, seed ^ 0xca70u));
            let c2 = abs(fbm3(p, 1, 11u, 2u, seed ^ 0xca71u));
            // (alcoves, gullies and talus: see field_extra)
            let w1 = vnoise3(p, 1, 7u, seed ^ 0xca72u).x;
            let w2 = vnoise3(p, 1, 5u, seed ^ 0xca73u).x;
            let d = max(max(1.0 - c1 * (1.0 / 0.13), 0.8 * (1.0 - c2 * (1.0 / 0.16)) * (1.0 - smoothstep(0.12, 0.36, c1))) + 0.05 * w1 + 0.06 * max(1.0 - abs(w2) * (1.0 / 0.10), 0.0), 0.0);
            let tl = 0.03 + 0.09 * smoothstep(-0.3, 0.5, w2);
            let k1 = smoothstep(0.12, 0.20, d);
            let k2 = smoothstep(0.19, 0.26 + tl, d);
            let k3 = smoothstep(0.50, 0.57, d);
            let k4 = smoothstep(0.56, 0.62 + tl, d);
            o -= deep * (42.0 * k1 + 28.0 * k2 + 42.0 * k3 + 28.0 * k4);
            wv = w1;
            // (for the ground's colour: how far down into a canyon, and whether on one of its walls)
            g_cany = deep * (k1 + k2 + k3 + k4) / f32(4);
            g_wall = deep * f32(4) * max(max(k1 * (f32(1) - k1), k2 * (f32(1) - k2)), max(k3 * (f32(1) - k3), k4 * (f32(1) - k4)));
        }
        let ub = o + 7.0 * sin(o * 0.031) + 4.0 * sin(o * 0.083 + 1.7) + 3.0 * wv;
        let u = ub * (1.0 / 16.0);
        let hard = smoothstep(-0.5, 0.1, sin(floor(u) * 2.399 + 0.5));
        o += m * 0.7 * hard * ((floor(u) + smoothstep(0.30, 0.70, u - floor(u))) * 16.0 - ub);
    }
    // (ground agent) the ergs: dune seas in regions of their own, the dunes by the wind of the region (see field_extra).
    // Compiled out of the pipelines of nodes no erg reaches (VOLC_CODE, see Terrain::node_bounds).
    if (VOLC_CODE && q.dune > 0.0) {
        let open = smoothstep(3.0, 14.0, a0) * (1.0 - smoothstep(0.5, 5.0, cut)) * smoothstep(1000.0, 5000.0, abs(f32(p.i.y)));
        // (the noises are read at full detail whatever the distance: the dunes are faded as a whole below)
        let keep_l = g_lmin;
        g_lmin = f32(0);
        let ergn = fbm3(p, 1, 16u, 2u, seed ^ 0xe760u);
        let d = q.dune * open * smoothstep(-0.05, 0.1, ergn);
        if (d > 0.0) {
            let ea = smoothstep(-0.05, 0.45, ergn);
            let star_w = smoothstep(0.2, 0.5, vnoise3(p, 1, 15u, seed ^ 0xe761u).x);
            let lin_w = (1.0 - star_w) * smoothstep(-0.05, 0.25, vnoise3(p, 1, 14u, seed ^ 0xe762u).x);
            var add = 0.0;
            // (far grids cannot hold what is finer than two of their cells: each kind fades to its mean height there)
            {
                let amp = smoothstep(-0.45, 0.15, fbm3(p, 1, 11u, 2u, seed ^ 0xd00eu)) * ea;
                let w1 = vnoise3(p, 3, 12u, seed ^ 0xd11eu);
                let cr = vnoise3(p, 3, 11u, seed ^ 0xd22eu);
                let n3 = vnoise3(p, 3, 10u, seed ^ 0xd33eu);
                let n4 = vnoise3(p, 1, 9u, seed ^ 0xd44eu);
                let crest = 0.3 + 0.7 * smoothstep(-0.6, 0.5, cr.x);
                var south = 1.0;
                if (p.i.y < 0) { south = -1.0; }
                let u = south * (lattice(p, 4, 10u, vec3i(0)).f.y + 1.3 * w1.x) - 0.35 * (1.0 - crest) - 0.35 * n3.x - 0.6 * n4.x;
                let t = u - floor(u);
                let g = clamp(abs(south * (1.0 + 0.244 * w1.z) + 0.08 * cr.z - 0.26 * n3.z - 0.15 * n4.z), 0.7, 2.5);
                let hh = d * (10.0 + 26.0 * amp) * crest / g;
                var sf = clamp(hh * g * 0.0068, 0.03, 0.4);
                sf = max(sf, min(keep_l / f32(128), f32(1) / f32(2)));
                var x = (1.0 - t) / sf;
                if (t < 1.0 - sf) { x = t / (1.0 - sf); }
                var prof = max(x * x * (2.0 - x) - 0.35 * (1.0 - amp), 0.0);
                if (keep_l > f32(0)) { prof = mix(amp / f32(3), prof, clamp(f32(110) / keep_l - f32(1), f32(0), f32(1))); }
                add += hh * prof;
            }
            if (lin_w > 0.0) {
                let ps = wind_stretch(p);
                let l1 = vnoise3(ps, 1, 11u, seed ^ 0xe763u).x + 0.35 * vnoise3(ps, 1, 10u, seed ^ 0xe764u).x + 0.12 * vnoise3(p, 1, 9u, seed ^ 0xe765u).x;
                let hl = d * (40.0 + 70.0 * ea) * smoothstep(-0.7, 0.4, vnoise3(ps, 1, 13u, seed ^ 0xe766u).x);
                // (vegetation) a slip face on one side of the crest, see field_extra
                var la = l1 * 0.8;
                if (l1 > 0.0) { la = l1 * 1.8; }
                let sl = 1.0 - min(abs(la) * (1.0 / 0.25), 1.0);
                var s2 = sl * sl;
                if (keep_l > f32(0)) { s2 = mix(f32(1) / f32(12), s2, clamp(f32(1000) / keep_l - f32(1), f32(0), f32(1))); }
                add += lin_w * hl * s2;
            }
            if (star_w > 0.0) {
                // (vegetation) two crossing sets of arms, each a ridge with a slip face, see field_extra
                let sa = vnoise3(p, 1, 12u, seed ^ 0xe767u).x;
                let sb = vnoise3(p, 1, 11u, seed ^ 0xe768u).x + 0.4 * vnoise3(p, 1, 10u, seed ^ 0xe769u).x;
                let sc = vnoise3(p, 1, 11u, seed ^ 0xe76au).x;
                let mound = smoothstep(-0.3, 0.6, sa);
                var ab = sb * 0.8;
                if (sb > 0.0) { ab = sb * 1.8; }
                var ac = sc * 0.8;
                if (sc < 0.0) { ac = sc * 1.8; }
                let a1 = 1.0 - min(abs(ab) * (1.0 / 0.3), 1.0);
                let a3 = 1.0 - min(abs(ac) * (1.0 / 0.3), 1.0);
                let arm = max(a1, 0.85 * a3);
                var a2 = arm * arm;
                if (keep_l > f32(0)) { a2 = mix(f32(1) / f32(7), a2, clamp(f32(1000) / keep_l - f32(1), f32(0), f32(1))); }
                add += star_w * d * (60.0 + 190.0 * ea) * mound * (2.0 - mound) * (0.15 + 0.85 * a2);
            }
            o += add;
            // (for the ground's colour: an erg here, and how much of a dune; between them the flats)
            g_erg = vec2f(d, clamp(add / f32(6), f32(0), f32(1)));
        }
        g_lmin = keep_l;
    }
    // (ground agent) karst: dolines, collapse sinkholes and cenotes, and groups of limestone towers (see field_extra).
    // Compiled out with the volcanoes' code where no karst reaches (VOLC_CODE, see Terrain::node_bounds); the
    // towers and pits fade out by 9 km (karst_fade), where the nodes stop asking for it.
    // (the camera's distance and the home site first: they are cheap, the noises are not)
    var kf = f32(0);
    var kh = f32(0);
    if (KARST_CODE && VOLC_CODE && !g_karst_off && g_kq.x > 0.0) {
        kf = karst_fade(b, p);
        if (kf > f32(0)) { kh = karst_home(b, p); }
    }
    if (kf * kh > f32(0)) {
        let keep_l = g_lmin;
        g_lmin = f32(0);
        let open = smoothstep(2.0, 10.0, a0) * (1.0 - smoothstep(1.0, 6.0, cut));
        let reg = g_kq.x * open * smoothstep(0.15, 0.4, vnoise3(p, 1, 14u, seed ^ 0xca51u).x) * kh;
        var k = 0.0;
        if (reg > 0.0) {
            k = reg * smoothstep(0.35, 0.75, limestone(p, seed));
        }
        if (k > 0.0) {
            var add = 0.0;
            let dc = karst_cell(p, 7u, seed ^ 0xca55u);
            if (dc.y < 0.8 * k) {
                let r = 0.12 + 0.2 * dc.z;
                let x = dc.x / r;
                var pit = 40.0 * r * max(1.0 - x * x, 0.0) * max(1.0 - x * x, 0.0);
                if (dc.w < 0.125) {
                    pit = (6.0 + 64.0 * r) * (1.0 - smoothstep(0.82, 1.0, x));
                }
                // (a far grid cannot hold a pit)
                pit *= kf;
                add -= pit;
            }
            let tw = g_kq.y * k * smoothstep(-0.2, 0.25, vnoise3(p, 1, 12u, seed ^ 0xca52u).x);
            if (tw > 0.0) {
                let tc = karst_cell(p, 8u, seed ^ 0xca53u);
                if (tc.y < 0.85) {
                    let r = 0.16 + 0.14 * tc.z;
                    let x = tc.x / r * (1.0 + 0.12 * vnoise3(p, 1, 5u, seed ^ 0xca54u).x);
                    let x2 = x * x;
                    let hh = tw * (70.0 + 150.0 * tc.w) * (1.0 + 0.1 * vnoise3(p, 1, 6u, seed ^ 0xca56u).x);
                    var tp = pow(max(1.0 - x2 * x2, 0.0), 0.5) + 0.1 * (1.0 - smoothstep(0.9, 1.5, x));
                    tp *= kf;
                    add += hh * tp;
                }
            }
            o += add;
            g_karst = vec2f(k, g_kq.y);
        }
        g_lmin = keep_l;
    }
    return o;
}

// The field's relief scales the land about the zero level, and the river's water level (g_wl) with it.
fn shape_wl(b: u32, q: ShapeQ) {
    let zl = zero_level(b);
    g_wl = zl + q.rel * (g_wl - zl);
    g_mesa = clamp(q.cliff - 2.0, 0.0, 1.0);
}

// Height above the datum radius at p, shape field included, before terrain edits. Twin of BodyData::height_base.
fn terrain_height_shaped(b: u32, p: WPos, up: vec3f) -> f32 {
    let s = terrain_layers(b, p, up);
    if (!shape_on(b)) { return s.h; }
    let q = shape_q(b, shape_cf(b, p, up, shape_land(s)));
    shape_wl(b, q);
    return shape_extra(b, p, q, s.hr - s.h, shape_apply(b, s, q));
}

fn terrain_height(b: u32, p: WPos, up: vec3f) -> f32 {
    return stamp_height(b, p, terrain_height_shaped(b, p, up));
}

// The terrain edits on top of a height: only those that may reach p (edit_iter), in the order they were made.
// Twin of procgen::apply_stamps.
// The optional fourth word lives after the ordinary edit records. Match
// procgen::Stamp::sample in body-fixed metres, including on large planets.
fn edit_sample(st: StampGpu, p: WPos) -> vec3f {
    let delta = vec3f(p.i - st.ci.xyz) + (p.f - st.cf.xyz);
    if (st.p.w > 0.0) {
        let road = bitcast<vec4f>(stamp_buf[stamp_buf[2].y + u32(st.p.w) - 1u]);
        let len2 = max(dot(road.xyz, road.xyz), 1e-6);
        let u = dot(delta, road.xyz) / len2;
        if (st.p.y > 4.5) { // a rectangular pad
            let along = clamp(u, 0.0, 1.0);
            let past = abs(u - along) * sqrt(len2);
            let side = max(length(delta - road.xyz * u) - st.cf.w, 0.0);
            return vec3f(st.cf.w + length(vec2f(side, past)), st.p.x + along * road.w, 1.0);
        }
        if (st.p.y > 3.5) { return vec3f(length(delta), st.p.x + u * road.w, 1.0); } // a disc of sloping plane
        let t = clamp(u, 0.0, 1.0);
        let over = abs(u - t) * sqrt(len2);
        let off = delta - road.xyz * t;
        var height = st.p.x + t * road.w;
        if (st.p.y > 3.0) {
            // a banked bed: level along the road, sloping across it (the crown is taken back)
            let right = cross(road.xyz, normalize(vec3f(st.ci.xyz)));
            let across = clamp(dot(off, right) / max(length(right), 1e-6), -st.cf.w, st.cf.w);
            height += 0.02 * length(off) - (st.p.y - 3.25) * across;
        }
        return vec3f(length(off), height, 1.0 - smoothstep(2.0, 6.0, over));
    }
    return vec3f(length(delta), st.p.x, 1.0);
}

// How much of the ground at the place `stamp_height` last looked at was graded by an edit (a yard, a street), 0..1.
var<private> g_graded: f32 = 0.0;

fn stamp_height(b: u32, p: WPos, h_in: f32) -> f32 {
    g_graded = 0.0;
    var h = h_in;
    var best = 1e30;
    var bed = 0.0;
    var weight = 0.0;
    var it = edit_iter(b, p);
    loop {
        let k = edit_next(&it);
        if (k == STAMP_NONE) { break; }
        let st = edit_at(k);
        if (st.ci.w != i32(b) || st.p.y > 6.5) { continue; }
        let bed_sample = edit_sample(st, p);
        let d = bed_sample.x;
        let t = bed_sample.z * (1.0 - smoothstep(st.cf.w, st.cf.w + max(st.p.z, 0.01), d));
        if (t <= 0.0) { continue; }
        g_graded = max(g_graded, t);
        if (st.p.w > 0.0 && st.p.y < 3.5) {
            let score = d / st.cf.w;
            if (score < best) {
                best = score;
                bed = bed_sample.y - 0.02 * d;
            }
            weight = max(weight, t);
            continue;
        }
        if ((st.p.y < 1.5 || st.p.y > 3.5) && weight > 0.0) {
            h = mix(h, bed, weight);
            best = 1e30;
            weight = 0.0;
        }
        if (st.p.y < 0.5 || st.p.y > 3.5) { h = mix(h, bed_sample.y, t); } else if (st.p.y < 1.5) { h += st.p.x * t; }
    }
    return mix(h, bed, weight);
}

// ----------------------------------------------------------------- shape multipliers, baked
// Finding a place's multipliers means finding its climate (six noise sums and the broad land upwind),
// which cost more than the terrain itself when every vertex of every pass did it. So they are worked
// what they are read from (shape_cf: temperature, moisture and one noise, all of which change smoothly) is
// worked out once per terrain node on a grid of 17 x 17 points (every second vertex; shape_bake.wgsl,
// kept until the node goes); the vertices read between those points and look the multipliers up
// (shape_q_node in terrain.wgsl and water.wgsl). The node's place in that table rides in bits 16..30 of
// Node.info.
const SHAPE_ROW: u32 = 17u;
const SHAPE_TEXELS: u32 = 289u;
const SHAPE_NO_SLOT: u32 = 0x1fffu;
fn node_slot(node: Node) -> u32 { return (node.info >> 17u) & 0x1fffu; }

// terrain_height with the multipliers handed in (those of a place a step away will do: they change over
// hundreds of metres).
fn terrain_height_q(b: u32, p: WPos, up: vec3f, q: ShapeQ) -> f32 {
    var own = q;
    return terrain_height_share(b, p, up, false, &own);
}

// terrain_height that finds the shape multipliers of its place (`find`), or takes those found close by.
fn terrain_height_share(b: u32, p: WPos, up: vec3f, find: bool, q: ptr<function, ShapeQ>) -> f32 {
    let s = terrain_layers(b, p, up);
    var h = s.h;
    if (shape_on(b)) {
        if (find) { *q = shape_q(b, shape_cf(b, p, up, shape_land(s))); }
        shape_wl(b, *q);
        h = shape_extra(b, p, *q, s.hr - s.h, shape_apply(b, s, *q));
    }
    return stamp_height(b, p, h);
}

// 1 where trees and bushes may grow, 0 inside flatten/clear edits and glades.
fn vegetation_mask(b: u32, p: WPos) -> f32 { return growth_mask(b, p, false); }
// The same for the grass, which stays in a glade.
fn grass_mask(b: u32, p: WPos) -> f32 { return growth_mask(b, p, true); }
fn growth_mask(b: u32, p: WPos, grass: bool) -> f32 {
    // (the least answer of any edit counts, whatever their order: see drained)
    let it = edit_iter(b, p);
    var m = vegetation_run(b, p, it.r3, 1.0, grass);
    m = vegetation_run(b, p, it.r2, m, grass);
    m = vegetation_run(b, p, it.r1, m, grass);
    return vegetation_run(b, p, it.r0, m, grass);
}
fn vegetation_run(b: u32, p: WPos, run: vec2u, m0: f32, grass: bool) -> f32 {
    var m = m0;
    for (var n = run.x; n < run.y; n++) {
        if (m <= 0.0) { break; }
        let st = edit_at(stamp_word(n));
        if (st.ci.w != i32(b) || (st.p.y > 0.5 && st.p.y < 1.5) || (grass && st.p.y > 2.6 && st.p.y < 2.9) || (st.p.y > 3.5 && st.p.y < 4.5) || (st.p.y > 5.5 && st.p.y < 6.5)) { continue; }
        let extra = select(st.p.z * 0.5, 0.0, st.p.y >= 1.5);
        let d = edit_sample(st, p).x;
        // (the wild grass comes up to the very edge of a field; it is not kept off it by a strip of bare green)
        if (grass && st.p.y > 6.5) { m = min(m, smoothstep(st.cf.w, st.cf.w + 0.5, d)); continue; }
        m = min(m, smoothstep(st.cf.w + extra * 0.6, st.cf.w + extra + 2.0, d));
    }
    return m;
}

// Where a town keeps its grass short: ground that was cleared or levelled (0..1), but not under a road or a runway, whose
// paving hides it.
fn mown_ground(b: u32, p: WPos) -> f32 {
    let it = edit_iter(b, p);
    var w = mown_run(b, p, it.r3, 0.0);
    w = mown_run(b, p, it.r2, w);
    w = mown_run(b, p, it.r1, w);
    return max(mown_run(b, p, it.r0, w), 0.0);
}
fn mown_run(b: u32, p: WPos, run: vec2u, w0: f32) -> f32 {
    var w = w0;
    for (var n = run.x; n < run.y; n++) {
        if (w < 0.0) { break; }
        let st = edit_at(stamp_word(n));
        let k = st.p.y;
        if (st.ci.w != i32(b) || (k > 0.5 && k < 1.5) || (k > 2.6 && k < 2.9) || (k > 3.6 && k < 4.5) || k > 5.5) { continue; }
        let d = edit_sample(st, p).x;
        // (a road's bed reaches 2.2 to 2.5 m past its paving on each side)
        if (k > 2.5 && d < st.cf.w - select(2.1, 0.0, k > 4.5)) { return -1.0; }
        w = max(w, 1.0 - smoothstep(st.cf.w, st.cf.w + max(st.p.z, 1.0), d));
    }
    return w;
}

// The field at p (edits of kind 7 + crop, procgen.rs CROP). crop < 0: none. to_row: from p to the nearest plant's place in
// the drill rows of that crop, along the ground (body axes, metres); edge: metres to the field's nearest side; across: metres
// across the rows from the field's middle line; along: the way the rows run.
struct CropAt { crop: i32, edge: f32, to_row: vec3f, across: f32, along: vec3f };
fn crop_ground(b: u32, p: WPos) -> CropAt {
    let it = edit_iter(b, p);
    var o = CropAt(-1, 0.0, vec3f(0.0), 0.0, vec3f(0.0));
    o = crop_run(b, p, it.r0, o);
    o = crop_run(b, p, it.r1, o);
    o = crop_run(b, p, it.r2, o);
    return crop_run(b, p, it.r3, o);
}
fn crop_run(b: u32, p: WPos, run: vec2u, o0: CropAt) -> CropAt {
    if (o0.crop >= 0) { return o0; }
    for (var n = run.x; n < run.y; n++) {
        let st = edit_at(stamp_word(n));
        if (st.ci.w != i32(b) || st.p.y < 6.5 || st.p.w <= 0.0) { continue; }
        let delta = vec3f(p.i - st.ci.xyz) + (p.f - st.cf.xyz);
        let axis = bitcast<vec4f>(stamp_buf[stamp_buf[2].y + u32(st.p.w) - 1u]).xyz;
        let len = max(length(axis), 1e-3);
        let dir = axis / len;
        let side = normalize(cross(normalize(vec3f(st.ci.xyz)), dir));
        let u = dot(delta, dir);
        let v = dot(delta, side);
        let edge = min(min(u, len - u), st.cf.w - abs(v));
        if (edge <= 0.0) { continue; }
        let crop = i32(st.p.y - 7.0 + 0.5);
        if (crop == 3 || crop == 6) { continue; } // (ploughed; vines: no plants of the ground's own)
        // (the rows entity.wgsl crop_rows paints on the soil: how far apart along and across them, and where they start)
        var step = vec2f(0.0);
        var start = vec2f(0.0);
        switch crop {
            case 1: { step = vec2f(0.0, 0.17); start = vec2f(0.0, 0.5); }
            case 2: { step = vec2f(0.4, 0.75); start = vec2f(0.5, 0.5); }
            case 5: { step = vec2f(0.3, 0.3); }
            case 7: { step = vec2f(0.0, 0.17); }
            default: {}
        }
        var q = vec2f(u, v);
        if (step.x > 0.0) { q.x = (round(u / step.x - start.x) + start.x) * step.x; }
        if (step.y > 0.0) { q.y = (round(v / step.y - start.y) + start.y) * step.y; }
        if (crop == 2) {
            // (set by hand: each plant a few fingers off its mark)
            let at = vec2i(round(q * vec2f(5.0, 8.0)));
            let hs = hash3(vec3i(at, 0), 0x51e7u);
            q += (vec2f(f32(hs & 0xffffu), f32(hs >> 16u)) / 65535.0 - 0.5) * vec2f(0.17, 0.15);
        }
        return CropAt(crop, edge, dir * (q.x - u) + side * (q.y - v), v, dir);
    }
    return o0;
}

// How far the ground at p was cleared, levelled or paved by a terrain edit, 0..1 (towns, their fields, roads, glades):
// x for its water, which is drained to the edge of the edit; y for its plants, which come back over the outer part of
// a wide clearing in a ragged fringe, so that a town does not lie on a green disc.
// (The largest answer of any edit counts, whatever their order: the runs are read one after the other, the widest edits
// first, as those most often settle it. Merging the runs read four of their heads for every edit, and a pixel of a city
// has dozens.)
// The edits are kept at the datum's radius, and so are their cells: a place on the ground (a pixel's) is brought down to
// it first. Measured from 98 m up, no edit narrower than that reached it.
fn drained(b: u32, at: WPos) -> vec2f {
    let c = vec3f(at.i) + at.f;
    let far = length(c);
    let p = wpos_add(at, c * ((PL.bodies[b].center.w - far) / far));
    let it = edit_iter(b, p);
    var w = drained_run(b, p, it.r3, vec2f(0.0));
    w = drained_run(b, p, it.r2, w);
    w = drained_run(b, p, it.r1, w);
    return drained_run(b, p, it.r0, w);
}
fn drained_run(b: u32, p: WPos, run: vec2u, w0: vec2f) -> vec2f {
    var w = w0;
    for (var n = run.x; n < run.y; n++) {
        if (w.y > 0.99) { break; }
        let st = edit_at(stamp_word(n));
        // (land only raised, lowered or smoothed keeps its water: kinds 1 and 4)
        if (st.ci.w != i32(b) || (st.p.y > 0.5 && st.p.y < 1.5) || (st.p.y > 3.6 && st.p.y < 4.5)) { continue; }
        // (a glade, kind 2.75, is wild meadow, not a lawn)
        if (st.p.y > 2.6 && st.p.y < 2.9) { continue; }
        let d = edit_sample(st, p).x;
        let r = st.cf.w;
        let in_x = 1.0 - smoothstep(r, r + max(st.p.z, 1.0), d);
        if (in_x <= w.y) { continue; }
        // (a field is no lawn: between its plants, along its edge and all over a pasture the ground is the meadow's)
        if (st.p.y > 6.5) { w.x = max(w.x, in_x); continue; }
        var in_y = in_x;
        if (st.p.y > 1.5 && st.p.y < 2.5 && r > 40.0 && d > 0.55 * r) {
            in_y *= 1.0 - smoothstep(0.68, 0.92, d / r + 0.55 * fbm3(p, 1, 7u, 4u, 0x71u));
        }
        w = max(w, vec2f(in_x, in_y));
    }
    return w;
}

// Height used for the tree line and snow line: colder towards the poles.
fn climate_height(b: u32, h: f32, up: vec3f) -> f32 {
    return h + PL.bodies[b].rot2.w * smoothstep(0.6, 0.97, abs(up.y));
}

// ----------------------------------------------------------------- far coasts
// Far coasts (see the terrain's fs): how far (m) the sea is drawn in over the land beyond the line where the coarse
// far grid meets the sea's sphere, wandering with a noise from 16 km down to a few pixels: none within 12 km, up
// to dist/300 from 30 km out. The straight segments of that line become the ragged line of a real coast.
fn coast_pull(b: u32, wp: WPos, dist: f32) -> f32 {
    let on = smoothstep(12000.0, 30000.0, dist);
    if (on <= 0.0) { return 0.0; }
    let keep = g_lmin;
    g_lmin = dist * (1.0 / 300.0);
    var a = 0.0;
    var amp = 0.5;
    for (var o = 0u; o < 8u; o++) {
        let w = octave_weight(1, 14u, o);
        if (w <= 0.0) { break; }
        a += amp * w * noise_octave(wp, 1, 14u, o, body_seed(b) ^ 0x5c3u).x;
        amp *= 0.55;
    }
    g_lmin = keep;
    // (never none: then the straight line itself would show where the noise is low)
    return (0.3 + 0.7 * smoothstep(-0.30, 0.30, a)) * dist * (1.0 / 300.0) * on;
}

// How fast the water deepens (m per m) across a pixel, from the screen-space slopes of a depth that is
// linear over each triangle (call in uniform control flow).
fn coast_slope(depth: f32, rel: vec3f) -> vec2f {
    let rx = max(length(dpdx(rel)), 1e-3);
    let ry = max(length(dpdy(rel)), 1e-3);
    return vec2f(length(vec2f(dpdx(depth) / rx, dpdy(depth) / ry)), max(rx, ry));
}

// ----------------------------------------------------------------- biomes
// Twin of src/biomes.rs (Climate::point, azonal_weights, sample): keep the numbers the same,
// a test compares them.

const BIOME_GRID: i32 = 8;
const BIOME_AZONAL: i32 = 9;
const BIOME_VEC4: i32 = 6;

// What the ground and the plants are like at one place (the rows of biomes.rs rows_of).
struct BiomeSample {
    a: vec4f,   // grass tint rgb, grass cover
    b: vec4f,   // bare ground colour rgb, sand
    c: vec4f,   // rock tint rgb, grass height
    d: vec4f,   // forest, conifer share, snow, wetness
    e: vec4f,   // stones, bare rock, pools of standing water, aridity
    f: vec4f,   // colour of the low woody cover (heather, sage, maquis) rgb, its share of the ground
};

fn biome_mode(b: u32) -> bool { return PL.bodies[b].clim.x > 0.5; }
// temperature lost from the equator to the pole (see ClimateRules::gradient; stored with the mode flag)
fn climate_gradient(b: u32) -> f32 { return PL.bodies[b].clim.x - 1.0; }

// The level heights are counted from: the sea, or the base height of a dry body.
fn zero_level(b: u32) -> f32 {
    return select(PL.bodies[b].cam_f.w, body_sea(b), (body_flags(b) & 1u) != 0u);
}

// (temperature, moisture, lava patches, local variation). Twin of Climate::point (see there for the model).
// The home forest's climate (tint_b.w mode 3, Climate::gpu_showcase): temperature and moisture in 255ths.
fn home_tm(mode: u32) -> vec2f {
    return vec2f(f32((mode >> 2u) & 255u), f32((mode >> 10u) & 255u)) / 255.0;
}

fn climate_point(b: u32, p: WPos, up: vec3f, h: f32) -> vec4f {
    let seed = body_seed(b);
    let cl4 = PL.bodies[b].clim;
    let kt = bitcast<u32>(cl4.z);
    let km = bitcast<u32>(cl4.w);
    let zl = zero_level(b);
    let alt = max(h - zl, 0.0);
    let lat = abs(up.y);
    let d1 = fbm3(p, 5, 14u, 3u, seed ^ 0xc3u);
    let d2 = fbm3(p, 3, 13u, 3u, seed ^ 0xc4u);
    let d3 = fbm3(p, 1, 15u, 4u, seed ^ 0xc6u);
    let cl = sqrt(max(1.0 - lat * lat, 0.0));
    let wind = 3.0 * cl - 4.0 * cl * cl * cl;
    let east = vec3f(up.z, 0.0, -up.x);
    // (the broad shape of the land is the same from any distance: its octaves are never faded)
    let keep_l = g_lmin;
    g_lmin = f32(0);
    g_octcap = 2u;
    // (a simulated planet's rain has met its mountains already)
    var hu = max(h, zl);
    if (!geo_on(b)) { hu = max(terrain_height_base(b, wpos_add(p, east * (-wind * PL.bodies[b].az2.y)), up), zl); }
    g_octcap = 99u;
    g_lmin = keep_l;
    let hh = max(h, zl);
    let lee = smoothstep(120.0, 600.0, hu - hh) * min(abs(wind) * 2.0, 1.0);
    let lift = smoothstep(100.0, 500.0, hh - hu) * min(abs(wind) * 2.0, 1.0);
    let nt = fbm3(p, i32(kt & 0xffffu), kt >> 16u, 3u, seed ^ 0xc1u);
    let nm = fbm3(p, i32(km & 0xffffu), km >> 16u, 4u, seed ^ 0xc2u);
    var tm: vec2f;
    var far = 0.0;
    let sc = PL.bodies[b].tint_b;
    let mode = u32(sc.w);
    if (sc.w > 0.0 && (mode & 3u) != 3u) {
        // (a simulated planet keeps Earth's lapse for its alpine rule; its showcase cools as fast as any)
        tm = showcase_tm(nt, nm, d1, d2, d3, alt, select(cl4.y, SHOWCASE_LAPSE, geo_on(b)));
        if ((mode & 3u) == 2u) {
            let w = showcase_far(length(up - sc.xyz) * PL.bodies[b].center.w, nt, d1);
            far = w;
            if (w > 0.0 && !geo_on(b)) {
                let f = mode >> 2u;
                let ntf = fbm3(p, i32(f & 3u) * 2 + 1, (f >> 2u) & 31u, 3u, seed ^ 0xc1u);
                let nmf = fbm3(p, i32((f >> 7u) & 3u) * 2 + 1, (f >> 9u) & 31u, 4u, seed ^ 0xc2u);
                let fr = far_remap(b, far_tm(asin(min(lat, 1.0)) * 0.63661977, alt, ntf, nmf, d1, d2, d3, lee, lift, PL.bodies[b].az2.z, climate_gradient(b), PL.bodies[b].az2.w));
                tm = mix(tm, fr, vec2f(sqrt(w), w));
            }
        }
    } else {
        tm = planet_tm(b, lat, alt, nt, nm, d1, d2, d3, lee, lift, cl4.y);
        // (the home forest: its climate round the spawn, the planet's own beyond)
        if ((mode & 3u) == 3u) {
            let w = showcase_far(length(up - sc.xyz) * PL.bodies[b].center.w, nt, d1);
            var hm = home_tm(mode);
            hm.x -= alt * cl4.y * 0.5;
            // (and lava fields and salt pans as rare as beyond a showcase: this is an Earth)
            far = 1.0;
            tm = mix(hm, tm, vec2f(sqrt(w), w));
        }
    }
    // (a simulated planet's climate comes from its own winds and rain, see geology.rs)
    if (geo_on(b)) {
        let g = geo_at(b, p, up, !g_river_off);
        var f = earth_tm(g.e, alt, d1, d2, d3) + PL.bodies[b].az2.zw;
        f.y = geo_damp(g.open, f.y);
        if (sc.w > 0.0 && (mode & 3u) != 3u) {
            // (the showcase round the spawn, greener by its rivers too; the planet's own climate beyond)
            if (far > 0.0) { f = far_remap(b, f); }
            tm.y = geo_damp(g.open, tm.y);
            tm = mix(tm, f, vec2f(sqrt(far), far));
        } else {
            far = 1.0;
            tm = f;
        }
    }
    // (a body drawn from the Earth map takes its climate from the map's biomes, see earth.rs)
    if (earth_on(b)) { tm = earth_tm(earth_sample(up), alt, d1, d2, d3); far = 0.0; }
    var vl: f32;
    if (VOLC_CODE) { vl = volcano_lava(b, p); }
    return vec4f(clamp(tm.x, 0.0, 1.0), clamp(tm.y, 0.0, 1.0), fbm3(p, 7, 15u, 3u, seed ^ 0xc5u) - FAR_LAVA * far + vl, d2 - FAR_LOCAL * far);
}

// The planet's own climate: latitude bands, rain belts, the lowlands and the rain shadow (see Climate::point).
fn planet_tm(b: u32, lat: f32, alt: f32, nt: f32, nm: f32, d1: f32, d2: f32, d3: f32, lee: f32, lift: f32, lapse: f32) -> vec2f {
    let temp = 1.0 + PL.bodies[b].az2.z - pow(lat, 1.4) * 1.02 * climate_gradient(b) - alt * lapse + 0.05 * nt + 0.04 * d3 + 0.035 * d1;
    let moist = 0.5 + PL.bodies[b].az2.w + 0.36 * nm + 0.26 * cos(lat * 8.6) + 0.08 * (1.0 - smoothstep(0.0, 80.0, alt)) - 0.07 * d3 - 0.30 * lee + 0.10 * lift + 0.04 * d2;
    return vec2f(temp, moist);
}

// The showcase round a home site gives way to the planet's climate: 0 inside, 1 beyond. Twin of biomes::showcase_far.
const FAR_LAPSE: f32 = 1.0 / 5500.0;

// The climate beyond the showcase, drawn after Earth's. Twin of biomes::far_tm (see there).
fn far_tm(phi: f32, alt: f32, nt: f32, nm: f32, d1: f32, d2: f32, d3: f32, lee: f32, lift: f32, t0: f32, grad: f32, wet0: f32) -> vec2f {
    let m0 = 0.45 + wet0 + 0.40 * nm + 0.38 * cos(phi * 11.31) - 0.18 * smoothstep(0.05, 0.16, phi) * (1.0 - smoothstep(0.26, 0.40, phi)) + 0.06 * (1.0 - smoothstep(0.0, 300.0, alt)) - 0.10 * smoothstep(300.0, 1200.0, alt) - 0.10 * d3 - 0.30 * lee + 0.10 * lift;
    // (the wet tropics are a mosaic, not one rainforest: drier woodland and savanna between the wet cores, by the 32 km
    // noise and the drier side of the continent noise; never so dry as desert)
    let m = m0 - (1.0 - smoothstep(0.10, 0.22, phi)) * 0.6 * clamp(m0 - 0.45, 0.0, 0.5) * smoothstep(-0.25, 0.25, d3 - 0.5 * nm);
    let t = 1.0 + t0 - 1.1 * pow(phi, 1.35) * grad - alt * FAR_LAPSE - 0.22 * smoothstep(1800.0, 2800.0, alt) + 0.05 * nt + 0.06 * d3 + 0.07 * (1.0 - smoothstep(0.06, 0.24, m));
    return vec2f(t, mix(m, 0.5, 1.0 - smoothstep(0.02, 0.12, t)));
}
const SHOWCASE_LAPSE: f32 = 0.000625;
const FAR_LAVA: f32 = 1.2;
const FAR_LOCAL: f32 = 0.8;

// Beyond the showcase, a climate in a showcase cell that holds another biome than the planet's own table moves
// to the nearest cell of that biome (Climate::far_remap: two moves of 12 bits per word, in tint_a.xyz and shape1.w).
fn far_remap(b: u32, tm: vec2f) -> vec2f {
    let t = clamp(tm, vec2f(0.0), vec2f(0.99999));
    let ix = floor(t.x * 8.0);
    let iy = floor(t.y * 8.0);
    let j = u32(iy * 8.0 + ix);
    let words = vec4u(bitcast<vec3u>(PL.bodies[b].tint_a.xyz), bitcast<u32>(PL.bodies[b].shape1.w));
    for (var e = 0u; e < 8u; e++) {
        let v = (words[e >> 1u] >> (16u * (e & 1u))) & 0xfffu;
        let a = v & 63u;
        let c = v >> 6u;
        if (a == j && a != c) {
            return t + (vec2f(f32(c & 7u), f32(c >> 3u)) - vec2f(ix, iy)) / 8.0;
        }
    }
    return t;
}
fn showcase_far(chord: f32, nt: f32, d1: f32) -> f32 {
    let e = chord + clamp(9000.0 * nt + 3000.0 * d1, -5000.0, 5000.0);
    return smoothstep(12000.0, 24000.0, e);
}

// The showcase climate (tint_b.w > 0): the planet-wide bands are set aside and temperature and moisture
// come from two noises a few km across, spread evenly over 0..1, so every climate (and so every biome)
// turns up within a short flight, in regions of every size with ragged borders. High ground is colder and
// low ground by the water wetter, so the biomes follow the land. Twin of biomes::showcase_tm.
fn showcase_tm(nt: f32, nm: f32, d1: f32, d2: f32, d3: f32, alt: f32, lapse: f32) -> vec2f {
    let t = 0.5 + 0.5 * tanh(3.2 * (nt + 0.30 * d1 + 0.15 * d3)) - alt * lapse;
    let m = 0.5 + 0.5 * tanh(3.2 * (nm + 0.30 * d2 - 0.15 * d3)) + 0.10 * (1.0 - smoothstep(0.0, 40.0, alt));
    return vec2f(t, m);
}

// The climate at a vertex. The fraying of the borders (3 km down to 400 m) fades where the terrain
// grid is too coarse to carry it (g_lmin, from about 100 km away): from orbit the borders are smooth
// lines instead of a speckle of single vertices; nearer than that nothing moves as the camera does.
fn climate_at(b: u32, p: WPos, up: vec3f, h: f32) -> vec4f {
    return climate_point(b, p, up, h);
}

// Weights of the azonal rows at a place. Twin of Climate::azonal_weights.
// (as two vectors and a number, not an array: an array that is indexed by a variable is kept in memory by the driver)
struct Azonal { a: vec4f, b: vec4f, c: f32 };   // places 0..3, 4..7, 8
fn azonal_weights(b: u32, cp: vec4f, alt: f32, slope: f32) -> Azonal {
    let flat = 1.0 - smoothstep(0.012, 0.045, slope);
    let low = alt + cp.w * 2.0;
    let a0 = PL.bodies[b].az0;
    let a1 = PL.bodies[b].az1;
    let a2 = PL.bodies[b].az2;
    let mire = max(1.0 - smoothstep(3.5, 8.0, low), smoothstep(0.80, 0.92, cp.y) * smoothstep(0.10, 0.40, cp.w)) * flat * smoothstep(0.38, 0.52, cp.y);
    // (a river delta: g_delta, see Climate::azonal_weights)
    let dl = g_delta * f32(DELTA_CODE);
    let ra = vec4f(
        (1.0 - smoothstep(7.0, 14.0, low)) * flat * smoothstep(0.25, 0.35, cp.x) * (1.0 - dl),
        max(mire * smoothstep(0.32, 0.42, cp.x), dl * smoothstep(0.32, 0.42, cp.x) * smoothstep(0.30, 0.42, cp.y) * (1.0 - smoothstep(0.74, 0.82, cp.x))),
        mire * (1.0 - smoothstep(0.32, 0.42, cp.x)) * smoothstep(0.08, 0.14, cp.x) * (1.0 - dl),
        (1.0 - smoothstep(1.6, 3.4, alt + cp.w * 1.2)) * (1.0 - smoothstep(0.06, 0.16, slope)) * (1.0 - dl));
    let rb = vec4f(
        max((1.0 - smoothstep(1.8, 4.0, alt)) * (1.0 - smoothstep(0.04, 0.10, slope)) * smoothstep(0.74, 0.82, cp.x) * smoothstep(0.35, 0.5, cp.y), dl * smoothstep(0.74, 0.82, cp.x) * smoothstep(0.35, 0.5, cp.y)),
        (1.0 - smoothstep(2.5, 6.0, alt)) * smoothstep(0.10, 0.30, cp.w + slope * 2.0) * (1.0 - dl),
        (1.0 - smoothstep(0.14, 0.22, cp.y)) * (1.0 - smoothstep(0.004, 0.012, slope)) * smoothstep(0.05, 0.25, cp.w) * smoothstep(3.0, 8.0, alt) * (1.0 - smoothstep(160.0, 320.0, alt)),
        smoothstep(0.26, 0.40, alt * PL.bodies[b].clim.y) * (1.0 - smoothstep(0.24, 0.34, cp.x)));
    let rc = smoothstep(0.30 - g_eco_lava, 0.38 + g_eco_lava, cp.z) * (1.0 - dl);
    // (a place whose setting is above this is there everywhere)
    let always = 1.5;
    let full = vec4f(1.0);
    return Azonal(select(a0 * ra, full, a0 > vec4f(always)), select(a1 * rb, full, a1 > vec4f(always)), select(a2.x * rc, full.x, a2.x > always));
}

fn lut_cell(b: u32, cell: i32) -> BiomeSample {
    let o = (i32(b) * (BIOME_GRID * BIOME_GRID + BIOME_AZONAL) + cell) * BIOME_VEC4;
    return BiomeSample(PL.lut[o], PL.lut[o + 1], PL.lut[o + 2], PL.lut[o + 3], PL.lut[o + 4], PL.lut[o + 5]);
}
fn biome_mix(p: BiomeSample, q: BiomeSample, t: f32) -> BiomeSample {
    return BiomeSample(mix(p.a, q.a, t), mix(p.b, q.b, t), mix(p.c, q.c, t), mix(p.d, q.d, t), mix(p.e, q.e, t), mix(p.f, q.f, t));
}

// ---- variants inside a biome (twin of Climate::variant, vary_add and the end of Climate::sample)
const VARY_VEC4: i32 = 7;

// How much of each variant of the biome rules a place: (lush, sparse, other, old).
fn vary_wave(x: f32) -> f32 {
    let u = 2.0 * fract(x * 0.15915494) - 1.0;
    return -4.0 * u * (1.0 - abs(u));
}
fn variant_weights(cp: vec4f) -> vec4f {
    let s1 = vary_wave(cp.w * 4.0 + 1.4) * vary_wave(cp.z * 7.0 + 7.07);
    let s2 = vary_wave(cp.z * 7.0 + 0.9) * vary_wave(cp.w * 3.2 + 3.0);
    let other = smoothstep(0.30, 0.50, s2);
    let lush = smoothstep(0.12, 0.32, s1) * (1.0 - other);
    let sparse = smoothstep(0.22, 0.42, -s1) * (1.0 - other);
    return vec4f(lush, sparse, other, smoothstep(0.25, 0.45, -s2));
}

// What the variants add to the ground of one table cell: a (grass cover, grass height, forest, scrub),
// b (sand, stones, bare rock, pools), w (wetness, the variation dial). No branches: they cost more here than
// the rows they would save (measured: 0.9 ms of the terrain pass at 1440p).
struct VaryAdd { a: vec4f, b: vec4f, w: vec2f };
fn vary_add(b: u32, cell: i32, vw: vec4f) -> VaryAdd {
    let o = (i32(b) * (BIOME_GRID * BIOME_GRID + BIOME_AZONAL) + cell) * VARY_VEC4;
    let side = select(0, 2, vw.y > 0.0);
    let ws = max(vw.x, vw.y);
    let last = BV.rows[o + 6];
    return VaryAdd(BV.rows[o + side] * ws + BV.rows[o + 4] * vw.z, BV.rows[o + side + 1] * ws + BV.rows[o + 5] * vw.z, vec2f(dot(last.xyz, vw.xyz), last.w));
}
fn vary_mix(p: VaryAdd, q: VaryAdd, t: f32) -> VaryAdd {
    return VaryAdd(mix(p.a, q.a, t), mix(p.b, q.b, t), mix(p.w, q.w, t));
}

// How much wider the ecotone between two climate cells is drawn (0 = as Climate::sample has it, 0.25 = over the
// whole way from cell to cell); the variants inside a biome fade out as it widens. The terrain's colour pass widens it far away, where the climate is a vertex value
// of a coarse grid: a narrow ecotone there follows the grid's lines; a wide one is a soft blend, as Earth from orbit.
var<private> g_eco: f32 = 0.0;
// (and the edge of the lava fields, which the lava noise draws sharp)
var<private> g_eco_lava: f32 = 0.0;

// The blend of biome rows at a place; cp from climate_at, alt above zero_level. Twin of Climate::sample.
fn biome_sample(b: u32, cp: vec4f, alt: f32, slope: f32) -> BiomeSample {
    let g = f32(BIOME_GRID);
    let x = clamp(cp.x * g - 0.5, 0.0, g - 1.0);
    let y = clamp(cp.y * g - 0.5, 0.0, g - 1.0);
    let x0 = min(i32(floor(x)), BIOME_GRID - 2);
    let y0 = min(i32(floor(y)), BIOME_GRID - 2);
    let fx = smoothstep(0.25 - g_eco, 0.75 + g_eco, x - f32(x0));
    let fy = smoothstep(0.25 - g_eco, 0.75 + g_eco, y - f32(y0));
    let c = y0 * BIOME_GRID + x0;
    // (most places lie in the heart of one cell: its neighbours are read only where they count)
    let near = c + select(0, 1, fx >= 1.0) + select(0, BIOME_GRID, fy >= 1.0);
    let mix_x = fx > 0.0 && fx < 1.0;
    var v = lut_cell(b, near);
    if (mix_x) { v = biome_mix(v, lut_cell(b, near + 1), fx); }
    if (fy > 0.0 && fy < 1.0) {
        var u = lut_cell(b, near + BIOME_GRID);
        if (mix_x) { u = biome_mix(u, lut_cell(b, near + BIOME_GRID + 1), fx); }
        v = biome_mix(v, u, fy);
    }
    // the variants of the biome here: of the nearest cell alone, fading out where the nearest cell changes
    let vw = variant_weights(cp);
    let varied = vw.x + vw.y + vw.z + vw.w > 0.0;
    var add = VaryAdd(vec4f(0.0), vec4f(0.0), vec2f(0.0));
    if (varied) {
        let m = smoothstep(0.0, 0.25, abs(fx - 0.5)) * smoothstep(0.0, 0.25, abs(fy - 0.5));
        let q = vary_add(b, c + select(0, 1, fx > 0.5) + select(0, BIOME_GRID, fy > 0.5), vw);
        add = VaryAdd(q.a * m, q.b * m, q.w * m);
    }
    // inside one biome the forest still follows the temperature: more conifers towards the cold
    v.d.y = clamp(v.d.y + clamp((0.36 - cp.x) * 1.5, -0.15, 0.6), 0.0, 1.0);
    let w = azonal_weights(b, cp, alt, slope);
    // (one bit for each place that counts here; mostly none does)
    let on = vec4u(w.a > vec4f(0.0)) * vec4u(1u, 2u, 4u, 8u) + vec4u(w.b > vec4f(0.0)) * vec4u(16u, 32u, 64u, 128u);
    var left = on.x + on.y + on.z + on.w + select(0u, 256u, w.c > 0.0);
    while (left != 0u) {
        let k = i32(firstTrailingBit(left));
        left &= left - 1u;
        let wk = select(select(w.b, w.a, k < 4)[k & 3], w.c, k == 8);
        v = biome_mix(v, lut_cell(b, BIOME_GRID * BIOME_GRID + k), wk);
        if (varied) {
            let q = vary_add(b, BIOME_GRID * BIOME_GRID + k, vw);
            add = vary_mix(add, q, wk);
        }
    }
    if (varied) {
        // (they fade out where the ecotone is widened: regions of a km are far below what the coarse grid there can
        // draw, and sampled at its vertices they come out as a mosaic of its cells)
        let vf = 1.0 - 4.0 * g_eco;
        add = VaryAdd(add.a * vf, add.b * vf, add.w * vf);
        v.a.w = clamp(v.a.w + add.a.x, 0.0, 1.0);
        v.c.w = clamp(v.c.w + add.a.y, 0.1, 2.0);
        v.d.x = clamp(v.d.x + add.a.z, 0.0, 1.0);
        v.f.w = clamp(v.f.w + add.a.w, 0.0, 1.0);
        v.b.w = clamp(v.b.w + add.b.x, 0.0, 1.0);
        v.e.x = clamp(v.e.x + add.b.y, 0.0, 1.0);
        v.e.y = clamp(v.e.y + add.b.z, 0.0, 1.0);
        v.e.z = clamp(v.e.z + add.b.w, 0.0, 1.0);
        v.d.w = clamp(v.d.w + add.w.x, 0.0, 1.0);
        // colour, so that the regions read from the air (see Climate::sample)
        let t = vec4f(vw.xyz, vw.w * v.d.x) * add.w.y;
        let grass = vec3f(1.0) + t.x * vec3f(-0.24, -0.10, -0.28) + t.y * vec3f(0.16, 0.07, -0.12) + t.z * vec3f(0.06, 0.05, -0.08) + t.w * vec3f(-0.28, -0.20, -0.28);
        v.a = vec4f(v.a.rgb * grass, v.a.w);
        v.f = vec4f(v.f.rgb * (1.0 - 0.18 * t.x + 0.14 * t.y - 0.15 * t.w), v.f.w);
        v.b = vec4f(v.b.rgb * ((1.0 + 0.10 * t.y - 0.08 * t.x) * (1.0 - 0.45 * max(add.b.y, 0.0))), v.b.w);
    }
    // a rocky coast is rock on its slopes and its rim: the level land behind is coastal turf (see Climate::sample)
    let turf = w.b.y * (1.0 - smoothstep(0.004, 0.020, slope)) * smoothstep(0.8, 2.0, alt);
    if (turf > 0.0) {
        v.a = mix(v.a, vec4f(0.98, 1.0, 0.72, 0.88), turf);
        v.b = vec4f(mix(v.b.rgb, vec3f(0.17, 0.135, 0.09), turf), v.b.w);
        v.c.w = mix(v.c.w, 0.7, turf);
        v.e.x *= 1.0 - 0.92 * turf;
        v.e.y *= 1.0 - turf;
    }
    // a river delta's ground is wet mud, bare where neither reeds nor mangroves stand (see Climate::sample)
    if (DELTA_CODE && g_delta > 0.0) {
        let mud = g_delta * (1.0 - max(w.a.y, w.b.x));
        v.a.w *= 1.0 - mud;
        v.d.x *= 1.0 - mud;
        v.f.w *= 1.0 - mud;
        v.e.x *= 1.0 - g_delta;
        v.e.y *= 1.0 - g_delta;
        v.e.z = mix(v.e.z, 0.12 + 0.3 * mud, g_delta);
        v.d.w = max(v.d.w, g_delta);
        v.b = vec4f(mix(v.b.rgb, vec3f(0.085, 0.072, 0.055), 0.8 * g_delta), v.b.w * (1.0 - g_delta));
    }
    return v;
}

// How far this place is lawn and garden instead of wild land: where the ground was cleared (see `drained`), but not
// in deserts and on sand, where a town stands on the bare ground. (Water is drained from bare mud and sand as well.)
fn lawn(b: u32, p: WPos, s: BiomeSample) -> vec2f {
    let green = (1.0 - smoothstep(0.3, 0.6, s.e.w)) * (1.0 - smoothstep(0.3, 0.6, s.b.w));
    if (green <= 0.0 && s.e.z <= 0.0) { return vec2f(0.0); }
    return vec2f(select(green, 1.0, s.e.z > 0.0), green) * drained(b, p);
}
// Wet ground that became lawn (k from `lawn`) grows an ordinary sward: the pools and the bare mud of a marsh, bog or
// flood plain are gone, and so are the straw of its sedge and its heather.
fn lawn_ground(s: BiomeSample, k: vec2f) -> BiomeSample {
    var v = s;
    let was_wet = k.y * smoothstep(0.0, 0.06, s.e.z);
    v.a = vec4f(mix(v.a.rgb, vec3f(0.86, 1.04, 0.62), 0.85 * was_wet), mix(v.a.w, max(v.a.w, 0.97), was_wet));
    v.c.w = mix(v.c.w, min(v.c.w, 0.8), was_wet);
    v.d.w *= 1.0 - 0.8 * was_wet;
    v.e.z *= 1.0 - k.x;
    v.f.w *= 1.0 - was_wet;
    return v;
}

// The biome at a point, or a neutral sample (a.w < 0 marks "no biomes on this body").
fn biome_none() -> BiomeSample { return BiomeSample(vec4f(1.0, 1.0, 1.0, -1.0), vec4f(0.0), vec4f(1.0), vec4f(-1.0, -1.0, 0.0, 0.0), vec4f(0.0), vec4f(0.0)); }
fn biome_here(b: u32, p: WPos, up: vec3f, h: f32, slope: f32) -> BiomeSample {
    if (!biome_mode(b)) { return biome_none(); }
    return biome_sample(b, climate_at(b, p, up, h), max(h - zero_level(b), 0.0), slope);
}

// Forest density in [0,1]; slope = 1 - dot(normal, up). `up` is in body space.
fn forest_density(b: u32, p: WPos, up: vec3f, h: f32, slope: f32) -> f32 {
    return forest_density_f(b, p, up, h, slope, biome_here(b, p, up, h, slope).d.x);
}

// The two noise fields of the last forest_density_f call, as they came out (-1..1): where the woods
// stand (1.7 km on the default planet, four octaves) and where their clearings lie (170 m, three).
// The terrain hands them to its pixels, which colour far ground and far canopy by them: slow fields
// like these cost the vertex shader nothing more here, and cost a great deal anywhere else.
var<private> g_forest_fields: vec2f = vec2f(0.0);
// how far the clearings' field moves the edge of the woods (procgen.rs has the same number)
const WOOD_FRAY: f32 = 0.26;

// The same with the biome's tree cover already known (below 0: this body has no biomes).
fn forest_density_f(b: u32, p: WPos, up: vec3f, h: f32, slope: f32, bf: f32) -> f32 {
    if ((body_flags(b) & 2u) == 0u) { return 0.0; }
    let kn = PL.bodies[b].layers.z;
    let bi = PL.bodies[b].biome0;
    let nr = fbm3(p, i32(kn & 0xffffu), kn >> 16u, 4u, body_seed(b) ^ 0x77u);
    // natural clearings and glades inside the forest; the same field frays the edge of the woods, which would else be
    // a smooth curve, as if cut out with scissors
    let cl = fbm3(p, 3, 9u, 3u, body_seed(b) ^ 0x79u);
    let n = nr * 0.5 + 0.5 - cl * WOOD_FRAY;
    var d = smoothstep(bi.x, bi.y, n);
    var glades = 1.0;
    if (bf >= 0.0) {
        // the biome moves the thresholds: 0.5 is the woods-and-clearings default, 1 closed forest, 0 none
        // (closed forest has no glades: they fill in as the biome's tree cover goes from 0.7 to 0.95)
        glades = 1.0 - smoothstep(0.7, 0.95, bf);
        let sh = (0.5 - bf) * 0.8;
        d = smoothstep(bi.x + sh, bi.y + sh, n) * smoothstep(0.0, 0.12, bf);
    }
    d *= 1.0 - smoothstep(bi.z, bi.w, climate_height(b, h, up));
    // (g_wl: the water level at the terrain point this height came from, see "rivers")
    d *= smoothstep(g_wl + 1.5, g_wl + 5.0, h);
    d *= 1.0 - smoothstep(0.45, 0.75, slope);
    g_forest_fields = vec2f(nr, cl);
    d *= 1.0 - smoothstep(0.60, 0.72, cl * 0.5 + 0.5) * glades;
    return d * vegetation_mask(b, p);
}

fn conifer_factor(b: u32, p: WPos, up: vec3f, h: f32) -> f32 {
    return conifer_factor_f(b, p, up, h, biome_here(b, p, up, h, 0.0).d.y);
}

fn conifer_factor_f(b: u32, p: WPos, up: vec3f, h: f32, bc: f32) -> f32 {
    let kn = PL.bodies[b].layers.w;
    let bi = PL.bodies[b].biome1;
    let n = fbm3(p, i32(kn & 0xffffu), kn >> 16u, 3u, body_seed(b) ^ 0x88u);
    if (bc >= 0.0) { return clamp(bc + n * 0.3, 0.0, 1.0); }
    return clamp(smoothstep(bi.x, bi.y, climate_height(b, h, up)) + n * 0.6, 0.0, 1.0);
}

// ----------------------------------------------------------------- cube sphere

fn face_n(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0));
    return t[f];
}
fn face_u(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(0.0, 0.0, -1.0), vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0));
    return t[f];
}
fn face_v(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(0.0, 1.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, -1.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 1.0, 0.0));
    return t[f];
}

struct SpherePoint {
    off: vec3f,   // offset from the reference point on the unit sphere (body space), computed without cancellation
    dir: vec3f,   // unit direction from the body centre
};

// The point at face coordinates uv0 + duv, relative to the point at uv0.
// Faces use a tangent warp (cube point = N + tan(u pi/4) U + tan(v pi/4) V),
// which keeps cells nearly uniform; all differences are formed analytically
// so a 1 m grid stays exact on a planet of any size.
fn sphere_point(uv0: vec2f, face: u32, duv: vec2f) -> SpherePoint {
    let q = 0.78539816;
    let n = face_n(face);
    let u = face_u(face);
    let v = face_v(face);
    let t0 = tan(uv0 * q);
    let c0 = n + u * t0.x + v * t0.y;
    // (the sine of a small angle by its series: a graphics card's own is good to some 1e-7 whatever the angle, half a
    // percent of a small node's, and its edges fell short of its neighbours' by several centimetres)
    let a = duv * q;
    let a2 = a * a;
    let sa = select(sin(a), a * (1.0 - a2 / 6.0 * (1.0 - a2 / 20.0)), abs(a) < vec2f(0.1));
    let dt = sa / (cos((uv0 + duv) * q) * cos(uv0 * q));
    let d = u * dt.x + v * dt.y;
    let l0sq = dot(c0, c0);
    let l0 = sqrt(l0sq);
    let e = (2.0 * dot(c0, d) + dot(d, d)) / l0sq;
    let s = sqrt(1.0 + e);
    let delta = (d - c0 * (e / (1.0 + s))) / (l0 * s);
    return SpherePoint(delta, normalize(c0 / l0 + delta));
}

struct GridPoint {
    off: vec3f,   // metres from the node centre on the datum sphere (body space)
    dir: vec3f,   // up, body space
    wp: WPos,     // position on the datum sphere, body space
};

// Vertex g (0..32 on each axis) of a node's shared grid.
fn node_grid(node: Node, g: vec2f) -> GridPoint {
    let b = (node.info >> 4u) & 7u;
    let sp = sphere_point(node.uv0, node.info & 7u, (g.yx / 16.0 - 1.0) * node.half);
    let off = sp.off * PL.bodies[b].center.w;
    return GridPoint(off, sp.dir, wpos_add(WPos(node.pos_i, node.pos_f), off));
}
