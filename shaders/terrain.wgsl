// CDLOD terrain on a cube-sphere: one shared grid mesh, instanced per quadtree
// node of a planet face. Heights are evaluated procedurally per vertex (no
// heightmap) from the body's terrain recipe, and far forests are rendered as
// a raised, crown-textured canopy layer.

struct PassU { view_proj: mat4x4f, params: vec4u };

@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> nodes: array<Node>;
@group(2) @binding(1) var<storage, read> shape_bake: array<vec4f>;  // see "shape multipliers, baked" in planet.wgsl

// The node's baked shape_cf (see "shape multipliers, baked" in planet.wgsl) between four grid points `st` apart, starting at i.
fn shape_bil(base: u32, i: vec2u, st: u32, f: vec2f) -> vec4f {
    let a = base + i.y * SHAPE_ROW + i.x;
    let dy = st * SHAPE_ROW;
    return mix(mix(shape_bake[a], shape_bake[a + st], f.x), mix(shape_bake[a + dy], shape_bake[a + dy + st], f.x), f.y);
}

// The multipliers at grid position g (0..32) of a node. k is the vertex's CDLOD morph: at 1 the grid
// points are read as the next coarser node has them (every second one), so that the two meet without a
// step along their shared edge, and a node that splits starts where its parent was.
fn shape_q_node(b: u32, slot: u32, g: vec2f, k: f32) -> ShapeQ {
    let base = slot * SHAPE_TEXELS;
    let t = clamp(g * 0.5, vec2f(0.0), vec2f(16.0));
    let i = min(vec2u(t), vec2u(15u));
    var cf = shape_bil(base, i, 1u, t - vec2f(i));
    if (k > 0.0) {
        let j = min(vec2u(t * 0.5), vec2u(7u)) * 2u;
        cf = mix(cf, shape_bil(base, j, 2u, (t - vec2f(j)) * 0.5), k);
    }
    return shape_q(b, cf.xyz);
}

// (vegetation) The gullies (gully in planet.wgsl) are baked per node, order by order, on the node's own 33 x 33 grid
// (gully_bake.wgsl; the renderer hands out the places, see Renderer::gully_slots), so the vertex reads them instead of
// working out four stripe noises. gully_data holds first each drawn node's place (the terrain's nodes, then the
// shadows', four to an entry, GULLY_NO_SLOT for a node too far off to show any), then the places' texels: the four
// orders' heights (two f32, two f16) and their beds (8 bits each).
@group(2) @binding(2) var<storage, read> gully_data: array<vec4u>;
const GULLY_ROW: u32 = 33u;
const GULLY_TEXELS: u32 = 1089u;
const GULLY_TEXELS_AT: u32 = 4096u;
const GULLY_NO_SLOT: u32 = 0xffffffffu;
var<private> g_gslot: u32 = 0xffffffffu;
// (the gullies at the vertex, as gully_at gives them: height, then its slope per metre along the ground)
var<private> g_gully_at: vec4f = vec4f(0.0);
// (what terrain_height3 added for the gullies at the vertex and its two neighbours, and how much steeper they made
// the ground there: the ground's material does not see that, see VOut::slow)
var<private> g_gully_d3: vec3f = vec3f(0.0);
var<private> g_gully_ds: f32 = 0.0;
fn gully_slot(ni: u32, shadow: bool) -> u32 {
    let i = ni + select(0u, 8192u, shadow);
    return gully_data[i >> 2u][i & 3u];
}
// (one texel: the orders faded as the vertex draws them, summed; and the bed share)
fn gully_texel(a: u32, fade: vec4f) -> vec2f {
    let t = gully_data[GULLY_TEXELS_AT + a];
    let h = vec4f(bitcast<f32>(t.x), bitcast<f32>(t.y), unpack2x16float(t.z));
    let bd = unpack4x8unorm(t.w) * fade;
    return vec2f(dot(h, fade), max(max(bd.x, bd.y), max(bd.z, bd.w)));
}
// The baked gullies at grid position g of the node (between its points), with their slope per metre in body space;
// sets g_gbed. gp: the grid point at g.
fn gully_at(node: Node, gp: GridPoint, g: vec2f) -> vec4f {
    g_gbed = 0.0;
    // (the 16 m order is left out within 55 m of the camera, and in full from 80 m: grass hides it at eye height, and
    // steep rills underfoot cost the walk most. The CPU leaves it out everywhere, so the walker stands on what is
    // drawn; see Body::height_layers_raw)
    var fade = gully_fade();
    fade.w *= smoothstep(55.0, 80.0, g_lmin * 128.0);
    if (g_gslot == GULLY_NO_SLOT || all(fade <= vec4f(0.0))) {
        return vec4f(0.0);
    }
    let i = min(vec2u(clamp(g, vec2f(0.0), vec2f(32.0))), vec2u(31u));
    // (the overlap strip at a node's edge reaches 0.04 of a cell past its grid)
    let f = g - vec2f(i);
    let a = g_gslot * GULLY_TEXELS + i.y * GULLY_ROW + i.x;
    let c00 = gully_texel(a, fade);
    let c10 = gully_texel(a + 1u, fade);
    let c01 = gully_texel(a + GULLY_ROW, fade);
    let c11 = gully_texel(a + GULLY_ROW + 1u, fade);
    let h = mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
    g_gbed = h.y;
    // the slope: per grid step along the node's two axes, then per metre along the ground (G.e1 = dx, G.e2 = dy)
    let dx = mix(c10.x - c00.x, c11.x - c01.x, f.y);
    let dy = mix(c01.x - c00.x, c11.x - c10.x, f.x);
    let e1 = node_grid(node, g + vec2f(1.0, 0.0)).off - gp.off;
    let e2 = node_grid(node, g + vec2f(0.0, 1.0)).off - gp.off;
    let m11 = dot(e1, e1);
    let m12 = dot(e1, e2);
    let m22 = dot(e2, e2);
    let det = max(m11 * m22 - m12 * m12, 1e-12);
    return vec4f(h.x, ((dx * m22 - dy * m12) * e1 + (dy * m11 - dx * m12) * e2) / det);
}

// The height of a node's vertex from the recipe's sums there.
fn node_height(b: u32, slot: u32, s: LayerSums, g: vec2f, k: f32, p: WPos) -> f32 {
    var h = s.h;
    if (shape_on(b)) {
        let q = shape_q_node(b, slot, g, k);
        shape_wl(b, q);
        h = shape_extra(b, p, q, s.hr - s.h, shape_apply(b, s, q));
    }
    return stamp_height(b, p, h);
}

const GRID: u32 = 32u;
// Largest terrain facet of the low-poly art style, metres.
const LOWPOLY_FACET_M: f32 = 6.0;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) up: vec3f,                      // local up, render frame
    @location(3) canopy: f32,
    @location(4) density: f32,
    @location(5) height: f32,                    // metres above the datum radius
    @location(6) @interpolate(flat) body: u32,
    @location(7) conif: f32,
    @location(8) clim: vec4f,                    // climate at the vertex (bodies with biomes): temperature, moisture, lava, local
    @location(9) @interpolate(flat) lp: vec4f,   // low-poly art style: the facet's colour, w = 1 + tree cover (0 = not used)
    @location(10) slow: vec3f,                   // xy: the fields that place woods (km) and clearings (170 m), -1..1: the far field's drifts; z: (vegetation) how much the gullies steepen the ground (g_gully_ds)
    @location(12) mesa: vec4f,                   // x: canyon country here, 0..1 (g_mesa in planet.wgsl): its rock is sandstone; y: alpine range here (g_alp); z: on a canyon wall (g_wall); w: how far down in a canyon (g_cany)
    @location(11) wl: f32,                       // the water level here: the sea, or the river that runs here (g_wl in planet.wgsl)
    @location(13) glac: vec4f,                   // glaciers: glacier_field in planet.wgsl (w = 0: none here)
    @location(14) de: vec4f,                     // x: how much of a river delta's fan this is, 0..1 (g_delta in planet.wgsl); yz: (ground agent) an erg here and how much of a dune (g_erg), or with y below 0 karst: -its share and how warm (g_karst); w: how much of a gully's bed (g_gbed)
};

// The low-poly art style's ground is compiled into a second set of terrain pipelines (the renderer
// switches this constant on for them), so that the photoreal shader does not carry a line of it.
const LOWPOLY_CODE: bool = false;

// Low-poly art style: the one flat colour of a ground facet, from what the vertex knows of its
// biome, slope, height and tree cover. No texture, no detail: the facets and their colours are the look.
// ------------------------------------------------------------------ rock types
// The bedrock of a region, from the seed, over tens of kilometres: (granite, limestone, sandstone,
// basalt), summing to 1, with a few kilometres of mixed ground between regions. `p` is the point
// on the datum sphere (so a cliff is one rock from foot to top). Twin of BodyData::rock_kind.
fn rock_kind(b: u32, p: WPos) -> vec4f {
    let s = body_seed(b);
    let u = vnoise3(p, 1, 15u, s ^ 0x51u).x + 0.35 * vnoise3(p, 1, 13u, s ^ 0x52u).x;
    let v = vnoise3(p, 1, 15u, s ^ 0x53u).x + 0.35 * vnoise3(p, 1, 13u, s ^ 0x54u).x;
    let gx = smoothstep(-0.05, 0.05, u);
    let gy = smoothstep(-0.05, 0.05, v);
    return vec4f((1.0 - gx) * (1.0 - gy), gx * (1.0 - gy), (1.0 - gx) * gy, gx * gy);
}
// What each rock does to the grey rock texture's colour. `red`: sandstone from buff (0) to red (1).
const ROCK_GRANITE: vec3f = vec3f(1.20, 1.12, 1.12);
const ROCK_LIME: vec3f = vec3f(1.42, 1.37, 1.22);
const ROCK_SAND_BUFF: vec3f = vec3f(1.42, 1.02, 0.62);
const ROCK_SAND_RED: vec3f = vec3f(1.22, 0.56, 0.34);
const ROCK_BASALT: vec3f = vec3f(0.17, 0.18, 0.21);
fn rock_tint(w: vec4f, red: f32) -> vec3f {
    return ROCK_GRANITE * w.x + ROCK_LIME * w.y + mix(ROCK_SAND_BUFF, ROCK_SAND_RED, red) * w.z + ROCK_BASALT * w.w;
}
// one band of a banded rock: a value 0..1 per bed, blended over the bedding planes
fn bed_tone(t: f32, seed: u32) -> f32 {
    let k = i32(floor(t));
    return mix(hashf(k, 5, seed), hashf(k + 1, 5, seed), smoothstep(0.35, 0.65, t - floor(t)));
}

fn lowpoly_ground(b: u32, bs_in: BiomeSample, slope: f32, h: f32, dens: f32, conif: f32, canopy: f32, rk: vec3f) -> vec3f {
    let flags = body_flags(b);
    let wl = g_wl;
    let wet_world = (flags & 1u) != 0u;
    var bs = bs_in;
    var snow = smoothstep(0.35, 0.65, bs.d.z);
    if (!biome_mode(b)) {
        // one biome everywhere: temperate grass over brown soil, snow above the body's snow line
        bs = BiomeSample(vec4f(1.0), vec4f(0.19, 0.14, 0.09, 0.0), vec4f(1.0), vec4f(0.0), vec4f(0.0), vec4f(0.0));
        let sl = PL.bodies[b].biome1.zw;
        snow = smoothstep(sl.x, sl.y, h);
    }
    // Grass as the photoreal ground averages out: green where the biome's turf is green, straw where
    // its tint is warm (savanna, steppe, tundra sedge) or the air is dry, thin over the bare ground
    // where the cover is thin.
    let gt = bs.a.rgb;
    let dryk = max(smoothstep(0.05, 0.45, bs.e.w), clamp((gt.r / max(gt.g, 0.05) - 1.0) * 2.2, 0.0, 1.0));
    let straw = vec3f(0.250, 0.195, 0.080) * gt / max(gt.g, 0.05);
    var grass = mix(vec3f(0.085, 0.165, 0.040) * gt, straw, dryk);
    if (g_sea.y + g_sea.z > 0.0) { grass = season_grass(grass, 0.5, g_sea); }
    var col = mix(bs.b.rgb, grass, smoothstep(0.10, 0.75, bs.a.w) * mix(1.0, 0.8, dryk));
    col = mix(col, bs.f.rgb * 1.6, bs.f.w * 0.6);
    var floor_c = mix(vec3f(0.070, 0.105, 0.035), vec3f(0.085, 0.060, 0.035), conif) * mix(bs.a.rgb, vec3f(1.0), 0.5);
    // (under dry woods the floor is litter and dust, not moss)
    floor_c = mix(floor_c, mix(bs.b.rgb, straw, 0.35) * 0.8, dryk);
    col = mix(col, floor_c, smoothstep(0.24, 0.62, dens));
    if ((flags & 2u) == 0u) {
        // a barren body: its own two surface colours, the second on slopes
        col = mix(PL.bodies[b].tint_a.rgb, PL.bodies[b].tint_b.rgb, smoothstep(0.08, 0.30, slope));
        return col;
    }
    if (wet_world) {
        col = mix(col, vec3f(0.40, 0.34, 0.22), 1.0 - smoothstep(wl + 0.3, wl + 2.2, h));
        col = mix(col, vec3f(0.17, 0.17, 0.12), 1.0 - smoothstep(wl - 3.0, wl - 0.5, h));
    }
    let rock = vec3f(0.235, 0.228, 0.212) * bs.c.rgb * rk;
    col = mix(col, rock, max(smoothstep(0.24, 0.30, slope), step(0.6, bs.e.y)));
    col = mix(col, vec3f(0.80, 0.82, 0.86), snow * (1.0 - smoothstep(0.35, 0.60, slope)));
    var broadleaf = vec3f(0.070, 0.160, 0.036);
    if (g_sea.x != 1.0) { broadleaf = season_wood(broadleaf, 0.5, 0.0); }
    col = mix(col, mix(broadleaf, vec3f(0.035, 0.090, 0.042), conif), clamp(canopy * 1.4, 0.0, 1.0));
    return col;
}

// Seasons on the far woods (the canopy layer and the wooded ground beyond the tree models): what
// veg.wgsl does to each broadleaf crown, for a crown seen as a dot. `c` = its summer colour, `r` = the
// crown's own 0..1, `stand` = the stand's -0.5..0.5 (a stand shares part of its calendar). Conifers are
// not passed through here. Not called in summer (g_sea.x == 1). (g_sea: the season of the place, season_set)
fn season_wood(c: vec3f, r: f32, stand: f32) -> vec3f {
    let sw = g_sea.x;
    let off = (r - 0.5) * 0.5 + stand * 0.14;
    let tl = select(sw, sw + 4.0, sw < 1.0) + off * 0.6;
    var o = c;
    var shed = 0.0;
    if (sw < 1.0 || tl > 3.5) {
        // late winter to early summer: bare, then the thin yellow-green of new leaves
        shed = 1.0 - smoothstep(3.45, 4.15, tl);
        o = mix(c, c * vec3f(1.50, 1.46, 0.72), (1.0 - smoothstep(4.2, 4.95, tl)) * 0.9);
    } else {
        // summer to winter: dull yellow, the crown's own autumn colour, brown, bare
        // (yellow species turn before russet ones, and each tree differs more: veg.wgsl's turning time)
        let h = 0.08 + 0.55 * fract(r * 5.31 + 0.2);
        let u = (sw + clamp(off * 1.3 + (0.45 - h) * 0.27, -0.45, 0.35) - 1.5) / 0.6;
        let p = clamp(select(u, 1.0 + (u - 1.0) * 0.667, u > 1.0), 0.0, 2.2);
        let l = clamp(dot(c, vec3f(0.25, 0.60, 0.15)) / 0.066, 0.45, 1.6);
        var peak = mix(vec3f(0.235, 0.165, 0.024), vec3f(0.220, 0.104, 0.024), smoothstep(0.0, 0.4, h));
        peak = mix(peak, vec3f(0.160, 0.046, 0.022), smoothstep(0.4, 0.72, h));
        var a = mix(vec3f(0.150, 0.140, 0.030), peak, smoothstep(0.40, 1.0, p));
        a = mix(a, vec3f(0.082, 0.052, 0.028), smoothstep(1.25, 2.0, p));
        o = mix(c, a * l, smoothstep(0.0, 0.62, p));
        shed = smoothstep(1.95, 2.85, sw + max(off, -0.25) * 0.6);
    }
    // a bare wood from far off: grey-brown twigs and the floor between them
    // (a haze of twigs, (0.100, 0.086, 0.074) over a sixth of the view, with the litter showing through)
    return mix(o, mix(vec3f(0.080, 0.066, 0.048), vec3f(0.100, 0.086, 0.074), 0.17) * (0.8 + 0.4 * r), shed);
}

fn canopy_fade(dist: f32) -> f32 {
    return smoothstep(G.lod.w * 0.8, G.lod.w * 0.97, dist);
}

// The nearest crown of the far canopy (cellular3 with the second distance and the offset): d1, d2 in cells,
// id 0..1, off = from the crown's centre to the point, in cells (body axes).
struct CanopyCell { d1: f32, d2: f32, id: f32, off: vec3f };
fn canopy_cell(p: WPos, k: i32, n: u32, s: u32) -> CanopyCell {
    let l = lattice(p, k, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var o = CanopyCell(9.0, 9.0, 0.0, vec3f(0.0));
    for (var q = 0; q < 8; q++) {
        let off = base + vec3i(q & 1, (q >> 1) & 1, (q >> 2) & 1);
        let h = hash3(l.c + off, s);
        let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15;
        let v = l.f - (vec3f(off) + jit);
        let d = length(v);
        if (d < o.d1) { o.d2 = o.d1; o.d1 = d; o.id = f32(h >> 24u) / 255.0; o.off = v; } else if (d < o.d2) { o.d2 = d; }
    }
    return o;
}

// ---------------------------------------------------------------- three heights at once
// A vertex needs the terrain height at its own position and at two points one cell away
// (for the normal). Evaluating the recipe three times repeats most of the work: every noise
// octave whose lattice is much coarser than a cell finds all three points in the same lattice
// cell, with the same eight corner values. terrain_height3 walks the recipe once for the
// three points and hashes each octave's corners once when they share a cell (and separately
// when they do not), so the results are the same as three calls of terrain_height.
// Keep in step with terrain_height in planet.wgsl and BodyData::height in src/procgen.rs.

fn octave_lattice(p: WPos, k: i32, n: u32, o: u32) -> Lattice {
    var ko = k;
    var no = 0u;
    if (n >= o) { no = n - o; } else { ko = k << (o - n); }
    let unit = (1i << no) >> 4u;
    let shift = vec3i(unit * i32((o * 6u) & 15u), unit * i32((o * 11u) & 15u), unit * i32((o * 13u) & 15u));
    return lattice(p, ko, no, shift);
}

struct Oct3 { p: vec4f, q: vec4f, r: vec4f };

fn noise_octave3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, o: u32, s: u32) -> Oct3 {
    let l0 = octave_lattice(p0, k, n, o);
    let l1 = octave_lattice(p1, k, n, o);
    let l2 = octave_lattice(p2, k, n, o);
    let c0 = noise_corners(l0.c, s + o);
    var c1 = c0;
    var c2 = c0;
    if (any(l1.c != l0.c)) { c1 = noise_corners(l1.c, s + o); }
    if (any(l2.c != l0.c)) { c2 = noise_corners(l2.c, s + o); }
    return Oct3(noise_at(c0, l0.f), noise_at(c1, l1.f), noise_at(c2, l2.f));
}

fn fbm3_3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, octaves: u32, s: u32, ridged: bool) -> vec3f {
    var a = vec3f(0.0);
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let t = noise_octave3(p0, p1, p2, k, n, o, s);
        var v = vec3f(t.p.x, t.q.x, t.r.x);
        if (ridged) { v = 1.0 - 2.0 * abs(v); }
        a += b * w * v;
        b *= 0.5;
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

// rugged_region (planet.wgsl) on the shared-corner path: the same numbers.
fn rugged_region3(p: WPos, s: u32) -> f32 {
    let l0 = lattice(p, 1, 16u, vec3i(0));
    return 0.34 - 2.4 * abs(noise_at(noise_corners(l0.c, s ^ RUGGED_SEED), l0.f).x);
}

// alpine3 (planet.wgsl) at three points: the lattice corners are shared where the points share a cell.
fn alpine3_3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, octaves: u32, s: u32) -> vec3f {
    let wl = exp2(f32(n)) / f32(k);
    // (octave 0 of a noise is the noise itself)
    let wv = noise_octave3(p0, p1, p2, k, n + 1u, 0u, s ^ 0xa1e5u);
    let q0 = wpos_add(p0, wv.p.yzw * (wl * 0.30));
    let q1 = wpos_add(p1, wv.q.yzw * (wl * 0.30));
    let q2 = wpos_add(p2, wv.r.yzw * (wl * 0.30));
    var a = vec3f(0.0);
    var b = 0.5;
    var wgt = vec3f(1.0);
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let t = noise_octave3(q0, q1, q2, k, n, o, s);
        var r = 1.0 - min(abs(vec3f(t.p.x, t.q.x, t.r.x)), vec3f(1.0));
        r = r * r * wgt;
        wgt = clamp(r * 2.0, vec3f(0.0), vec3f(1.0));
        a += b * w * r;
        b *= 0.5;
    }
    return a * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

// crag3 (planet.wgsl) at three points.
fn crag3_3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, s: u32) -> vec3f {
    let w0 = octave_weight(k, n, 2u);
    if (w0 <= 0.0) { return vec3f(0.0); }
    let mv = noise_octave3(p0, p1, p2, 1, 10u, 0u, s ^ 0xc4abu);
    let m = smoothstep(vec3f(-0.15), vec3f(0.35), vec3f(mv.p.x, mv.q.x, mv.r.x));
    if (!any(m > vec3f(0.0))) { return vec3f(0.0); }
    let a0 = noise_octave3(p0, p1, p2, k, n, 0u, s);
    let a1 = noise_octave3(p0, p1, p2, k, n, 1u, s);
    let a2 = noise_octave3(p0, p1, p2, k, n, 2u, s);
    let b = vec3f(a0.p.x, a0.q.x, a0.r.x) + 0.45 * vec3f(a1.p.x, a1.q.x, a1.r.x) + 0.22 * vec3f(a2.p.x, a2.q.x, a2.r.x);
    let th = 0.50 - 0.22 * m;
    let t1 = 0.72 * smoothstep(th, th + 0.07, b) + 0.28 * smoothstep(th - 0.11, th + 0.01, b);
    if (!any(t1 > vec3f(0.0))) { return vec3f(0.0); }
    let t2 = smoothstep(th + 0.24, th + 0.30, b);
    let a3 = noise_octave3(p0, p1, p2, k, n, 3u, s);
    let top = 0.10 * vec3f(a3.p.x, a3.q.x, a3.r.x) * octave_weight(k, n, 3u);
    return w0 * m * (t1 * (0.55 + top) + 0.40 * t2);
}

// crest_breakup (planet.wgsl) at three points.
fn crest_breakup3(p0: WPos, p1: WPos, p2: WPos, s: u32, mtn: vec3f, above: vec3f) -> vec3f {
    let w = smoothstep(vec3f(300.0), vec3f(1100.0), mtn) * smoothstep(vec3f(100.0), vec3f(400.0), above);
    var v = vec3f(0.0);
    for (var o = 0u; o < 4u; o++) {
        let f = crest_fade(800.0 * exp2(-f32(o)));
        if (f <= 0.0) { break; }
        let q = noise_octave3(p0, p1, p2, 1, 11u, o, s ^ CREST_SEED);
        let x = vec3f(q.p.x, q.q.x, q.r.x);
        let c = max(1.0 - 2.6 * abs(x), vec3f(0.0));
        v -= f * c * c * (1.0 - 0.25 * f32(o));
        if (o == 1u) { let t = max(x, vec3f(0.0)); v += f * 0.8 * t * t; }
    }
    return min(0.2 * mtn, vec3f(CREST_DEPTH)) * w * v;
}

fn and3(a: vec3<bool>, b: vec3<bool>) -> vec3<bool> { return vec3<bool>(a.x && b.x, a.y && b.y, a.z && b.z); }

// fbm3g (planet.wgsl) at three points.
fn fbm3g_3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, octaves: u32, s: u32) -> Oct3 {
    var a = Oct3(vec4f(0.0), vec4f(0.0), vec4f(0.0));
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        var ko = k;
        var no = 0u;
        if (n >= o) { no = n - o; } else { ko = k << (o - n); }
        let sc = f32(ko) / f32(1u << no);
        let m = b * w * vec4f(1.0, sc, sc, sc);
        let t = noise_octave3(p0, p1, p2, k, n, o, s);
        a.p += t.p * m;
        a.q += t.q * m;
        a.r += t.r * m;
        b *= 0.5;
    }
    let nm = 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
    return Oct3(a.p * nm, a.q * nm, a.r * nm);
}

fn erosion3_3(p0: WPos, p1: WPos, p2: WPos, k: i32, n: u32, octaves: u32, s: u32, up: vec3f) -> vec3f {
    var a = vec3f(0.0);
    var b = 1.0;
    var d0 = vec3f(0.0);
    var d1 = vec3f(0.0);
    var d2 = vec3f(0.0);
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let t = noise_octave3(p0, p1, p2, k, n, o, s);
        let n0 = t.p * w;
        let n1 = t.q * w;
        let n2 = t.r * w;
        d0 += n0.yzw - up * dot(n0.yzw, up);
        d1 += n1.yzw - up * dot(n1.yzw, up);
        d2 += n2.yzw - up * dot(n2.yzw, up);
        a += vec3f(b * n0.x / (1.0 + dot(d0, d0)), b * n1.x / (1.0 + dot(d1, d1)), b * n2.x / (1.0 + dot(d2, d2)));
        b *= 0.5;
    }
    return a;
}

// (terrain_height at p0, at p1, at p2), all with the same `up`; slot, g, k: where the node's baked shape
// multipliers are and where p0 is on its grid (see shape_q_node).
fn terrain_height3(b: u32, p0: WPos, p1: WPos, p2: WPos, up: vec3f, slot: u32, g: vec2f, k: f32) -> vec3f {
    // shape field sums (see terrain_layers in planet.wgsl), one component per point
    var s_mtn = vec3f(0.0);
    var s_rug = vec3f(0.0);
    var s_carve = vec3f(0.0);
    var s_mtn_r = vec3f(0.0);
    var s_rug_r = vec3f(0.0);
    var s_carve_r = vec3f(0.0);
    var s_tc = vec3f(0.0);
    var s_pm = vec3f(0.0);
    var s_pr = vec3f(0.0);
    var s_pbw = vec3f(0.0);
    var s_pbt = vec3f(0.0);
    var s_pc = vec3f(0.0);
    var h = vec3f(PL.bodies[b].cam_f.w);
    var s_hr = h;
    let sea = body_sea(b);
    let first = PL.bodies[b].layers.x;
    let count = PL.bodies[b].layers.y;
    var reg: array<vec3f, 12>;
    var rugged = -9.0;
    var rcut = vec3f(0.0);
    var crest = 0.0;
    var spur = 0.0;
    // the Earth map at the three points (layers of the earth kinds, see terrain_layers)
    var e0 = vec4f(0.0);
    var e1 = vec4f(0.0);
    var e2 = vec4f(0.0);
    var em_set = false;
    // (the river layer's relief, for the gullies: see terrain_layers in planet.wgsl)
    var gks = 0.0;
    g_wl = sea;
    g_alp = 0.0;
    g_delta = 0.0;
    var geo0: GeoAt;
    var geo1: GeoAt;
    var geo2: GeoAt;
    if (geo_on(b)) {
        geo0 = geo_at(b, p0, up, !g_river_off);
        geo1 = geo_at(b, p1, normalize(vec3f(p1.i) + p1.f), !g_river_off);
        geo2 = geo_at(b, p2, normalize(vec3f(p2.i) + p2.f), !g_river_off);
        e0 = geo0.e;
        e1 = geo1.e;
        e2 = geo2.e;
        em_set = true;
    }
    for (var i = 0u; i < count; i++) {
        let l = PL.layers[first + i];
        let noise = l.u.x & 0xffu;
        let remap = (l.u.x >> 8u) & 0xffu;
        let op = (l.u.x >> 16u) & 0xffu;
        let mask = (l.u.x >> 24u) & 0xfu;
        let lclass = l.u.x >> 28u;
        var mf = vec3f(1.0);
        if (mask > 0u) { mf = l.w.y + l.w.z * reg[mask - 1u]; }
        // a point whose mask is zero skips the layer (its register stays zero, its height unchanged)
        var live = mf != vec3f(0.0);
        if (noise >= 6u && !em_set) {
            em_set = true;
            e0 = earth_sample(up);
            e1 = earth_sample(normalize(vec3f(p1.i) + p1.f));
            e2 = earth_sample(normalize(vec3f(p2.i) + p2.f));
        }
        if (noise == 8u) {
            let d = vec3f(earth_coast(e0.x, h.x, sea, l.v.y), earth_coast(e1.x, h.y, sea, l.v.y), earth_coast(e2.x, h.z, sea, l.v.y)) * mf;
            h += d;
            s_hr += d;
            continue;
        }
        if (noise == 4u || noise == 5u) {
            // (alpine ranges and crags, see terrain_layers: off for the whole node, or by the mask, the shore and the region)
            if (g_mtn_off) { continue; }
            var bl = vec3f(1.0);
            if (l.x.y > l.x.x) { bl = smoothstep(vec3f(sea + l.x.x), vec3f(sea + l.x.y), h); }
            var jn = 0.0;
            if (noise == 4u) { jn = ALPINE_JOIN; }
            var dry = bl > vec3f(0.0);
            if (noise == 4u) { dry = h > vec3f(sea + l.x.x - 0.9 * (l.x.y - l.x.x)); }
            if (!any(and3(mf > vec3f(-jn), dry))) { continue; }
            // (the region is the same at the three points to one part in a million: asked once)
            if (rugged < -8.0) {
                if (geo_on(b)) { rugged = geo_rugged(e0.w); } else { rugged = rugged_region3(p0, body_seed(b)); }
            }
            let core = crag_region(rugged);
            if (noise == 5u) {
                mf = clamp(mf, vec3f(0.0), vec3f(1.0)) * bl * core;
                let sc = PL.bodies[b].shape0;
                if (sc.x != 0.0 && sc.w < 15.9) { mf = min(mf, vec3f(sc.w * 4.0 / max(abs(l.v.x), 0.001))); }
            } else {
                let sc = PL.bodies[b].shape0;
                let bc = belt_core(rugged);
                var jn2 = ALPINE_JOIN;
                var rc = rcut * belt_source(rugged);
                crest = belt_crest(rugged);
                if (sc.x != 0.0 && sc.w < 15.9) { jn2 = 0.0; rc = vec3f(0.0); crest = 0.0; }
                else if (l.x.y > l.x.x) { bl = smoothstep(vec3f(sea + l.x.x), vec3f(sea + l.x.y), h + 0.9 * (l.x.y - l.x.x) * bc * smoothstep(vec3f(sea - 0.2 * (l.x.y - l.x.x)), vec3f(sea), s_hr - s_mtn_r - s_rug_r - s_carve_r)); }
                spur = bc * sign(crest);
                mf = clamp(mf + jn2 * bc, vec3f(0.0), vec3f(1.0)) * bl * (alpine_region(rugged) * (0.62 + 0.38 * bc)) * (1.0 - rc);
                g_alp = mf.x;
            }
            live = mf > vec3f(0.0);
        }
        if (!any(live)) { continue; }
        if (GEO_CODE && noise == 9u) {
            // a simulated planet's rivers and lakes (see terrain_layers_raw in planet.wgsl)
            reg[i] = vec3f(0.0);
            gks = l.x.x;
            if (g_river_off) { continue; }
            let c0 = geo_cut(geo0, h.x, sea, l.x.x, l.v.x);
            let c1 = geo_cut(geo1, h.y, sea, l.x.x, l.v.x);
            let c2 = geo_cut(geo2, h.z, sea, l.x.x, l.v.x);
            let t = vec3f(c0.x, c1.x, c2.x);
            h = vec3f(c0.y, c1.y, c2.y);
            rcut = t;
            let keep = 1.0 - t;
            s_mtn *= keep;
            s_rug *= keep;
            s_carve *= keep;
            s_tc = s_tc * keep + t * h;
            let cutting = t > vec3f(0.0);
            s_pbw += select(vec3f(0.0), vec3f(l.x.w), cutting);
            s_pbt += select(vec3f(0.0), l.x.w * h, cutting);
            g_wl = c0.z;
            reg[i] = t;
            continue;
        }
        let k = i32(l.u.y);
        let n = l.u.z;
        let oct = l.u.w;
        let s = bitcast<u32>(l.x.z);
        if (op == 3u) {
            // a river (see terrain_layers in planet.wgsl); the water level kept in g_wl is that of p0
            reg[i] = vec3f(0.0);
            if (gks == 0.0) { gks = l.x.x; }
            if (g_river_off) { continue; }
            let land = s_hr - s_mtn_r - s_rug_r - s_carve_r;
            // (and a delta at the river's mouth, see delta_reach in planet.wgsl: the coast's field is 32 km across, so the
            // neighbours, a cell away, take p0's share and width; only two values stay live, registers are dear here)
            let dp0 = delta_reach(l, sea, land.x, h.x, mf.x, p0, s, 1.1).xy;
            var rv = vec3f(river_reach(l, sea, land.x, h.x, mf.x), river_reach(l, sea, land.y, h.y, mf.y), river_reach(l, sea, land.z, h.z, mf.z));
            if (DELTA_CODE && dp0.x > 0.0) { rv = max(rv, vec3f(0.44 * dp0.y + 160.0)); }
            let reach = rv > vec3f(0.0);
            if (!any(reach)) { continue; }
            let nz = fbm3g_3(p0, p1, p2, k, n, oct, s);
            let gtp = nz.p.yzw - up * dot(nz.p.yzw, up);
            let gtq = nz.q.yzw - up * dot(nz.q.yzw, up);
            let gtr = nz.r.yzw - up * dot(nz.r.yzw, up);
            let gm0 = max(vec3f(length(gtp), length(gtq), length(gtr)), vec3f(RIVER_GMIN));
            var nv = vec3f(nz.p.x, nz.q.x, nz.r.x);
            // (what the tributaries need of the river's line, kept small: the whole of it is in registers for the
            // rest of the layer, and every register costs the terrain's vertex shader)
            let sd0 = nv / gm0;
            let sel = vec3f(dot(gtp, vec3f(0.48, 0.6, 0.64)), dot(gtq, vec3f(0.48, 0.6, 0.64)), dot(gtr, vec3f(0.48, 0.6, 0.64))) / gm0;
            var side = sign(nv) * 1e9;
            let h0 = h;
            var t = vec3f(0.0);
            var twl = 0.0;
            var rise = 0.0;
            // the river itself, stage by stage (out of reach of a stage, only which side of it a point is)
            var near = and3(reach, abs(nv) <= gm0 * (3.0 * rv + 505.0));
            if (any(near)) {
                // (octave 0 of a noise is the noise itself: the three points share their lattice corners)
                let m1 = noise_octave3(p0, p1, p2, 1, 9u, 0u, s ^ 0x51edu);
                nv += gm0 * 300.0 * vec3f(m1.p.x, m1.q.x, m1.r.x);
                side = select(side, sign(nv) * 1e9, near);
                near = and3(near, abs(nv) <= gm0 * (3.0 * rv + 205.0));
                if (any(near)) {
                    let m2 = noise_octave3(p0, p1, p2, 1, 8u, 0u, s ^ 0x7a3fu);
                    nv += gm0 * 160.0 * vec3f(m2.p.x, m2.q.x, m2.r.x);
                    side = select(side, sign(nv) * 1e9, near);
                    near = and3(near, abs(nv) <= gm0 * (3.0 * rv + 45.0));
                    if (any(near)) {
                        let m3 = noise_octave3(p0, p1, p2, 1, 7u, 0u, s ^ 0x2c95u);
                        let r1 = river_bend(nz.q, m1.q, m2.q, m3.q, up);
                        let r2 = river_bend(nz.r, m1.r, m2.r, m3.r, up);
                        let r0 = river_bend(nz.p, m1.p, m2.p, m3.p, up);
                        side = select(side, vec3f(r0.x, r1.x, r2.x) * sign(nv + gm0 * 45.0 * vec3f(m3.p.x, m3.q.x, m3.r.x)), near);
                        var tgt = vec3f(0.0);
                        if (near.x) {
                            let c = river_cut(l, sea, land.x, h0.x, r0.x, m3.p.x, mf.x);
                            t.x = c.x;
                            tgt.x = c.y;
                            twl = c.x;
                            rise = c.w;
                        }
                        if (near.y) { let c = river_cut(l, sea, land.y, h0.y, r1.x, m3.q.x, mf.y); t.y = c.x; tgt.y = c.y; }
                        if (near.z) { let c = river_cut(l, sea, land.z, h0.z, r2.x, m3.r.x, mf.z); t.z = c.x; tgt.z = c.y; }
                        h = mix(h, tgt, t);
                        rcut = max(rcut, t);
                        let keep = 1.0 - t;
                        s_mtn *= keep;
                        s_rug *= keep;
                        s_carve *= keep;
                        s_tc = s_tc * keep + t * tgt;
                        let cutting = t > vec3f(0.0);
                        s_pbw += select(vec3f(0.0), vec3f(l.x.w), cutting);
                        s_pbt += select(vec3f(0.0), l.x.w * tgt, cutting);
                    }
                }
            }
            // the tributaries (river_trib in planet.wgsl); a tributary only ever cuts down, so it opens into the
            // river and does not fill it
            let xr = max(land + l.w.w - sea, vec3f(0.0));
            let upr = smoothstep(vec3f(8.0 * l.x.x), vec3f(16.0 * l.x.x), xr * xr / (xr + 4.0 * l.x.x)) * trib_near();
            var trib = and3(and3(reach, abs(sd0) <= vec3f(900.0)), upr > vec3f(0.0));
            if (TRIB_CODE && !g_trib_off && any(trib)) {
                let allow = smoothstep(vec3f(-l.v.y), vec3f(0.0), side * select(vec3f(-1.0), vec3f(1.0), sel >= vec3f(0.0))) * (1.0 - smoothstep(vec3f(550.0), vec3f(900.0), abs(sd0))) * smoothstep(vec3f(0.45), vec3f(0.60), abs(sel)) * upr;
                trib = and3(trib, allow > vec3f(0.0));
                if (any(trib)) {
                    let nt = fbm3g_3(p0, p1, p2, k, n - 1u, 1u, s ^ 0x3b1du);
                    let gt = max(vec3f(length(nt.p.yzw - up * dot(nt.p.yzw, up)), length(nt.q.yzw - up * dot(nt.q.yzw, up)), length(nt.r.yzw - up * dot(nt.r.yzw, up))), vec3f(RIVER_GMIN));
                    let dt = abs(vec3f(nt.p.x, nt.q.x, nt.r.x)) / gt * 1.8 + (1.0 - allow) * 1.2 * rv;
                    trib = and3(trib, dt <= rv);
                    if (any(trib)) {
                        var te = vec3f(0.0);
                        var tgte = vec3f(0.0);
                        if (trib.x) {
                            let c = river_cut(l, sea, land.x, h0.x, dt.x, 0.0, mf.x);
                            te.x = c.x * smoothstep(0.0, 0.5, h.x - c.y);
                            tgte.x = c.y;
                            twl = max(twl, c.x);
                            rise = c.w;
                        }
                        if (trib.y) { let c = river_cut(l, sea, land.y, h0.y, dt.y, 0.0, mf.y); te.y = c.x * smoothstep(0.0, 0.5, h.y - c.y); tgte.y = c.y; }
                        if (trib.z) { let c = river_cut(l, sea, land.z, h0.z, dt.z, 0.0, mf.z); te.z = c.x * smoothstep(0.0, 0.5, h.z - c.y); tgte.z = c.y; }
                        h = mix(h, tgte, te);
                        rcut = max(rcut, te);
                        let keep = 1.0 - te;
                        s_mtn *= keep;
                        s_rug *= keep;
                        s_carve *= keep;
                        s_tc = s_tc * keep + te * tgte;
                        let fresh = and3(te > vec3f(0.0), t <= vec3f(0.0));
                        s_pbw += select(vec3f(0.0), vec3f(l.x.w), fresh);
                        s_pbt += select(vec3f(0.0), l.x.w * tgte, fresh);
                        t = max(t, te);
                    }
                }
            }
            // the delta, over the river's own cut (delta_cut in planet.wgsl): worked out at p0 only, and the neighbours
            // pulled to the same height by the same share (the fan is all but level, and one call instead of three
            // keeps the shader small: the delta code cost even where it did not run)
            if (DELTA_CODE && dp0.x > 0.0) {
                var td = vec3f(0.0);
                var tg = h;
                let u0 = (sea + 5.0 * l.x.x - land.x) / (12.6 * l.x.x);
                if (u0 >= -0.05 && u0 <= 1.1 && mf.x > 0.0) {
                    let c = delta_cut(l, sea, h.x, side.x, sd0.x, dp0.x, dp0.y, u0, p0, s);
                    td = vec3f(c.x);
                    tg = vec3f(c.y);
                    g_delta = max(g_delta, c.x);
                }
                h = mix(h, tg, td);
                rcut = max(rcut, td);
                let keep = 1.0 - td;
                s_mtn *= keep;
                s_rug *= keep;
                s_carve *= keep;
                s_tc = s_tc * keep + td * tg;
                let fresh = and3(td > vec3f(0.0), t <= vec3f(0.0));
                s_pbw += select(vec3f(0.0), vec3f(l.x.w), fresh);
                s_pbt += select(vec3f(0.0), l.x.w * tg, fresh);
                t = max(t, td);
            }
            reg[i] = t;
            if (twl > 0.0) { g_wl = sea + rise * twl; }
            continue;
        }
        var v = vec3f(0.0);
        if (noise == 1u) { v = erosion3_3(p0, p1, p2, k, n, oct, s, up); }
        else if (noise == 2u) { v = fbm3_3(p0, p1, p2, k, n, oct, s, true); }
        else if (noise == 3u) { v = vec3f(craters3(p0, k, n, oct, s), craters3(p1, k, n, oct, s), craters3(p2, k, n, oct, s)); }
        else if (noise == 4u) { v = alpine3_3(p0, p1, p2, k, n, oct, s); v = min(v * (1.0 + 0.4 * spur + 0.7 * crest) + 0.22 * crest, vec3f(1.93)); }
        else if (noise == 5u) { v = crag3_3(p0, p1, p2, k, n, s); }
        else if (noise == 6u) { v = vec3f(e0.x, e1.x, e2.x); }
        else if (noise == 7u) { v = vec3f(e0.w, e1.w, e2.w); }
        else if (GEO_CODE && noise == 10u) { v = vec3f(geo0.open * geo_low(e0.x), geo1.open * geo_low(e1.x), geo2.open * geo_low(e2.x)); }
        else { v = fbm3_3(p0, p1, p2, k, n, oct, s, false); }
        if (remap == 1u) { v = smoothstep(vec3f(l.v.y), vec3f(l.v.z), v); }
        else if (remap == 2u) { v = max(v * 0.5 + 0.5, vec3f(0.0)); }
        else if (remap == 3u) { v = 1.0 - smoothstep(vec3f(l.v.y), vec3f(l.v.z), abs(v)); }
        if (l.v.w != 1.0) { v = pow(max(v, vec3f(0.0)), vec3f(l.v.w)); }
        if (op == 1u) {
            reg[i] = v * mf;
        } else if (op == 2u) {
            reg[i] = select(vec3f(0.0), v, live);
            var t = v * mf * l.v.x;
            if (l.x.y > l.x.x) { t *= smoothstep(vec3f(sea + l.x.x), vec3f(sea + l.x.y), h); }
            t = select(vec3f(0.0), clamp(t, vec3f(0.0), vec3f(1.0)), live);
            let reach = t / max(v, vec3f(0.000001)) * l.x.w;
            let tgt = sea + l.w.w;
            h = select(h, mix(h, vec3f(sea + l.w.w), t), live);
            let keep = 1.0 - t;
            s_mtn *= keep;
            s_rug *= keep;
            s_carve *= keep;
            s_tc = s_tc * keep + t * tgt;
            s_pbw += reach;
            s_pbt += reach * tgt;
        } else {
            reg[i] = select(vec3f(0.0), v, live);
            var dd = l.v.x * (v + l.w.x) * mf;
            if (noise == 4u) {
                dd = (max(l.v.x * (v + l.w.x), (l.w.w - 1.0) * max(s_mtn, vec3f(0.0))) - l.w.w * max(s_mtn, vec3f(0.0))) * mf;
                if (l.x.y > l.x.x) { dd = max(dd, min(sea + 0.6 * l.x.x - h, vec3f(0.0))); }
            }
            let d = select(vec3f(0.0), dd, live);
            h = select(h, h + dd, live);
            s_hr += d;
            if (lclass == 1u) {
                s_mtn += d;
                s_mtn_r += d;
                s_pm += abs(l.v.x * mf) * l.x.w;
            } else if (lclass == 2u) {
                s_rug += d;
                s_rug_r += d;
                s_pr += abs(l.v.x * mf) * l.x.w;
            } else if (lclass == 3u) {
                s_carve += d;
                s_carve_r += d;
                s_pc += abs(l.v.x * mf) * l.x.w;
            }
        }
    }
    // the gullies (gully in planet.wgsl) after the rivers, as the vertex read them from its node's bake (g_gully_at,
    // see gully_at); the neighbours take them along their slope
    let gbed = g_gbed;
    g_gbed = 0.0;
    if (gks > 0.0 && gully_on(b)) {
        let gu = g_gully_at;
        let o1 = vec3f(p1.i - p0.i) + (p1.f - p0.f);
        let o2 = vec3f(p2.i - p0.i) + (p2.f - p0.f);
        let gd = vec3f(gu.x, gu.x + dot(gu.yzw, o1), gu.x + dot(gu.yzw, o2)) * gks * (1.0 - rcut) * (1.0 - clamp(g_alp, 0.0, 1.0)) * smoothstep(vec3f(sea), vec3f(sea + 60.0 * gks), h);
        g_gbed = gbed * (1.0 - rcut.x);
        g_gully_d3 = gd;
        h += gd;
        s_hr += gd;
        s_rug += gd;
        s_rug_r += gd;
    }
    // (the broken crests: see crest_breakup in planet.wgsl)
    let ck = crest_k(b);
    if (ck > 0.0 && any(s_mtn > vec3f(300.0 * ck)) && any(h > vec3f(sea + 100.0 * ck))) {
        let d = ck * crest_breakup3(p0, p1, p2, body_seed(b), s_mtn / ck, (h - sea) / ck);
        h += d;
        s_hr += d;
        s_mtn += d;
        s_mtn_r += d;
    }
    // (the cirque lakes: see terrain_layers in planet.wgsl; the two neighbours take the vertex's tarn)
    if (ck > 0.0 && g_alp > 0.25 && h.x > sea + 200.0 * ck) {
        let t = tarn_find(b, p0);
        if (t.r0 > 0.0) {
            let lv = t.level;
            {
                let g0 = tarn_shape(t.d / t.r0, t.r0, lv);
                let g1 = tarn_shape(length(vec3f(p1.i - t.c.i) + (p1.f - t.c.f)) / t.r0, t.r0, lv);
                let g2 = tarn_shape(length(vec3f(p2.i - t.c.i) + (p2.f - t.c.f)) / t.r0, t.r0, lv);
                let w = vec3f(g0.y, g1.y, g2.y);
                let tg = vec3f(g0.x, g1.x, g2.x);
                let kp = 1.0 - w;
                h = h * kp + w * tg;
                s_hr = s_hr * kp + w * tg;
                s_mtn *= kp;
                s_rug *= kp;
                s_carve *= kp;
                s_mtn_r *= kp;
                s_rug_r *= kp;
                s_carve_r *= kp;
                s_tc *= kp;
                s_pm *= kp;
                s_pr *= kp;
                s_pbw *= kp;
                s_pbt *= kp;
                s_pc *= kp;
                if (g0.z > 0.0) { g_wl += (lv - g_wl) * g0.z; }
            }
        }
    }
    // (the volcanoes: see volcano_shape in planet.wgsl; each point its own)
    var vr = vec2u(0u);
    if (VOLC_CODE) { vr = volc_range(); }
    for (var i = vr.x; i < vr.y; i++) {
        if (stamp_at(i).ci.w != i32(b)) { continue; }
        let v = volc_get(i);
        let g0 = volcano_shape(p0, v, body_seed(b), h.x);
        let g1 = volcano_shape(p1, v, body_seed(b), h.y);
        let g2 = volcano_shape(p2, v, body_seed(b), h.z);
        let w = vec3f(g0.y, g1.y, g2.y);
        let tg = vec3f(g0.x, g1.x, g2.x);
        if (all(w <= vec3f(0.0))) { continue; }
        g_wl = min(g_wl, g_wl + (tg.x - 30.0 - g_wl) * w.x);
        let kp = 1.0 - w;
        h = h * kp + w * tg;
        s_hr = s_hr * kp + w * tg;
        s_mtn *= kp;
        s_rug *= kp;
        s_carve *= kp;
        s_mtn_r *= kp;
        s_rug_r *= kp;
        s_carve_r *= kp;
        s_tc *= kp;
        s_pm *= kp;
        s_pr *= kp;
        s_pbw *= kp;
        s_pbt *= kp;
        s_pc *= kp;
    }
    if (shape_on(b)) {
        // The multipliers of a place change over hundreds of metres: the two neighbours one cell away
        // use the vertex's own.
        let q = shape_q_node(b, slot, g, k);
        shape_wl(b, q);
        let cut = s_hr - h;
        h = vec3f(
            shape_apply(b, LayerSums(h.x, s_hr.x, s_mtn.x, s_rug.x, s_carve.x, s_mtn_r.x, s_rug_r.x, s_carve_r.x, s_tc.x, s_pm.x, s_pr.x, s_pbw.x, s_pbt.x, s_pc.x), q),
            shape_apply(b, LayerSums(h.y, s_hr.y, s_mtn.y, s_rug.y, s_carve.y, s_mtn_r.y, s_rug_r.y, s_carve_r.y, s_tc.y, s_pm.y, s_pr.y, s_pbw.y, s_pbt.y, s_pc.y), q),
            shape_apply(b, LayerSums(h.z, s_hr.z, s_mtn.z, s_rug.z, s_carve.z, s_mtn_r.z, s_rug_r.z, s_carve_r.z, s_tc.z, s_pm.z, s_pr.z, s_pbw.z, s_pbt.z, s_pc.z), q));
        // (karst: not near the camera's home site nor from 9 km, see karst_fade)
        var extra = q.cliff > 2.0 || q.dune > 0.0;
        if (KARST_CODE && VOLC_CODE && !extra && !g_karst_off && g_kq.x > 0.0) { extra = karst_fade(b, p0) * karst_home(b, p0) > 0.0; }
        if (extra) {
            // (p0 last: g_cany and g_wall are then those of the vertex itself)
            let e1 = shape_extra(b, p1, q, cut.y, h.y);
            let e2 = shape_extra(b, p2, q, cut.z, h.z);
            h = vec3f(shape_extra(b, p0, q, cut.x, h.x), e1, e2);
        }
    }
    return vec3f(stamp_height(b, p0, h.x), stamp_height(b, p1, h.y), stamp_height(b, p2, h.z));
}

// ------------------------------------------------------------------ the ground cache
// What `vs_eval` works out for a vertex (the whole terrain recipe, three times over for the normal, the climate,
// the woods) does not depend on where the camera looks and hardly on where it stands: only the fades with distance
// (the noise detail a far vertex drops, the CDLOD morph, the far canopy) follow the camera. Working it out for
// every vertex of every node in every pass of every frame was most of the frame (terrain 28 ms and most of the
// shadows' 11 ms at any resolution on a V100). So the renderer keeps each node's vertices (Renderer::vc_slots):
// `vc_bake` fills a node's place when it is new, or when the camera has moved far enough against the node's
// distance for one of those fades to have changed by a few percent, and `vs_cached` and `vs_cached_shadow` draw
// from the kept vertices. Everything is kept in the body's frame, relative to the node's centre.
const VC_VERTS: u32 = 1089u;     // (GRID + 1)^2
const VC_STRIDE: u32 = 9u;       // vec4f per vertex
const VC_NO_SLOT: u32 = 0xffffffffu;
@group(2) @binding(3) var<storage, read> vc_in: array<vec4f>;
// (each drawn node's place: the terrain's nodes, then from 8192 the shadows')
@group(2) @binding(4) var<storage, read> vc_index: array<u32>;
@group(2) @binding(5) var<storage, read_write> vc_out: array<vec4f>;
// (per node to bake, in step with `nodes`: its place, its place in the gully bake, the pipeline kind that bakes it)
@group(2) @binding(6) var<storage, read> vc_jobs: array<vec4u>;
override VC_KIND: u32 = 0u;

@compute @workgroup_size(64)
fn vc_bake(@builtin(global_invocation_id) gid: vec3u) {
    let j = gid.x / VC_VERTS;
    let job = vc_jobs[j];
    // (the list ends with a job without a place: the last workgroup runs past the end. And every kind of
    // pipeline is run over the whole list, each baking its own nodes.)
    if (job.x == VC_NO_SLOT || job.z != VC_KIND) { return; }
    let vid = gid.x % VC_VERTS;
    let node = nodes[j];
    let o = vs_eval(node, vid, job.y, false);
    let rot = body_rot((node.info >> 4u) & 7u);
    let a = (job.x * VC_VERTS + vid) * VC_STRIDE;
    // (v * rot: by the transpose, render frame -> body frame)
    vc_out[a] = vec4f((o.rel - node.center_rel) * rot, o.height);
    vc_out[a + 1u] = vec4f(o.normal * rot, o.canopy);
    vc_out[a + 2u] = vec4f(o.up * rot, o.density);
    vc_out[a + 3u] = o.clim;
    vc_out[a + 4u] = vec4f(o.slow, o.conif);
    vc_out[a + 5u] = o.mesa;
    vc_out[a + 6u] = o.glac;
    vc_out[a + 7u] = o.de;
    vc_out[a + 8u] = vec4f(o.wl, 0.0, 0.0, 0.0);
}

@vertex
fn vs_cached(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut {
    let node = nodes[ni];
    let b = (node.info >> 4u) & 7u;
    let rot = body_rot(b);
    let a = (vc_index[ni] * VC_VERTS + vid) * VC_STRIDE;
    let v0 = vc_in[a];
    let v1 = vc_in[a + 1u];
    let v2 = vc_in[a + 2u];
    let v4 = vc_in[a + 4u];
    var o: VOut;
    o.rel = node.center_rel + rot * v0.xyz;
    o.clip = P.view_proj * vec4f(o.rel, 1.0);
    o.height = v0.w;
    o.normal = rot * v1.xyz;
    o.canopy = v1.w;
    o.up = rot * v2.xyz;
    o.density = v2.w;
    o.clim = vc_in[a + 3u];
    o.slow = v4.xyz;
    o.conif = v4.w;
    o.mesa = vc_in[a + 5u];
    o.glac = vc_in[a + 6u];
    o.de = vc_in[a + 7u];
    o.wl = vc_in[a + 8u].x;
    o.body = b;
    o.lp = vec4f(0.0);
    return o;
}

@vertex
fn vs_cached_shadow(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> @builtin(position) vec4f {
    let node = nodes[ni];
    let rot = body_rot((node.info >> 4u) & 7u);
    let a = (vc_index[ni + 8192u] * VC_VERTS + vid) * VC_STRIDE;
    return P.view_proj * vec4f(node.center_rel + rot * vc_in[a].xyz, 1.0);
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut {
    let is_shadow = P.params.y == 1u;
    var o = vs_eval(nodes[ni], vid, gully_slot(ni, is_shadow), is_shadow);
    o.clip = P.view_proj * vec4f(o.rel, 1.0);
    return o;
}

// One vertex of a node (`gslot`: the node's place in the gully bake), everything but its place on the screen.
fn vs_eval(node: Node, vid: u32, gslot: u32, is_shadow: bool) -> VOut {
    let b = (node.info >> 4u) & 7u;
    g_river_off = (node.info & 0x4000u) != 0u;
    g_delta_off = (node.info & 0x10000u) != 0u;
    g_trib_off = (node.info & 8u) != 0u;
    g_mtn_off = (node.info & 0x2000u) != 0u;
    g_karst_off = (node.info & 0x40000000u) == 0u;
    let rot = body_rot(b);
    let g0 = vec2f(f32(vid % (GRID + 1u)), f32(vid / (GRID + 1u)));
    var g = g0;
    if (G.style.x > 1.5 && G.style.x < 2.5) {
        // Low-poly style: near nodes drop to facets a few metres across. The step is a power of two
        // on a quadtree, so every node snaps to the same lattice and shared edges still meet.
        let st = clamp(exp2(floor(log2(LOWPOLY_FACET_M / node.cell))), 1.0, f32(GRID));
        g = floor(g0 / st + 0.5) * st;
    }
    var gp = node_grid(node, g);
    // Fade noise detail finer than the grid can show at this distance (a
    // function of position only, so neighbouring nodes agree on shared edges).
    g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
    g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
    g_tribd = g_lmin * 128.0;
    // Border vertices reach a little into the neighbouring node. Neighbours compute the
    // shared edge from different origins, so without the overlap rounding leaves hairline
    // gaps; both nodes sample the same surface, so the overlap itself is invisible.
    let edge = step(vec2f(f32(GRID) - 0.5), g0) - step(g0, vec2f(0.5));
    let is_edge = edge.x != 0.0 || edge.y != 0.0;
    var h = 0.0;
    var k = 0.0;
    var n = gp.dir;
    let slot = node_slot(node);
    g_gslot = gslot;
    if (is_shadow) {
        var s = terrain_layers(b, gp.wp, gp.dir);
        h = node_height(b, slot, s, g, 0.0, gp.wp);
        // CDLOD morph towards the next coarser grid with distance.
        let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * h));
        k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
        let gm = g - fract(g * 0.5) * 2.0 * k;
        // (even vertices do not move: the recipe is not evaluated again, only the shape multipliers
        // are read again, which morph too)
        if (k > 0.0 && any(gm != g)) {
            g = gm;
            gp = node_grid(node, g);
            g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
            g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
            g_tribd = g_lmin * 128.0;
            s = terrain_layers(b, gp.wp, gp.dir);
            h = node_height(b, slot, s, g, k, gp.wp);
        } else if (k > 0.0 && shape_on(b)) {
            h = node_height(b, slot, s, g, k, gp.wp);
        }
        if (is_edge) {
            gp = node_grid(node, g + edge * 0.04);
            g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
            g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
            g_tribd = g_lmin * 128.0;
            s = terrain_layers(b, gp.wp, gp.dir);
            h = node_height(b, slot, s, g + edge * 0.04, k, gp.wp);
        }
        // (the gullies the last terrain_layers left out, once, into its sums as it would have put them, and the
        // height from those again: the shape field and the stamps must take them as the main pass's do, or the
        // shadow map lies above the ground)
        if (g_gully_k > 0.0) {
            let gd = gully_at(node, gp, select(g, g + edge * 0.04, is_edge)).x * g_gully_k;
            s.h += gd;
            s.hr += gd;
            s.rug += gd;
            s.rug_r += gd;
            h = node_height(b, slot, s, select(g, g + edge * 0.04, is_edge), k, gp.wp);
        }
        n = gp.dir;
    } else {
        // The height and its two neighbours for the normal are evaluated together (see
        // terrain_height3). Which grid point a vertex sits on depends on the CDLOD morph, and
        // the morph on the height, so: where the vertex cannot be morphing yet (judged from its
        // horizontal distance alone, which is never more than the real one) the three heights
        // are taken at once and are final if the morph factor comes out as zero.
        var t1 = tangent_x(gp.dir);
        var t2 = cross(gp.dir, t1);
        var eps = max(node.cell, 0.5);
        var h3 = vec3f(0.0);
        let x0 = node.center_rel + rot * gp.off;
        let upr = rot * gp.dir;
        let hd = x0 - upr * dot(x0, upr);
        if (dot(hd, hd) < node.morph_start * node.morph_start * 0.98) {
            g_gully_at = gully_at(node, gp, g);
            h3 = terrain_height3(b, gp.wp, wpos_add(gp.wp, t1 * eps), wpos_add(gp.wp, t2 * eps), gp.dir, slot, g, 0.0);
            h = h3.x;
        } else {
            h = node_height(b, slot, terrain_layers(b, gp.wp, gp.dir), g, 0.0, gp.wp);
            k = -1.0;
        }
        let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * h));
        let k0 = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
        if (k0 > 0.0 || k < 0.0) {
            k = k0;
            let gm = g - fract(g * 0.5) * 2.0 * k;
            if (any(gm != g)) {
                g = gm;
                gp = node_grid(node, g);
                g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
                g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
                g_tribd = g_lmin * 128.0;
                t1 = tangent_x(gp.dir);
                t2 = cross(gp.dir, t1);
            }
            eps = max(node.cell * (1.0 + k), 0.5);
            g_gully_at = gully_at(node, gp, g);
            h3 = terrain_height3(b, gp.wp, wpos_add(gp.wp, t1 * eps), wpos_add(gp.wp, t2 * eps), gp.dir, slot, g, k);
            h = h3.x;
        }
        let hx1 = h3.y;
        let hz1 = h3.z;
        n = normalize(gp.dir * eps + t1 * (h - hx1) + t2 * (h - hz1));
        // (the normal without the gullies, for the ground's material: a gully wall steep enough for soil, scree or
        // rock made the ground shader lay all of them close up, which cost 1.8 ms on the walk; the light keeps them)
        let gd3 = g_gully_d3;
        let n0 = normalize(gp.dir * eps + t1 * ((h - gd3.x) - (hx1 - gd3.y)) + t2 * ((h - gd3.x) - (hz1 - gd3.z)));
        g_gully_ds = dot(n0, gp.dir) - dot(n, gp.dir);
        if (is_edge) {
            // The overlap strip is 4% of a cell wide: follow the slope just measured for the
            // normal instead of evaluating the whole terrain recipe again.
            let ge = node_grid(node, g + edge * 0.04);
            let d = ge.off - gp.off;
            h += (dot(d, t1) * (hx1 - h) + dot(d, t2) * (hz1 - h)) / eps;
            gp = ge;
        }
    }
    var o: VOut;
    o.wl = g_wl;
    // (ground agent: ergs and karst never meet, one is dry and the other wet; y < 0 is karst)
    var ek = g_erg;
    if (g_karst.x > 0.0 && g_erg.x <= 0.0) { ek = vec2f(-g_karst.x, g_karst.y); }
    o.de = vec4f(delta_ground(b, h), ek, g_gbed);
    g_delta = o.de.x;
    o.mesa = vec4f(g_mesa, g_alp, g_wall, g_cany);
    let slope = 1.0 - dot(n, gp.dir);
    var rel = node.center_rel + rot * (gp.off + gp.dir * h);
    let dist = length(rel);
    var canopy = 0.0;
    var dens = 0.0;
    let cf = canopy_fade(dist);
    // the climate is worked out once per vertex; the fragment shader reads the biome table with it
    var cp = vec4f(0.0);
    var bf = -1.0;
    var bc = -1.0;
    var lbs: BiomeSample;   // (low-poly art style only)
    let lp_on = LOWPOLY_CODE && !is_shadow;
    if ((cf > 0.0 || !is_shadow) && biome_mode(b)) {
        cp = climate_at(b, gp.wp, gp.dir, h);
        let bsv = biome_sample(b, cp, max(h - zero_level(b), 0.0), slope);
        bf = bsv.d.x;
        bc = bsv.d.y;
        if (lp_on) { lbs = bsv; }
    }
    if (!is_shadow) { o.glac = glacier_field(b, gp.wp, gp.dir, o.mesa.y, cp.x, climate_height(b, h, gp.dir), slope, bf); }
    if (cf > 0.0 || !is_shadow) {
        // (from far off a river is much narrower than a grid cell: a vertex that lands in one must not take the woods
        // off its whole cell, which showed as olive cells along the rivers from orbit; the same fade as the pixels' wl)
        g_wl = mix(g_wl, min(g_wl, body_sea(b)), smoothstep(150000.0, 300000.0, dist));
        dens = forest_density_f(b, gp.wp, gp.dir, h, slope, bf);
    }
    var conif = 0.0;
    if (!is_shadow) { conif = conifer_factor_f(b, gp.wp, gp.dir, h, bc); }
    if (cf > 0.0 && dens > 0.0) {
        if (is_shadow) { conif = conifer_factor_f(b, gp.wp, gp.dir, h, bc); }
        canopy = dens * cf;
        rel += rot * (gp.dir * (canopy * mix(15.0, 20.0, conif) * G.misc.x));
    }
    o.clip = vec4f(0.0);
    o.rel = rel;
    o.normal = rot * n;
    o.up = rot * gp.dir;
    o.canopy = canopy;
    o.density = dens;
    o.height = h;
    o.body = b;
    o.conif = conif;
    o.clim = cp;
    // (the noise that places the woods and their clearings, see g_forest_fields: the far field's drifts)
    o.slow = vec3f(g_forest_fields, g_gully_ds);
    o.lp = vec4f(0.0);
    if (lp_on) {
        // every facet near the eye a slightly different tone (from its own height: stable from frame to
        // frame); none further out, where it would only make a mosaic of the big far cells
        let tone = 1.0 + (fract(h * 3.17 + slope * 91.0) - 0.5) * 0.07 * (1.0 - smoothstep(40.0, 140.0, dist));
        season_set(gp.dir.y, place_temp(biome_mode(b), cp.x, gp.dir.y));
        o.lp = vec4f(lowpoly_ground(b, lbs, slope, h, dens, conif, canopy, rock_tint(rock_kind(b, gp.wp), 0.4)) * tone, 1.0 + dens * (1.0 - cf));
    }
    return o;
}

// ---------------------------------------------------------------- material
// Everything about what the ground IS lives here (albedo, normal, roughness,
// AO, canopy cover); the lighting below only consumes a GroundMat.

@group(3) @binding(0) var ground_a: texture_2d_array<f32>;  // albedo rgb + height
@group(3) @binding(1) var ground_b: texture_2d_array<f32>;  // normal.xy + roughness + AO
@group(3) @binding(2) var ground_samp: sampler;

const G_LITTER: i32 = 0;
const G_NEEDLES: i32 = 1;
const G_SOIL: i32 = 2;
const G_MOSS: i32 = 3;
const G_TURF: i32 = 4;
const G_PEBBLES: i32 = 5;
const G_ROCK: i32 = 6;
const G_SAND: i32 = 7;
const TILE_NEAR: f32 = 1.7;                 // metres covered by one texture tile up close
const TILE_FAR_MUL: f32 = 9.0;              // far tile = 9x larger, hides repetition at range

struct GroundMat {
    albedo: vec3f,
    normal: vec3f,
    roughness: f32,
    ao: f32,
    canopy: f32,   // 1 where this pixel is distant tree canopy rather than ground
    sun: f32,      // sunlight left after the ground's own relief has shadowed it (see ground_trace)
};

// a: albedo + height, b: normal.xy + roughness + AO, w: the detail normal as a
// world-space offset (so layers projected from the top and from the sides blend).
struct GroundTex { a: vec4f, b: vec4f, w: vec3f };

const ROCK_RELIEF: f32 = 0.60;  // metres between the proudest block and the deepest joint on a cliff

// ------------------------------------------------------------------ relief
// The relief rule for the ground, the same as for bark (relief_trace in veg.wgsl). A material that
// has real depth up close provides a height map (alpha of its first texture), a normal map made from
// that height map, and its depth in metres. Within about 8 m the view ray is carried on into the
// height field (ground_trace): what the eye sees is where it lands, how deep that point lies (the
// floor of a joint sees less sky) and whether the relief around it hides the sun (Surface.sun_occ).
// It fades out by 15 m. Nothing here is noise: the result depends on the view ray alone, so it holds
// still under TAA and moves as real depth does. The top of the relief is the mesh surface: the ray
// only ever sinks, so stones, plants and litter that stand on the mesh still stand on the ground.
//
// Per layer: (depth in metres, the lowest height in its texture, the highest). Twin of GROUND_RELIEF
// in src/groundtex.rs (a test compares them).
fn ground_relief(layer: i32) -> vec3f {
    var d = array<vec3f, 8>(
        vec3f(0.012, 0.11, 0.45),   // leaf litter: leaves and twigs lying on one another
        vec3f(0.008, 0.06, 0.79),   // needle carpet
        vec3f(0.015, 0.13, 0.36),   // bare soil, dry mud: crumbs and clods
        vec3f(0.020, 0.18, 0.44),   // moss cushions
        vec3f(0.004, 0.08, 0.86),   // turf: the soil between the blades is nearly flat
        vec3f(0.035, 0.10, 0.91),   // scree and gravel: stones standing proud
        vec3f(0.050, 0.07, 0.69),   // bedrock: blocks with open joints
        vec3f(0.006, 0.32, 0.40));  // sand
    return d[clamp(layer, 0, 7)];
}
const MUD_CRACK_M: f32 = 0.015;   // depth of the sun cracks in dry mud (they are drawn by rule, not from a texture)

struct GRelief {
    off: vec2f,   // how far the texture coordinates move to where the ray meets the height field
    h: f32,       // height there, 1 = top of the relief
    sun: f32,     // 1 = the sun reaches the point, 0 = a stone or the lip of a joint stands in the way
};

// uv, gx, gy: the layer's texture coordinates and their screen gradients; per: repeats per metre.
// vt: the view direction (towards the eye) along the surface, in the texture's (u, v); vn: its part
// along the normal. st, sn: the same for the sun. depth: metres, already faded by distance.
fn ground_trace(layer: i32, uv: vec2f, gx: vec2f, gy: vec2f, per: f32, vt: vec2f, vn: f32, st: vec2f, sn: f32, depth: f32) -> GRelief {
    var o = GRelief(vec2f(0.0), 1.0, 1.0);
    let r = ground_relief(layer);
    let k = 1.0 / (r.z - r.y);
    // texture distance the ray covers on its way to the floor; limited at grazing angles, where the
    // relief settles towards the outline instead of smearing
    let span = -vt * (depth * per / max(vn, 0.28));
    // steps by angle and by how many millimetres are left after the distance fade
    let steps = max(ceil(mix(7.0, 18.0, 1.0 - clamp(vn, 0.0, 1.0)) * clamp(depth / 0.012, 0.35, 1.0)), 4.0);
    let inv = 1.0 / steps;
    // (the heights are read at a level whose texels are as wide as one step: a joint narrower than
    // a step is otherwise caught by some rays and stepped over by their neighbours, and shows as a
    // row of dots. Up close the screen footprint is far below a texel, so it cannot set the level.
    // What the height maps hold must itself be wide enough for their texels: see rock() in groundtex.rs.)
    let gl = max(max(length(gx), length(gy)), 1e-7);
    let hs = max(2.0, length(span) * inv / gl);
    let hx = gx * hs;
    let hy = gy * hs;
    var t0 = 0.0;
    var gap0 = 1.0 - clamp((textureSampleGrad(ground_a, ground_samp, uv, layer, hx, hy).a - r.y) * k, 0.0, 1.0);
    var hit = 1.0;
    for (var q = 1.0; q <= steps; q += 1.0) {
        let t = q * inv;
        let gap = (1.0 - t) - clamp((textureSampleGrad(ground_a, ground_samp, uv + span * t, layer, hx, hy).a - r.y) * k, 0.0, 1.0);
        if (gap <= 0.0) {
            // the wall of a joint is steep: close in on it by halving (a straight fit between the two
            // steps put it at a different place for every ray, and a joint became a row of dots)
            var ta = t0;
            var ga = gap0;
            var tb = t;
            var gb = gap;
            for (var j = 0; j < 4; j++) {
                let tm = 0.5 * (ta + tb);
                let gm = (1.0 - tm) - clamp((textureSampleGrad(ground_a, ground_samp, uv + span * tm, layer, hx, hy).a - r.y) * k, 0.0, 1.0);
                if (gm <= 0.0) { tb = tm; gb = gm; } else { ta = tm; ga = gm; }
            }
            hit = mix(ta, tb, ga / max(ga - gb, 1e-4));
            break;
        }
        t0 = t;
        gap0 = gap;
    }
    o.off = span * hit;
    o.h = 1.0 - hit;
    // towards the sun from the point found: does the relief rise above the ray?
    if (sn > 0.02 && hit > 0.02) {
        let sspan = st * (depth * per * hit / max(sn, 0.30));
        var over = 0.0;
        let ss = max(2.5, length(sspan) / 6.0 / gl);
        // (a coarser level of the height map: the few taps must not step over a thin lip and miss it,
        // which showed as a dotted shadow along every joint)
        for (var q = 1.0; q <= 6.0; q += 1.0) {
            let t = (q - 0.5) / 6.0;
            let h = clamp((textureSampleGrad(ground_a, ground_samp, uv + o.off + sspan * t, layer, gx * ss, gy * ss).a - r.y) * k, 0.0, 1.0);
            over = max(over, (h - (o.h + hit * t)) * (1.3 - t));
        }
        o.sun = 1.0 - smoothstep(0.0, 0.10, over);
    }
    return o;
}
const FAR_SOFT: f32 = 16.0;   // organic layers: the far tile only carries colour drift, not 9x enlarged leaves

// One ground layer at two scales: a detailed tile near the camera and a
// larger one further out. `uvf` is in far-tile units. `soft` > 1 blurs the far
// tile (litter, turf, moss, soil: a leaf must never be drawn a metre long); with
// `soft` = 1 the far tile keeps its shapes and relief (rock beds, scree).
fn ground_layer(layer: i32, uvf: vec2f, dxf: vec2f, dyf: vec2f, near_w: f32, soft: f32) -> GroundTex {
    var t: GroundTex;
    // the far sample is rotated so its repetition never lines up with the near one
    // (layers with structure that must keep its direction, such as rock beds, are shifted instead)
    var ruv = uvf + vec2f(0.37, 0.61);
    var rdx = dxf;
    var rdy = dyf;
    if (soft > 1.0) {
        ruv = vec2f(uvf.x * 0.8 - uvf.y * 0.6, uvf.x * 0.6 + uvf.y * 0.8);
        // A softened sample is a round blur. (Scaling the real footprint instead made a long thin one
        // at grazing angles: the anisotropic filter then took a few taps far apart along the view
        // direction, and sand, gravel and turf smeared into streaks pointing at the camera.)
        let la = length(dxf);
        let lb = length(dyf);
        let gr = max(min(la, lb) * soft, max(la, lb));
        rdx = vec2f(gr, 0.0);
        rdy = vec2f(0.0, gr);
    }
    let fa = textureSampleGrad(ground_a, ground_samp, ruv, layer, rdx, rdy);
    t.a = fa;
    t.b = vec4f(0.5, 0.5, 0.85, 1.0);
    var fn2 = vec2f(0.0);
    if (soft <= 1.0) {
        t.b = textureSampleGrad(ground_b, ground_samp, ruv, layer, rdx, rdy);
        fn2 = t.b.xy * 2.0 - 1.0;
    }
    var nn2 = fn2;
    if (near_w > 0.0) {
        let na = textureSampleGrad(ground_a, ground_samp, uvf * TILE_FAR_MUL, layer, dxf * TILE_FAR_MUL, dyf * TILE_FAR_MUL);
        let nb = textureSampleGrad(ground_b, ground_samp, uvf * TILE_FAR_MUL, layer, dxf * TILE_FAR_MUL, dyf * TILE_FAR_MUL);
        // keep the large-scale colour variation of the far tile under the near detail
        var far_avg = fa;
        if (soft <= 1.0) { far_avg = textureSampleLevel(ground_a, ground_samp, ruv, layer, 5.0); }
        let near_avg = textureSampleLevel(ground_a, ground_samp, uvf * TILE_FAR_MUL, layer, 9.0);
        let tinted = vec4f(na.rgb * clamp(far_avg.rgb / max(near_avg.rgb, vec3f(0.01)), vec3f(0.6), vec3f(1.6)), na.a);
        if (soft <= 1.0) {
            // Layers with structure (rock beds): one scale in world units at every distance. The
            // large tile always draws the beds; the small tile only adds grain to it up close, as
            // contrast that fades in and out. (Cross-fading the two scales made the beds of a cliff
            // shrink ninefold as the player walked up to it.)
            let grain = clamp(na.rgb / max(near_avg.rgb, vec3f(0.01)), vec3f(0.55), vec3f(1.7));
            t.a = vec4f(fa.rgb * mix(vec3f(1.0), grain, near_w), fa.a + (na.a - 0.5) * (0.2 * near_w));
            t.b = vec4f(t.b.xy, mix(t.b.z, nb.z, 0.5 * near_w), t.b.w * mix(1.0, nb.w, near_w));
            nn2 = fn2 + (nb.xy * 2.0 - 1.0) * (0.8 * near_w);
        } else {
            t.a = mix(fa, tinted, near_w);
            t.b = mix(t.b, nb, near_w);
            // near bumps ride on the far relief instead of replacing it
            nn2 = fn2 * (1.0 - 0.5 * near_w) + (nb.xy * 2.0 - 1.0) * near_w;
        }
    }
    t.b = vec4f(nn2 * 0.5 + 0.5, t.b.zw);
    t.w = vec3f(nn2.x, 0.0, nn2.y);
    return t;
}

// A ground layer on a steep face: projected from the two sides instead of from
// above, so the texture does not stretch down cliffs. `p`, `dx`, `dy` are the
// position and its screen derivatives in far-tile units. The texture's v axis
// runs up the face, which is what the bedding of the rock layer expects.
fn ground_steep(layer: i32, top: GroundTex, p: vec3f, dx: vec3f, dy: vec3f, n: vec3f, near_w: f32, steep: f32, soft: f32) -> GroundTex {
    return ground_steep_o(layer, top, p, dx, dy, n, near_w, steep, soft, vec2f(0.0), vec2f(0.0));
}
// ox, oz: relief offsets of the two side projections (see ground_trace), in the units of p.
fn ground_steep_o(layer: i32, top: GroundTex, p: vec3f, dx: vec3f, dy: vec3f, n: vec3f, near_w: f32, steep: f32, soft: f32, ox: vec2f, oz: vec2f) -> GroundTex {
    if (steep <= 0.0) { return top; }
    let wx = n.x * n.x / (n.x * n.x + n.z * n.z + 1e-5);
    var side: GroundTex;
    if (wx > 0.02) {
        side = ground_layer(layer, p.zy + ox, dx.zy, dy.zy, near_w, soft);
        let q = side.b.xy * 2.0 - 1.0;
        side.w = vec3f(0.0, q.y, q.x);
    }
    if (wx < 0.98) {
        var c = ground_layer(layer, p.xy + oz, dx.xy, dy.xy, near_w, soft);
        let q = c.b.xy * 2.0 - 1.0;
        c.w = vec3f(q.x, q.y, 0.0);
        if (wx > 0.02) { side = GroundTex(mix(c.a, side.a, wx), mix(c.b, side.b, wx), mix(c.w, side.w, wx)); } else { side = c; }
    }
    return GroundTex(mix(top.a, side.a, steep), mix(top.b, side.b, steep), mix(top.w, side.w, steep));
}

// Height-aware blend: the layer whose surface is higher wins near the boundary.
fn hblend(base: GroundTex, top: GroundTex, w: f32) -> GroundTex {
    let k = smoothstep(0.0, 1.0, clamp((w * 2.0 - 1.0) * 1.4 + (top.a.a - base.a.a) * 1.2 + 0.5, 0.0, 1.0));
    let m = select(k, w, w <= 0.0 || w >= 1.0);
    return GroundTex(mix(base.a, top.a, m), mix(base.b, top.b, m), mix(base.w, top.w, m));
}

// The same blend with a harder height term, for layers that stand proud of what they lie on
// (stones, moss cushions). Returns (mask, unclamped blend value): stone by stone the top layer
// wins where it is high, and whatever lies between shows through.
fn hmask(base: GroundTex, top: GroundTex, w: f32, sharp: f32) -> vec2f {
    let kraw = (w * 2.0 - 1.0) * 1.4 + (top.a.a - base.a.a) * sharp + 0.5;
    let k = smoothstep(0.0, 1.0, clamp(kraw, 0.0, 1.0));
    return vec2f(select(k, w, w <= 0.0 || w >= 1.0), kraw);
}
fn hproud(base: GroundTex, top: GroundTex, hm: vec2f, near_w: f32) -> GroundTex {
    // what lies between raised stones or beside a cushion sits in their shade
    let shade = 1.0 - 0.5 * (1.0 - hm.x) * smoothstep(-0.9, 0.05, hm.y) * near_w * 0.7;
    let ba = vec4f(base.a.rgb * shade, base.a.a);
    let bb = vec4f(base.b.xyz, base.b.w * shade);
    return GroundTex(mix(ba, top.a, hm.x), mix(bb, top.b, hm.x), mix(base.w, top.w, hm.x));
}

// Stepped bedding on rock faces. The mesh is a smooth sheet; real strata break it into
// risers (the broken edge of a bed, near vertical) and treads (the top of the bed below,
// lying in the bedding plane). One scale of that staircase, painted on the sheet:
//   t      bed coordinate (height across the beds / bed thickness), dt its screen footprint
//   sa, ca sine and cosine of the face's angle; vh, vu the view direction (towards the eye)
//          along the face's horizontal normal and along up; sh, su the same for the sun
// How much of each bed shows as riser depends on where it is seen from (from below only the
// risers, from above mostly the treads): that is the parallax of a real staircase.
// Returns (tread weight, strength of the step, light factor, hollow-corner factor).
fn rock_strata(t: f32, dt: f32, seed: u32, sa: f32, ca: f32, vh: f32, vu: f32, sh: f32, su: f32) -> vec4f {
    let k = floor(t);
    let f = t - k;
    let hk = hashf(i32(k), 91, seed);
    let hk2 = fract(hk * 13.37);
    let rr = sa * max(vh, 0.0);
    let tr = ca * max(vu, 0.0) * mix(0.55, 1.6, hk2);   // some beds stand further out than others
    let rho = clamp(rr / max(rr + tr, 1e-4), 0.14, 0.90);
    let aa = max(dt, 1e-3);
    let tread = smoothstep(rho - aa * 0.5, rho + aa * 0.5, f) * (1.0 - smoothstep(1.0 - aa, 1.0, f));
    // one bed in five is welded to its neighbour: no step there
    let w = smoothstep(0.18, 0.30, hk) * (1.0 - smoothstep(0.22, 0.55, dt));
    // the riser above throws its shadow on the back of the tread when the sun stands behind the face
    var lit = 1.0;
    if (su > 0.02 && sh < 0.0) {
        let reach = clamp(sa * -sh / max(ca * su, 1e-3), 0.0, 1.0);
        lit = 1.0 - smoothstep(1.0 - (1.0 - rho) * reach - aa, 1.0 - (1.0 - rho) * reach + aa, f) * tread;
    }
    // the inner corner (back of the tread, foot of the riser) sees little sky; the outer edge is worn pale
    let inner = max(smoothstep(1.0 - 0.6 * (1.0 - rho), 1.0, f), 1.0 - smoothstep(0.0, 0.12 * rho + aa, f));
    return vec4f(tread, w, lit, inner);
}

// Cells with their borders: (distance to the nearest border, 0 on it; cell id 0..1). For the
// polygons of sun-cracked mud and of a salt crust. Fixed in the world like every noise here.
fn cells3(p: WPos, k: i32, n: u32, s: u32) -> vec2f {
    let l = lattice(p, k, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var f1 = 9.0;
    var f2 = 9.0;
    var id = 0.0;
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let off = base + vec3i(dx, dy, dz);
                let h = hash3(l.c + off, s);
                let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15;
                let d = length(vec3f(off) + jit - l.f);
                if (d < f1) { f2 = f1; f1 = d; id = f32(h >> 24u) / 255.0; } else if (d < f2) { f2 = d; }
            }
        }
    }
    return vec2f(f2 - f1, id);
}

// cells3 with what lies across the nearest border: (0 on the border, this cell's id, the neighbour's
// id, the direction to the neighbour in body space). For relief between neighbouring blocks of rock.
struct CellN { d: f32, id: f32, id2: f32, dir: vec3f };
fn cells3n(p: WPos, k: i32, n: u32, s: u32) -> CellN {
    let l = lattice(p, k, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var f1 = 9.0;
    var f2 = 9.0;
    var id = 0.0;
    var id2 = 0.0;
    var v1 = vec3f(0.0);
    var v2 = vec3f(0.0);
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let off = base + vec3i(dx, dy, dz);
                let h = hash3(l.c + off, s);
                let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15;
                let v = vec3f(off) + jit - l.f;
                let d = length(v);
                let hid = f32(h >> 24u) / 255.0;
                if (d < f1) { f2 = f1; id2 = id; v2 = v1; f1 = d; id = hid; v1 = v; } else if (d < f2) { f2 = d; id2 = hid; v2 = v; }
            }
        }
    }
    let dv = v2 - v1;
    return CellN(f2 - f1, id, id2, dv / max(length(dv), 1e-4));
}

// Far off the climate and the woods are values at the vertices of a coarse grid, and borders drawn from them would
// run along the grid's straight edges. Noise per pixel bends them into the ragged lines of real ones (see fs): four
// fields from one fbm (the value and its slopes), 65 km down to 2 km; octaves finer than a few pixels fade, so it
// does not shimmer.
fn clim_warp(b: u32, wp: WPos, dist: f32) -> vec4f {
    let keep = g_lmin;
    g_lmin = dist * (1.0 / 400.0);
    var a = vec4f(0.0);
    var amp = 0.5;
    for (var o = 0u; o < 6u; o++) {
        let w = octave_weight(1, 16u, o);
        if (w <= 0.0) { break; }
        a += amp * w * noise_octave(wp, 1, 16u, o, body_seed(b) ^ 0x5b1u);
        amp *= 0.5;
    }
    g_lmin = keep;
    return a * vec4f(2.0, 0.6, 0.6, 0.6);
}

fn terrain_material(i0: VOut) -> GroundMat {
    var i = i0;
    let dist = length(i.rel);
    let b = i.body;
    let rot = body_rot(b);
    let up = normalize(i.up);
    // World-anchored noise position (body space, exact at any distance from the origin).
    let wp = wpos_from_rel(b, i.rel);
    let geo_n = normalize(i.normal);
    // the season of this place: the hemisphere's, fading out towards the tropics (common.wgsl)
    let sin_lat = (up * rot).y;
    season_set(sin_lat, place_temp(biome_mode(b), i.clim.x, sin_lat));
    // (the slope of the ground without the gullies' walls, see VOut::slow)
    let slope = 1.0 - dot(geo_n, up) - i.slow.z;
    let h = i.height;
    let hc = climate_height(b, h, up * rot);
    let flags = body_flags(b);
    // (a river's water level is dropped beyond some 150 km, where the grid's cells are kilometres across: a corner on
    // a river spread its level over the cells round it, drawn as squares and triangles of water or river bed on the land)
    let wl = mix(i.wl, min(i.wl, body_sea(b)), smoothstep(150000.0, 300000.0, dist));
    let wet_world = (flags & 1u) != 0u;
    var m: GroundMat;
    // The biome of this spot (bodies with biomes): tints and covers that turn the temperate
    // ground below into steppe, tundra, desert and the rest. bio is false on other bodies.
    var bs = BiomeSample(vec4f(1.0, 1.0, 1.0, -1.0), vec4f(0.0), vec4f(1.0), vec4f(-1.0, -1.0, 0.0, 0.0), vec4f(0.0), vec4f(0.0));
    var tended = vec2f(0.0);     // lawn and garden, 0..1 (see `lawn`)
    let bio = biome_mode(b);
    // (vegetation: the pixel's footprint for the ergs' far dune grain below, taken where derivatives work)
    let erg_px = max(length(dpdx(i.rel)), length(dpdy(i.rel)));
    if (bio) {
        // (from far off the borders between biomes are soft blends, not the lines of the coarse terrain grid)
        g_eco = 0.25 * smoothstep(12000.0, 80000.0, dist);
        g_eco_lava = 0.08 * smoothstep(10000.0, 60000.0, dist);
        g_delta = i.de.x;
        bs = biome_sample(b, i.clim, max(h - zero_level(b), 0.0), slope);
        if (bs.e.z > 0.0 || bs.e.x > 0.0 || slope > 0.08) {
            tended = lawn(b, wp, bs);
            bs = lawn_ground(bs, tended);
        }
        g_eco = 0.0;
        g_eco_lava = 0.0;
        // (ground agent) An erg (shape_extra): sand over everything, its colour by region (pale cream, golden, or
        // rusty orange-red over tens of kilometres); between the dunes the flats are dark gravel, or white salt
        // pans in patches a few kilometres across (the salt crust's polygons come with the bright colour).
        if (i.de.y > 0.0) {
            let ef = clamp(i.de.y, 0.0, 1.0);
            let se = body_seed(b);
            let rt = vnoise3(wp, 1, 15u, se ^ 0xe770u).x + 0.4 * vnoise3(wp, 1, 13u, se ^ 0xe771u).x;
            // (vegetation: lighter and warmer than the stony desert round it, so a sand sea reads as one from orbit)
            var sc = mix(vec3f(0.95, 0.64, 0.32), vec3f(0.90, 0.45, 0.18), smoothstep(-0.2, 0.7, rt));
            sc = mix(sc, vec3f(0.96, 0.80, 0.54), 1.0 - smoothstep(-0.8, -0.4, rt));
            var inter = 1.0 - smoothstep(0.1, 0.5, i.de.z);
            // (vegetation) The dunes' grain from afar: where the mesh no longer holds the dunes (shape_extra fades them to
            // their mean height), the ground draws their pattern itself, the same noises at the same places: the linear
            // dunes' ridges, the star dunes' arms and the transverse crests while they cover a few pixels. Crests and
            // windward sand are light, slip faces and the flats between darker, so an erg has a grain from 30 to 300 km.
            if (VOLC_CODE) {
                let gfar = smoothstep(1500.0, 6000.0, dist);
                if (gfar > 0.0) {
                    let ps = wind_stretch(wp);
                    let l1 = vnoise3(ps, 1, 11u, se ^ 0xe763u).x + 0.35 * vnoise3(ps, 1, 10u, se ^ 0xe764u).x;
                    var la = l1 * 0.8;
                    if (l1 > 0.0) { la = l1 * 1.8; }
                    let sl = 1.0 - min(abs(la) * 4.0, 1.0);
                    let star_w = smoothstep(0.2, 0.5, vnoise3(wp, 1, 15u, se ^ 0xe761u).x);
                    let lin_w = (1.0 - star_w) * smoothstep(-0.05, 0.25, vnoise3(wp, 1, 14u, se ^ 0xe762u).x);
                    let sb = vnoise3(wp, 1, 11u, se ^ 0xe768u).x + 0.4 * vnoise3(wp, 1, 10u, se ^ 0xe769u).x;
                    var ab = sb * 0.8;
                    if (sb > 0.0) { ab = sb * 1.8; }
                    let arm = 1.0 - min(abs(ab) * (1.0 / 0.3), 1.0);
                    var tr = 0.0;
                    let tw = 1.0 - smoothstep(60.0, 160.0, erg_px);
                    if (tw > 0.0) {
                        var south = 1.0;
                        if (wp.i.y < 0) { south = -1.0; }
                        let tt = fract(south * (lattice(wp, 4, 10u, vec3i(0)).f.y + 1.3 * vnoise3(wp, 3, 12u, se ^ 0xd11eu).x));
                        // (a long windward slope up to the crest, a slip face down from it: light, then dark)
                        tr = tw * select(0.75 * tt / 0.8, -0.6, tt > 0.8);
                    }
                    let ridge = max(max(lin_w * sl * sl, star_w * arm * arm), 0.0);
                    sc *= mix(1.0, 0.74 + 0.48 * ridge + 0.32 * tr, gfar);
                    // (a sand sea is mostly sand: the gravel between its big dunes is a narrow share of it from afar)
                    inter = mix(inter, 0.3 * (1.0 - smoothstep(0.0, 0.4, ridge)) * (lin_w + star_w), gfar);
                }
            }
            let pan = smoothstep(0.4, 0.65, vnoise3(wp, 1, 12u, se ^ 0xe772u).x + 0.3 * vnoise3(wp, 1, 9u, se ^ 0xe773u).x);
            let flat_c = mix(vec3f(0.24, 0.19, 0.14), vec3f(0.64, 0.61, 0.55), pan);
            let fw = 0.75 * inter;
            bs.b = mix(bs.b, vec4f(mix(sc, flat_c, fw), 1.0), ef);
            bs.a.w *= 1.0 - ef;
        }
        // From far off the share of conifers is the biome's, read per pixel, not values at the corners of big
        // cells: a corner with more conifers than its neighbours (darker, bluer crowns) drew a faint square round it.
        // (the noise that varies it is finer than those cells there and has faded out of them anyway)
        let fp = smoothstep(80000.0, 250000.0, dist);
        if (fp > 0.0) {
            if (bs.d.y >= 0.0) { i.conif = mix(i.conif, clamp(bs.d.y, 0.0, 1.0), fp); }
        }
        // the dry season of the tropics: the savanna's grass cures to straw and lies lower (settings::season_place)
        let tdry = g_sea_dry * tropical_dry_share(i.clim.y);
        g_sea.z = max(g_sea.z, 0.85 * tdry);
        g_sea.w = min(g_sea.w, 1.0 - 0.25 * tdry);
        // The same for the woods themselves: the grid's corners lie kilometres apart out there, and the tree cover
        // read at them (a coarse noise cut by a steep threshold) was drawn as green blocks and triangles with straight
        // edges in the savanna and steppe. Each pixel works the cover out itself, from the biome's tree cover and the
        // noise at the octaves its size allows, with a softer edge (a twin of forest_density_f without the glades,
        // which are far finer than a pixel there).
        let fw = smoothstep(100000.0, 250000.0, dist);
        if (fw > 0.0 && bs.d.x >= 0.0 && (flags & 2u) != 0u) {
            let wp = wpos_from_rel(b, i.rel);
            let kn = PL.bodies[b].layers.z;
            let bi = PL.bodies[b].biome0;
            let keep = g_lmin; g_lmin = dist * (1.0 / 400.0);
            let n = fbm3(wp, i32(kn & 0xffffu), kn >> 16u, 4u, body_seed(b) ^ 0x77u) * 0.5 + 0.5;
            g_lmin = keep;
            let sh = (0.5 - bs.d.x) * 0.8;
            var d = smoothstep(bi.x + sh - 0.08, bi.y + sh + 0.08, n) * smoothstep(0.0, 0.12, bs.d.x);
            d *= (1.0 - smoothstep(bi.z, bi.w, hc)) * smoothstep(wl + 1.5, wl + 5.0, h) * (1.0 - smoothstep(0.45, 0.75, slope));
            d *= vegetation_mask(b, wp);
            i.density = mix(i.density, d, fw);
        }
    }

    // Texture coordinates are built from the camera-relative position so they
    // keep sub-millimetre precision anywhere on a planet (render frame: +Y is up near the camera).
    let tile_far = TILE_NEAR * TILE_FAR_MUL;
    let cam_off = G.cam_pos.xz - floor(G.cam_pos.xz / tile_far) * tile_far;
    var uvf = (i.rel.xz + cam_off) / tile_far;
    let dxf = dpdx(i.rel.xz) / tile_far;
    let dyf = dpdy(i.rel.xz) / tile_far;
    let near_w = 1.0 - smoothstep(18.0, 70.0, dist);
    let cam_off3 = G.cam_pos.xyz - floor(G.cam_pos.xyz / tile_far) * tile_far;
    var p3 = (i.rel + cam_off3) / tile_far;
    let d3x = dpdx(i.rel) / tile_far;
    let d3y = dpdy(i.rel) / tile_far;
    let steep = smoothstep(0.22, 0.40, slope);

    // Large-scale variation and biome masks.
    let var1 = fbm3(wp, 5, 8u, 2u, 21u) * 0.5 + 0.5;
    let var2 = fbm3(wp, 5, 5u, 2u, 22u) * 0.5 + 0.5;
    let patch_n = fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5;
    let near_water = select(0.0, 1.0 - smoothstep(wl + 1.0, wl + 14.0, h), wet_world);
    let moist_n = fbm3(wp, 13, 12u, 2u, body_seed(b) ^ 0xa1u);
    let moist = clamp(moist_n * 0.6 + 0.5 + near_water * 0.6, 0.0, 1.0);
    // litter takes over only under closed canopy: grass and herbs run in under the first trees
    let forest = smoothstep(0.24, 0.62, i.density);
    let conif = i.conif;

    // Low-frequency lumps (2.3 m and 0.5 m): the floor is not a billiard table. The same
    // field says where hollows are (damp: moss, deeper litter) and where crowns are (drier, worn).
    // (how much ground one pixel covers decides what can still be drawn, not the distance alone:
    // the tussocks stay for as long as they are wider than a couple of pixels, from above as well)
    let fpx = max(length(dpdx(i.rel)), length(dpdy(i.rel)));
    let lump_fade = 1.0 - smoothstep(0.5, 1.25, fpx);
    var lump_g = vec3f(0.0);
    var hollow = 0.0;
    var crown_w = 0.0;
    var tuss = 0.0;
    var sward_g = vec3f(0.0);
    if (lump_fade > 0.0) {
        let l1 = vnoise3(wp, 7, 4u, 17u);
        lump_g = l1.yzw * 0.18;
        // the half-metre lumps are below a pixel's reach long before the big ones
        if (dist < 40.0) { lump_g += vnoise3(wp, 2, 0u, 18u).yzw * (0.05 * (1.0 - smoothstep(25.0, 40.0, dist))); }
        hollow = smoothstep(0.05, 0.6, -l1.x) * lump_fade;
        crown_w = smoothstep(0.25, 0.75, l1.x) * lump_fade;
        tuss = l1.x * lump_fade;
    }
    // Tufts of the sward (0.76 m): beyond the real blades the ground itself has to read as grass,
    // tuft by tuft, until a tuft is smaller than two pixels.
    let sward_w = (1.0 - smoothstep(0.16, 0.42, fpx)) * smoothstep(10.0, 28.0, dist);
    var sward = 0.0;
    if (sward_w > 0.0) {
        let t = vnoise3(wp, 21, 4u, 53u);
        sward = t.x * sward_w;
        sward_g = t.yzw * (0.16 * sward_w);
    }
    // Meso relief beyond the reach of the lumps: hummocks 9 m across and swells of 26 m, the
    // scale between the tussocks underfoot and the mesh. Without it a hillside seen from 150 m
    // to a few kilometres is a smooth sheet. Each scale fades before it falls below two pixels.
    let meso_fade = smoothstep(45.0, 150.0, dist) * (1.0 - smoothstep(3500.0, 6000.0, dist));
    var meso_g = vec3f(0.0);
    var meso_v = 0.0;
    if (meso_fade > 0.0) {
        let w9 = 1.0 - smoothstep(1.6, 4.2, fpx);
        let w26 = 1.0 - smoothstep(4.5, 12.0, fpx);
        if (w26 > 0.0) {
            let m2 = vnoise3(wp, 5, 7u, 52u);
            meso_g = m2.yzw * (0.22 * w26);
            meso_v = m2.x * 0.6 * w26;
        }
        if (w9 > 0.0) {
            let m1 = vnoise3(wp, 7, 6u, 51u);
            meso_g += m1.yzw * (0.28 * w9);
            meso_v += m1.x * 0.5 * w9;
        }
    }
    // shaded side of slopes (same convention as the moss on trunks in veg.wgsl)
    let shady = smoothstep(0.02, 0.25, geo_n.z) * smoothstep(0.01, 0.08, slope);

    // Far field (audit W8). From a few hundred metres up, or across a valley, the noise above (50 m
    // and finer) is below a pixel and the land was one green. What the eye reads from there is
    // larger: drifts of dry and rank ground hundreds of metres across, and on hillsides the gullies
    // and ribs that run down them. All of it is fixed in the world and comes in with distance.
    let far_w = smoothstep(70.0, 450.0, dist);
    // The drifts come from fields that exist already. The widest is the noise that places the woods
    // (kilometres; from the vertex): open ground is ranker towards the trees and in glades, drier out
    // on the plain, and a wood changes tone from its edge to its heart. Then the moisture field
    // (315 and 160 m) and the field of the clearings (170 m, from the vertex).
    let mac = -(i.slow.x + 0.45) * 2.0;     // open ground: about -0.4 next to the trees, +0.5 far out
    let mac_c = (i.slow.x - 0.15) * 1.6;    // woods: about -0.5 at the edge, +0.5 in the heart
    let mac2 = moist_n * 0.7 + i.slow.y * 0.5;
    // the alpine zone: from where the trees begin to thin out (0) to the snow line (1)
    let tree_l = PL.bodies[b].biome0.zw;
    let snow_l = PL.bodies[b].biome1.zw;
    let alp = smoothstep(tree_l.x, snow_l.x, hc);
    // Gullies: the mesh carries them now (gully in planet.wgsl: a network that branches uphill and joins downhill);
    // the vertex hands on how much of a gully's bed it is (de.w), and the ground takes it from there: -1 in the bed
    // of a gully, about +0.3 on the rib between two. Darker, ranker or stonier beds and drier ribs read from far off,
    // and a little close up. (not on an alpine range or in canyon country: their own ribs and gullies)
    let gul_w = (0.6 + 0.4 * smoothstep(300.0, 1300.0, dist)) * select(0.0, 1.0, (flags & 2u) != 0u) * (1.0 - smoothstep(0.0, 0.4, i.mesa.y));
    let gv = 0.3 - 1.3 * i.de.w;
    let gul_g = vec3f(0.0);
    // earth banks far away read as overgrown, but not above the trees or in the bed of a gully
    let bare_far = clamp(alp * 0.9 + gul_w * smoothstep(0.0, 0.8, -gv) * 0.5, 0.0, 1.0);
    // far slopes are smoother in the mesh than they are: bedrock shows a little sooner there, in
    // gully beds first, and sooner still above the trees
    let far_rk = gul_w * (0.03 * smoothstep(300.0, 1300.0, dist) + 0.07 * smoothstep(0.0, 0.8, -gv)) + alp * (0.12 + 0.08 * (patch_n - 0.5)) + i.mesa.y * (0.22 + 0.08 * (patch_n - 0.5)) + i.mesa.z * 0.36;

    // The weights of the layers that are laid further down, needed here already: the relief is
    // traced through whichever of them covers this spot.
    // Bare soil: worn patches, steep earth banks, thin ground under dense canopy.
    // Litter and turf creep off slopes steeper than about 26 degrees and are gone by 38 (a town's banks are sown).
    let soil_w = clamp(smoothstep(0.60, 0.88, patch_n + forest * 0.12 + crown_w * 0.10 - hollow * 0.15) * mix(0.40 * (1.0 - 0.8 * smoothstep(50.0, 260.0, dist)), 0.9, forest) + smoothstep(0.10, 0.21, slope + (patch_n - 0.5) * 0.07 - 0.2 * bs.b.w) * 0.9 * (1.0 - 0.85 * tended.y), 0.0, 1.0);
    // (biomes with rock pavement show bedrock on level ground too: lava, summits, desert floors)
    // (blown sand lies at its angle of repose: the slip face of a dune is sand, not bedrock)
    let rock_w = max(smoothstep(0.23, 0.34, slope + far_rk + (var1 - 0.5) * 0.10 - 0.12 * bs.b.w), step(0.001, bs.e.y) * smoothstep(-0.08, 0.08, (var1 * 0.5 + patch_n * 0.5) * 1.3 - 0.15 - (1.0 - bs.e.y)));
    // Scree lies in patches at the angle of repose (about 33 to 40 degrees), below the rock that sheds it.
    // (biomes: a shore of mud, peat or bedrock has no strand of sand and gravel)
    let strand = select(1.0, (1.0 - smoothstep(0.08, 0.3, bs.e.z)) * (1.0 - smoothstep(0.3, 0.6, bs.e.y)), bio);
    var peb_w = clamp(smoothstep(0.15, 0.24, slope + (var2 - 0.5) * 0.1 - 0.14 * bs.b.w) * smoothstep(mix(0.50, 0.66, forest), mix(0.66, 0.78, forest), var2 + (patch_n - 0.5) * 0.4) * 0.85 * (1.0 - tended.y) + select(0.0, (1.0 - smoothstep(wl + 0.8, wl + 2.6, h + var2)) * strand, wet_world), 0.0, 1.0);
    // scree chutes in the gullies of high ground, and scree fields above the trees
    let scree_far = smoothstep(0.42, 0.80, gul_w * (-gv) * 0.30 + alp * 0.85 + slope * 1.4 + (var2 - 0.5) * 0.3) * max(gul_w, alp) * 0.9;
    peb_w = max(peb_w, scree_far);
    // a canyon's walls are rock, with talus at the foot and debris on the ledges: no turf on every bed
    peb_w = max(peb_w, i.mesa.z * 0.55 * smoothstep(0.10, 0.22, slope) * (1.0 - smoothstep(0.34, 0.52, slope)));
    // (a stony patch of a biome: from further off it is stones with grass and soil between them, so its edge
    // widens and it covers less, where the biome has grass to show between them; nobody leaves stones in a lawn)
    if (bio) {
        let pf = smoothstep(25.0, 200.0, dist) * smoothstep(0.02, 0.35, bs.a.w);
        peb_w = max(peb_w, step(0.001, bs.e.x) * smoothstep(-0.10 - 0.14 * pf, 0.10 + 0.14 * pf, (var2 * 0.6 + patch_n * 0.4) * 1.3 - 0.15 - (1.0 - bs.e.x)) * mix(0.9, 0.5, pf) * (1.0 - tended.y));
    }
    // The rock of the region (rock_kind): bedrock, and the scree and shingle it breaks into.
    var rk_k = vec4f(0.0, 1.0, 0.0, 0.0);
    var rk_red = 0.0;
    var rk_tint = vec3f(1.0);
    if (rock_w > 0.0 || peb_w > 0.0) {
        let dp = wpos_add(wp, (up * rot) * (-h));
        rk_k = rock_kind(b, dp);
        // (canyon country is cut in bedded red sandstone, whatever the region's rock)
        rk_k = mix(rk_k, vec4f(0.0, 0.0, 1.0, 0.0), i.mesa.x);
        if (rk_k.z > 0.0) { rk_red = max(smoothstep(-0.30, 0.30, vnoise3(dp, 1, 12u, body_seed(b) ^ 0x55u).x), 0.6 * i.mesa.x); }
        rk_tint = rock_tint(rk_k, rk_red);
    }
    // Sand at the waterline.
    let sand_w = select(0.0, (1.0 - smoothstep(wl + 0.2, wl + 1.3, h + (var2 - 0.5) * 0.6)) * strand, wet_world);

    var under = 0.0;      // how deep in the relief the view ray ended (0 top, 1 bottom)
    var relief_sun = 1.0; // sunlight left by the relief's own shadow
    // the view and sun directions along the surface, and how far the relief still reaches (see ground_trace)
    let rv = -i.rel / max(dist, 1e-3);
    let rvn = dot(rv, geo_n);
    let rvt = rv - geo_n * rvn;
    let rsn = dot(G.sun_dir.xyz, geo_n);
    let rst = G.sun_dir.xyz - geo_n * rsn;
    let relief_near = (1.0 - smoothstep(8.0, 15.0, dist)) * smoothstep(0.02, 0.12, rvn);
    if (near_w > 0.0) {
        // Bend the tile lattice (4 m waves, about 10 cm) so the near tile does not repeat in straight rows.
        let wv = vnoise3(wp, 1, 2u, 19u).yw * (0.05 / tile_far) * near_w;
        uvf += wv;
        p3 += vec3f(wv.x, 0.0, wv.y);
        // Relief of what lies on level ground (rock traces its own, below): the layer that covers this
        // spot, and less of it the less sure that is, so the depth closes at the border between two
        // materials instead of jumping there.
        if (relief_near > 0.0 && steep < 1.0) {
            var pl = select(G_TURF, select(G_LITTER, G_NEEDLES, conif > 0.5), forest > 0.5);
            var sure = smoothstep(0.0, 0.5, abs(forest - 0.5) * 2.0);
            // (in the order the layers are laid: each covers the ones before it)
            var bare_e = 0.0;
            if (bio) { let tb = bs.a.w * 1.4 - 0.2; bare_e = smoothstep(tb - 0.2, tb + 0.2, patch_n * 0.55 + var2 * 0.45); }
            if (bare_e > 0.5) { pl = select(G_SOIL, G_SAND, bs.b.w > 0.5); sure = smoothstep(0.5, 0.85, bare_e); } else { sure *= 1.0 - smoothstep(0.15, 0.5, bare_e); }
            if (soil_w > 0.5) { pl = G_SOIL; sure = smoothstep(0.5, 0.85, soil_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, soil_w); }
            if (peb_w > 0.5) { pl = G_PEBBLES; sure = smoothstep(0.5, 0.85, peb_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, peb_w); }
            sure *= 1.0 - smoothstep(0.15, 0.5, rock_w);
            if (sand_w > 0.5) { pl = G_SAND; sure = smoothstep(0.5, 0.85, sand_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, sand_w); }
            let depth = ground_relief(pl).x * relief_near * (1.0 - steep) * sure;
            if (depth > 0.001) {
                let on = clamp(depth / 0.002, 0.0, 1.0);
                let rl = ground_trace(pl, uvf * TILE_FAR_MUL, dxf * TILE_FAR_MUL, dyf * TILE_FAR_MUL, 1.0 / TILE_NEAR, rvt.xz, rvn, rst.xz, rsn, depth);
                let shift = rl.off / TILE_FAR_MUL;
                uvf += shift;
                p3 += vec3f(shift.x, 0.0, shift.y);
                under = (1.0 - rl.h) * on;
                relief_sun = mix(1.0, rl.sun, on);
            }
        }
    }

    // Forest floor: broadleaf litter or needle carpet; open ground: turf.
    // (layers whose weight is zero are never sampled: no turf under closed forest, no litter in the open)
    var g: GroundTex;
    if (forest < 1.0) { g = ground_layer(G_TURF, uvf, dxf, dyf, near_w, FAR_SOFT); }
    // dry/lush colour drift across meadows
    g.a = vec4f(g.a.rgb * mix(vec3f(0.34, 0.50, 0.44), vec3f(0.52, 0.60, 0.50), var1) * mix(vec3f(1.0), vec3f(1.2, 1.08, 0.8), smoothstep(0.62, 0.9, var2) * 0.5), g.a.a);
    // beyond the reach of the grass blades the ground has to carry their colour itself (sunlit
    // canopy of blades, paler and yellower than the thatch between them), or the meadow changes
    // tone where the blades thin out; right under the camera the thatch is darker so blades read
    let blade_w = smoothstep(G.misc.y * 0.3, G.misc.y * 0.95, dist) * (1.0 - smoothstep(0.13, 0.23, slope));
    // A far meadow takes its tone from the land, not from blots of noise: slopes drain and bleach
    // (the sunny side most), convex brows and high ground are thin and pale, hollows and the
    // shaded side stay rank and dark, wet ground is lush. Noise only adds a faint grain on top:
    // five octaves from 50 m down to 3 m, already evaluated above.
    let grain = (var1 - 0.5) * 0.9 + (patch_n - 0.5) * 0.6 + (var2 - 0.5) * 0.45;
    let cdx = dpdx(i.rel);
    let cdy = dpdy(i.rel);
    // mean curvature from the interpolated normal: + on brows and ridges, - in hollows (about 40 m radius = 1)
    let curv = clamp((dot(dpdx(geo_n), cdx) / max(dot(cdx, cdx), 1e-6) + dot(dpdy(geo_n), cdy) / max(dot(cdy, cdy), 1e-6)) * 40.0, -1.0, 1.0);
    let sunny = smoothstep(0.0, 0.2, -geo_n.z) * smoothstep(0.01, 0.08, slope);
    // (biomes whose grass is straw-coloured are dry everywhere, not only on their sunny brows)
    let dry_bio = select(0.0, smoothstep(1.02, 1.30, bs.a.r / max(bs.a.g, 0.01)), bio);
    let dryness = max(dry_bio, clamp(smoothstep(0.015, 0.16, slope) * (0.42 + 0.38 * sunny - 0.30 * shady) + 0.30 * curv + 0.22 * smoothstep(wl + 30.0, wl + 320.0, h) - (moist - 0.5) * 0.55 + grain * 0.30 + 0.12 + far_w * (mac * 0.85 - mac2 * 0.90) + gul_w * gv * 0.30 + alp * 0.40, 0.0, 1.0));
    var canopy_c = mix(vec3f(0.044, 0.092, 0.028), vec3f(0.118, 0.126, 0.058), dryness) * (1.0 + 0.32 * grain);
    if (far_w > 0.0) {
        // cured, straw-coloured drifts where it is driest; rank dark sward on low wet ground and in
        // gully beds; thin turf with the soil showing through on poor ground
        canopy_c = mix(canopy_c, vec3f(0.200, 0.172, 0.076) * (1.0 + 0.32 * grain), smoothstep(0.45, 0.95, dryness + mac * 0.25) * far_w * 0.45);
        let rank = max(smoothstep(0.34, 0.0, dryness), gul_w * smoothstep(0.2, 0.9, -gv) * 0.7);
        canopy_c *= mix(vec3f(1.0), vec3f(0.64, 0.78, 0.72), rank * far_w);
        // (seen through a kilometre of grass stems and seed heads a meadow is olive, not lawn green)
        canopy_c *= mix(vec3f(1.0), vec3f(1.04, 0.90, 0.94), far_w);
        let thin = smoothstep(0.30, 0.75, mac * 0.5 - mac2 * 0.6 + (patch_n - 0.5) * 0.6 + slope * 1.5 + alp * 0.4);
        canopy_c = mix(canopy_c, vec3f(0.115, 0.092, 0.060) * (0.85 + 0.3 * var2), thin * far_w * 0.55);
    }
    // worn ground: rare and small
    canopy_c = mix(canopy_c, vec3f(0.092, 0.086, 0.052), smoothstep(0.90, 0.98, patch_n + (var2 - 0.5) * 0.3) * 0.3);
    // (straw-coloured biomes: the thatch underfoot is cured too)
    // (and from a distance cured grass is pale straw, not the olive of a drought-stressed lawn)
    if (dry_bio > 0.0) { g.a = vec4f(mix(g.a.rgb, vec3f(dot(g.a.rgb, vec3f(0.3, 0.6, 0.1))) * vec3f(1.60, 1.48, 1.0), dry_bio * 0.9), g.a.a); canopy_c = mix(canopy_c, vec3f(0.19, 0.20, 0.19) * (1.0 + 0.32 * grain), dry_bio * 0.85); }
    // seasons: the thatch and the far sward go the way of the blades (common.wgsl), patch by patch
    if (g_sea.y + g_sea.z > 0.0) {
        let sr = clamp(0.5 + (var2 - 0.5) * 1.1 + (patch_n - 0.5) * 0.5, 0.0, 1.0);
        // (season_grass shades each blade by fract(r * 7.31): on a smooth field that would draw
        // contour rings, so blend two values of r that land on the same shade)
        let sq = sr * 7.31 - 0.5;
        let r0 = (floor(sq) + 0.5) / 7.31;
        let r1 = r0 + 1.0 / 7.31;
        g.a = vec4f(mix(season_grass(g.a.rgb, r0, g_sea), season_grass(g.a.rgb, r1, g_sea), fract(sq)), g.a.a);
        canopy_c = mix(season_grass(canopy_c, r0, g_sea), season_grass(canopy_c, r1, g_sea), fract(sq));
    }
    // Wind crossing the land: the gusts that bend the near blades (grass.wgsl) also run over the far sward, as a
    // paler, yellower sheen (the blades laid over show their undersides and catch the sky); and over the far
    // crowns of the woods below (wood_far). The same gust field and the same speed, so the wave runs on unbroken
    // from the blades at the feet to the far hillside.
    var gust_far = 0.0;
    if (dist > 18.0 && G.fog.w > 0.05) {
        gust_far = wind_gust_far(G.cam_pos.xz + i.rel.xz, G.cam_pos.w) * min(G.fog.w, 1.5) * smoothstep(18.0, 60.0, dist);
        canopy_c = mix(canopy_c, canopy_c * vec3f(1.42, 1.38, 1.18) + vec3f(0.010, 0.010, 0.004), gust_far);
    }
    // (a far hillside too steep for the blades is still grass to the eye: the same sward, not the turf tile's green)
    g.a = vec4f(mix(g.a.rgb * mix(0.82, 1.0, smoothstep(2.0, 14.0, dist)), canopy_c, max(blade_w, far_w * 0.9) * 0.80), g.a.a);
    var bare_w = 0.0;
    var scrub_w = 0.0;
    var crack = 0.0;      // sun cracks in dry mud and the seams of a salt crust
    if (bio) {
        g.a = vec4f(g.a.rgb * bs.a.rgb, g.a.a);
        if (tended.y > 0.0) {
            // mown turf is cut to its pale stems: duller than the meadow, straw in it, uneven from one yard to the next
            let k = dot(g.a.rgb, vec3f(0.3, 0.6, 0.1));
            let dull = mix(vec3f(k * 0.98, k * 1.06, k * 0.56), vec3f(k * 1.35, k * 1.12, k * 0.62), smoothstep(0.35, 0.75, var2 * 0.6 + patch_n * 0.4));
            g.a = vec4f(mix(g.a.rgb, dull, 0.72 * tended.y), g.a.a);
        }
        // the turf of dry grassland is cured straw and grey thatch with a little green at its roots, not a lawn
        let cured = smoothstep(1.06, 1.18, bs.a.r / max(bs.a.g, 0.05)) * smoothstep(0.2, 0.55, bs.e.w);
        g.a = vec4f(mix(g.a.rgb, dot(g.a.rgb, vec3f(0.3, 0.6, 0.1)) * vec3f(1.40, 1.12, 0.70), 0.75 * cured), g.a.a);
        // open ground that the biome leaves bare, in patches: soil or sand in the biome's colour
        let tb = bs.a.w * 1.4 - 0.2;
        // (the edge is ragged, grass thinning over a few metres rather than a cut line: var1 roughs it up)
        // (and wider still further off, where one pixel spans the whole fringe)
        let bfar = smoothstep(25.0, 200.0, dist);
        bare_w = smoothstep(tb - 0.24 - 0.12 * bfar, tb + 0.30 + 0.12 * bfar, patch_n * 0.55 + var2 * 0.45 + (var1 - 0.5) * 0.10 + 0.22 * cured * hollow);
        if (bare_w > 0.0) {
            let bl = select(G_SOIL, G_SAND, bs.b.w > 0.5);
            var br = ground_layer(bl, uvf, dxf, dyf, near_w, FAR_SOFT);
            let avg = textureSampleLevel(ground_a, ground_samp, vec2f(0.5), bl, 9.0).rgb;
            var tone = 1.0;
            // sand: grain and wind ripples fixed in the world
            let sandy = bare_w * smoothstep(0.4, 0.6, bs.b.w);
            // a slip face is fresh, loose sand at the angle of repose: a shade deeper than the wind-packed flats
            tone *= 1.0 - 0.2 * sandy * smoothstep(0.07, 0.13, slope);
            let grain_w = (1.0 - smoothstep(0.05, 0.16, fpx)) * sandy;
            if (grain_w > 0.0) {
                let gn = vnoise3(wp, 5, 0u, 61u);
                tone *= 1.0 + 0.08 * gn.x * grain_w;
                lump_g += gn.yzw * (0.04 * grain_w);
            }
            // a salt crust is not blown sand: no ripples, but polygons a metre or two across with raised seams;
            // dry mud between desert shrubs cracks into plates a hand or two wide
            let salt = sandy * smoothstep(0.55, 0.70, dot(bs.b.rgb, vec3f(0.3, 0.6, 0.1))) * smoothstep(0.5, 0.9, bs.e.w);
            let flat_w = 1.0 - smoothstep(0.03, 0.09, slope);
            let salt_w = salt * flat_w * (1.0 - smoothstep(0.02, 0.07, fpx));
            if (salt_w > 0.0) {
                let cs = cells3(wp, 1, 1u, 64u);
                let seam = 1.0 - smoothstep(0.0, 0.07, cs.x);
                tone *= 1.0 + salt_w * (0.10 * seam + 0.07 * (cs.y - 0.5));
                crack = -0.5 * seam * salt_w;
            }
            let mud_w = bare_w * (1.0 - smoothstep(0.3, 0.6, bs.b.w)) * smoothstep(0.3, 0.7, bs.e.w) * flat_w * (1.0 - smoothstep(0.006, 0.02, fpx)) * smoothstep(0.35, 0.6, var2);
            if (mud_w > 0.0) {
                let cs = cells3(wp, 3, 0u, 65u);
                let gap = 1.0 - smoothstep(0.02, 0.07, cs.x);
                // The cracks are open to MUD_CRACK_M: the same rule as ground_trace, on a height field
                // that is a formula. Where the view ray, carried down to the floor of the crack, is
                // still inside it the floor shows (dark, and lit only if the sun's ray gets down there
                // too); where it is not, the eye is on the far wall.
                var floor_w = gap;
                var wall_w = 0.0;
                let cd = MUD_CRACK_M * relief_near;
                if (cd > 0.001 && gap > 0.0) {
                    let cf = cells3(wpos_from_rel(b, i.rel - rvt * (cd / max(rvn, 0.28))), 3, 0u, 65u);
                    let gf = 1.0 - smoothstep(0.02, 0.07, cf.x);
                    let on = clamp(cd / 0.004, 0.0, 1.0);
                    floor_w = gap * mix(1.0, gf, on);
                    wall_w = gap * (1.0 - gf) * on;
                    if (rsn > 0.02) {
                        let cl = cells3(wpos_from_rel(b, i.rel - rvt * (cd / max(rvn, 0.28)) + rst * (cd / max(rsn, 0.22))), 3, 0u, 65u);
                        relief_sun = min(relief_sun, 1.0 - mud_w * floor_w * on * smoothstep(0.02, 0.07, cl.x));
                    }
                    under = max(under, floor_w * on * mud_w);
                }
                // (the wall that faces the eye is lit when the sun stands behind the eye)
                let wall_lit = smoothstep(-0.2, 0.5, dot(rvt, rst) / max(length(rvt) * length(rst), 1e-4));
                tone *= 1.0 - mud_w * (0.45 * floor_w + wall_w * mix(0.40, -0.06, wall_lit) - 0.10 * (cs.y - 0.5));
                crack = gap * mud_w;
            }
            // (a ripple 15 cm long needs six pixels or more: with fewer, at mid distance, the crests beat against
            // the pixel grid in broad bands (W12); where they fade, their mean brightening stays)
            let rip_on = sandy * (1.0 - salt) * (1.0 - smoothstep(0.05, 0.2, slope));
            let rip_w = (1.0 - smoothstep(0.008, 0.025, fpx)) * rip_on;
            tone *= 1.0 + 0.00875 * (rip_on - rip_w);
            if (rip_w > 0.0) {
                // wind ripples 15 cm apart, crests across the wind like the dunes' (see shape_extra) and nearly
                // straight: they bend over metres, not within one step (phase is exact: the lattice wraps on whole waves)
                let rp = vec3f(wp.i & vec3i(63)) + wp.f;
                let ph = dot(rp, vec3f(1.0, 7.0, 2.0)) * (58.0 * 6.2831853 / 64.0) + vnoise3(wp, 1, 2u, 62u).x * 7.0;
                // sharp crests, wide troughs
                let rs = sin(ph);
                tone *= 1.0 + 0.05 * (rs + 0.35 * rs * rs) * rip_w;
                lump_g += vec3f(1.0, 7.0, 2.0) * (cos(ph) * 0.011 * rip_w);
            }
            br.a = vec4f(bs.b.rgb * clamp(br.a.rgb / max(avg, vec3f(0.01)), vec3f(0.5), vec3f(1.6)) * tone * mix(0.86 + 0.28 * var1, 0.93 + 0.14 * var1, sandy), br.a.a);
            // Seen from further off a bare patch in grassland is not clean soil: tufts, moss and dead grass cover
            // part of it and the soil shows through in between, so its colour sits between the two and its edge is
            // soft. Up close the height blend keeps the soil and turf apart crisply; past about 30 m the patch fades
            // into the grass (the open ground of biomes with little grass cover (bs.a.w), dune seas among them, keeps its colour; sandy
            // patches in grassland fade like soil ones).
            let veil = smoothstep(25.0, 160.0, dist) * smoothstep(0.02, 0.35, bs.a.w);
            br.a = vec4f(mix(br.a.rgb, mix(br.a.rgb, g.a.rgb, 0.6) * vec3f(0.93, 0.96, 1.0), veil), br.a.a);
            let hb = hblend(g, br, bare_w);
            let soft_w = bare_w * (1.0 - 0.45 * veil);
            let lin = GroundTex(mix(g.a, br.a, soft_w), mix(g.b, br.b, soft_w), mix(g.w, br.w, soft_w));
            let lin_k = smoothstep(18.0, 60.0, dist);
            g = GroundTex(mix(hb.a, lin.a, lin_k), mix(hb.b, lin.b, lin_k), mix(hb.w, lin.w, lin_k));
        }
        // Low woody cover between the grass: heather, sage, maquis, dwarf shrubs. Clumps a metre
        // or two across (the lumps of the ground are the clumps), gathered in drifts of 10 to 50 m.
        if (bs.f.w > 0.0) {
            let st = 0.5 + (0.5 - bs.f.w) * 0.6;
            // Up close a clump is a clump with a sharp edge. Further off a drift is shrubs with grass between them,
            // thinning out towards its edge: the edge widens and the drift covers about half the ground, so from
            // the air it is a soft darker tone in the grass, not a blot cut out of it.
            let sfar = smoothstep(20.0, 140.0, dist);
            let sedge = 0.05 + 0.17 * sfar;
            scrub_w = smoothstep(st - sedge, st + sedge, var1 * 0.55 + patch_n * 0.25 + (tuss * 0.5 + 0.5) * 0.2 + sward * 0.08);
            let sc = bs.f.rgb * (0.72 + 0.56 * var2) * mix(1.0, 0.55 + 0.9 * g.a.a, near_w);
            g.a = vec4f(mix(g.a.rgb, sc, scrub_w * mix(0.82, 0.50, sfar)), g.a.a);
            lump_g *= 1.0 + 1.4 * scrub_w;
        }
    }
    if (forest > 0.0) {
        var fl: GroundTex;
        if (conif < 0.98) { fl = ground_layer(G_LITTER, uvf, dxf, dyf, near_w, FAR_SOFT); }
        if (conif > 0.02) {
            let nd = ground_layer(G_NEEDLES, uvf, dxf, dyf, near_w, FAR_SOFT);
            if (conif < 0.98) { fl = hblend(fl, nd, smoothstep(0.25, 0.75, conif + (patch_n - 0.5) * 0.5)); } else { fl = nd; }
        }
        // weathered leaves are dull grey-brown: most of the orange has gone by the time they lie flat
        let fl_l = dot(fl.a.rgb, vec3f(0.3, 0.6, 0.1));
        fl.a = vec4f(mix(vec3f(fl_l) * vec3f(1.20, 1.0, 0.66), fl.a.rgb, 0.40) * 1.12, fl.a.a);
        if (forest < 1.0) { g = hblend(g, fl, forest); } else { g = fl; }
    }
    // Bare soil (soil_w, above).
    if (soil_w > 0.0) { var so = ground_steep(G_SOIL, ground_layer(G_SOIL, uvf, dxf, dyf, near_w, FAR_SOFT), p3, d3x, d3y, geo_n, near_w, steep, FAR_SOFT); so.a = vec4f(mix(mix(so.a.rgb, vec3f(dot(so.a.rgb, vec3f(0.3, 0.6, 0.1))), 0.35 * forest) * vec3f(0.74, 0.76, 0.80), mix(mix(vec3f(0.060, 0.070, 0.036) * (0.8 + 0.4 * var2), mix(g.a.rgb, canopy_c, 0.5) * 0.85, 0.5), vec3f(0.135, 0.115, 0.088) * (0.85 + 0.3 * var2), bare_far), smoothstep(35.0, 170.0, dist) * 0.88), so.a.a); g = hblend(g, so, soil_w); }
    // Moss carpets where it is damp and shaded.
    // Moss carpets where it is damp and shaded: wet ground, hollows, the shaded side of slopes.
    // frayed edge: cushions break up into islands over the last half metre
    let fray = mix(0.5, g.a.a, near_w);   // the relief of whatever lies there already
    let moss_raw = moist * 0.35 + var2 * 0.45 + hollow * 0.20 + shady * 0.05 - slope * 0.5;
    // ragged edge: the carpet keeps to the hollows and breaks off on the crowns of the 2 m lumps;
    // closer in, the relief of the litter itself frays it into bays and outlying cushions
    var rag = -0.10 * crown_w;
    // (one octave of 80 cm noise, only in the thin band where the carpet ends and only in the middle distance)
    if (dist < 45.0 && abs(moss_raw - 0.75) < 0.14) { rag += vnoise3(wp, 5, 2u, 31u).x * 0.22; }
    // (moss needs living, damp ground: none on sand, salt, lava or snow)
    let moss_w = smoothstep(0.70, 0.80, moss_raw + rag + (fray - 0.5) * 0.24) * (0.35 + 0.65 * forest) * select(1.0, smoothstep(0.35, 0.8, bs.a.w) * (1.0 - bs.b.w) * (1.0 - bs.d.z) * (1.0 - smoothstep(0.2, 0.6, bs.e.w)), bio);
    // ... and on the ledges and tops of damp rock
    let rock_moss = select(0.0, smoothstep(0.50, 0.75, moist * 0.6 + var2 * 0.45 + shady * 0.25 + forest * 0.1) * (1.0 - smoothstep(0.26, 0.40, slope)) * (1.0 - smoothstep(0.2, 0.6, bs.e.w)) * (1.0 - bs.d.z), rock_w > 0.0);
    var ms: GroundTex;
    if (moss_w > 0.0 || rock_moss > 0.0) {
        ms = ground_layer(G_MOSS, uvf, dxf, dyf, near_w, FAR_SOFT);
        ms.a = vec4f(mix(vec3f(dot(ms.a.rgb, vec3f(0.3, 0.6, 0.1))), ms.a.rgb, 0.6) * 0.72, ms.a.a);
        // from a distance a carpet is never clean green: fallen leaves lie all over it
        ms.a = vec4f(mix(ms.a.rgb, mix(ms.a.rgb * 1.25, g.a.rgb, 0.5), smoothstep(9.0, 40.0, dist) * 0.8), ms.a.a);
    }
    // height (metres) by which moss cushions and stones stand above the floor: shaded as relief below
    var proud = 0.0;
    let close = 1.0 - smoothstep(14.0, 30.0, dist);   // where that relief is worth shading
    var moss_m = 0.0;
    if (moss_w > 0.0) {
        let hm = hmask(g, ms, moss_w, 2.2);
        g = hproud(g, ms, hm, near_w);
        moss_m = hm.x;
        proud += clamp(hm.y * 0.45 + 0.5, 0.0, 1.0) * (0.035 + 0.03 * ms.a.a);
        // inside the carpet: cushions a hand or two across, lit on their crowns and dark between
        if (close > 0.0 && hm.x > 0.0) {
            let cu = vnoise3(wp, 3, 0u, 29u);
            lump_g += cu.yzw * (0.035 * hm.x * close);
            g.a = vec4f(g.a.rgb * mix(1.0, 0.74 + 0.5 * smoothstep(-0.6, 0.6, cu.x), hm.x * close), g.a.a);
        }
    }
    // Scree and stream gravel.
    // (peb_w, above)
    if (peb_w > 0.0) { var pb = ground_steep(G_PEBBLES, ground_layer(G_PEBBLES, uvf, dxf, dyf, near_w, FAR_SOFT * 4.0), p3, d3x, d3y, geo_n, near_w, steep, FAR_SOFT * 4.0); // damp stones under trees are dark; between the stones it is darker still (they stand a few centimetres proud)
        let gap = mix(1.0, mix(0.52, 1.08, smoothstep(0.25, 0.62, pb.a.a)), near_w);
        pb.a = vec4f(mix(pb.a.rgb * mix(0.62, 0.40, forest) * mix(vec3f(1.0), vec3f(0.92, 0.97, 0.90), forest) * gap, g.a.rgb * 0.9, smoothstep(120.0, 500.0, dist) * 0.6 * (1.0 - 0.75 * alp)), pb.a.a);
        pb.a = vec4f(pb.a.rgb * bs.c.rgb, pb.a.a);
        // (biomes: a stone pavement to the horizon must not show its tile: beyond 6 to 24 m it keeps its tone, not its stones)
        if (bio && dist > 6.0) { pb.a = vec4f(mix(pb.a.rgb, mix(textureSampleLevel(ground_a, ground_samp, vec2f(0.5), G_PEBBLES, 9.0).rgb * mix(0.62, 0.40, forest) * bs.c.rgb, bs.b.rgb * 0.78, bs.e.w * 0.7) * (0.80 + 0.40 * var1), smoothstep(6.0, 24.0, dist) * 0.88), pb.a.a); pb.w *= 1.0 - 0.8 * smoothstep(6.0, 24.0, dist); }
        pb.a = vec4f(pb.a.rgb * mix(vec3f(1.0), rk_tint, 0.8), pb.a.a);
        pb.b = vec4f(pb.b.xyz, pb.b.w * mix(1.0, gap, 0.7)); let hm = hmask(g, pb, peb_w, 3.0); g = hproud(g, pb, hm, near_w); proud = proud * (1.0 - hm.x) + clamp(hm.y * 0.45 + 0.5, 0.0, 1.0) * (0.01 + 0.04 * pb.a.a); }
    // Bedrock on steep slopes.
    // Bedrock where nothing loose can stay (from about 40 degrees).
    var strata_n = geo_n;
    var strata_w = 0.0;
    var joint_g = vec3f(0.0);   // relief of opened rock joints (body space)
    // height covered by a pixel: what the beds have to stay wider than. From the distance and the
    // angles, not from screen derivatives of the height (those are constant over each mesh triangle,
    // and everything faded by them showed the triangles as blocks).
    let bed_px = dist * 1.6 * G.screen.w * sqrt(max(slope * (2.0 - slope), 0.0));
    var bed_y = h;
    // how strongly this rock is bedded and jointed, and how much of the texture's blocks it keeps
    let rk_bed = dot(rk_k, vec4f(0.10, 1.0, 0.75, 0.15));
    let rk_joint = dot(rk_k, vec4f(0.50, 1.0, 0.30, 0.70));
    let rk_flat = dot(rk_k, vec4f(0.90, 0.0, 0.50, 0.50));
    if (rock_w > 0.0) {
        // always projected from the sides: beds stay level whichever way the face looks
        var rk0: GroundTex;
        // Beds are never ruled lines: they dip, roll and pinch over a few metres.
        // (at every distance: a cut-off made the beds jump where the camera crossed it)
        {
            let rw = vnoise3(wp, 1, 4u, 41u).yzw * 0.55;
            p3 += vec3f(rw.x * 0.3, rw.y + rw.z * 0.5, rw.z * 0.3) / tile_far;
        }
        // (p3 wraps by whole tiles as the camera moves; the dip has to count those tiles, or every
        // 15 m of walking the beds of the whole face jumped 2.6 m)
        let tiles_gone = floor(G.cam_pos.xz / tile_far);
        p3 = vec3f(p3.x, p3.y + (p3.x + tiles_gone.x) * 0.17 - (p3.z + tiles_gone.y) * 0.11, p3.z);
        // Stepped bedding: beds, benches and terraces, all lying
        // in one gently rolling bedding plane (see rock_strata). Done before the texture is laid:
        // the texture's own blocks and cracks then sit on the steps.
        var st_lit = 1.0;
        var st_occ = 1.0;
        var st_soil = 0.0;
        var st_side = smoothstep(0.05, 0.16, slope);   // 1: rock laid from the side, 0: from above
        var st_nopom = 0.0;
        var st_n = geo_n;
        var st_nw = 0.0;
        var st_lip = 0.0;
        {
            let dipn = vnoise3(wp, 1, 6u, 45u);
            var yb = h + dipn.x * 6.0;
            // (the beds of an alpine range are folded: they dip this way and that over a kilometre or so (the slow
            // field that places the woods, already at hand), so their outcrops cross a face at an angle instead of
            // following its contours)
            yb += i.slow.x * 110.0 * i.mesa.y;
            var broken = 0.0;
            // ledges wander and break off along the face
            {
                let wob = vnoise3(wp, 3, 3u, 46u);
                // (sandstone is laid flat: its beds wander a third as much, or they read as wind ripples)
                yb += wob.x * 0.30 * (1.0 - 0.65 * rk_k.z);
                broken = wob.x;
                // and their edges are chipped block by block
                if (dist < 60.0) { yb += vnoise3(wp, 9, 3u, 47u).x * (0.07 * (1.0 - smoothstep(35.0, 60.0, dist))); }
            }
            let bedn = normalize(up + (rot * dipn.yzw) * (6.0 / 64.0));
            let hraw = geo_n - bedn * dot(geo_n, bedn);
            let hdir = hraw / max(length(hraw), 1e-4);
            let ca = clamp(dot(geo_n, bedn), 0.0, 1.0);
            let sa = sqrt(max(1.0 - ca * ca, 0.0));
            let v = -i.rel / max(dist, 1e-3);
            let vh = dot(v, hdir);
            let vu = dot(v, bedn);
            let sh = dot(G.sun_dir.xyz, hdir);
            let su = dot(G.sun_dir.xyz, bedn);
            let riser_n = normalize(hdir + bedn * 0.22);
            // Near field: the beds are really cut into the sheet. Each bed (0.3 to 1.2 m thick) is a
            // step: its riser stands back from the sheet at the bed's foot and meets it at the top,
            // and the top of the bed below is the tread in front of it. The view ray is carried on
            // from the sheet to whichever of the two it meets, exactly; the rock texture, the normal
            // and the shadow of the riser are taken at that point.
            let tc = yb * (1.0 / 0.3);
            let near_bed = (1.0 - smoothstep(0.22, 0.65, bed_px * (1.0 / 0.3))) * smoothstep(0.0, 0.6, rock_w);
            var cut = 0.0;
            if (near_bed > 0.0) {
                let kc = i32(floor(tc));
                var lo = kc;
                for (var j = 0; j < 3; j++) { if ((lo & 3) == 0 || hashf(lo, 91, 71u) < 0.5) { break; } lo -= 1; }
                var hi = kc + 1;
                for (var j = 0; j < 3; j++) { if ((hi & 3) == 0 || hashf(hi, 91, 71u) < 0.5) { break; } hi += 1; }
                let bt = f32(hi - lo) * 0.3;
                let f = clamp((tc - f32(lo)) / f32(hi - lo), 0.0, 1.0);
                // one bed in four is flush with the sheet; ledges also die out along the face
                let stepped = step(0.25, hashf(lo, 17, 74u)) * smoothstep(-0.25, 0.25, broken + (hashf(lo, 23, 74u) - 0.5) * 0.7);
                cut = near_bed * stepped * rk_bed;
                if (cut > 0.0) {
                    // The steps are fixed on the rock: which part of a bed is riser and which is tread
                    // depends only on the angle of the face, never on where it is seen from (an earlier
                    // version carried the view ray into the step; the rock then slid as the player moved).
                    let cot = ca / max(sa, 0.2);
                    let rho = clamp(sa * sa, 0.22, 0.85);
                    let on_tread = f >= rho;
                    // distance from the riser along the tread, height above the tread on the riser
                    let q = (1.0 - f) / (1.0 - rho) * bt * cot;
                    let hr = f / rho * bt;
                    // Tread and riser meet in a worn, rounded lip (and in a tight inner corner): over a few
                    // centimetres the rock is laid half from above and half from the side, at one and the
                    // same point of the stone, so its cracks run on across the edge instead of jumping.
                    var side = 0.0;
                    var lip = 0.0;
                    if (on_tread) {
                        lip = 1.0 - smoothstep(0.0, 0.09, (f - rho) / (1.0 - rho) * bt * cot);
                        side = 0.5 * max(lip, 1.0 - smoothstep(0.0, 0.05, q));
                        st_n = normalize(mix(bedn, riser_n, 0.5 * lip));
                        if (su > 0.02 && sh < 0.0) { st_lit = 1.0 - cut * (1.0 - smoothstep(0.85, 1.15, q * su / max(bt * -sh, 1e-3))); }
                        st_occ = 1.0 - cut * 0.38 * (1.0 - smoothstep(0.0, 0.35 * bt, q));
                    } else {
                        lip = 1.0 - smoothstep(0.0, 0.09, (rho - f) / rho * bt);
                        side = 1.0 - 0.5 * max(lip, 1.0 - smoothstep(0.0, 0.05, hr));
                        st_n = normalize(mix(riser_n, bedn, 0.5 * lip));
                        st_occ = 1.0 - cut * 0.45 * (1.0 - smoothstep(0.0, 0.3 * bt, hr));
                    }
                    st_side = mix(st_side, side, cut);
                    st_nopom = cut;
                    st_lip = lip * cut;
                    st_nw = cut;
                }
            }
            // Further off the same staircase at larger scales is painted on (benches of about 3 m,
            // terraces of 14 m): the eye cannot tell the parallax there, only the light and shade.
            let far_w = smoothstep(35.0, 110.0, dist);
            let t1 = yb * (1.0 / 3.2) + 0.35 * sin(yb * 0.37 + 1.3) + 2.7;
            let t2 = yb * (1.0 / 14.0) + 0.30 * sin(yb * 0.09 + 0.4) + 5.1;
            var s2 = rock_strata(t2, bed_px * (1.0 / 14.0), 73u, sa, ca, sa, ca, sh, su);
            var s1 = rock_strata(t1, bed_px * (1.0 / 3.2), 72u, sa, ca, sa, ca, sh, su);
            // (painted beds come in stretches, not on every face from top to bottom, and fainter on the massive
            // rock of an alpine range: unbroken, they read as the grain of wood)
            let bed_far = far_w * rk_bed * (0.35 + 0.65 * smoothstep(-0.30, 0.15, dipn.x)) * (1.0 - 0.5 * i.mesa.y);
            s2.y *= bed_far;
            s1.y *= bed_far;
            bed_y = yb;
            var sn = geo_n;
            sn = mix(sn, mix(riser_n, bedn, s2.x), s2.y * 0.9);
            sn = mix(sn, mix(riser_n, bedn, s1.x), s1.y * 0.9);
            sn = mix(sn, st_n, st_nw);
            strata_n = normalize(sn);
            strata_w = rock_w;
            st_lit *= mix(1.0, s2.z, s2.y) * mix(1.0, s1.z, s1.y);
            st_occ *= (1.0 - 0.35 * s2.w * s2.y) * (1.0 - 0.45 * s1.w * s1.y);
            // wide treads hold soil and turf (a tread's run is thickness / tan of the face angle)
            let run = ca / max(sa, 0.05);
            st_soil = max(s2.x * s2.y * smoothstep(0.5, 2.0, run * 14.0), s1.x * s1.y * smoothstep(0.6, 1.6, run * 3.2)) * smoothstep(0.35, 0.50, var2 + (patch_n - 0.5) * 0.5) * 0.85 * smoothstep(90.0, 220.0, dist);
        }
        var pr = p3;
        var sunk = 0.0;
        // Relief: within 70 m the beds and blocks of the far tile really stand proud of the face.
        // Parallax occlusion along the view ray in the plane of the dominant side projection.
        // (the view-ray search through the rock's own relief is off: it made cracks slide with the camera)
        let pom_w = 0.0 * st_nopom;
        // The rule (ground_trace) instead: the open joints of the rock texture are 5 cm deep. One trace
        // for each projection the rock is laid from here, in that projection's own plane.
        var rk_ot = vec2f(0.0);
        var rk_ox = vec2f(0.0);
        var rk_oz = vec2f(0.0);
        var rk_h = 1.0;
        var rk_on = 0.0;
        {
            let depth = ground_relief(G_ROCK).x * relief_near * smoothstep(0.5, 0.85, rock_w);
            if (depth > 0.001) {
                rk_on = clamp(depth / 0.002, 0.0, 1.0);
                let wx = geo_n.x * geo_n.x / (geo_n.x * geo_n.x + geo_n.z * geo_n.z + 1e-5);
                let w_t = 1.0 - st_side;
                let w_x = st_side * wx;
                let w_z = st_side * (1.0 - wx);
                var hs = 0.0;
                var ss = 0.0;
                var ws = 0.0;
                let ro = vec2f(0.37, 0.61);   // (the far tile's shift, see ground_layer)
                if (w_t > 0.12) {
                    let rl = ground_trace(G_ROCK, p3.xz + ro, d3x.xz, d3y.xz, 1.0 / tile_far, rvt.xz, rvn, rst.xz, rsn, depth);
                    rk_ot = rl.off; hs += rl.h * w_t; ss += rl.sun * w_t; ws += w_t;
                }
                if (w_x > 0.12) {
                    let rl = ground_trace(G_ROCK, p3.zy + ro, d3x.zy, d3y.zy, 1.0 / tile_far, rvt.zy, rvn, rst.zy, rsn, depth);
                    rk_ox = rl.off; hs += rl.h * w_x; ss += rl.sun * w_x; ws += w_x;
                }
                if (w_z > 0.12) {
                    let rl = ground_trace(G_ROCK, p3.xy + ro, d3x.xy, d3y.xy, 1.0 / tile_far, rvt.xy, rvn, rst.xy, rsn, depth);
                    rk_oz = rl.off; hs += rl.h * w_z; ss += rl.sun * w_z; ws += w_z;
                }
                if (ws > 0.0) {
                    rk_h = hs / ws;
                    relief_sun = min(relief_sun, mix(1.0, ss / ws, rk_on));
                }
            }
        }
        if (pom_w > 0.0) {
            let v = -i.rel / max(dist, 1e-3);
            let use_x = geo_n.x * geo_n.x > geo_n.z * geo_n.z;
            let va = select(abs(v.z), abs(v.x), use_x);
            // at grazing angles the few steps would show as stairs: let the relief sink back there
            let step3 = -v / max(va, 0.45) * (ROCK_RELIEF * pom_w * smoothstep(0.22, 0.5, va) * smoothstep(0.40, 0.80, abs(dot(v, geo_n))) / tile_far);
            let gdx = select(d3x.xy, d3x.zy, use_x);
            let gdy = select(d3y.xy, d3y.zy, use_x);
            var t0 = 0.0;
            var d0 = 0.0;
            var t1 = 1.0;
            var d1 = 1.0;
            for (var k = 1; k <= 6; k++) {
                let t = f32(k) / 6.0;
                let q = p3 + step3 * t;
                let hq = textureSampleGrad(ground_a, ground_samp, select(q.xy, q.zy, use_x) + vec2f(0.37, 0.61), G_ROCK, gdx, gdy).a;
                let below = t - (1.0 - hq);
                if (below >= 0.0) { t1 = t; d1 = below; break; }
                t0 = t;
                d0 = -below;
            }
            sunk = t0 + (t1 - t0) * d0 / max(d0 + d1, 1e-4);
            pr = p3 + step3 * sunk;
        }
        // on the flatter parts of a rock slab a side projection stretches into streaks:
        // there the rock is laid from above instead
        let rside = st_side;
        if (rside < 1.0) { rk0 = ground_layer(G_ROCK, pr.xz + rk_ot, d3x.xz, d3y.xz, near_w, 1.0); }
        var rk = ground_steep_o(G_ROCK, rk0, pr, d3x, d3y, geo_n, near_w, rside, 1.0, rk_ox, rk_oz);
        // massive and fine-grained rocks show little of the texture's blocks and beds
        if (rk_flat > 0.0) {
            let mean = textureSampleLevel(ground_a, ground_samp, vec2f(0.5), G_ROCK, 9.0).rgb;
            rk.a = vec4f(mix(rk.a.rgb, mean * (0.93 + 0.14 * var2), rk_flat * 0.85), rk.a.a);
            rk.b = vec4f(rk.b.xy * (1.0 - 0.7 * rk_flat), rk.b.z, mix(rk.b.w, 1.0, 0.5 * rk_flat));
            rk.w *= 1.0 - 0.7 * rk_flat;
        }
        // the floor of a joint sees a slit of sky
        {
            let cav = 1.0 - 0.55 * rk_on * pow(1.0 - rk_h, 1.5);
            rk.a = vec4f(rk.a.rgb * cav, rk.a.a);
            rk.b = vec4f(rk.b.xyz, rk.b.w * cav);
        }
        // recesses between blocks see less sky
        rk.a = vec4f(rk.a.rgb * (1.0 - 0.45 * sunk * pom_w), rk.a.a);
        rk.b = vec4f(rk.b.xyz, rk.b.w * (1.0 - 0.5 * sunk * pom_w));
        // Joints: three families of steep fracture planes fixed in the world, each with its own
        // strike and spacing. Two of them stop at bedding planes and start again, offset, in the next
        // course (like masonry); the third are master joints that run through. A hairline, with
        // an opened, weathered edge up close that is shaded as relief.
        {
            let jl = vec3f(wp.i & vec3i(4095)) + wp.f;
            let upb = up * rot;
            let course = i32(floor(h * (1.0 / 0.9) + 0.35 * var1));
            let jw = max(0.004, fpx * 0.9);
            // (beyond half a metre a pixel a joint is a thirtieth of a pixel wide: faded out and not worked out)
            let jfade = min(1.0, 0.014 / jw) * smoothstep(0.03, 0.06, 0.014 / jw);
            let open_w = 1.0 - smoothstep(0.012, 0.045, fpx);
            var jc = 0.0;
            var jsoft = 0.0;
            var jn = 0.0;
            var jk = 3;
            if (jfade > 0.0) { jn = vnoise3(wp, 5, 2u, 87u).x; jk = 0; }   // 0.8 m: a fracture wanders by a few centimetres
            for (var k = jk; k < 3; k++) {
                var sd = vec3f(0.80, 0.05, 0.60);
                var sp = 1.1;
                var crs = course;
                if (k == 1) { sd = vec3f(-0.55, 0.10, 0.83); sp = 0.7; }
                if (k == 2) { sd = vec3f(0.26, 0.0, -0.97); sp = 2.6; crs = 0; }
                sd = normalize(sd - upb * dot(sd, upb));
                // Along its strike a joint runs a few metres, then ends: the next stretch starts offset or
                // not at all (on level rock, where there are no courses to stop it, it was a ruler across
                // the whole view). Each strip between two joints breaks at its own places.
                let along = dot(jl, cross(upb, sd));
                let seg = along / (sp * select(2.6, 3.4, k == 2)) + hashf(i32(floor(dot(jl, sd) / sp)), 11 + k, 84u);
                let sgi = i32(floor(seg));
                crs += sgi * 37;
                // waviness, so a plane is never a ruled line: each stretch bows a little
                let s = (dot(jl, sd) + 0.05 * var2 + 0.05 * jn * select(1.0, -1.0, k == 1) + 0.07 * sp * sin((seg - f32(sgi)) * 3.14159 + 6.28 * hashf(sgi, crs + k, 85u)) * hashf(sgi, crs - k, 86u)) / sp + hashf(crs, 7 + k, 81u) * 0.7;
                let c = floor(s);
                let ci = i32(c);
                if (hashf(ci, crs * 3 + k, 83u) < select(0.55, 0.40, k == 2)) { continue; }
                let off = s - c - (0.2 + 0.6 * hashf(ci, crs * 5 + k, 82u));
                let d = abs(off) * sp;
                // a stretch thins out towards its two ends
                let st = seg - f32(sgi);
                let taper = smoothstep(0.0, 0.15, st) * smoothstep(0.0, 0.15, 1.0 - st);
                jc = max(jc, (1.0 - smoothstep(jw * 0.5, jw, d)) * jfade * taper * select(0.8, 1.0, k == 2));
                if (open_w > 0.0) {
                    let o = (1.0 - smoothstep(0.0, select(0.018, 0.035, k == 2), d)) * open_w * taper;
                    jsoft = max(jsoft, o);
                    joint_g += sd * (sign(off) * o * 0.7);
                }
            }
            jc *= rk_joint;
            jsoft *= rk_joint;
            joint_g *= rk_joint;
            rk.a = vec4f(rk.a.rgb * (1.0 - 0.52 * jc) * (1.0 + 0.10 * jsoft * (1.0 - jc)), rk.a.a - 0.3 * jc);
            rk.b = vec4f(rk.b.xyz, rk.b.w * (1.0 - 0.5 * jc));
            joint_g *= rock_w;
        }
        // Broken rock: a face is not a sheet with lines on it but the scars of the blocks that have come off it. Two
        // sizes of fracture facet (2 m and half a metre), each lying at its own angle, with a
        // crack open along some of their edges. Massive granite and columned basalt have their own forms and show less.
        {
            // (a thing of the near view: from across a valley a face covered in them read as cobbles)
            let fa = (1.0 - smoothstep(0.05, 0.22, fpx)) * (1.0 - smoothstep(25.0, 90.0, dist));
            if (fa > 0.0) {
                let fk = dot(rk_k, vec4f(0.80, 1.0, 0.85, 0.50)) * rock_w * mix(0.35, 1.0, smoothstep(0.30, 0.65, var2));
                let fw3 = vnoise3(wp, 1, 1u, 88u);
                let fp = wpos_add(wp, fw3.yzw * 0.35);
                let open = smoothstep(-0.15, 0.35, fw3.x);
                let c1 = cells3n(fp, 1, 1u, 89u);
                let a1 = c1.id * 81.7;
                joint_g += vec3f(cos(a1), sin(c1.id * 193.0) * 0.6, sin(a1)) * (0.40 * fa * fk);
                var ft = mix(1.0, (0.96 + 0.08 * c1.id) * (1.0 - 0.45 * open * (1.0 - smoothstep(0.0, max(0.035, fpx * 0.6), c1.d))), fa);
                let fb = fa * (1.0 - smoothstep(0.03, 0.10, fpx));
                if (fb > 0.0) {
                    let c2 = cells3n(fp, 2, 0u, 90u);
                    let a2 = c2.id * 67.3;
                    joint_g += vec3f(cos(a2), sin(c2.id * 151.0) * 0.6, sin(a2)) * (0.36 * fb * fk);
                    ft *= mix(1.0, (0.97 + 0.06 * c2.id) * (1.0 - 0.30 * (1.0 - open) * (1.0 - smoothstep(0.0, max(0.03, fpx * 1.2), c2.d))), fb);
                }
                rk.a = vec4f(rk.a.rgb * mix(1.0, ft, fk), rk.a.a);
            }
        }
        // rain-washed faces are paler, sheltered and seeping ones darker and greener
        // broad weathering: darker damp bands and paler rain-washed ribs, 10 to 60 m across
        let wth = clamp(patch_n * 1.3 - var1 * 0.3, 0.0, 1.0);
        rk.a = vec4f(rk.a.rgb * mix(vec3f(0.80, 0.86, 0.80), vec3f(1.08, 1.05, 1.0), var2) * (1.0 - 0.18 * smoothstep(0.55, 0.9, moist)) * mix(0.76, 1.05, smoothstep(0.25, 0.75, wth)), rk.a.a);
        // far away the ruled beds of one 15 m tile would repeat like lined paper: keep the banding faint
        if (dist > 150.0) { rk.a = vec4f(mix(rk.a.rgb, textureSampleLevel(ground_a, ground_samp, vec2f(0.5), G_ROCK, 9.0).rgb * mix(0.76, 1.05, smoothstep(0.25, 0.75, wth)) * (0.85 + 0.3 * var2), smoothstep(150.0, 700.0, dist) * 0.8), rk.a.a); }
        // beyond the reach of the outcrop meshes their ledges and shadowed undersides are painted in
        let blk_w = smoothstep(120.0, 260.0, dist) * (1.0 - smoothstep(2500.0, 5000.0, dist));
        if (blk_w > 0.0) {
            let blk = cellular3(wpos_add(wp, (up * rot) * (h * 2.0)), 1, 3u, 44u); // flattened cells: ledges, not cobbles
            // (each ledge a shade of its own with a thin dark undercut; the cells used to be dark all
            // through with pale rims, which from above turned a bluff into a black net)
            rk.a = vec4f(rk.a.rgb * mix(1.0, mix(0.88, 1.08, blk.y) * (1.0 - 0.22 * (1.0 - smoothstep(0.0, 0.10, blk.x))), blk_w), rk.a.a);
        }
        // from a distance ledges carry grass and scrub: a face is never clean stone
        // (not in the dry: desert rock is bare from any distance)
        let ledge = smoothstep(0.45, 0.75, wth * 0.5 + var1 * 0.6) * (1.0 - smoothstep(0.30, 0.50, slope)) * smoothstep(40.0, 200.0, dist) * (1.0 - smoothstep(0.3, 0.8, bs.e.w));
        // (in the colour of the ground around the rock: a fixed dark green turned whole river bluffs black from above)
        rk.a = vec4f(mix(rk.a.rgb, g.a.rgb * 0.85, ledge * 0.7), rk.a.a);
        // the staircase: shadowed tread backs, dark inner corners, soil and turf on wide treads
        // (painted shadow only where the face itself takes the sun: on a face already in shade it
        // darkened the rock a second time)
        st_lit = mix(1.0, st_lit, smoothstep(-0.05, 0.20, dot(geo_n, G.sun_dir.xyz)));
        rk.a = vec4f(mix(rk.a.rgb * (mix(0.62, 1.0, st_lit) * mix(1.0, st_occ, 0.45) * (1.0 + 0.14 * st_lip)), g.a.rgb * (0.65 + 0.3 * var1) * mix(0.6, 1.0, st_lit), st_soil * (1.0 - smoothstep(0.3, 0.8, bs.e.w))), rk.a.a);
        rk.b = vec4f(rk.b.xyz, rk.b.w * st_occ);
        // The rock's own colour and grain.
        {
            var kg = ROCK_GRANITE;
            var kl = ROCK_LIME;
            var ks = mix(ROCK_SAND_BUFF, ROCK_SAND_RED, rk_red);
            var kb = ROCK_BASALT;
            let b1 = bed_tone(bed_y * (1.0 / 0.9) + 0.3, 62u) - 0.5;
            let f1 = 1.0 - smoothstep(0.3, 1.2, bed_px);
            if (rk_k.x > 0.0) {
                // granite: crystals of a centimetre (pale feldspar, grey quartz, black mica), pinker in patches
                let sf = 1.0 - smoothstep(0.004, 0.020, fpx);
                if (sf > 0.0) {
                    let sp = vnoise3(wp, 96, 0u, 63u).x;
                    kg *= 1.0 + sf * (0.20 * sp - 0.38 * smoothstep(0.38, 0.62, sp));
                }
                kg *= mix(vec3f(0.94, 0.98, 1.0), vec3f(1.08, 0.97, 0.94), var1);
                // no beds: a few curved joints metres apart cut it into rounded slabs, each a shade of its own
                // (the net is a thing of the near view: from across a valley granite is massive, and a
                // net drawn there read as dried mud)
                let nf = 1.0 - smoothstep(40.0, 150.0, dist);
                let jf = (1.0 - smoothstep(0.15, 0.7, fpx)) * mix(0.2, 1.0, nf);
                let rf = 1.0 - smoothstep(0.8, 3.0, fpx);
                if (rf > 0.0) {
                    let jw = vnoise3(wp, 1, 3u, 66u);
                    // (the slabs are pulled out of shape over 16 m, so no two are alike and none is a neat polygon;
                    // a joint runs for a while and dies out: two thirds of the net are closed. An even net of
                    // open joints read as cracked mud.)
                    let ow = vnoise3(wp, 1, 4u, 68u);
                    let c = cells3n(wpos_add(wp, jw.yzw * 1.5 + ow.yzw * 2.2), 1, 3u, 67u);
                    let open = smoothstep(-0.02, 0.30, ow.x + 0.3 * jw.x);
                    kg *= mix(1.0, (0.95 + 0.10 * c.id) * (1.0 - 0.28 * open * (1.0 - smoothstep(0.0, max(0.006, fpx * 0.25), c.d))), jf);
                    // Rounded slabs: towards an open joint the rock falls away in a curve, so each slab is a
                    // low dome that takes the light on one flank and loses it on the other (this is shading
                    // of the face's own normal, so it shows from as far as a slab covers a few pixels).
                    let fall = 1.0 - smoothstep(0.0, 0.34, c.d);
                    let gw = open * rf * rk_k.x * rock_w * mix(0.22, 1.0, nf);
                    joint_g += c.dir * (fall * fall * 0.75 * gw);
                    kg *= 1.0 - 0.16 * fall * fall * fall * gw;
                    // Exfoliation: the dome sheds shells a hand to an arm thick; each ends in a small step
                    // that runs round the slab, some of them only.
                    let sh = c.d * 3.2 + 0.45 * jw.x + 0.2 * var2;
                    let shk = floor(sh);
                    let she = sh - shk;
                    let shell = step(0.45, hashf(i32(shk), i32(c.id * 255.0), 69u)) * step(0.5, sh) * (1.0 - smoothstep(0.3, 1.2, fpx)) * nf * rk_k.x * rock_w;
                    if (shell > 0.0) {
                        let edge = 1.0 - smoothstep(0.0, max(0.05, fpx * 1.2), she);
                        joint_g += c.dir * (edge * 0.6 * shell);
                        kg *= 1.0 - 0.20 * edge * (1.0 - smoothstep(0.0, 0.02, she)) * shell;
                    }
                }
            }
            if (rk_k.y > 0.0) {
                // limestone: bed after bed a shade paler or greyer
                kl *= 1.0 + 0.22 * b1 * f1;
            }
            if (rk_k.z > 0.0) {
                // sandstone: laminae of a few centimetres, beds of a metre, and bands of several metres
                // that go from buff to red and show from across a valley
                let lam = bed_tone(bed_y * (1.0 / 0.05), 61u) - 0.5;
                let b2 = bed_tone(bed_y * (1.0 / 6.0) + 0.25 * sin(bed_y * 0.21), 64u) - 0.5;
                let f0 = 1.0 - smoothstep(0.02, 0.08, bed_px);
                let f2 = 1.0 - smoothstep(2.0, 8.0, bed_px);
                ks = mix(ROCK_SAND_BUFF, ROCK_SAND_RED, clamp(rk_red + b2 * 0.9 * f2 + b1 * 0.35 * f1, 0.0, 1.0)) * (1.0 + 0.30 * lam * f0 + 0.20 * b1 * f1);
            }
            if (rk_k.w > 0.0) {
                // basalt: columns, polygons of about 0.7 m that stand through the whole flow
                let cf = (1.0 - smoothstep(0.06, 0.30, fpx)) * smoothstep(0.08, 0.22, slope);
                if (cf > 0.0) {
                    let c = cells3n(wpos_add(wp, (up * rot) * (-h)), 3, 1u, 65u);
                    var tone = (0.78 + 0.44 * c.id) * (1.0 - 0.65 * (1.0 - smoothstep(0.0, max(0.05, fpx * 2.5), c.d)));
                    // On a steep face the columns stand: each is a prism with its own facets, some stand
                    // a hand prouder than their neighbours and shade them, and their edges catch the light.
                    // (Level tops stay a pavement of polygons.)
                    let stand = smoothstep(0.20, 0.42, slope) * cf * rk_k.w * rock_w;
                    if (stand > 0.0) {
                        let upb = up * rot;
                        let dh = c.id2 - c.id;
                        let rim = 1.0 - smoothstep(0.0, 0.08 + 0.30 * abs(dh), c.d);
                        let sun_side = dot(G.sun_dir.xyz * rot, c.dir);
                        tone *= 1.0 - stand * 0.55 * rim * step(0.0, dh) * smoothstep(-0.1, 0.3, sun_side);
                        var hd = c.dir - upb * dot(c.dir, upb);
                        joint_g += hd * (rim * stand * select(-0.5, 0.9, dh < 0.0));
                        let fa = c.id * 37.7;
                        var fv = vec3f(cos(fa), 0.0, sin(fa));
                        fv -= upb * dot(fv, upb);
                        joint_g += fv * (0.32 * stand);
                    }
                    kb *= mix(1.0, tone, cf);
                }
                // weathered brown rinds here and there
                kb *= mix(vec3f(1.0), vec3f(1.25, 1.08, 0.90), smoothstep(0.65, 0.90, var1));
            }
            rk.a = vec4f(rk.a.rgb * (kg * rk_k.x + kl * rk_k.y + ks * rk_k.z + kb * rk_k.w), rk.a.a);
            rk.b = vec4f(rk.b.xy, clamp(rk.b.z + dot(rk_k, vec4f(-0.03, 0.0, 0.05, 0.25)), 0.05, 1.0), rk.b.w);
        }
        rk.a = vec4f(rk.a.rgb * bs.c.rgb, rk.a.a);
        g = hblend(g, rk, rock_w);
        // stones and moss cushions buried under the rock must not emboss it (bedrock looked scaly)
        proud *= 1.0 - rock_w;
        if (rock_moss > 0.0) {
            // moss in irregular cushions (0.5 to 2 m), not block by block
            let mw = rock_moss * rock_w * smoothstep(0.45, 0.70, fbm3(wp, 3, 1u, 3u, 27u) * 0.5 + 0.5 + (ms.a.a - 0.5) * 0.25);
            g = GroundTex(mix(g.a, ms.a, mw), mix(g.b, ms.b, mw), mix(g.w, ms.w, mw));
        }
    }
    // Sand at the waterline (sand_w, above).
    if (sand_w > 0.0) {
        // (the far tile only tints: a sand tile drawn nine times too large smeared into streaks
        // pointing at the camera; grain and ripples come from noise fixed in the world instead)
        var sd = ground_layer(G_SAND, uvf, dxf, dyf, near_w, FAR_SOFT);
        var tone = 0.6;
        let grain_w = (1.0 - smoothstep(0.05, 0.16, fpx)) * sand_w;
        if (grain_w > 0.0) {
            let gn = vnoise3(wp, 5, 0u, 61u);
            tone *= 1.0 + 0.10 * gn.x * grain_w;
            lump_g += gn.yzw * (0.05 * grain_w);
        }
        let rip_w = (1.0 - smoothstep(0.008, 0.027, fpx)) * sand_w * smoothstep(-0.2, 0.3, patch_n - 0.5 + (wl - h) * 0.4);
        if (rip_w > 0.0) {
            // wave ripples 16 cm apart, crests wandering (phase is exact: the lattice wraps on whole waves)
            let rp = vec3f(wp.i & vec3i(63)) + wp.f;
            let ph = dot(rp, vec3f(5.0, 1.0, 7.0)) * (46.0 * 6.2831853 / 64.0) + vnoise3(wp, 1, 0u, 62u).x * 5.0;
            tone *= 1.0 + 0.07 * sin(ph) * rip_w;
            lump_g += vec3f(5.0, 1.0, 7.0) * (cos(ph) * 0.012 * rip_w);
        }
        sd.a = vec4f(sd.a.rgb * tone, sd.a.a);
        g = hblend(g, sd, sand_w);
    }

    m.albedo = g.a.rgb;
    if ((flags & 2u) == 0u) {
        // bodies without vegetation: two-tone regolith with the rock texture's relief, darker on slopes
        let rk = ground_layer(G_ROCK, uvf, dxf, dyf, near_w, 1.0);
        let ta = PL.bodies[b].tint_a.rgb;
        let tb = PL.bodies[b].tint_b.rgb;
        m.albedo = mix(ta, tb, var1) * (0.7 + 0.3 * var2 + 0.3 * rk.a.a);
        m.albedo = mix(m.albedo, tb * 0.7, smoothstep(0.3, 0.6, slope));
        g = GroundTex(vec4f(m.albedo, rk.a.a), rk.b, rk.w);
    }
    // Autumn: the fresh fall of leaves over the floor of the broadleaf woods and a little past their edge, thickening
    // as they come down, lying through the winter, rotting away in spring (litter_amount: the same calendar as the
    // leaves veg.wgsl strews round each near tree, which fade into this). In drifts, the colours of the autumn crowns
    // here (season_wood's yellow to russet), browning as the season goes on; none under conifers, on rock, sand or
    // under water.
    if (g_sea.x != 1.0 && (flags & 2u) != 0u) {
        let lf = litter_amount(g_sea.x) * smoothstep(0.04, 0.40, i.density) * (1.0 - smoothstep(0.35, 0.75, i.conif)) * (1.0 - rock_w) * (1.0 - sand_w) * select(1.0, smoothstep(wl + 0.1, wl + 0.6, h), wet_world);
        if (lf > 0.0) {
            let hue = clamp(0.5 + (var2 - 0.5) * 1.6 + (patch_n - 0.5) * 0.8, 0.0, 1.0);
            var leaf_c = mix(mix(vec3f(0.30, 0.21, 0.06), vec3f(0.29, 0.12, 0.04), smoothstep(0.0, 0.55, hue)), vec3f(0.19, 0.07, 0.035), smoothstep(0.55, 1.0, hue));
            let age = select(g_sea.x, g_sea.x + 4.0, g_sea.x < 1.0);
            leaf_c = mix(leaf_c, vec3f(0.13, 0.08, 0.045), clamp(smoothstep(2.4, 3.4, age) * 0.8 + (var1 - 0.5) * 0.3, 0.0, 1.0));
            // (drifts: deeper in the hollows, thinner on the brows; the turf shows through at the edge of the wood)
            let drift = clamp(0.45 + (var1 - 0.5) * 0.9 + hollow * 0.35 - crown_w * 0.2, 0.0, 1.0);
            m.albedo = mix(m.albedo, leaf_c * (0.85 + 0.3 * patch_n), lf * (0.15 + 0.35 * drift));
        }
    }
    // From far away the eye sees understorey and crowns rather than litter.
    // (at the forest's edge and in thin stands the floor is grass and herbs, not bare bright litter)
    let edge_w = smoothstep(0.02, 0.30, i.density) * (1.0 - rock_w);
    var wood_far = vec3f(0.030, 0.062, 0.020) * (0.8 + 0.5 * var2);
    if (g_sea.x != 1.0) { wood_far = mix(season_wood(wood_far, var2, var1 - 0.5), wood_far, i.conif); }
    // (a gust turns the broadleaf crowns' pale undersides up; needles barely change)
    wood_far *= 1.0 + gust_far * 0.30 * (1.0 - 0.7 * i.conif);
    m.albedo = mix(m.albedo, mix(canopy_c * 0.75, wood_far, forest) * select(vec3f(1.0), mix(bs.a.rgb, vec3f(1.0), 0.5 * forest), bio), max(forest * smoothstep(45.0, 140.0, dist), edge_w * smoothstep(18.0, 70.0, dist)) * 0.9);
    m.roughness = g.b.z;
    // turf is a mat of blades, not a surface: no sheen towards a low sun
    m.roughness = mix(m.roughness, 0.88, (1.0 - forest) * (1.0 - soil_w) * (1.0 - peb_w) * (1.0 - rock_w) * (1.0 - sand_w));
    m.ao = mix(1.0, g.b.w, near_w) * (1.0 - 0.35 * under);
    // deep between the leaves little light arrives; their own shadows fall on the ones below
    m.albedo *= 1.0 - 0.22 * under;
    // A river from far off: beyond the reach of its water mesh the bed is drawn as the water it holds
    if (wet_world && dist > 3000.0 && wl > body_sea(b) + 0.5) {
        let rw = (1.0 - smoothstep(wl - 0.2, wl + 0.6, h)) * smoothstep(3000.0, 5500.0, dist);
        m.albedo = mix(m.albedo, vec3f(0.030, 0.080, 0.110), rw);
        m.roughness = mix(m.roughness, 0.14, rw);
    }
    // wet darkening near water
    let wet = max(select(0.0, 1.0 - smoothstep(wl, wl + 1.5, h), wet_world), bs.d.w * (0.45 + 0.55 * smoothstep(0.35, 0.7, 1.0 - var2 + hollow * 0.3)));
    // Standing water (marsh, bog, tidal mud, thaw ponds): pools lie where the mud is barest, with a
    // rim of wet mud; the water is shallow and dark with peat and silt.
    var pool_w = 0.0;
    var mud_rim = 0.0;
    if (bio && bs.e.z > 0.0) {
        let pf = patch_n * 0.55 + var2 * 0.45;
        let pt = 0.80 - 0.5 * bs.e.z;
        // (far off the slope is a coarse triangle's: a flat one would be one pool from edge to edge, so there the
        // pools are read as small and scattered, a fraction of each pixel, whatever the slope)
        let pmid = smoothstep(3000.0, 15000.0, dist);
        let lie = mix(1.0 - smoothstep(0.02, 0.07, slope), 1.0, pmid) * (1.0 - rock_w);
        // (from further off the edge is sedge and wet moss closing over the water, not a cut line)
        let pfar = smoothstep(30.0, 200.0, dist);
        pool_w = smoothstep(pt, pt + 0.03 + 0.09 * pfar, pf) * lie * (1.0 - 0.75 * pmid);
        mud_rim = smoothstep(pt - 0.07 - 0.05 * pfar, pt, pf) * lie;
        // (land that was cleared or levelled to be lived on has been drained)
        pool_w *= 1.0 - tended.x;
        mud_rim *= 1.0 - tended.x;
    }
    let wet_all = max(wet, mud_rim);
    m.albedo *= 1.0 - 0.35 * wet_all;
    // Wet sand: the band the water has just left, along every shore. Soaked ground is darker (the water
    // in it swallows the light that dry grains scatter back) and smooth enough to shine; it dries out
    // within a metre of height above the water, in an edge that wanders with the grain of the ground.
    var wet_band = 0.0;
    if (wet_world) {
        let wb = 1.0 - smoothstep(wl + 0.04, wl + 0.95, h + (var2 - 0.5) * 0.30 + (patch_n - 0.5) * 0.16);
        wet_band = wb * sqrt(wb);
        // (turf and litter soak it up and show little of it; sand, shingle, soil and rock show it all)
        let bare_g = clamp(sand_w + peb_w + soil_w + bare_w + rock_w, 0.0, 1.0);
        m.albedo *= 1.0 - (0.14 + 0.28 * bare_g) * wet_band;
    }
    // the litter of a wet forest is dark rotting leaves: sun flecks on it must not read as snow or sand
    if (bio) { m.albedo *= 1.0 - 0.8 * bs.d.w * forest; }
    m.roughness = mix(m.roughness, 0.35, wet_all * 0.7);
    if (wet_band > 0.0) {
        let bare_g = clamp(sand_w + peb_w + soil_w + bare_w + rock_w, 0.0, 1.0);
        m.roughness = mix(m.roughness, mix(0.10, 0.28, smoothstep(40.0, 500.0, dist)), wet_band * (0.35 + 0.6 * bare_g));
        // the film of water on it mirrors the sky at a low angle
        let fres = pow(1.0 - clamp(dot(-i.rel / max(dist, 1e-3), up), 0.0, 1.0), 4.0);
        m.albedo = mix(m.albedo, mix(vec3f(0.15, 0.20, 0.26), m.albedo, 0.35), wet_band * wet_band * bare_g * (0.05 + 0.45 * fres));
    }
    if (pool_w > 0.0) {
        // shallow at the rim (the bed shows), dark with peat further in; at a low angle the water mirrors the sky
        let fres = pow(1.0 - clamp(dot(-i.rel / max(dist, 1e-3), up), 0.0, 1.0), 4.0);
        // (seen from above at a distance a pool is a small mirror of the sky with weed and sedge in it, a muted
        // grey-blue rather than a black hole in the grass)
        let pfar = smoothstep(30.0, 200.0, dist);
        // (from kilometres up a marsh is dark green-brown with glints, not a blue-grey sheet of sky)
        let pkm = smoothstep(3000.0, 15000.0, dist);
        let water = mix(mix(m.albedo * 0.45, vec3f(0.022, 0.027, 0.020), smoothstep(0.2, 1.0, pool_w)), mix(vec3f(0.15, 0.20, 0.26), vec3f(0.035, 0.050, 0.030), smoothstep(0.35, 0.75, bs.d.x)), min(0.04 + 0.55 * fres + 0.30 * pfar * (1.0 - pkm), 1.0));
        m.albedo = mix(m.albedo, water, pool_w);
        // (vegetation: and rougher from a few hundred metres off, where a pool is a few pixels: every pool lies level,
        // so a smooth one each caught the sun alike and a mud flat full of them glittered like broken glass)
        m.roughness = mix(m.roughness, mix(0.04, 0.30, max(pkm, smoothstep(40.0, 500.0, dist))), pool_w);
        m.ao = mix(m.ao, 1.0, pool_w);
    }
    // (ground agent) A cenote (shape_extra): the floor of a collapse sinkhole in warm karst is flooded, clear water,
    // green-blue over the pale limestone at its middle and near black in the shade of the walls, mirroring the sky at a
    // low angle.
    if (KARST_CODE && VOLC_CODE && i.de.y < 0.0 && i.de.z > 0.1) {
        let dc = karst_cell(wp, 7u, body_seed(b) ^ 0xca55u);
        if (dc.w < 0.125 && dc.y < -0.8 * i.de.y) {
            let x = dc.x / (0.12 + 0.2 * dc.z);
            let cw = 1.0 - smoothstep(0.76, 0.8, x);
            if (cw > 0.0) {
                let fres = pow(1.0 - clamp(dot(-i.rel / max(dist, 1e-3), up), 0.0, 1.0), 4.0);
                let deep = mix(vec3f(0.035, 0.12, 0.10), vec3f(0.008, 0.035, 0.032), smoothstep(0.25, 0.7, x));
                let water = mix(deep, vec3f(0.15, 0.20, 0.26), min(0.03 + 0.6 * fres, 1.0));
                m.albedo = mix(m.albedo, water, cw);
                m.roughness = mix(m.roughness, 0.03, cw);
                m.ao = mix(m.ao, 1.0, cw);
                pool_w = max(pool_w, cw);
            }
        }
    }
    // Puddles: in rain the flat low spots of open soil hold water, a dark film that mirrors the sky and, near the
    // camera, the scene (lit: g_puddle). They fill while it rains and shrink as the ground dries (G.wet.y, weather.rs
    // Wetness; 0 with the puddles setting off); never on slopes, sand, rock or the shore, and few under trees.
    var puddle_w = 0.0;
    if (G.wet.y > 0.02 && dist < 300.0) {
        let level = smoothstep(0.02, 0.7, G.wet.y) * (1.0 - smoothstep(120.0, 300.0, dist));
        let flat = 1.0 - smoothstep(0.002, 0.010, slope);
        var ground_ok = (1.0 - sand_w) * (1.0 - rock_w) * (1.0 - 0.7 * forest) * (1.0 - pool_w);
        if (bio) { ground_ok *= 1.0 - bare_w * smoothstep(0.4, 0.6, bs.b.w); }
        if (wet_world) { ground_ok *= smoothstep(wl + 0.3, wl + 0.8, h); }
        if (flat * ground_ok > 0.0) {
            let pn = fbm3(wp, 5, 3u, 2u, 0x77au) * 0.5 + 0.5;
            let low = pn * 0.6 + (1.0 - var2) * 0.4 + hollow * 0.3;
            let t = 0.90 - 0.16 * level;
            // (soil and worn ground hold it best; in turf it is a sheen between the blades)
            let soil = clamp(soil_w + bare_w, 0.0, 1.0);
            puddle_w = smoothstep(t, t + 0.05, low) * flat * ground_ok * mix(0.55, 1.0, soil) * level
                // (turf drinks what falls on it: a lawn has wet feet, not a flood; only its worn hollows stand in water)
                * (1.0 - 0.92 * tended.y * (1.0 - soil));
        }
    }
    if (puddle_w > 0.0) {
        m.albedo = mix(m.albedo, m.albedo * 0.45, puddle_w);
        m.roughness = mix(m.roughness, 0.03, puddle_w);
        m.ao = mix(m.ao, 1.0, puddle_w);
        pool_w = max(pool_w, puddle_w);
    }
    // (standing water near the camera mirrors the scene: lit)
    g_puddle = pool_w;
    // (and a wet film lies on bare soil, mud and rock, hardly on turf: lit, ray-traced reflections)
    g_film = mix(0.1, 0.8, clamp(soil_w + bare_w + rock_w + peb_w, 0.0, 1.0)) * (1.0 - 0.6 * sand_w);
    // The volcanoes (g_volc, see volcano_cone): the upper cone bare grey ash, black basalt where the lava field and its
    // tongues lie (the climate's lava, raised there), fraying out about two thirds of the way down; the snow slides
    // off its dark rock and melts on warm ground: only a cap at the summit (none in an active crater) and streaks in
    // the gully beds keep theirs, and no glacier lies on it.
    // Scoria in rusty reds in patches, on the cinder cones and round the crater; the snow cap ragged and patches of
    // snow below it. Inside the crater the walls show beds of ash and lava, talus lies at their foot, the floor is
    // dark, and little of the sky reaches down there; an active crater's lake is a black crust (its glow: volcano_glow).
    var vsf = vec3f(0.0);
    if (VOLC_CODE && g_volc.x < 1.0) {
        let v = volc_get(u32(g_volc.w));
        let sv = body_seed(b) ^ VOLC_SEED;
        let xv = g_volc.x;
        let xr = v.crater / v.r;
        let n1 = vnoise3(wp, 1, 8u, sv ^ 0x5a1u).x;
        let n2 = vnoise3(wp, 1, 6u, sv ^ 0x5a2u).x;
        let vb = volcano_bare(g_volc, b, 0.24 * (var1 - 0.5));
        let cap = (1.0 - smoothstep(0.14, 0.26, xv + 0.09 * n1 + 0.04 * n2)) * g_volc.y;
        let streak = gul_w * smoothstep(0.15, 0.6, -gv) * (1.0 - smoothstep(0.45, 0.75, xv)) * smoothstep(0.15, 0.25, xv);
        let spot = smoothstep(0.25, 0.55, n1 + 0.5 * n2) * smoothstep(0.2, 0.28, xv) * (1.0 - smoothstep(0.35, 0.55, xv)) * (1.0 - smoothstep(0.25, 0.5, slope));
        vsf = vec3f(vb, vb * (1.0 - max(cap, max(0.9 * streak, 0.85 * spot))), smoothstep(0.6, 1.0, i.clim.z));
        var alb = mix(vec3f(0.115, 0.108, 0.102), vec3f(0.034, 0.032, 0.031), vsf.z);
        var cin = 0.0;
        if (g_volc.z >= 0.0) { cin = volcano_cinders(g_volc.z, xv, v.r, v.h, sv).y; }
        let rust = max(max(0.55 * smoothstep(0.15, 0.6, 0.7 * n1 + 0.5 * n2), cin), 0.6 * (1.0 - smoothstep(xr, 2.2 * xr, xv))) * smoothstep(0.95 * xr, 1.1 * xr, xv);
        alb = mix(alb, vec3f(0.16, 0.07, 0.045), rust * (1.0 - 0.6 * vsf.z));
        if (xv < 1.15 * xr) {
            let xc = xv / xr;
            // (the beds lie nearly level: a stack of lava and ash layers of uneven thickness, each its own grey
            // to black, broken in places by fallen rock; no wavy bands)
            let hb = (h - v.base) + 3.0 * n2 + 1.5 * n1;
            let l1 = hashf3(vec3i(i32(floor(hb / 7.0)), 0, 0), sv ^ 0x5a4u);
            let l2 = hashf3(vec3i(i32(floor(hb / 19.0 + 0.37)), 1, 0), sv ^ 0x5a5u);
            let brk = smoothstep(-0.6, 0.6, vnoise3(wp, 1, 7u, sv ^ 0x5a3u).x);
            let tone = mix(0.5, 0.6 * l1 + 0.4 * l2, brk);
            let wall = smoothstep(0.15, 0.5, slope) * (1.0 - smoothstep(1.0, 1.15, xc));
            alb = mix(alb, mix(vec3f(0.022, 0.021, 0.021), vec3f(0.085, 0.082, 0.08), tone), wall);
            let talus = smoothstep(0.55, 0.72, xc) * (1.0 - smoothstep(0.8, 0.95, xc)) * (1.0 - wall);
            alb = mix(alb, vec3f(0.13, 0.12, 0.11), 0.7 * talus);
            alb = mix(alb, select(vec3f(0.03, 0.028, 0.027), vec3f(0.018, 0.016, 0.015), v.live), 1.0 - smoothstep(0.5, 0.65, xc));
            m.ao *= mix(0.35, 1.0, smoothstep(0.6, 1.1, xc));
        }
        m.albedo = mix(m.albedo, alb, vsf.x);
        m.roughness = mix(m.roughness, 0.85, vsf.x);
    }
    // snow
    let sl = snow_l;
    // (from afar: it lies longer in gully beds and on the shaded side, and the line wanders)
    let snow_far = far_w * mac * 60.0 + gul_w * (-gv) * 70.0 + (shady - sunny) * 50.0;
    // (biomes: lying snow in patches that close up as the biome gets colder; none where the biome has no snow: the
    // peaks of the noise pass 1 and lay as white blots on lawns and in warm woods)
    // (in winter the snow line comes down the mountains, and snow lies wherever the place is cold enough:
    // lit() whitens what faces the sky, as it does for fallen snow)
    // (only on a body with plants: the airless and barren ones have no seasons)
    // (none in warm or dry country, a light dusting at most in the temperate woods: see settings::winter_snow)
    let w_temp = place_temp(bio, i.clim.x, sin_lat);
    g_place_snow = winter_snow(g_sea_winter, w_temp, select(1.0, i.clim.y, bio)) * (1.0 - pool_w) * select(0.0, 1.0, (flags & 2u) != 0u) * (1.0 - vsf.y) * (1.0 - 0.85 * i.de.x);
    // (a delta's wet mud flats and reed beds hold little snow, of either kind: tide and river water thaw them)
    let snow_amt = (1.0 - vsf.y) * max(smoothstep(sl.x, sl.y, hc + var1 * 120.0 + snow_far + g_sea_winter * winter_line(w_temp) * select(0.0, 800.0, (flags & 2u) != 0u)), smoothstep(0.0, 0.04, bs.d.z) * smoothstep(-0.12, 0.12, bs.d.z * 1.3 - 0.15 - (1.0 - (var1 * 0.6 + var2 * 0.4)))) * (1.0 - smoothstep(0.20, 0.44, slope + (var2 - 0.5) * 0.16 + i.mesa.y * 0.10 * (0.5 + patch_n))) * (1.0 - pool_w) * (1.0 - 0.85 * i.de.x);
    m.albedo = mix(m.albedo, vec3f(0.85, 0.87, 0.92), snow_amt);
    m.roughness = mix(m.roughness, 0.6, snow_amt);
    // Glaciers (glacier_field): bluish-white ice, crevassed across its flow where it steepens and at its margins,
    // dark stripes of moraine along it, whiter firn up in its cirques, a dirty snout, and grey outwash gravel below.
    var ice_w = 0.0;
    var crev_n = 0.0;
    if (i.glac.w > 0.5 && i.glac.x > -0.06) {
        let gz = i.glac.y;
        let gf = i.glac.x;
        let gvv = i.glac.z;
        // (ragged edges: two noises, the finer one fading out with distance)
        let near_g = 1.0 - smoothstep(600.0, 3000.0, dist);
        let en = vnoise3(wp, 3, 7u, 0x9a1u).x + 0.5 * near_g * vnoise3(wp, 5, 5u, 0x9a2u).x;
        let vth = gvv - gf;
        ice_w = smoothstep(-0.004, 0.004, gf + 0.012 * en) * smoothstep(0.0, 0.05, gz + 0.04 * en) * (1.0 - pool_w) * (1.0 - vsf.x);
        // outwash: the valley floor below the snout, grey gravel with pale braided channels
        let wash = (1.0 - ice_w) * (1.0 - vsf.x) * smoothstep(-0.02, 0.0, gf + 0.025 + 0.01 * en) * smoothstep(-0.40, -0.10, gz) * (1.0 - smoothstep(-0.02, 0.04, gz)) * (1.0 - pool_w);
        if (wash > 0.0) {
            let br = smoothstep(0.55, 0.75, abs(vnoise3(wp, 3, 6u, 0x9a3u).x + 0.4 * vnoise3(wp, 5, 4u, 0x9a4u).x));
            m.albedo = mix(m.albedo, mix(vec3f(0.30, 0.29, 0.27), vec3f(0.46, 0.50, 0.50), br), wash);
            m.roughness = mix(m.roughness, mix(0.85, 0.35, br), wash);
        }
        if (ice_w > 0.0) {
            // the ice: blue-white and glossy low down, white firn up in the cirques, dirty near the snout
            var ice = mix(vec3f(0.56, 0.68, 0.78), vec3f(0.80, 0.84, 0.90), smoothstep(0.75, 1.1, gz + 0.1 * en));
            ice = mix(ice, vec3f(0.30, 0.29, 0.28), (1.0 - smoothstep(0.04, 0.22, gz + 0.05 * en)) * 0.75);
            // moraines: rubble along the margins and two stripes down the middle (where its branches joined)
            let lat = 1.0 - smoothstep(0.0, 0.010, gf - 0.004 * en);
            let med = 1.0 - smoothstep(0.03, 0.09, abs(gvv / max(vth, 0.01) - 2.0 - 0.3 * en) * 3.0);
            ice = mix(ice, vec3f(0.20, 0.19, 0.18), max(lat * 0.85, med * 0.7 * smoothstep(0.1, 0.4, gz) * (1.0 - smoothstep(0.85, 1.0, gz))));
            // crevasses: across the flow, so along the contours; where it steepens (icefalls) and at the margins
            let cw = smoothstep(0.06, 0.22, slope) + 0.6 * (1.0 - smoothstep(0.0, 0.03, gf));
            // (each a gash some tens of metres long, slantwise to its neighbours and closed at both ends; unbroken they
            // were the contour lines of a map)
            let gash = vnoise3(wp, 1, 5u, 0x9a5u).x;
            let bend = vnoise3(wp, 1, 6u, 0x9a6u).x;
            let cu = fract((h + 9.0 * en + 16.0 * bend) * (1.0 / 13.0));
            let wide = 0.05 * smoothstep(0.05, 0.45, gash);
            let crev = select(0.0, smoothstep(0.88 - wide, 0.89, cu) - smoothstep(0.89, 0.90 + wide, cu), wide > 0.001) * smoothstep(0.05, 0.25, gash) * min(cw, 1.0) * (1.0 - smoothstep(0.9, 1.15, gz));
            // (far off the lines are finer than a pixel: their average darkens and blues the ice)
            let cf = 1.0 - smoothstep(1500.0, 5000.0, dist);
            ice = mix(ice, vec3f(0.12, 0.22, 0.32), crev * cf + 0.12 * min(cw, 1.0) * (1.0 - cf));
            crev_n = crev * cf;
            m.albedo = mix(m.albedo, ice, ice_w);
            m.roughness = mix(m.roughness, mix(0.25, 0.55, smoothstep(0.75, 1.1, gz)), ice_w);
            m.ao = mix(m.ao, 1.0 - 0.5 * crev_n, ice_w);
        }
    }

    // Detail normal from the textures (already a world-space offset, see GroundTex),
    // plus the low-frequency lumps.
    var n = geo_n;
    if (strata_w > 0.0) { n = normalize(mix(geo_n, strata_n, strata_w * (1.0 - snow_amt))); }
    n = normalize(n + g.w * (1.15 * (1.0 - snow_amt * 0.7)));
    n = normalize(n + rot * joint_g * (1.0 - snow_amt));
    if (lump_fade > 0.0) {
        let dg = rot * lump_g;
        // moss swells into cushions over the lumps it grows on
        n = normalize(n - (dg - up * dot(dg, up)) * (lump_fade * (1.0 + 1.6 * moss_m)));
    }
    // hummocks and swells of open ground (crowns hide them under forest, rock has its beds)
    // (a sand sea is smooth between its dunes: wind levels what frost and roots heave up elsewhere)
    let meso_w = meso_fade * (1.0 - rock_w) * (1.0 - 0.75 * forest) * (1.0 - snow_amt * 0.5) * (1.0 - 0.85 * bs.b.w);
    if (meso_w > 0.0) {
        let dg = rot * meso_g;
        n = normalize(n - (dg - up * dot(dg, up)) * meso_w);
        // hollows are ranker and see less sky, crowns are drier and paler
        m.albedo *= 1.0 + meso_w * (0.15 * smoothstep(-0.1, 0.7, meso_v) - 0.22 * smoothstep(-0.1, 0.7, -meso_v));
    }
    // gullies and ribs of far hillsides: lit and shaded walls, a darker bed
    if (gul_w > 0.0) {
        n = normalize(n - (rot * gul_g) * (0.50 * gul_w * (1.0 - 0.5 * snow_amt)));
        m.albedo *= 1.0 + gul_w * (0.12 * smoothstep(0.0, 0.8, gv) - 0.36 * smoothstep(0.1, 0.9, -gv)) * (1.0 - snow_amt);
    }
    // canyon country from far off: the floors lie in the shade of their walls, the walls are darker than the
    // tableland and banded bed by bed
    if (i.mesa.w > 0.0) {
        let cf = smoothstep(150.0, 1500.0, dist) * (1.0 - snow_amt);
        m.albedo *= 1.0 - cf * (0.30 * smoothstep(0.2, 1.0, i.mesa.w) + 0.12 * i.mesa.z);
        m.albedo *= 1.0 + i.mesa.z * smoothstep(60.0, 400.0, dist) * (1.0 - snow_amt) * 0.16 * sin(h * 0.39 + 1.5 * sin(h * 0.083));
    }
    // open ground beyond the blades: sunlit tuft tops and the dark thatch between them
    let sward_far = blade_w * (1.0 - forest) * (1.0 - rock_w) * (1.0 - snow_amt) * (1.0 - sand_w) * (1.0 - peb_w) * (1.0 - soil_w) * (1.0 - bare_w);
    if (sward_far > 0.0) {
        let dg = rot * sward_g;
        n = normalize(n - (dg - up * dot(dg, up)) * sward_far);
        let tv = clamp(sward * 0.75 + tuss * 0.6, -1.0, 1.0);
        m.albedo *= mix(vec3f(1.0), mix(vec3f(0.62, 0.70, 0.62), vec3f(1.30, 1.24, 1.02), tv * 0.5 + 0.5), sward_far * 0.85);
    }
    // edges of moss cushions and stones: the step up from the floor catches light and shade
    if (close > 0.0 && proud > 0.0) {
        let ax = dpdx(i.rel);
        let ay = dpdy(i.rel);
        var gw = ax * (dpdx(proud) / max(dot(ax, ax), 1e-9)) + ay * (dpdy(proud) / max(dot(ay, ay), 1e-9));
        gw -= geo_n * dot(gw, geo_n);
        n = normalize(n - gw * (min(1.0, 1.1 / max(length(gw), 1e-4)) * close * (1.0 - snow_amt)));
    }
    // damp hollows: darker, slightly glossier litter
    m.albedo *= 1.0 - 0.18 * hollow * (1.0 - snow_amt);
    m.roughness = mix(m.roughness, 0.6, hollow * 0.25);
    // sun cracks: a dark gap with lit and shaded lips (seams of salt stand up instead)
    if (crack != 0.0) {
        let ax = dpdx(i.rel);
        let ay = dpdy(i.rel);
        var gw = ax * (dpdx(crack) / max(dot(ax, ax), 1e-9)) + ay * (dpdy(crack) / max(dot(ay, ay), 1e-9));
        gw -= geo_n * dot(gw, geo_n);
        n = normalize(n + gw * (min(1.0, 0.9 / max(length(gw), 1e-4)) * 0.02));
    }
    // a pool is level and smooth whatever lies under it
    if (pool_w > 0.0) { n = normalize(mix(n, up, pool_w)); }
    // (and while it rains, rings spread on them from the drops)
    if (puddle_w > 0.0 && G.wet.z > 0.005 && dist < 25.0) { n = normalize(n + rain_rings_fine(wp, rot, up, G.wet.z) * (puddle_w * (1.0 - smoothstep(8.0, 25.0, dist)))); }
    // (vegetation) A delta's wet mud from a few hundred metres off: its fine relief is far below a pixel there, and with
    // the wet sheen each bump caught the sun, a glitter of white specks over the whole fan. The fine normal gives way to
    // the ground's own and the sheen spreads.
    if (i.de.x > 0.0) {
        let fd = i.de.x * smoothstep(60.0, 400.0, dist);
        n = normalize(mix(n, geo_n, 0.7 * fd));
        m.roughness = mix(m.roughness, max(m.roughness, 0.6), fd);
    }
    // ice is smooth but for its crevasses (no rock or soil texture under it)
    if (ice_w > 0.0) { n = normalize(mix(n, geo_n, ice_w * 0.85)); }
    m.normal = n;
    // snow and standing water fill the relief
    m.sun = mix(1.0, relief_sun, (1.0 - snow_amt) * (1.0 - pool_w));
    m.sun = mix(m.sun, 1.0, ice_w);

    // Distant canopy: single crowns (6.4 m cells) in groups (25.6 m cells), each a dome lit on the sun's side with a
    // dark, shadowed gap round it, of mixed sizes and tones. Each level is drawn while its cells cover a few pixels and
    // fades to its own mean as they shrink below a pixel, so the wood keeps its tone from 4 km out to orbit.
    m.canopy = 0.0;
    // (the pixel's footprint on the ground, the mean of its width and its length, which a grazing view stretches: a
    // little aliasing along the view rather than no crowns at all; taken outside the branch, where derivatives work)
    let pix = sqrt(length(dpdx(i.rel)) * length(dpdy(i.rel)));
    if (i.canopy > 0.001) {
        let sharp_c = 1.0 - smoothstep(0.30, 0.65, pix / 6.4);
        let sharp_g = 1.0 - smoothstep(0.30, 0.65, pix / 25.6);
        let sun_t = G.sun_dir.xyz - up * dot(G.sun_dir.xyz, up);
        let sdir = sun_t / max(length(sun_t), 1e-4);
        // (a low sun throws longer shadows across the gaps)
        let slen = clamp(1.25 - dot(G.sun_dir.xyz, up), 0.35, 1.0);
        let stand = var1 - 0.5;
        // crowns
        var crown_f = 0.89;
        var crown_s = 0.93;
        var crown_n = up;
        var crown_y = var2;
        var inside = 0.78;
        if (sharp_c > 0.0) {
            let c = canopy_cell(wp, 5, 5u, 31u);
            crown_y = c.id;
            // smaller, narrower crowns where conifers stand; one crown in eight stands out above the rest
            let big = step(0.875, fract(c.id * 7.31));
            let r = mix(0.56, 0.74, fract(c.id * 3.17)) * mix(1.0, 0.80, i.conif) * (1.0 + 0.22 * big);
            let t = c.d1 / r;
            let ins = 1.0 - smoothstep(0.88, 1.04, t);
            let ot = rot * c.off;
            let ot2 = ot - up * dot(ot, up);
            let dir = ot2 / max(length(ot2), 1e-4);
            let tl = clamp(t, 0.0, 1.0);
            let dome = normalize(up * sqrt(max(1.0 - tl * tl, 0.0)) + dir * (tl * 0.95));
            let cone = normalize(up * 0.75 + dir * (tl * 0.85));
            crown_n = normalize(mix(up, mix(dome, cone, i.conif), sharp_c));
            // the gap: the floor and the lower crowns, in the shadow of the crown on its sun side
            let shade = smoothstep(-0.15, 0.55, -dot(dir, sdir) * slen + 0.25 * (1.0 - smoothstep(1.0, 1.5, t)));
            let gap_f = 0.42 * (1.0 - 0.35 * shade);
            crown_f = mix(crown_f, mix(gap_f, 1.0 + 0.10 * big, ins), sharp_c);
            crown_s = mix(crown_s, mix(1.0 - 0.80 * shade, 1.0, ins), sharp_c);
            inside = mix(inside, ins, sharp_c);
        }
        // groups of crowns: a clump of trees, then a lane of shadow between it and the next
        var group_f = 0.86;
        var group_s = 0.94;
        var group_t = 1.0;
        var tilt = vec3f(0.0);
        if (sharp_g > 0.0) {
            let g = canopy_cell(wp, 5, 7u, 33u);
            let r = mix(0.62, 0.86, fract(g.id * 5.13));
            let t = g.d1 / r;
            let ot = rot * g.off;
            let ot2 = ot - up * dot(ot, up);
            let dir = ot2 / max(length(ot2), 1e-4);
            let ins = 1.0 - smoothstep(0.85, 1.10, t);
            let shade = smoothstep(-0.2, 0.6, -dot(dir, sdir) * slen) * (1.0 - ins);
            // each clump its own tone (age, species), lit a little more on its sun side
            let lit_side = dot(dir, sdir) * smoothstep(0.3, 1.0, t) * ins;
            group_f = mix(group_f, mix(0.38, 1.0 + 0.12 * lit_side, ins) * (0.85 + 0.30 * g.id), sharp_g);
            group_s = mix(group_s, 1.0 - 0.7 * shade, sharp_g);
            group_t = mix(1.0, 0.85 + 0.30 * fract(g.id * 11.7), sharp_g);
            // (a clump is a low dome of crowns: its sun side lit, its far side in shade)
            tilt += dir * (clamp(t, 0.0, 1.2) * 0.75 * ins * sharp_g);
        }
        // clusters of groups (100 m): a closed stand, then a lane or a thin patch where the floor shows between
        var clus_f = 0.90;
        var clus_s = 0.96;
        let sharp_k = 1.0 - smoothstep(0.25, 0.60, pix / 102.4);
        if (sharp_k > 0.0) {
            let k = canopy_cell(wp, 5, 9u, 35u);
            let r = mix(0.66, 0.90, fract(k.id * 3.71));
            let t = k.d1 / r;
            let ot = rot * k.off;
            let ot2 = ot - up * dot(ot, up);
            let dir = ot2 / max(length(ot2), 1e-4);
            let ins = 1.0 - smoothstep(0.80, 1.15, t);
            let shade = smoothstep(-0.2, 0.6, -dot(dir, sdir) * slen) * (1.0 - ins);
            clus_f = mix(clus_f, mix(0.55, 1.0, ins) * (0.88 + 0.24 * k.id), sharp_k);
            clus_s = mix(clus_s, 1.0 - 0.5 * shade, sharp_k);
            tilt += dir * (clamp(t, 0.0, 1.2) * 0.45 * ins * sharp_k);
        }
        let leaf_b = vec3f(0.040, 0.092, 0.024) * (0.72 + 0.56 * crown_y);
        let leaf_c = vec3f(0.026, 0.058, 0.028) * (0.75 + 0.5 * crown_y);
        var leaf_s = leaf_b;
        if (g_sea.x != 1.0) { leaf_s = season_wood(leaf_b, crown_y, stand); }
        // (a crown's own tone, a little warmer or bluer, and its group's)
        let hue = mix(vec3f(1.0), mix(vec3f(0.90, 0.98, 1.10), vec3f(1.10, 1.04, 0.86), fract(crown_y * 13.1)), 0.6 * sharp_c * inside);
        var leaf = mix(leaf_s, leaf_c, i.conif) * hue * (crown_f * group_f * group_t * clus_f * (0.80 / (0.89 * 0.86 * 0.90))) * (1.0 + 0.35 * stand);
        // Stands (60 m): the roof of a forest is not level. Old stands stand above young ones, and
        // where a few trees have fallen there is a hole with the dark floor at the bottom of it.
        // (the 50 m and 20 m fields the ground uses, worked out already)
        let stn = (var1 - 0.5) * 2.2 + (patch_n - 0.5) * 1.2;
        // (a hole is a few crowns wide: beyond a few kilometres it is part of the wood's tone)
        let gap = smoothstep(0.50, 0.80, -stn + mac_c * 0.5) * far_w * (1.0 - 0.7 * smoothstep(1500.0, 4500.0, dist));
        // from one valley to the next the wood changes: paler and yellower where birch and aspen
        // stand, darker and bluer where the soil is deep (the same drifts as the open ground)
        leaf *= (1.0 + far_w * (0.26 * mac2 - 0.16 * mac_c)) * mix(vec3f(1.0), mix(vec3f(0.84, 0.95, 1.06), vec3f(1.20, 1.08, 0.80), smoothstep(-0.8, 0.8, mac2 * 1.4 - mac_c * 0.6)), far_w * 0.5) * (1.0 + 0.14 * stn);
        m.canopy = clamp(i.canopy * 1.4, 0.0, 1.0);
        m.albedo = mix(m.albedo, mix(leaf, leaf * vec3f(0.30, 0.34, 0.36), gap), m.canopy);
        // the crowns' domes, and the roof of the wood rising and falling from stand to stand (60 m)
        m.normal = normalize(mix(m.normal, normalize(crown_n + tilt), m.canopy * 0.85));
        let roof = rot * vnoise3(wp, 17, 10u, 34u).yzw;
        m.normal = normalize(m.normal - (roof - up * dot(roof, up)) * (0.35 * far_w * m.canopy));
        // the shadows between the crowns and between the groups (the cascades do not reach this far)
        m.sun = mix(m.sun, crown_s * group_s * clus_s * (1.0 - 0.5 * gap), m.canopy);
        m.ao = mix(m.ao, mix(0.30, 0.65, inside) * (1.0 - 0.6 * gap), m.canopy);
        m.roughness = mix(m.roughness, 0.97, m.canopy);
    }
    // Wet and dry seasons of the tropics: where the rains come for half the year (savanna, the dry woods) the
    // grass goes to straw and the woods drop their leaves in the dry half, which is the local winter; the
    // rainforest cores and the deserts stay as they are. From orbit the belt is a patchwork of green and tan
    // that shifts from one hemisphere to the other with the seasons. (not in the showcase round the spawn)
    if (bio) {
        let ub = up * rot;
        let sc = PL.bodies[b].tint_b;
        var away = 1.0;
        if (sc.w > 0.0) { away = smoothstep(24000.0, 40000.0, length(ub - sc.xyz) * PL.bodies[b].center.w); }
        let seas = away * smoothstep(0.70, 0.80, i.clim.x) * smoothstep(0.14, 0.26, i.clim.y) * (1.0 - smoothstep(0.52, 0.70, i.clim.y));
        if (seas > 0.0) {
            // the rains when the sun stands over this hemisphere (season_set), mixed across the equator
            let wet = (1.0 - 2.0 * g_sea_dryph) * clamp(abs(ub.y) * 12.0, 0.0, 1.0);
            let dry = seas * (0.55 - 0.45 * wet) * (1.0 - snow_amt);
            let lum = dot(m.albedo, vec3f(0.3, 0.5, 0.2));
            m.albedo = mix(m.albedo, vec3f(1.45, 1.10, 0.62) * lum * 1.15, dry * 0.4);
        }
    }
    return m;
}

// Whether the water over a bed hides it. From above: by the same path and loss as the water's own cover (alpha in
// water.wgsl, twin of `path` and `warm` there), once less than one part in 3,000 of the bed's light is left, with 3 m
// to spare for the waves. From under water: over 130 m (WATER_EXT).
fn bed_unseen(i: VOut, dist: f32) -> bool {
    let depth = i.wl - i.height;
    if (G.misc.w > 0.0) { return depth > 0.0 && dist > 130.0; }
    // (far off the meshes of water and bed are coarse, and along a coast the bed can lie bare between them)
    if (depth < 10.0 || dist > 8000.0) { return false; }
    let up = normalize(i.up);
    var warm = 0.0;
    if (biome_mode(i.body)) {
        let ub = up * body_rot(i.body);
        warm = smoothstep(0.60, 0.80, 1.0 + PL.bodies[i.body].az2.z - pow(abs(ub.y), 1.4) * 1.02 * climate_gradient(i.body));
    }
    let cos_i = max(dot(-i.rel, up) / dist, 0.0);
    let path = (depth - 3.0) * (1.0 + 1.0 / sqrt(1.0 - (1.0 - cos_i * cos_i) * 0.5653));
    return path * mix(0.42, 0.11, warm) > 8.0;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    // the floor of deep water: only the water shows
    if ((body_flags(i.body) & 1u) != 0u && bed_unseen(i, dist)) { return vec4f(apply_fog(vec3f(0.0), i.rel), 1.0); }
    var mat: GroundMat;
    var j = i;
    // Far coasts: the sea is a sphere and this a coarse mesh of flat triangles, so the line where they meet is a
    // chain of straight segments a cell long. A noisy strip of the lowest land along it is drawn as the shallows of
    // the sea (see coast_pull), so the coast is ragged. (the height above the sea is linear over each triangle:
    // how far a pixel lies from the waterline is that height over its slope)
    let hs = i.height - body_sea(i.body);
    let cs = coast_slope(hs, i.rel);
    var sea_w = 0.0;
    if (!LOWPOLY_CODE && dist > 12000.0 && hs > 0.0 && hs < min(cs.x * dist * (1.0 / 300.0), 20.0) && cs.x > 0.002 && (body_flags(i.body) & 1u) != 0u && i.wl <= body_sea(i.body) + 0.01) {
        let reach = cs.x * coast_pull(i.body, wpos_from_rel(i.body, i.rel), dist);
        // (not where the land is nearly flat, which would flood whole plains, and no more than 20 m up: across the
        // edge between two triangles the slope read from a pixel's neighbours can be anything)
        sea_w = (1.0 - smoothstep(reach, reach + cs.x * cs.y * 1.5 + 0.01, hs)) * smoothstep(0.002, 0.004, cs.x) * (1.0 - smoothstep(12.0, 20.0, hs));
    }
    if (LOWPOLY_CODE) {
        // low-poly art style: the facet's flat colour (see lowpoly_ground), nothing else
        mat = GroundMat(i.lp.rgb, normalize(i.normal), 0.9, 1.0, 0.0, 1.0);
    } else {
        let fw = smoothstep(8000.0, 20000.0, dist);
        if (fw > 0.0 && biome_mode(i.body)) {
            let n = clim_warp(i.body, wpos_from_rel(i.body, i.rel), dist) * fw;
            // (moisture borders run with the noises of the land and are bent most; temperature, which runs with the
            // latitude over thousands of km, hardly at all)
            j.clim += n * vec4f(0.05, 0.12 + 0.22 * smoothstep(100000.0, 800000.0, dist), 0.16, 0.16);
            // the edge of the woods with it: wetter, more trees
            let fd = n.y * 0.8 * smoothstep(15000.0, 60000.0, dist);
            j.density = clamp(j.density + fd, 0.0, 1.0);
            j.canopy = clamp(j.canopy + fd * canopy_fade(dist), 0.0, 1.0);
            // The field that places woods and open ground (forest_density_f) is read at the grid's corners, where its
            // finer octaves are faded out: one or two octaves of value noise cut by a steep threshold, drawn as
            // blocky patches with stepped, diagonal edges (the tropical patchwork at 50 to 100 km). Each pixel works
            // the field out with the octaves its own size allows and moves the tree cover by the difference, where
            // the cover is changing (not in the heart of a wood or out on open ground).
            let ww = smoothstep(20000.0, 40000.0, dist) * clamp(4.0 * j.density * (1.0 - j.density), 0.0, 1.0);
            if (ww > 0.0) {
                let kn = PL.bodies[i.body].layers.z;
                let keep = g_lmin; g_lmin = dist * (1.0 / 400.0);
                let nr = fbm3(wpos_from_rel(i.body, i.rel), i32(kn & 0xffffu), kn >> 16u, 4u, body_seed(i.body) ^ 0x77u);
                g_lmin = keep;
                let dd = (nr - i.slow.x) * 1.6 * ww;
                j.density = clamp(j.density + dd, 0.0, 1.0);
                j.canopy = clamp(j.canopy + dd * canopy_fade(dist), 0.0, 1.0);
            }
        }
        // (no woods on the bare upper cone of a volcano, which the far blends above would put there)
        g_volc = vec4f(9.0, 1.0, -1.0, 0.0);
        if (VOLC_CODE && volc_range().y > volc_range().x) {
            g_volc = volcano_cone(i.body, wpos_from_rel(i.body, i.rel));
            let vb = volcano_bare(g_volc, i.body, 0.0);
            j.density *= 1.0 - vb;
            j.canopy *= 1.0 - vb;
        }
        mat = terrain_material(j);
    }
    if (sea_w > 0.0) {
        // the colour of the water's shallow edge seen from high up (water.wgsl: clear, the bed showing through,
        // turquoise in warm seas)
        var warm = 0.0;
        let ub = normalize(i.up) * body_rot(i.body);
        if (biome_mode(i.body)) { warm = smoothstep(0.60, 0.80, 1.0 + PL.bodies[i.body].az2.z - pow(abs(ub.y), 1.4) * 1.02 * climate_gradient(i.body)); }
        // (a wet, dark green-brown edge, the same for sea and lake: the shelf's turquoise here drew a thin rim round
        // every lake inland)
        let sea_c = vec3f(0.030, 0.050, 0.036) + 0.012 * warm;
        mat.albedo = mix(mat.albedo, mix(sea_c, mat.albedo, 0.25), sea_w);
        mat.normal = normalize(mix(mat.normal, normalize(i.up), sea_w));
        mat.roughness = mix(mat.roughness, 0.25, sea_w);
        mat.canopy = mat.canopy * (1.0 - sea_w);
    }
    let albedo = mat.albedo;
    let n = mat.normal;
    let ao = mat.ao;
    let is_canopy = mat.canopy;

    // Material -> shared lighting model (shaders/lighting.wgsl).
    var s = surface_default();
    s.albedo = albedo;
    s.n = n;
    s.rough = mat.roughness;
    s.ao = ao;
    s.up = normalize(i.up);
    // (on the canopy layer mat.sun is the shadow of the crowns on each other, see terrain_material)
    s.sun_occ = mat.sun;
    // (a triangle of a far node is flat and dips below the round planet between its corners: on low land the
    // dip would put the ground under the sea for the lighting, a dark dot in every triangle seen from orbit)
    s.lift = clamp(i.height - altitude(i.rel), 0.0, 3000.0);
    // Under trees the ground sees the sky only through gaps in the canopy.
    var under = j.density * (1.0 - is_canopy) * (1.0 - sea_w);
    if (LOWPOLY_CODE) { under = i.lp.w - 1.0; }
    s.sky_vis = mix(1.0, 0.22, smoothstep(0.1, 0.8, under));
    if (is_canopy > 0.0) {
        s.foliage = is_canopy;
        s.wrap = 0.4 * is_canopy;
        s.trans = albedo * 0.5 * is_canopy;
    }
    var col = lit(s, i.rel, i.clip.xy);
    // Beyond the shadow cascades tree shadows are not rendered: darken the forest floor instead.
    let far_shade = smoothstep(G.cascade_splits.w * 0.7, G.cascade_splits.w, dist) * under;
    col *= 1.0 - 0.4 * far_shade;
    if (!LOWPOLY_CODE) { col += city_lights(j, hs, sea_w, dist); }
    if (!LOWPOLY_CODE && VOLC_CODE && g_volc.x < 0.5) { col += volcano_glow(j, dist); }
    return vec4f(apply_fog(col, i.rel), 1.0);
}

// Where p lies on the volcanoes (see procgen::Volcano): x how far out on the nearest, in foot radii (9 on none), y 0
// in an active crater and round it (warm ground), else 1. Distances along the ground: the pixel is up on the cone,
// the middle on the datum sphere. Worked out once per pixel by fs, for terrain_material (g_volc).
// z: the bearing round it (-1 at the middle, see volcano_bearing), w: its index in the stamps.
fn volcano_cone(b: u32, p: WPos) -> vec4f {
    var o = vec4f(9.0, 1.0, -1.0, 0.0);
    let r = volc_range();
    for (var k = r.x; k < r.y; k++) {
        if (stamp_at(k).ci.w != i32(b)) { continue; }
        let v = volc_get(k);
        let dv = vec3f(p.i - v.c.i) + (p.f - v.c.f);
        let vu = volc_up(v);
        let x = length(dv - vu * dot(dv, vu)) / v.r;
        if (x < o.x) { o = vec4f(x, select(1.0, smoothstep(v.crater / v.r, 1.8 * v.crater / v.r, x), v.live), 0.0, f32(k)); }
    }
    if (o.x < 9.0) {
        let v = volc_get(u32(o.w));
        o.z = volcano_bearing(p, v.c, volc_up(v));
    }
    return o;
}
var<private> g_volc: vec4f = vec4f(9.0, 1.0, -1.0, 0.0);

// How bare of plants the cone is at g (see volcano_cone), 0..1: the upper cone, and less of it on the old, worn side
// (volcano_side), where the woods climb higher. j: a jitter of the edge.
fn volcano_bare(g: vec4f, b: u32, j: f32) -> f32 {
    var sd = 0.55;
    if (g.z >= 0.0) { sd = volcano_side(g.z, body_seed(b) ^ VOLC_SEED); }
    return 1.0 - smoothstep(0.62 - 0.25 * sd, 0.9 - 0.2 * sd, g.x + j);
}

// An active volcano's crater on the night side: a lava lake on its floor with a dark crust broken into plates, its
// lower walls lit by it, and a few glowing fissures down the upper flanks (see procgen::Volcano). The lake shows
// faintly by day.
fn volcano_glow(i: VOut, dist: f32) -> vec3f {
    let r = volc_range();
    if (r.y <= r.x) { return vec3f(0.0); }
    let mu = dot(normalize(i.up), G.sun_true.xyz);
    let dark = 1.0 - smoothstep(-0.10, 0.04, mu);
    let p = wpos_from_rel(i.body, i.rel);
    var c = vec3f(0.0);
    for (var k = r.x; k < r.y; k++) {
        if (stamp_at(k).ci.w != i32(i.body) || stamp_at(k).p.z < 1.5) { continue; }
        let v = volc_get(k);
        let dv = vec3f(p.i - v.c.i) + (p.f - v.c.f);
        let vu = volc_up(v);
        let lt = length(dv - vu * dot(dv, vu));
        let xf = lt / v.r;
        if (xf > 0.5) { continue; }
        let xc = lt / v.crater;
        let xr = v.crater / v.r;
        let sv = body_seed(i.body) ^ VOLC_SEED;
        // the lake: mostly dark, cooled crust in plates; thin seams glow between them, broken (most of a seam is
        // crusted over), with a few brighter patches where it is fresh, and here and there along the shore. It reads
        // by day too. Its glow lights the foot of the walls faintly from below, unevenly; little by day.
        let shore = 0.43 + 0.05 * vnoise3(p, 1, 7u, sv ^ 0x7a1u).x;
        if (xc < 0.6) {
            let near_l = 1.0 - smoothstep(300.0, 1500.0, dist);
            let lake = 1.0 - smoothstep(shore - 0.02, shore, xc);
            let cn = vnoise3(p, 1, 5u, sv ^ 0x7a2u).x + 0.4 * vnoise3(p, 1, 3u, sv ^ 0x7a3u).x * near_l;
            let open = smoothstep(-0.3, 0.3, vnoise3(p, 1, 5u, sv ^ 0x7a4u).x + 0.5 * vnoise3(p, 1, 3u, sv ^ 0x7a5u).x);
            let crack = (1.0 - smoothstep(0.0, 0.02 + 1.2e-5 * dist, abs(cn))) * open;
            let fresh = smoothstep(0.6, 0.85, vnoise3(p, 1, 5u, sv ^ 0x7a6u).x);
            let sh = smoothstep(0.2, 0.6, vnoise3(p, 1, 4u, sv ^ 0x7a7u).x);
            let edge = (1.0 - smoothstep(0.0, 0.015, shore - xc)) * sh;
            c += vec3f(1.0, 0.33, 0.06) * (lake * (5.0 * crack + 0.5 * fresh * (0.4 + 0.6 * open) * (1.0 - 0.7 * dark) + 2.0 * edge) * mix(1.0, 1.3, dark));
        }
        let wl = smoothstep(shore - 0.02, shore + 0.02, xc) * (1.0 - smoothstep(shore, shore + 0.15, xc));
        c += vec3f(0.8, 0.18, 0.04) * (wl * smoothstep(-0.5, 0.5, vnoise3(p, 1, 7u, sv ^ 0x7a8u).x) * mix(0.008, 0.02, dark));
        // fissures on the upper flanks at night: cracks that wander and branch (the zero lines of a noise), most of
        // them hidden under the crust, dull red to orange, brighter in places; whole flanks have none
        let a = volcano_bearing(p, v.c, vu);
        if (a >= 0.0 && dark > 0.0) {
            let band = smoothstep(1.3 * xr, 2.0 * xr, xf) * (1.0 - smoothstep(0.2, 0.45, xf + 0.1 * volcano_oct(a, 9, sv ^ 0xf150u)));
            let sect = smoothstep(0.1, 0.5, volcano_oct(a, 4, sv ^ 0xf151u));
            if (band * sect > 0.0) {
                let fz = vnoise3(p, 1, 7u, sv ^ 0xf152u).x + 0.35 * vnoise3(p, 1, 5u, sv ^ 0xf153u).x;
                let crack = 1.0 - smoothstep(0.0, 0.05 + 3e-5 * dist, abs(fz));
                let vis = smoothstep(-0.05, 0.4, vnoise3(p, 1, 8u, sv ^ 0xf154u).x);
                let hot = 0.5 + 0.5 * vnoise3(p, 1, 6u, sv ^ 0xf155u).x;
                c += mix(vec3f(0.45, 0.06, 0.01), vec3f(0.95, 0.32, 0.05), hot) * (crack * vis * sect * band * dark * (1.0 + 2.0 * hot));
            }
        }
    }
    return c;
}

// Places scattered in cells of 2^sh metres (at most one in a cell, at a random spot, if a hash beats `prob`): a glow
// round each, widened to the pixel's footprint `pix` with its light kept (so a far town is a dim dot, not a flicker).
// ub: up in the body frame (distances are measured along the ground). x: light, y: a wide halo round each (suburbs).
fn city_layer(p: WPos, ub: vec3f, sh: u32, pix: f32, seed: u32, prob: f32, rlo: f32, rhi: f32) -> vec2f {
    let cs = f32(1u << sh);
    let ci = p.i >> vec3u(sh);
    let fr = (vec3f(p.i & vec3i(i32((1u << sh) - 1u))) + p.f) / cs;
    let base = ci + select(vec3i(0), vec3i(-1), fr < vec3f(0.5));
    var acc = vec2f(0.0);
    for (var k = 0; k < 8; k++) {
        let c = base + vec3i(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let h = hash3(c, seed);
        if (f32(h & 1023u) * (1.0 / 1023.0) >= prob) { continue; }
        let h2 = hash3(c, seed ^ 0x5bd1u);
        let pt = vec3f(f32(h2 & 255u), f32((h2 >> 8u) & 255u), f32((h2 >> 16u) & 255u)) * (0.5 / 255.0) + 0.25;
        let dd = (vec3f(c - ci) + pt - fr) * cs;
        let dt = dd - ub * dot(dd, ub);
        let d2 = dot(dt, dt);
        let r = mix(rlo, rhi, f32(h >> 24u) * (1.0 / 255.0)) * cs;
        let b = 0.3 + 0.7 * f32((h >> 12u) & 255u) * (1.0 / 255.0);
        let re2 = max(r * r, pix * pix);
        acc += vec2f(b * (r * r / re2) * exp(-d2 / re2), b * exp(-d2 / (9.0 * r * r)));
    }
    return acc;
}

// City lights on the night side, seen from high up (above about 30 km; they fade out on the way down, so they
// never have to match the ground). Warm, sparse clusters where people would live: low, temperate to warm land near
// the coast and the rivers; none in deserts, on ice, deep in the rainforest or high in the mountains. A few bright
// cities in each region, towns round them and strung along the roads between, all at random spots: no grid.
fn city_lights(i: VOut, hs: f32, sea_w: f32, dist: f32) -> vec3f {
    let alt = G.space.x;
    if (alt < 30000.0 || dist < 15000.0 || hs <= 0.0 || sea_w > 0.5 || !biome_mode(i.body) || (body_flags(i.body) & 1u) == 0u) { return vec3f(0.0); }
    let up = normalize(i.up);
    let mu = dot(up, G.sun_true.xyz);
    let dark = (1.0 - smoothstep(-0.14, 0.0, mu)) * smoothstep(30000.0, 80000.0, alt);
    if (dark <= 0.001) { return vec3f(0.0); }
    let t = i.clim.x;
    let m = i.clim.y;
    // how far above the nearest sea, lake or river
    let above = i.height - max(i.wl, body_sea(i.body));
    let near = 1.0 - smoothstep(30.0, 350.0, above);
    let jungle = smoothstep(0.74, 0.84, t) * smoothstep(0.70, 0.82, m);
    let hab = smoothstep(0.30, 0.42, t) * smoothstep(0.18, 0.32, m) * (1.0 - smoothstep(500.0, 1400.0, hs)) * (0.2 + 0.8 * near) * (1.0 - jungle * (1.0 - 0.8 * near));
    if (hab <= 0.01) { return vec3f(0.0); }
    let p = wpos_from_rel(i.body, i.rel);
    let sd = body_seed(i.body);
    let keep = g_lmin;
    g_lmin = dist * (1.0 / 600.0);
    // settled regions (32 km noise, more of them by the water) and the roads across them (the zero lines of an 8 km noise)
    let reg = fbm3(p, 4, 17u, 3u, sd ^ 0xc17u) + 0.30 * (near - 0.5);
    var light = 0.0;
    if (reg > 0.0) {
        let rw = smoothstep(0.0, 0.40, reg) * hab;
        let road = 1.0 - smoothstep(0.0, 0.06, abs(fbm3(p, 4, 15u, 2u, sd ^ 0xc19u)));
        let ub = up * body_rot(i.body);
        let pix = dist * G.screen.w;
        // cities in 16 km cells, towns in 2 km cells: thick round the cities, strung along the roads, few elsewhere
        let city = city_layer(p, ub, 14u, pix, sd ^ 0xc1bu, 0.35 * rw, 0.04, 0.10);
        let town = city_layer(p, ub, 11u, pix, sd ^ 0xc1cu, min(rw * (0.12 + 0.45 * road + 0.8 * city.y), 0.9), 0.06, 0.16);
        light = city.x * 2.0 + city.y * rw * 0.10 + town.x * 0.8 + road * city.y * rw * 0.05;
    }
    g_lmin = keep;
    return vec3f(1.0, 0.60, 0.26) * (light * dark * 0.10);
}

@fragment
fn fs_shadow(i: VOut) {}

// GI_UPDATE_HERE (ray-traced modules: shaders/gi_update.wgsl, see raytrace::rt_source)
