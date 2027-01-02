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
fn shape_cf_node(slot: u32, g: vec2f, k: f32) -> vec3f {
    let base = slot * SHAPE_TEXELS;
    let t = clamp(g * 0.5, vec2f(0.0), vec2f(16.0));
    let i = min(vec2u(t), vec2u(15u));
    var cf = shape_bil(base, i, 1u, t - vec2f(i));
    if (k > 0.0) {
        let j = min(vec2u(t * 0.5), vec2u(7u)) * 2u;
        cf = mix(cf, shape_bil(base, j, 2u, (t - vec2f(j)) * 0.5), k);
    }
    return cf.xyz;
}
fn shape_q_node(b: u32, slot: u32, g: vec2f, k: f32) -> ShapeQ {
    return shape_q(b, shape_cf_node(slot, g, k));
}
// The multipliers `d` grid steps away from a vertex at g, whose own fields are cf0. Off the node's edge the fields run
// on as they came.
fn shape_q_beside(b: u32, slot: u32, g: vec2f, d: vec2f, k: f32, cf0: vec3f) -> ShapeQ {
    let n = g + d;
    var cf = vec3f(0.0);
    if (any(n < vec2f(0.0)) || any(n > vec2f(32.0))) { cf = 2.0 * cf0 - shape_cf_node(slot, g - d, k); } else { cf = shape_cf_node(slot, n, k); }
    if (cf0.x >= 0.0) { cf = max(cf, vec3f(0.0)); }
    return shape_q(b, cf);
}
// (where the two neighbours for the normal lie on the node's grid, in steps from the vertex: xy the first, zw the second)
var<private> g_beside: vec4f = vec4f(0.0);
fn grid_beside(node: Node, g: vec2f, gp: GridPoint, t1: vec3f, t2: vec3f, eps: f32) -> vec4f {
    let da = node_grid(node, g + vec2f(1.0, 0.0)).off - gp.off;
    let db = node_grid(node, g + vec2f(0.0, 1.0)).off - gp.off;
    let a = vec2f(dot(da, t1), dot(da, t2));
    let c = vec2f(dot(db, t1), dot(db, t2));
    let det = a.x * c.y - a.y * c.x;
    if (abs(det) < 1e-9) { return vec4f(0.0); }
    return clamp(vec4f(c.y, -a.y, -c.x, a.x) * (eps / det), vec4f(-2.0), vec4f(2.0));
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
// (and for the rock benches of mapped mountains, thick beds and thin ones, see bench in planet.wgsl)
var<private> g_bench_a: vec3f = vec3f(0.0);
var<private> g_bench_b: vec3f = vec3f(0.0);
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
const ROCK_SAND_RED: vec3f = vec3f(1.12, 0.68, 0.47);   // (a purer red was blood in the blue light of the shade)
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
        if (o >= 3u) { wgt = max(wgt, 0.70 * smoothstep(vec3f(0.10), vec3f(0.35), a)); }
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
    let high = smoothstep(vec3f(100.0), vec3f(400.0), above);
    let w = smoothstep(vec3f(300.0), vec3f(1100.0), mtn) * high;
    let wh = smoothstep(vec3f(120.0), vec3f(450.0), mtn) * high;
    var v = vec3f(0.0);
    var sharp = vec3f(0.0);
    var x1 = vec3f(0.0);
    for (var o = 0u; o < 4u; o++) {
        let f = crest_fade(800.0 * exp2(-f32(o)));
        if (f <= 0.0) { break; }
        let q = noise_octave3(p0, p1, p2, 1, 11u, o, s ^ CREST_SEED);
        let x = vec3f(q.p.x, q.q.x, q.r.x);
        let c = max(1.0 - 2.6 * abs(x), vec3f(0.0));
        v -= f * c * c * (1.0 - 0.25 * f32(o));
        if (o == 1u) { let t = max(x, vec3f(0.0)); v += f * 0.8 * t * t; x1 += f * x; }
        if (o == 2u) { x1 += f * x; }
        if (o == 3u) { x1 += f * 0.6 * x; }
        if (o >= 2u) { let r = 1.0 - min(2.2 * abs(x), vec3f(1.0)); sharp += f * (80.0 + 40.0 * f32(o)) * (r * r - 0.25); }
    }
    let d = min(0.2 * mtn, vec3f(CREST_DEPTH)) * w * v;
    let e = max(above + d - 600.0, vec3f(0.0));
    let t = e / (e + 500.0);
    return d + wh * t * (CREST_HORN * t * (smoothstep(vec3f(-0.9), vec3f(0.8), x1) - 0.35) + sharp);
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
    g_bench_a = vec3f(0.0);
    g_bench_b = vec3f(0.0);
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
    if (ck > 0.0 && any(h > vec3f(sea + 100.0 * ck))) {
        let m = s_mtn / ck;
        let above = (h - sea) / ck;
        var share = vec3f(0.0);
        var d = vec3f(0.0);
        if (geo_on(b)) {
            share.x = range_share(geo0.e.w, above.x, geo0.open * (1.0 - rcut.x));
            share.y = range_share(geo1.e.w, above.y, geo1.open * (1.0 - rcut.y));
            share.z = range_share(geo2.e.w, above.z, geo2.open * (1.0 - rcut.z));
        }
        if (any(share < vec3f(1.0)) && any(m > vec3f(120.0))) { d = (1.0 - share) * crest_breakup3(p0, p1, p2, body_seed(b), m, above); }
        if (any(share > vec3f(0.0))) {
            // (one body of code for the three points: three copies of the ribs would make the vertex shader slow to compile)
            var r = vec3f(0.0);
            for (var i = 0u; i < 3u; i++) {
                let first = i == 0u;
                let last = i == 2u;
                var pi = p1;
                if (first) { pi = p0; }
                if (last) { pi = p2; }
                let v = range_shape(pi, normalize(vec3f(pi.i) + pi.f), body_seed(b), select(select(m.y, m.z, last), m.x, first),
                    select(select(above.y, above.z, last), above.x, first), select(select(geo1.g, geo2.g, last), geo0.g, first));
                r = select(r, vec3f(v), vec3<bool>(first, i == 1u, last));
                g_bench_a = select(g_bench_a, vec3f(g_bench.x), vec3<bool>(first, i == 1u, last));
                g_bench_b = select(g_bench_b, vec3f(g_bench.y), vec3<bool>(first, i == 1u, last));
            }
            d += share * r;
            g_bench_a *= share * ck;
            g_bench_b *= share * ck;
        }
        d *= ck;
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
        // (each neighbour has its own multipliers: where canyon country begins the land rises 270 m within 50, and with
        // the vertex's own for all three that whole wall was lit and painted as level ground. The vertex's last: they
        // leave g_kq behind)
        let cf0 = shape_cf_node(slot, g, k);
        let q1 = shape_q_beside(b, slot, g, g_beside.xy, k, cf0);
        let q2 = shape_q_beside(b, slot, g, g_beside.zw, k, cf0);
        let q = shape_q(b, cf0);
        shape_wl(b, q);
        let cut = s_hr - h;
        h = vec3f(
            shape_apply(b, LayerSums(h.x, s_hr.x, s_mtn.x, s_rug.x, s_carve.x, s_mtn_r.x, s_rug_r.x, s_carve_r.x, s_tc.x, s_pm.x, s_pr.x, s_pbw.x, s_pbt.x, s_pc.x), q),
            shape_apply(b, LayerSums(h.y, s_hr.y, s_mtn.y, s_rug.y, s_carve.y, s_mtn_r.y, s_rug_r.y, s_carve_r.y, s_tc.y, s_pm.y, s_pr.y, s_pbw.y, s_pbt.y, s_pc.y), q1),
            shape_apply(b, LayerSums(h.z, s_hr.z, s_mtn.z, s_rug.z, s_carve.z, s_mtn_r.z, s_rug_r.z, s_carve_r.z, s_tc.z, s_pm.z, s_pr.z, s_pbw.z, s_pbt.z, s_pc.z), q2));
        // (karst: not near the camera's home site nor from 9 km, see karst_fade)
        var extra = max(q.cliff, max(q1.cliff, q2.cliff)) > 2.0 || max(q.dune, max(q1.dune, q2.dune)) > 0.0;
        if (KARST_CODE && VOLC_CODE && !extra && !g_karst_off && g_kq.x > 0.0) { extra = karst_fade(b, p0) * karst_home(b, p0) > 0.0; }
        if (extra) {
            // (p0 last: g_cany and g_wall are then those of the vertex itself)
            let e1 = shape_extra(b, p1, q1, cut.y, h.y);
            let e2 = shape_extra(b, p2, q2, cut.z, h.z);
            h = vec3f(shape_extra(b, p0, q, cut.x, h.x), e1, e2);
        }
    }
    let h0 = stamp_height(b, p0, h.x);
    let graded = g_graded;
    let hs = vec3f(h0, stamp_height(b, p1, h.y), stamp_height(b, p2, h.z));
    g_graded = graded;
    // (graded ground has no benches left)
    if (any(abs(hs - h) > vec3f(0.01))) {
        g_bench_a = vec3f(0.0);
        g_bench_b = vec3f(0.0);
    }
    return hs;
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
    vc_out[a + 8u] = vec4f(o.wl, g_graded, 0.0, 0.0);
}

// How far fallen snow (weather.rs Snowpack) raises the drawn ground, metres: not on graded ground, where streets, floors
// and yards of a town lie flush with it, nor on steep or wet ground, nor further off than it can be seen.
// (A function of the place alone, so neighbouring nodes agree on shared edges.)
fn snow_lift(b: u32, rel: vec3f, n_up: f32, over_water: f32, graded: f32) -> f32 {
    if (G.snowpack.x <= 0.0 || b != 0u) { return 0.0; }
    return min(G.snowpack.x, 0.16) * (1.0 - smoothstep(0.0, 0.25, graded)) * smoothstep(0.75, 0.92, n_up) * smoothstep(0.1, 0.7, over_water) * (1.0 - smoothstep(300.0, 700.0, length(rel)));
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
    let v8 = vc_in[a + 8u];
    o.rel += rot * v2.xyz * snow_lift(b, o.rel, dot(v1.xyz, v2.xyz), v0.w - max(v8.x, G.world.y), v8.y);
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
    o.wl = v8.x;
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
    if (!is_shadow) { o.rel += o.up * snow_lift(o.body, o.rel, dot(o.normal, o.up), o.height - max(o.wl, G.world.y), g_graded); }
    o.clip = P.view_proj * vec4f(o.rel, 1.0);
    return o;
}

// How far a point of the datum sphere is from the eye, for what detail the mesh shows there, its height not known yet.
// Straight down it counts no more than the eye stands above the ground: from the datum itself a summit 2 km up was
// 2 km from a walker standing on it, so high ranges were drawn without their fine shape and stones hung over them.
// (A function of the place alone, so neighbouring nodes agree on shared edges.)
fn datum_dist(rel: vec3f, up: vec3f) -> f32 {
    // (another body, seen from this one: as it is)
    if (distance(G.planet.xyz + up * G.planet.w, rel) > 0.02 * G.planet.w) { return length(rel); }
    let v = dot(rel, up);
    let w = min(abs(v), max(G.cam_pos.y - G.light3.x, 1.7));
    return sqrt(max(dot(rel, rel) - v * v, 0.0) + w * w);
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
    g_lmin = datum_dist(node.center_rel + rot * gp.off, rot * gp.dir) * (1.0 / 128.0);
    g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
    g_tribd = g_lmin * 128.0;
    // Border vertices reach a little into the neighbouring node. Neighbours compute the
    // shared edge from different origins, so without the overlap rounding leaves hairline
    // gaps; both nodes sample the same surface, so the overlap itself is invisible.
    let edge = step(vec2f(f32(GRID) - 0.5), g0) - step(g0, vec2f(0.5));
    let is_edge = edge.x != 0.0 || edge.y != 0.0;
    // (4% of a cell, and one or two centimetres in the small cells close by: nodes agree on a brook's bank to a hair, see
    // geo_at, and where the bank bends a wider strip stood out of it as a splinter)
    let lap = 0.04 * clamp(node.cell / 1.3, 0.5, 1.0);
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
            g_lmin = datum_dist(node.center_rel + rot * gp.off, rot * gp.dir) * (1.0 / 128.0);
            g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
            g_tribd = g_lmin * 128.0;
            s = terrain_layers(b, gp.wp, gp.dir);
            h = node_height(b, slot, s, g, k, gp.wp);
        } else if (k > 0.0 && shape_on(b)) {
            h = node_height(b, slot, s, g, k, gp.wp);
        }
        if (is_edge) {
            gp = node_grid(node, g + edge * lap);
            g_lmin = datum_dist(node.center_rel + rot * gp.off, rot * gp.dir) * (1.0 / 128.0);
            g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
            g_tribd = g_lmin * 128.0;
            s = terrain_layers(b, gp.wp, gp.dir);
            h = node_height(b, slot, s, g + edge * lap, k, gp.wp);
        }
        // (the gullies the last terrain_layers left out, once, into its sums as it would have put them, and the
        // height from those again: the shape field and the stamps must take them as the main pass's do, or the
        // shadow map lies above the ground)
        if (g_gully_k > 0.0) {
            let gd = gully_at(node, gp, select(g, g + edge * lap, is_edge)).x * g_gully_k;
            s.h += gd;
            s.hr += gd;
            s.rug += gd;
            s.rug_r += gd;
            h = node_height(b, slot, s, select(g, g + edge * lap, is_edge), k, gp.wp);
        }
        n = gp.dir;
    } else {
        // The height and its two neighbours for the normal are evaluated together (see
        // terrain_height3). Which grid point a vertex sits on depends on the CDLOD morph, and the morph on the height.
        var t1 = tangent_x(gp.dir);
        var t2 = cross(gp.dir, t1);
        var eps = max(node.cell, 0.5);
        // (the height first, alone, tells how far the vertex morphs; then the three heights once, where it ends up. A second
        // place for them, for the vertices that turn out to morph, doubled the time this shader takes to compile: the
        // driver writes the whole terrain out at every call. As a loop it crashed Mesa's software driver.)
        h = node_height(b, slot, terrain_layers(b, gp.wp, gp.dir), g, 0.0, gp.wp);
        let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * h));
        k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
        let gm = g - fract(g * 0.5) * 2.0 * k;
        if (any(gm != g)) {
            g = gm;
            gp = node_grid(node, g);
            g_lmin = datum_dist(node.center_rel + rot * gp.off, rot * gp.dir) * (1.0 / 128.0);
            g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
            g_tribd = g_lmin * 128.0;
            t1 = tangent_x(gp.dir);
            t2 = cross(gp.dir, t1);
        }
        eps = max(node.cell * (1.0 + k), 0.5);
        // (At a node's border the strip that reaches over the neighbour follows the slope measured here. Measured another way
        // than over the border, it is not the slope of the neighbour's ground: at the crest of a brook's bank the strip stood
        // two centimetres over it, a white spike in the edge of the snow. So beside water it is measured towards the
        // neighbour's next corner, and the strip lies in the neighbour's own ground.)
        if (is_edge && abs(h - g_wl) < 4.0) {
            let across = select(vec2f(0.0, edge.y), vec2f(edge.x, 0.0), edge.x != 0.0);
            let out = node_grid(node, g + across).off - gp.off;
            t1 = normalize(out - gp.dir * dot(out, gp.dir));
            t2 = cross(gp.dir, t1);
            t2 *= select(1.0, -1.0, dot(node_grid(node, g + edge).off - gp.off, t2) < 0.0);
        }
        g_gully_at = gully_at(node, gp, g);
        g_beside = grid_beside(node, g, gp, t1, t2, eps);
        let h3 = terrain_height3(b, gp.wp, wpos_add(gp.wp, t1 * eps), wpos_add(gp.wp, t2 * eps), gp.dir, slot, g, k);
        h = h3.x;
        let hx1 = h3.y;
        let hz1 = h3.z;
        // (the heights the light sees)
        var hn = h3;
        // Rock benches narrower than the grid's cells: one vertex lands on a bench and the next beside it, and a low sun
        // lit a row of equal teeth along each. There the face is lit as if they were not there; the ground shader paints
        // its ledges on. A bench runs four tenths of its bed's thickness, over the tangent of the slope.
        if (any(g_bench_a != vec3f(0.0)) || any(g_bench_b != vec3f(0.0))) {
            let hb = h3 - g_bench_a - g_bench_b;
            let runs = vec2f(18.0, 6.0) * eps / max(length(hb.xx - hb.yz), 0.05 * eps);
            let gone = 1.0 - smoothstep(vec2f(1.5 * eps), vec2f(4.0 * eps), runs);
            hn = h3 - g_bench_a * gone.x - g_bench_b * gone.y;
        }
        n = normalize(gp.dir * eps + t1 * (hn.x - hn.y) + t2 * (hn.x - hn.z));
        // (the normal without the gullies, for the ground's material: a gully wall steep enough for soil, scree or
        // rock made the ground shader lay all of them close up, which cost 1.8 ms on the walk; the light keeps them)
        let gd3 = g_gully_d3;
        let n0 = normalize(gp.dir * eps + t1 * ((hn.x - gd3.x) - (hn.y - gd3.y)) + t2 * ((hn.x - gd3.x) - (hn.z - gd3.z)));
        g_gully_ds = dot(n0, gp.dir) - dot(n, gp.dir);
        if (is_edge) {
            // The overlap strip is 4% of a cell wide: follow the slope just measured for the
            // normal instead of evaluating the whole terrain recipe again.
            let ge = node_grid(node, g + edge * lap);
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
@group(3) @binding(3) var noise_vol: texture_3d<f32>;       // groundtex::noise_volume
@group(3) @binding(4) var noise_samp: sampler;

// vnoise3 read from a volume that holds it ready (value and slopes, 32 cells each way and over again): another noise of the
// same kind at a fraction of the price. For the look alone: anything Rust or another shader works out too needs vnoise3.
fn tnoise3(p: WPos, k: i32, n: u32, s: u32) -> vec4f {
    let l = lattice(p, k, n, vec3i(0));
    return textureSampleLevel(noise_vol, noise_samp, (vec3f(l.c & vec3i(31)) + l.f) * (1.0 / 32.0) + fract(f32(s) * vec3f(0.7549, 0.5698, 0.4302)), 0.0);
}

const G_LITTER: i32 = 0;
const G_NEEDLES: i32 = 1;
const G_SOIL: i32 = 2;
const G_MOSS: i32 = 3;
const G_TURF: i32 = 4;
const G_PEBBLES: i32 = 5;
const G_ROCK: i32 = 6;
const G_SAND: i32 = 7;
const G_LIME: i32 = 8;
const G_SANDSTONE: i32 = 9;
const G_BASALT: i32 = 10;
const G_SHINGLE: i32 = 11;
const G_DESERT: i32 = 12;
const G_MUD: i32 = 13;
const G_SNOW: i32 = 14;
const G_RIPPLES: i32 = 15;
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
// Per layer: the depth in metres between the lowest and the highest point of its height map. Twin of
// GROUND_LAYERS in src/groundtex.rs, like the two tables after it (a test compares them).
var<private> g_lu: vec3f = vec3f(1.0, 0.0, 0.0);     // the directions in which the u and v of loose ground run (see the terrain's main)
var<private> g_lv: vec3f = vec3f(0.0, 0.0, 1.0);
var<private> g_dist: f32;     // metres from the eye to this pixel
// The two directions for a bank that faces `turn` eighths of a circle from x, laid from the sky (tl 0) or tilted by 37 (1)
// or 58 degrees (2).
struct BankAxes { u: vec3f, v: vec3f };
fn bank_axes(turn: f32, tl: i32) -> BankAxes {
    if (tl == 0) { return BankAxes(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0)); }
    let hd = vec2f(cos(turn * (PI / 4.0)), sin(turn * (PI / 4.0)));
    let t = select(vec2f(0.8, 0.6), vec2f(0.53, 0.848), tl == 2);
    return BankAxes(vec3f(hd.y, 0.0, -hd.x), vec3f(hd.x * t.x, -t.y, hd.y * t.x));
}
fn ground_relief(layer: i32) -> f32 {
    var d = array<f32, 16>(
        0.014,   // leaf litter: leaves and twigs lying on one another
        0.008,   // needle carpet
        0.025,   // bare soil: crumbs and clods
        0.030,   // moss cushions
        0.010,   // turf
        0.050,   // scree: broken stones standing proud
        0.090,   // granite: rounded slabs, open joints
        0.035,   // sand: loose, uneven
        0.120,   // limestone: beds and blocks
        0.080,   // sandstone: laminae and beds
        0.120,   // basalt: broken faces
        0.030,   // shingle: rounded pebbles
        0.030,   // desert floor: stones on hard sand
        0.020,   // dry mud: plates with open cracks
        0.040,   // snow
        0.011);  // wind ripples in sand
    return d[clamp(layer, 0, 15)];
}
// How often each layer repeats in one far tile (15.3 m): whole numbers, so that the texture coordinates may wrap by
// whole far tiles. They give each scan its real size (GROUND_LAYERS in src/groundtex.rs).
fn ground_tiles(layer: i32) -> f32 {
    var d = array<f32, 16>(9.0, 9.0, 8.0, 12.0, 11.0, 8.0, 4.0, 5.0, 4.0, 5.0, 4.0, 7.0, 4.0, 4.0, 6.0, 10.0);
    return d[clamp(layer, 0, 15)];
}
// The mean colour of each layer (linear). The scans are shifted to these tones when they are loaded, so a biome's
// or a rock's own colour is a tint on top of them.
fn ground_tone(layer: i32) -> vec3f {
    var d = array<vec3f, 16>(
        vec3f(0.112, 0.075, 0.047), vec3f(0.151, 0.096, 0.046), vec3f(0.100, 0.072, 0.047), vec3f(0.067, 0.101, 0.025),
        vec3f(0.082, 0.108, 0.033), vec3f(0.216, 0.195, 0.168), vec3f(0.197, 0.187, 0.171), vec3f(0.277, 0.244, 0.174),
        vec3f(0.197, 0.187, 0.171), vec3f(0.197, 0.187, 0.171), vec3f(0.197, 0.187, 0.171), vec3f(0.216, 0.195, 0.168),
        vec3f(0.100, 0.072, 0.047), vec3f(0.100, 0.072, 0.047), vec3f(0.600, 0.620, 0.650), vec3f(0.277, 0.244, 0.174));
    return d[clamp(layer, 0, 15)];
}
// How a scan of bare ground differs from its own mean, to be laid over the colour a biome gives its earth. Taken colour by
// colour, its grey grains came out pale green and its brown ones red: from the air open land was painted like camouflage.
// So mostly light and dark are kept, and of those less with the distance, where one pixel holds many grains.
fn bare_ratio(c: vec3f, tone: vec3f, dist: f32) -> vec3f {
    let far = smoothstep(12.0, 90.0, dist);
    let l = dot(c, vec3f(0.3, 0.6, 0.1)) / dot(tone, vec3f(0.3, 0.6, 0.1));
    return mix(vec3f(mix(l, 1.0, 0.35 * far)), c / tone, mix(0.45, 0.12, far));
}
// No visible repeats: the land is cut into patches a few metres wide along the contours of a slow noise, and each
// patch reads the tile from another place. In the seam between two patches both are read and the higher surface wins,
// so the seam runs round stones instead of through them. Set once per pixel (ground_patches).
var<private> g_pa: vec2f;     // this patch's place in the tile
var<private> g_pb: vec2f;     // the next one's
var<private> g_pw: f32;       // 0..1 across the seam (0: only the first is read)
fn ground_patches(wp: WPos, dist: f32) {
    g_pw = 0.0;
    let v = (vnoise3(wp, 1, 4u, 93u).x * 0.5 + 0.5) * 9.0;
    let k = floor(v);
    let i = i32(k);
    g_pa = vec2f(hashf(i, 3, 94u), hashf(i, 5, 95u));
    g_pb = vec2f(hashf(i + 1, 3, 94u), hashf(i + 1, 5, 95u));
    g_pw = smoothstep(0.30, 0.70, v - k);
    if (dist > 400.0) { g_pw = step(0.5, g_pw); }
    if (g_pw >= 1.0) { g_pa = g_pb; g_pw = 0.0; }
}

struct GRelief {
    off: vec2f,   // how far the texture coordinates move to where the ray meets the height field
    h: f32,       // height there, 1 = top of the relief
    sun: f32,     // 1 = the sun reaches the point, 0 = a stone or the lip of a joint stands in the way
};

// uv, gx, gy: the layer's texture coordinates and their screen gradients; per: repeats per metre.
// vt: the view direction (towards the eye) along the surface, in the texture's (u, v); vn: its part
// along the normal. st, sn: the same for the sun. depth: metres, already faded by distance.
fn ground_trace(layer: i32, uv0: vec2f, gx: vec2f, gy: vec2f, per: f32, vt: vec2f, vn: f32, st: vec2f, sn: f32, depth0: f32) -> GRelief {
    var o = GRelief(vec2f(0.0), 1.0, 1.0);
    // (in a seam between two patches the relief settles: the two would sink to different places)
    let uv = uv0 + select(g_pa, g_pb, g_pw > 0.5);
    let depth = depth0 * smoothstep(0.0, 0.5, abs(g_pw - 0.5));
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
    var gap0 = 1.0 - textureSampleGrad(ground_a, ground_samp, uv, layer, hx, hy).a;
    var hit = 1.0;
    for (var q = 1.0; q <= steps; q += 1.0) {
        let t = q * inv;
        let gap = (1.0 - t) - textureSampleGrad(ground_a, ground_samp, uv + span * t, layer, hx, hy).a;
        if (gap <= 0.0) {
            // the wall of a joint is steep: close in on it by halving (a straight fit between the two
            // steps put it at a different place for every ray, and a joint became a row of dots)
            var ta = t0;
            var ga = gap0;
            var tb = t;
            var gb = gap;
            for (var j = 0; j < 4; j++) {
                let tm = 0.5 * (ta + tb);
                let gm = (1.0 - tm) - textureSampleGrad(ground_a, ground_samp, uv + span * tm, layer, hx, hy).a;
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
            let h = textureSampleGrad(ground_a, ground_samp, uv + o.off + sspan * t, layer, gx * ss, gy * ss).a;
            over = max(over, (h - (o.h + hit * t)) * (1.3 - t));
        }
        o.sun = 1.0 - smoothstep(0.0, 0.10, over);
    }
    return o;
}
const FAR_SOFT: f32 = 16.0;   // organic layers: the far tile only carries colour drift, not 9x enlarged leaves

// One reading of a layer at some scale, across the seams of the patches.
struct GroundRead { a: vec4f, b: vec4f };
fn ground_read(layer: i32, uv: vec2f, dx: vec2f, dy: vec2f) -> GroundRead {
    var r = GroundRead(textureSampleGrad(ground_a, ground_samp, uv + g_pa, layer, dx, dy), textureSampleGrad(ground_b, ground_samp, uv + g_pa, layer, dx, dy));
    if (g_pw > 0.0) {
        let a = textureSampleGrad(ground_a, ground_samp, uv + g_pb, layer, dx, dy);
        let b = textureSampleGrad(ground_b, ground_samp, uv + g_pb, layer, dx, dy);
        let w = smoothstep(0.0, 1.0, clamp((g_pw * 2.0 - 1.0) * 1.1 + (a.a - r.a.a) * 1.2 * (1.0 - abs(g_pw * 2.0 - 1.0)) + 0.5, 0.0, 1.0));
        r = GroundRead(mix(r.a, a, w), mix(r.b, b, w));
    }
    return r;
}

// Dead stalks lying crosswise between the living: the needle carpet, half as large again, is a mat of things a finger to a hand
// long and a few millimetres wide. How light it is against its mean (about 0.3 on the dark between them to 2 on the topmost), and
// its relief. From some 15 m on a stalk is less than a pixel wide and the mat has one tone.
fn dead_stalks(uvf: vec2f, dxf: vec2f, dyf: vec2f) -> vec4f {
    let n = ground_tiles(G_NEEDLES) * 0.70;
    let r = ground_read(G_NEEDLES, uvf * n, dxf * n, dyf * n);
    let k = vec3f(0.3, 0.6, 0.1);
    let q = r.b.xy * 2.0 - 1.0;
    return vec4f(g_lu * q.x + g_lv * q.y, clamp(dot(r.a.rgb, k) / dot(ground_tone(G_NEEDLES), k), 0.25, 2.6));
}

// Open turf from the air, weight `w`. `drift` is the broad unevenness known already (hummocks, moisture), about -1 to 1: tall
// grass stands where it is low. `px` is the pixel's mean footprint in metres (its long axis alone, at a flat view, would wipe
// out all that the short one still shows). Patches 11 m across go when a pixel covers 6 m, shrubs 5 m apart at 3 m, tussocks
// 2.7 m apart at 1.6 m.
struct Mosaic { tint: vec3f, slope: vec3f };
// `kept`: 1 on a town's green. It is shared out: one piece mown, the next grazed, a third left to stand for hay, each up to
// a clear line. Tufts the beasts leave stand on it with their shade, sheep keep to narrow tracks of their own beside the
// paths of people (trails.rs), and dark rank grass grows where the water stays. `sun`: where it stands, in body space.
fn green_piece(id: f32) -> vec4f {
    // (its colour, and how thick tufts stand in it)
    if (id < 0.32) { return vec4f(1.34, 1.24, 1.02, 0.0); }
    if (id < 0.70) { return vec4f(1.0, 1.0, 1.0, 0.55); }
    return vec4f(0.68, 0.79, 0.64, 1.0);
}
fn meadow_mosaic(wp: WPos, px: f32, w: f32, drift: f32, kept: f32, sun: vec3f) -> Mosaic {
    let pw = w * (1.0 - smoothstep(2.6, 6.0, px));
    if (pw <= 0.0) { return Mosaic(vec3f(1.0), vec3f(0.0)); }
    let p = vnoise3(wp, 3, 5u, 61u);
    let edge = 0.06 + 0.04 * px;
    let tw = 1.0 - smoothstep(0.6, 1.6, px);
    var t = vec4f(0.0);
    if (tw > 0.0) { t = tnoise3(wp, 3, 3u, 71u); }
    // (single tufts, a stride across and less)
    let fw = 1.0 - smoothstep(0.25, 0.7, px);
    var u = vec4f(0.0);
    if (fw > 0.0) { u = tnoise3(wp, 3, 1u, 73u) * fw; }
    // (the tufts fray every outline: a smooth one is a blot)
    let fray = 0.22 * tw * t.x + 0.26 * u.x;
    let q = p.x * 0.85 - drift * 0.5 + fray;
    let soft_edge = edge;
    let tall = smoothstep(-soft_edge, soft_edge, q - 0.10);
    let grazed = smoothstep(-soft_edge, soft_edge, -q - 0.26);
    let plain = 1.0 - 0.65 * kept;
    var c = mix(vec3f(1.0), vec3f(0.64, 0.70, 0.60), tall * plain) * mix(vec3f(1.0), vec3f(1.30, 1.16, 0.96), grazed * plain);
    // (the tall patch stands knee-high: its near rim is lit or shaded)
    var g = p.yzw * (0.16 * tall * (1.0 - tall) * 4.0 * pw);
    let sw = (1.0 - smoothstep(1.4, 3.2, px)) * (1.0 - kept);
    if (sw > 0.0) {
        // low shrubs, in company: more of them in the tall grass, few on the grazed turf
        let d = tnoise3(wp, 3, 4u, 67u);
        let soft = 0.03 + 0.05 * px;
        let shrub = smoothstep(-soft, soft, d.x - 0.44 + 0.14 * tall * p.x - 0.16 * grazed + 0.45 * tw * t.x + 0.45 * u.x) * sw;
        c *= mix(vec3f(1.0), vec3f(0.42, 0.50, 0.38), shrub);
        g += d.yzw * (0.22 * shrub * w);
    }
    if (tw > 0.0) {
        // (on a grazed green they are faint: blots all a stride or two across, drawn out by the low view, were smeared paint)
        let calm = 1.0 - 0.72 * kept;
        c *= 1.0 + calm * tw * (0.50 * smoothstep(-0.25, 0.25, t.x) - 0.28);
        g += t.yzw * (0.14 * tw * w);
        c *= 1.0 + (0.42 - 0.27 * kept) * u.x;
        g += u.yzw * (0.05 * w);
        // (and the crisp grain of single tufts: blots alone, seen at a slant, looked smeared)
        let sw3 = (0.85 + 0.15 * kept) * (1.0 - smoothstep(0.10, 0.34, px));
        if (sw3 > 0.0) {
            let v = tnoise3(wp, 3, 0u, 0x7c4u);
            c *= 1.0 + sw3 * (0.25 * smoothstep(-0.10, 0.25, v.x) - 0.23 * smoothstep(0.0, 0.32, -v.x) - 0.01);
            // (and the turf's own, a hand across: without it a calm green was out of focus)
            let sw4 = sw3 * (1.0 - smoothstep(0.08, 0.20, px));
            if (sw4 > 0.0) {
                let b = tnoise3(wp, 9, 0u, 0x7c5u);
                c *= 1.0 + sw4 * (0.60 * b.x + 0.26 * smoothstep(0.10, 0.45, b.x + 0.5 * v.x) - 0.30 * smoothstep(0.05, 0.45, -b.x - 0.5 * v.x));
                g += b.yzw * (0.10 * sw4 * w);
            }
        }
    }
    // damp hollows of a green: rushes and rank grass, dark, with the yellow of the short turf round them
    if (kept > 0.0) {
        let damp = smoothstep(0.34, 0.44 + 0.06 * px, -drift + 0.5 * p.x + 1.4 * fray);
        c *= mix(vec3f(1.0), vec3f(0.70, 0.79, 0.68), damp * kept);
        // (the pieces are some 30 m across, their borders nearly straight: a scythe follows a line, a flock a rope)
        let lot = cells3n(wpos_add(wp, (vec3f(p.x, -p.x, p.x) * 0.9 + vec3f(t.x)) * 0.8), 1, 5u, 0x7c1u);
        let mine = green_piece(lot.id);
        let next = green_piece(lot.id2);
        let inn = 0.5 + 0.5 * smoothstep(0.0, 0.02 + 0.05 * px, lot.d);
        let sort = mix(next, mine, inn);
        c *= mix(vec3f(1.0), sort.rgb, kept);
        if (tw > 0.0) {
            // tufts, and the shade each throws on the short turf behind it
            let lim = mix(0.60, 0.33, sort.w);
            let soft = 0.15 + 0.16 * px;
            let tuft = smoothstep(lim, lim + soft, tnoise3(wp, 3, 2u, 0x7c3u).x + 0.55 * u.x + 0.25 * t.x) * tw;
            let back = smoothstep(lim, lim + soft, tnoise3(wpos_add(wp, sun * 0.6), 3, 2u, 0x7c3u).x + 0.55 * tnoise3(wpos_add(wp, sun * 0.6), 3, 1u, 73u).x + 0.25 * t.x) * tw;
            c *= mix(vec3f(1.0), vec3f(0.80, 0.87, 0.74), tuft * kept) * (1.0 - 0.22 * kept * back * (1.0 - tuft));
        }
        // tracks of sheep: a foot or two wide, trodden to the earth in places and lost in others
        let f = tnoise3(wp, 1, 5u, 0x7c2u);
        let at = 32.0 * abs(f.x - 0.05) / max(length(f.yzw), 0.35);
        let shown = (1.0 - smoothstep(0.16 + 0.35 * px, 0.34 + 0.8 * px, at + 0.12 * u.x)) * (1.0 - smoothstep(0.35, 1.2, px)) * smoothstep(-0.25, 0.15, p.x + 0.5 * t.x);
        c = mix(c, vec3f(1.50, 1.24, 1.05), 0.62 * shown * kept);
    }
    // Tracks of beasts and people: they keep to one line along the edge of the taller grass and wear it down to pale
    // earth, a stride wide, plain in some places and lost in others. (The line is a contour of the field of patches.)
    let line = 10.7 * abs(p.x + 0.10) / max(length(p.yzw), 0.2);
    let worn = (1.0 - smoothstep(0.25 + 0.30 * px, 0.60 + 0.75 * px, line)) * (1.0 - smoothstep(0.5, 2.4, px)) * smoothstep(-0.35, 0.05, drift) * (1.0 - kept);
    return Mosaic(mix(mix(vec3f(1.0), c, pw), vec3f(1.52, 1.27, 1.10), 0.70 * worn * smoothstep(0.02, 0.22, w)), g);
}

// One ground layer. `uvf` is in far-tile units (15.3 m). Loose ground (`soft` > 1: litter, turf, moss, soil, sand,
// stones) is drawn at its real size near the camera and carries only a blurred drift of colour further out: a leaf
// must never be drawn a metre long. Rock (`soft` = 1) looks alike at every size, so a face is built up of the same
// scan at its real size, on the far tile, on 61 m and on 306 m, each while it is large enough on the screen to be
// seen: a mountain keeps its ribs, buttresses and cracks to the horizon.
fn ground_layer(layer: i32, uvf: vec2f, dxf: vec2f, dyf: vec2f, near_w: f32, soft: f32) -> GroundTex {
    var t: GroundTex;
    let tone = ground_tone(layer);
    let n = ground_tiles(layer);
    if (soft > 1.0) {
        // the far sample is rotated so its repetition never lines up with the near one. A softened sample is a round
        // blur. (Scaling the real footprint instead made a long thin one at grazing angles, and sand, gravel and
        // turf smeared into streaks pointing at the camera.)
        let ruv = vec2f(uvf.x * 0.8 - uvf.y * 0.6, uvf.x * 0.6 + uvf.y * 0.8);
        let la = length(dxf);
        let lb = length(dyf);
        let gr = max(min(la, lb) * soft, max(la, lb));
        let fa = textureSampleGrad(ground_a, ground_samp, ruv, layer, vec2f(gr, 0.0), vec2f(0.0, gr));
        t.a = fa;
        t.b = vec4f(0.5, 0.5, 0.85, 1.0);
        if (near_w > 0.0) {
            let r = ground_read(layer, uvf * n, dxf * n, dyf * n);
            // keep the large-scale colour drift of the far tile under the near detail
            t.a = mix(fa, vec4f(r.a.rgb * clamp(fa.rgb / tone, vec3f(0.7), vec3f(1.4)), r.a.a), near_w);
            t.b = mix(t.b, r.b, near_w);
        }
        let q = t.b.xy * 2.0 - 1.0;
        t.w = g_lu * q.x + g_lv * q.y;
        return t;
    }
    let d = g_dist;
    var col = vec3f(1.0);
    var hgt = 0.0;
    var hw = 0.0;
    var nn = vec2f(0.0);
    var ra = vec2f(0.0);
    // (two sizes at a time, a third only where they change places: every size is up to six reads a pixel)
    let w0 = 1.0 - smoothstep(60.0, 150.0, d);
    let w1 = (0.45 + 0.55 * smoothstep(20.0, 120.0, d)) * (1.0 - smoothstep(500.0, 1300.0, d));
    let w2 = smoothstep(120.0, 340.0, d) * (1.0 - smoothstep(6000.0, 16000.0, d));
    let w3 = smoothstep(1100.0, 3200.0, d);
    var ws = array<f32, 4>(w0, w1, w2, w3);
    var sc = array<f32, 4>(n, 1.0, 0.25, 0.05);
    for (var k = 0; k < 4; k++) {
        let w = ws[k];
        if (w <= 0.0) { continue; }
        // (granite and basalt stand in upright joints: at the size of a cliff they are the blocks of the bedded rock,
        // turned on their side, for their own scans hold no crack larger than a hand)
        var r: GroundRead;
        if (k > 0 && (layer == G_ROCK || layer == G_BASALT)) {
            r = ground_read(G_LIME, uvf.yx * sc[k], dxf.yx * sc[k], dyf.yx * sc[k]);
            r.a = vec4f(r.a.rgb * (tone / ground_tone(G_LIME)), r.a.a);
            r.b = r.b.yxzw;
        } else {
            r = ground_read(layer, uvf * sc[k], dxf * sc[k], dyf * sc[k]);
        }
        col *= mix(vec3f(1.0), r.a.rgb / tone, w);
        nn += (r.b.xy * 2.0 - 1.0) * w;
        hgt += r.a.a * w;
        ra += mix(vec2f(0.0), r.b.zw, w);
        hw += w;
    }
    t.a = vec4f(tone * clamp(col, vec3f(0.12), vec3f(2.6)), hgt / max(hw, 1e-3));
    t.b = vec4f(nn * 0.5 + 0.5, ra / max(hw, 1e-3));
    t.w = vec3f(nn.x, 0.0, nn.y);
    return t;
}

// How much of a face the projection along x lays, against the one along z. (To the fourth power: evenly shared, the one
// that looks along the face still drew its streaks over a good part of it.)
fn side_share(n: vec3f) -> f32 {
    let a = n.x * n.x * n.x * n.x;
    let b = n.z * n.z * n.z * n.z;
    // (and outright one of them where it has nine tenths: a second reading of everything for a tenth of the picture)
    return smoothstep(0.08, 0.92, (a + 1e-6) / (a + b + 2e-6));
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
    let wx = side_share(n);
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

// One order of the rills that run down a steep slope, too fine for the mesh (gully.rs carries the wide ones, and none on
// an alpine range): stripes along the fall line, 2^n m apart, each corner of a square lattice with a phase of its own
// (the phasor noise of `gully`). `dir`: across the slope, in the plane of the two axes after `ax` (yz, zx, xy). Returns 0 in the bed to 1 on
// the rib, and the slope of that across, for one spacing. `wander` (turns) moves the stripes sideways, so they wind.
fn rill(p: WPos, ax: u32, n: u32, dir: vec2f, wander: f32, seed: u32) -> vec2f {
    let l = lattice(p, 1, n, vec3i(0));
    // (picked by select, not by index: an index worked out at run time puts the vector in memory)
    let ci = select(select(l.c.xy, l.c.zx, ax == 1u), l.c.yz, ax == 0u);
    let f = select(select(l.f.xy, l.f.zx, ax == 1u), l.f.yz, ax == 0u);
    let u = f * f * (3.0 - 2.0 * f);
    var acc = vec2f(0.0);
    for (var k = 0; k < 4; k++) {
        let o = vec2i(k & 1, k >> 1u);
        let w = select(1.0 - u.x, u.x, o.x == 1) * select(1.0 - u.y, u.y, o.y == 1);
        let ph = f32(hash3(vec3i(ci + o, i32(ax)), seed) >> 8u) * (1.0 / 16777216.0);
        let t = 6.2831853 * (dot(f - vec2f(o), dir) + ph + wander);
        acc += (w * (0.25 + 1.5 * min(fract(ph * 7.0), 0.5))) * vec2f(cos(t), sin(t));
    }
    let m = max(length(acc), 0.4);
    let r = sqrt(0.5 + 0.5 * acc.x / m + 0.08);
    return vec2f(r, -3.1415927 * acc.y / (m * 2.0 * r));
}

// A soft border `w` broken up by `f` (about -1..1) by `k`: only where both sides are present, so nothing appears in the
// middle of either.
fn frayed(w: f32, f: f32, k: f32) -> f32 {
    return mix(w, smoothstep(0.28, 0.72, w + f * min(1.0, 5.0 * w * (1.0 - w))), k);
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
struct CellN { d: f32, id: f32, id2: f32, dir: vec3f, b: f32 }; // b: the way to the border itself, in cells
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
    let dl = max(length(dv), 1e-4);
    return CellN(f2 - f1, id, id2, dv / dl, (f2 * f2 - f1 * f1) / (2.0 * dl));
}

// A lava field. Flows lie over one another, each with a lobed front a metre or two high: the young ones are black, the old
// ones brown-grey and spotted with lichen. Some froze as smooth plates, bulged and cracked, with the skin dragged into ropes;
// others broke into clinker, heap on heap of sharp lumps. Cinder is rusty in places, and in the gaps, most along the field's
// edge, grass has taken hold. `px`: metres under a pixel; `rim`: 1 at the edge of the field, 0 well inside it.
struct LavaGround { alb: vec3f, g: vec3f, shut: f32, rough: f32, raw: f32 };
fn lava_ground(wp: WPos, px: f32, rim: f32, ub: vec3f) -> LavaGround {
    let b1 = tnoise3(wp, 1, 5u, 0x7d1u);
    let b2 = tnoise3(wp, 1, 3u, 0x7d2u);
    let c1 = tnoise3(wp, 1, 1u, 0x7d3u);
    let fine1 = 1.0 - smoothstep(0.5, 1.6, px);
    let fray = 0.34 * b1.x + 0.15 * b2.x + 0.07 * c1.x * fine1;
    // the flows, the later over the earlier: tone, how far it is clinker, and the front of the one on top
    var tone = 0.62;
    var clinker = 0.0;
    var g = vec3f(0.0);
    var foot = 0.0;
    for (var k = 0u; k < 3u; k++) {
        let f = tnoise3(wp, 1, 7u - (k & 1u), 0x7d8u + k);
        let at = f.x + fray - 0.10;
        let w = 0.012 + 0.010 * px;
        let on = smoothstep(-w, w, at);
        let front = exp2(-abs(at) * 26.0);
        // (its front stands up over what it ran across, and throws rubble and shade at its foot)
        g = g * (1.0 - on) - (f.yzw * 0.5 + b1.yzw * 0.8 + b2.yzw * 1.2) * (0.55 * front * step(0.0, at));
        foot = max(foot * (1.0 - on), front * (1.0 - on));
        tone = mix(tone, select(select(0.10, 0.38, k == 1u), 0.95, k == 0u), on);
        clinker = mix(clinker, select(select(0.35, 1.0, k == 1u), 0.15, k == 0u), on);
    }
    clinker = smoothstep(0.30, 0.70, clinker + 0.45 * b1.x);
    var shut = 0.45 * foot;
    // plates: cracked from edge to edge, bulged between the cracks
    let plate_w = (1.0 - clinker) * (1.0 - smoothstep(0.7, 2.6, px));
    if (plate_w > 0.0) {
        // (stone breaks in a jagged line: bent by broad noise alone the cracks were drawn with a felt pen)
        let near_c = 1.0 - smoothstep(0.03, 0.12, px);
        var jag = vec3f(0.0);
        if (near_c > 0.0) { jag = tnoise3(wp, 3, 0u, 0x852u).yzw * (0.085 * near_c) + tnoise3(wp, 13, 0u, 0x853u).yzw * (0.022 * near_c); }
        let c = cells3n(wpos_add(wp, (b2.yzw + 0.5 * c1.yzw) * 0.5 + jag), 1, 3u, 0x7ddu);
        // where a plate sagged or was pushed up it broke again, into slabs a step or two across that lie at a slant
        let crushed = plate_w * near_c * smoothstep(0.02, 0.22, 0.6 * b2.x + 0.5 * c1.x + 0.4 * (c.id - 0.5));
        if (crushed > 0.0) {
            let e = cells3n(wpos_add(wp, c1.yzw * 0.25 + jag * 0.55), 1, 0u, 0x854u);
            let lean = vec3f(e.id, fract(e.id * 7.3), fract(e.id * 13.7)) * 2.0 - 1.0;
            g += lean * (0.34 * crushed);
            shut = max(shut, 0.85 * crushed * (1.0 - smoothstep(0.004, 0.02 + 0.10 * fract(e.id2 * e.id * 9.1) * e.id2 + px, e.d)));
            tone += 0.30 * (e.id2 - 0.5) * crushed;
        }
        let open = 0.015 + 0.05 * smoothstep(-0.2, 0.6, b2.x);
        // (some joints gape, most are a hairline: all alike they were the cracks of dry mud)
        let torn = smoothstep(0.40, 0.75, fract((c.id + c.id2) * 5.37) + 0.35 * b2.x);
        let wide = mix(0.004, open, torn) * (1.0 + 0.8 * c1.x) + 0.05 * px;
        let gap = (1.0 - smoothstep(wide * 0.45, wide, c.d)) * mix(0.55 * (1.0 - smoothstep(0.03, 0.15, px)), 1.0, torn);
        shut = max(shut, 0.85 * gap * plate_w);
        g -= c.dir * (0.50 * plate_w * (1.0 - smoothstep(0.0, 0.30, c.d)) * (0.35 + 0.65 * torn));
        g += c1.yzw * (0.10 * plate_w * fine1);
        tone += 0.16 * (c.id - 0.5) * plate_w;
        // ropes: the skin of a flow dragged into folds a hand wide, curved like the tide's lines
        let rope_w = plate_w * (1.0 - smoothstep(0.012, 0.04, px)) * smoothstep(0.10, 0.40, b2.x + 0.5 * b1.x + 0.3 * c1.x);
        if (rope_w > 0.0) {
            // (they run across the flow and bend with it. Lines of equal height of a noise alone closed into rings, a fingerprint)
            let l = lattice(wp, 1, 2u, vec3i(0));
            let ax = abs(ub);
            var k = vec3f(23.0, 17.0, 0.0);
            if (ax.y >= ax.x && ax.y >= ax.z) { k = vec3f(23.0, 0.0, 17.0); } else if (ax.x >= ax.z) { k = vec3f(0.0, 23.0, 17.0); }
            k *= 6.2831853;
            let r = dot(k, l.f) + 110.0 * b2.x + 24.0 * c1.x;
            let run = k * 0.25 + b2.yzw * (110.0 / 8.0) + c1.yzw * 12.0;
            g += run * (0.55 * cos(r) * rope_w / max(length(run), 20.0));
            shut = max(shut, 0.40 * rope_w * smoothstep(0.3, 1.0, -sin(r)));
        }
    }
    // clinker: lumps of every size, black between them
    if (clinker > 0.0) {
        var lump = 0.55 * c1.x * fine1;
        g += c1.yzw * (0.30 * clinker * fine1);
        let w2 = 1.0 - smoothstep(0.12, 0.45, px);
        if (w2 > 0.0) {
            let c2 = tnoise3(wp, 3, 1u, 0x7d4u);
            lump += 0.55 * c2.x * w2;
            g += c2.yzw * (0.42 * clinker * w2);
        }
        let w3 = 1.0 - smoothstep(0.04, 0.16, px);
        if (w3 > 0.0) {
            let c3 = tnoise3(wp, 5, 0u, 0x7d5u);
            lump += 0.50 * c3.x * w3;
            g += c3.yzw * (0.45 * clinker * w3);
            // (broken pieces with faces and edges, a head and a fist across: noise alone was a stain on sand)
            let near_k = 1.0 - smoothstep(0.02, 0.08, px);
            if (near_k > 0.0) {
                let here = clinker * near_k;
                let c6 = tnoise3(wp, 19, 0u, 0x856u);
                let q = cells3n(wpos_add(wp, c3.yzw * 0.07 + c6.yzw * 0.015), 5, 1u, 0x855u);
                let p = cells3n(wpos_add(wp, c6.yzw * 0.022), 9, 0u, 0x857u);
                let lean = vec3f(q.id, fract(q.id * 7.3), fract(q.id * 13.7)) * 2.0 - 1.0;
                let lean2 = vec3f(p.id, fract(p.id * 7.3), fract(p.id * 13.7)) * 2.0 - 1.0;
                // (some lie whole, between others that broke small; the rest is rubble with deep holes in it)
                let small = smoothstep(0.35, 0.65, fract(q.id * 5.1) + 0.3 * c3.x);
                g += (lean * (1.1 - 0.5 * small) + lean2 * (0.25 + 0.75 * small) + c6.yzw * 0.25) * here;
                let hole = smoothstep(0.55, 0.80, fract(p.id * 11.3)) * small;
                let gap_q = 1.0 - smoothstep(0.02, 0.05 + 0.30 * fract(q.id2 * 3.7) + 2.5 * px, q.d);
                let gap_p = (1.0 - smoothstep(0.02, 0.10 + 0.30 * p.id2 + 9.0 * px, p.d)) * (0.15 + 0.85 * small);
                shut = max(shut, here * max(max(0.85 * gap_q, 0.80 * gap_p), 0.85 * hole));
                tone += (0.35 * (q.id2 - 0.5) + 0.35 * small * (p.id2 - 0.5) - 0.22) * here;
            }
        }
        shut = max(shut, 0.80 * clinker * smoothstep(0.05, 0.60, -lump));
        tone += 0.28 * clinker * lump;
    }
    // (the grain of the stone itself: blisters and pits)
    let w4 = 1.0 - smoothstep(0.010, 0.040, px);
    if (w4 > 0.0) {
        let c4 = tnoise3(wp, 23, 0u, 0x7d6u);
        let c5 = tnoise3(wp, 61, 0u, 0x7d7u);
        let raw = mix(0.35, 1.0, clinker);
        g += (c4.yzw * 0.22 + c5.yzw * 0.20) * (w4 * raw);
        tone += (0.16 * c4.x + 0.14 * c5.x) * (w4 * raw);
    }
    tone = clamp(tone, 0.0, 1.2);
    var o: LavaGround;
    o.alb = mix(vec3f(0.020, 0.0195, 0.020), vec3f(0.070, 0.064, 0.058), tone);
    // lichen on what has lain long, in spots that run together; rust where it was cinder
    let lichen = smoothstep(0.30, 0.95, tone + 0.45 * b2.x + 0.35 * c1.x * fine1) * (1.0 - 0.8 * shut);
    o.alb = mix(o.alb, vec3f(0.108, 0.110, 0.090), 0.42 * lichen);
    // (gathered round a few old vents and along the fronts, one large and many small: evenly sprinkled spots were confetti)
    let vent = tnoise3(wp, 1, 8u, 0x851u).x;
    let rusty = 2.0 * vent - 1.02 + 0.50 * b1.x + 0.60 * b2.x + 0.22 * c1.x * fine1 + 0.40 * foot * smoothstep(-0.05, 0.25, vent);
    o.alb = mix(o.alb, vec3f(0.080, 0.050, 0.038), 0.50 * smoothstep(0.0, 0.45, rusty));
    // (tuft by tuft: a smooth outline was spilt paint)
    let tuft_w = 1.0 - smoothstep(0.10, 0.50, px);
    var tuft = 0.0;
    if (tuft_w > 0.0) { tuft = (0.40 * tnoise3(wp, 3, 0u, 0x7deu).x + 0.34 * tnoise3(wp, 11, 0u, 0x7dfu).x + 0.30 * tnoise3(wp, 37, 0u, 0x7e0u).x * (1.0 - smoothstep(0.01, 0.04, px))) * tuft_w; }
    // grass and low bushes in the gaps and at the foot of the fronts, where dust has blown together
    let plants = smoothstep(0.58, 0.70, 0.62 * rim + 0.36 * b2.x - 0.22 * b1.x + 0.30 * c1.x * fine1 + tuft + 0.34 * foot + 0.30 * shut - 0.10 * (1.0 - tone));
    o.alb = mix(o.alb, mix(vec3f(0.112, 0.096, 0.048), vec3f(0.040, 0.046, 0.022), smoothstep(-0.2, 0.4, b2.x + 0.6 * c1.x)) * (1.0 + 0.5 * c1.x * fine1 + 1.3 * tuft), 0.90 * plants);
    o.g = g * (1.0 - 0.6 * plants);
    o.shut = shut * (1.0 - 0.7 * plants);
    o.raw = max(clinker, plants);
    o.rough = mix(0.60, 0.93, o.raw);
    return o;
}

// Bedrock that lies bare on level ground: sheets of stone a hand thick, one weathered back from the next, parted by two ways of
// joints that come and go, pitted, with sand or earth in the hollows and the cracks. (The scan of a cliff laid flat was a floor of
// planks, and from the air a tiled roof.) `sun`: the way to it, in body space; `at`: metres east and south, in a square of `wrap` metres that repeats without a seam.
struct Pavement { tone: f32, g: vec3f, shut: f32, fill: f32, old: f32 };
fn rock_pavement(wp: WPos, at: vec2f, wrap: f32, px: f32, sun: vec3f) -> Pavement {
    let b1 = tnoise3(wp, 1, 5u, 0x811u);
    let b2 = tnoise3(wp, 1, 3u, 0x812u);
    let c1 = tnoise3(wp, 1, 1u, 0x813u);
    let fine1 = 1.0 - smoothstep(0.5, 1.6, px);
    let w3 = 1.0 - smoothstep(0.05, 0.20, px);
    var c3 = vec4f(0.0);
    if (w3 > 0.0) { c3 = tnoise3(wp, 5, 0u, 0x814u) * w3; }
    var o: Pavement;
    // the sheets: lines of equal height of a slow noise, chipped along their edges
    let q = 5.2 * b1.x + 1.5 * b2.x + 0.22 * c1.x * fine1 + 0.05 * c3.x;
    // (a noise gives its slope per cell: here per metre)
    let gq = b1.yzw * (5.2 / 32.0) + b2.yzw * (1.5 / 8.0) + c1.yzw * (0.11 * fine1);
    let rate = max(length(gq), 0.03);
    let sheet = floor(q);
    let f = q - sheet;
    let id = fract(sin(sheet * 12.9898) * 43758.547);
    // metres to the edge this sheet lies under (ahead) and to the one it ends in itself
    let to_up = (1.0 - f) / rate;
    let to_edge = f / rate;
    let w = 0.045 + 0.6 * px;
    // (an edge stands for some strides, sinks away under dust and comes up again: an even line all round looked drawn)
    let high = smoothstep(-0.20, 0.45, 0.8 * b2.x + 0.9 * c1.x * fine1);
    let step_w = high * (1.0 - smoothstep(0.5, 2.0, px));
    o.g = (gq / rate) * (0.75 * step_w * exp2(-to_edge / w));
    o.g += b2.yzw * 0.25 + c1.yzw * (0.16 * fine1) + c3.yzw * 0.05;
    o.shut = mix(0.62, 0.34, smoothstep(0.02, 0.10, px)) * step_w * exp2(-to_up / (1.6 * w));
    let wide = smoothstep(0.08, 0.5, px);
    o.tone = 1.0 + (0.08 + 0.12 * wide) * (id - 0.5) + 0.22 * b2.x * (1.0 - 0.6 * wide) + 0.20 * c1.x * fine1 + 0.16 * c3.x;
    // the joints
    let jw = 1.0 - smoothstep(0.10, 0.45, px);
    if (jw > 0.0) {
        let bend = vec2f(b1.y, b1.w) * 2.0 + vec2f(0.35 * b2.x + 0.24 * c1.y, 0.24 * c1.x + 0.35 * b2.y) + vec2f(c3.y, c3.w) * 0.014;
        let p = (at + bend) * (1.0 / wrap);
        let j = vec2f(dot(p, vec2f(71.0, 23.0)), dot(p, vec2f(-29.0, 103.0)));
        let gap = vec2f(wrap / 74.6, wrap / 107.0);
        // (they come at uneven distances, and no two are as wide: master joints, hairlines, and some that never opened)
        let jn = floor(j);
        let jr = fract(sin(jn * vec2f(12.9898, 78.233) + vec2f(1.3, 4.7)) * 43758.547);
        let d = abs(fract(j) - 0.25 - 0.5 * fract(jr * 17.0)) * gap;
        let size = max(jr * jr * 2.2 - 0.12, vec2f(0.0));
        // (a joint runs some metres, closes, and another opens beside it)
        let run = smoothstep(vec2f(0.16), vec2f(0.50), vec2f(tnoise3(wp, 1, 4u, 0x815u).x, tnoise3(wp, 1, 4u, 0x816u).x) + 0.75 * vec2f(c1.x, -c1.x) + 0.30 * c3.x);
        // (nor does any stay open all its way: dust and grit have shut it here and there, and what is left is a row of short cracks.
        // One dark line over ten metres of floor was a groove cut with a saw)
        let silted = smoothstep(-0.12, 0.30, 0.55 * c1.y + 0.45 * b2.z + 0.55 * c3.x + 0.10);
        let open = run * (0.10 + 0.90 * silted) * min(size, vec2f(1.0)) * (0.005 + 0.024 * smoothstep(-0.2, 0.6, 0.3 * b2.x + 0.7 * c1.x + 0.45 * c3.x) + 0.006 * c3.x * (1.0 - smoothstep(0.02, 0.06, px)));
        let cut = (1.0 - smoothstep(open * 0.4, open + 0.7 * px, d)) * step(vec2f(0.02), run) * min(size * 2.5, vec2f(1.0)) * min(vec2f(1.0), (open + 0.012) / (0.7 * px + 0.012));
        let c = max(cut.x, cut.y) * jw * (0.15 + 0.85 * silted);
        // (most have filled with dust: only here and there one looks down into the dark)
        o.shut = max(o.shut, c * (0.26 + 0.36 * smoothstep(0.0, 0.5, c1.x - 0.5 * b2.x)));
        // (their lips are worn round and paler)
        o.tone += 0.10 * jw * max(run.x * exp2(-d.x * 9.0), run.y * exp2(-d.y * 9.0));
    }
    // the stone's own grain, and pits where it has weathered
    let w4 = 1.0 - smoothstep(0.010, 0.040, px);
    if (w4 > 0.0) {
        let c4 = tnoise3(wp, 23, 0u, 0x817u);
        o.g += c4.yzw * (0.10 * w4);
        o.tone += 0.10 * c4.x * w4;
        let pit = smoothstep(0.36, 0.60, c4.x + 0.18 * c3.x + 0.35 * b2.x - 0.12) * w4;
        o.shut = max(o.shut, 0.24 * pit);
    }
    // what has blown and washed into the hollows, grain by grain at its rim
    var rag = 0.30 * c3.x;
    let w5 = 1.0 - smoothstep(0.02, 0.10, px);
    if (w5 > 0.0) { rag += 0.20 * tnoise3(wp, 17, 0u, 0x818u).x * w5; }
    o.fill = smoothstep(0.10 - 0.25 * wide, 0.22 + 0.45 * wide, -0.75 * c1.x * fine1 - 0.55 * b2.x + 0.30 * b1.x + rag + 0.42 * step_w * exp2(-to_up / 0.45) - 0.12);
    // (what frost and heat have split from the edge above lies at its foot: sharp pieces a finger to a hand long, thickest
    // against the step, a stray one further out)
    let w6 = 1.0 - smoothstep(0.012, 0.045, px);
    let lie = (step_w * (exp2(-to_up / 0.30) + 0.16 * exp2(-to_up / 1.6)) + 0.10 * o.fill) * w6;
    if (lie > 0.02) {
        for (var k = 0; k < 2; k++) {
            let r = cells3n(wpos_add(wp, c3.yzw * 0.012), select(7, 15, k == 1), 0u, 0x861u + u32(k));
            let sel = fract(r.id * 9.7);
            let here = smoothstep(0.0, 0.04, lie * select(0.55, 0.9, k == 1) - sel);
            if (here > 0.0) {
                let rim = 0.10 + 0.22 * fract(r.id * 23.1);
                let soft = 0.03 + select(7.0, 15.0, k == 1) * px;
                let on = smoothstep(rim - soft, rim + soft, r.d) * here;
                let lean = vec3f(r.id, fract(r.id * 7.3), fract(r.id * 13.7)) * 2.0 - 1.0;
                o.fill *= 1.0 - on;
                // (each throws its shadow to one side only: a dark line all round it was a drawing of a stone)
                let lee = smoothstep(0.05, 0.60, -dot(r.dir, sun));
                o.shut = mix(max(o.shut, 0.60 * here * lee * smoothstep(rim - 0.14 - soft, rim - 0.02, r.d)), 0.0, on);
                o.tone = mix(o.tone, 1.02 + 0.60 * (fract(r.id * 3.3) - 0.4), on);
                o.g = mix(o.g, lean * 0.55 + r.dir * (0.9 * exp2(-(r.d - rim) / 0.05)), on);
            }
        }
    }
    o.old = smoothstep(0.15, 0.75, id * 0.20 + 0.15 + 0.8 * b2.x + 0.45 * c1.x * fine1 + 0.35 * c3.x) * (1.0 - 0.55 * wide);
    return o;
}

// Single things strewn over the land, one to a cell of 2^n / per m: from here to the nearest one's middle, in cells, and its
// id 0..1. They lie in space, so the ground cuts them at every height and no two show the same size.
fn strewn(p: WPos, per: i32, n: u32, s: u32) -> vec4f {
    let l = lattice(p, per, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var best = vec4f(9.0, 0.0, 0.0, 0.0);
    var f1 = 9.0;
    for (var k = 0; k < 8; k++) {
        let off = base + vec3i(k & 1, (k >> 1u) & 1, k >> 2u);
        let h = hash3(l.c + off, s);
        let v = vec3f(off) + vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15 - l.f;
        let d = dot(v, v);
        if (d < f1) { f1 = d; best = vec4f(v, f32(h >> 24u) / 255.0); }
    }
    return best;
}

// The nearest of things strewn over the ground as a real ball half sunk in it, as the line of sight passes it: a flat picture of
// a round stone is a splinter when a bank is seen along its side. `lo`, `hi`: its radius in cells, `share`: how many places hold
// one, `lump` -1..1: how it bulges here. On it 0..1, its id, the shade it lays round itself, and the way it faces.
struct Ball { on: f32, id: f32, shade: f32, n: vec3f }
fn ball_on(p: WPos, per: i32, s: u32, rot: mat3x3f, gn: vec3f, ray: vec3f, px: f32, lo: f32, hi: f32, share: f32, lump: f32, sunk: f32) -> Ball {
    let l = lattice(p, per, 0u, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var best = Ball(0.0, 0.0, 0.0, gn);
    var near_t = 9.0;
    // (every one within reach is tried, not the nearest only: that one's cell ended in the middle of its neighbour)
    for (var k = 0; k < 8; k++) {
        let off = base + vec3i(k & 1, (k >> 1u) & 1, k >> 2u);
        let h = hash3(l.c + off, s);
        let id = f32(h >> 24u) / 255.0;
        if (fract(id * 13.0) >= share) { continue; }
        let v = rot * (vec3f(off) + vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15 - l.f);
        let deep = dot(v, gn);
        if (abs(deep) > 0.32) { continue; }
        let size = fract(id * 7.0);
        let r = mix(lo, hi, size * size);
        let flat_v = v - gn * deep;
        let q = flat_v + gn * (r * (mix(-0.45, 0.35, fract(id * 31.0)) - sunk));
        let along = dot(q, ray);
        let miss = q - ray * along;
        let rr = r * (1.0 + 0.16 * lump);
        let far_ = length(miss);
        best.shade = max(best.shade, 1.0 - smoothstep(0.75 * r, 1.45 * r, length(flat_v)));
        if (far_ > 1.3 * r || along > r || along > near_t) { continue; }
        let ball = normalize(-miss - ray * sqrt(max(rr * rr - far_ * far_, 0.0)) + gn * (0.001 * r));
        // (only what stands out of the ground)
        let aa = clamp(px * f32(per), 0.06 * r, 0.5 * r);
        let on = (1.0 - smoothstep(rr - aa, rr + 0.5 * aa, far_)) * smoothstep(-0.02 * r, 0.10 * r, dot(q + ball * rr, gn));
        if (on > best.on) { best.on = on; best.id = id; best.n = ball; near_t = along; }
    }
    best.shade *= 1.0 - best.on;
    return best;
}

// Broken earth: how deep it lies below its highest crowns here, metres, and the slope of that in body space. Lumps a foot, a
// hand and a finger wide, round on top with creases between. `rough` 0..1: washed smooth or freshly broken.
// (`d`: the broad swells, the same all along one line of sight)
fn earth_deep(p: WPos, d: vec4f, rough: f32, fine: f32) -> vec4f {
    let a = tnoise3(p, 3, 0u, 0x7d1u);
    let b = tnoise3(p, 8, 0u, 0x7d2u);
    var c = vec4f(0.0);
    if (fine > 0.0) { c = tnoise3(p, 21, 0u, 0x7d3u); }
    let ka = 0.060 * mix(0.35, 1.0, rough);
    let kb = 0.030 * mix(0.25, 1.0, rough);
    let kc = 0.006 * fine * mix(0.4, 1.0, rough);
    let deep = 0.045 * (0.5 - d.x) + ka * (0.55 - abs(a.x)) + kb * (0.55 - abs(b.x)) + kc * (0.55 - abs(c.x));
    return vec4f(max(deep, 0.0), -(0.045 * d.yzw + (3.0 * ka * sign(a.x)) * a.yzw + (8.0 * kb * sign(b.x)) * b.yzw + (21.0 * kc * sign(c.x)) * c.yzw));
}
// Where the line of sight meets that earth: `at` the place, `deep` 0..1 how far down, `slope` as above, `sun` 1 where the sun
// reaches it. `ray` and `sun` in body space, `gn` the ground's direction there; `k` 1 near the eye to 0 where it is flat.
struct Dug { at: WPos, deep: f32, slope: vec3f, sun: f32, off: vec3f }
fn earth_dug(p: WPos, ray: vec3f, gn: vec3f, sun: vec3f, rough: f32, fine: f32, k: f32) -> Dug {
    let d = tnoise3(p, 1, 0u, 0x7d4u);
    let vn = -dot(ray, gn);
    // (per metre down; along the ground at most 1.7 metres, else the relief smears at the rim)
    let go = (ray + gn * vn) / max(vn, 0.6) - gn;
    // (the highest crown and the deepest crease there can be here: only between them is there anything to look for)
    let top = k * max(0.045 * (0.5 - d.x), 0.0);
    let most = top + k * (0.033 * mix(0.35, 1.0, rough) + 0.017 * mix(0.25, 1.0, rough) + 0.003 * fine);
    let steps = ceil(mix(3.0, 6.0, k));
    var lo = top;
    var hi = most;
    for (var q = 1.0; q <= steps; q += 1.0) {
        let t = mix(top, most, q / steps);
        if (t >= k * earth_deep(wpos_add(p, go * t), d, rough, 0.0).x) { hi = t; break; }
        lo = t;
    }
    for (var q = 0; q < 3; q++) {
        let t = 0.5 * (lo + hi);
        if (t >= k * earth_deep(wpos_add(p, go * t), d, rough, 0.0).x) { hi = t; } else { lo = t; }
    }
    let at = wpos_add(p, go * hi);
    let e = earth_deep(at, d, rough, fine);
    var lit = 1.0;
    let sn = dot(sun, gn);
    if (sn > 0.02 && k > 0.2) {
        let up_s = (sun - gn * sn) / max(sn, 0.25) + gn;
        for (var q = 1; q <= 2; q++) {
            let t = (hi - top) * (f32(q) - 0.4) * 0.5;
            lit = min(lit, 1.0 - smoothstep(0.0, 0.010, (hi - t) - k * earth_deep(wpos_add(at, up_s * t), d, rough, 0.0).x - 0.003));
        }
    }
    return Dug(at, clamp(e.x / 0.09, 0.0, 1.0), e.yzw * k, lit, go * hi);
}

// One layer of fallen leaves lying on the ground, one to a cell of 1 / per m: how far inside the nearest leaf this point is
// (0 outside, 1 at its midrib), its id, and which way its blade faces here (added to the ground's direction, body space).
// `a1`, `a2`: level axes of the ground, each leaf points its own way in them.
struct Fallen { inside: f32, id: f32, gap: f32, vein: f32, tilt: vec3f }
fn fallen(p: WPos, per: i32, s: u32, a1: vec3f, a2: vec3f, bend: f32) -> Fallen {
    let st = strewn(p, per, 0u, s);
    let turn = 6.2832 * fract(st.w * 11.0);
    let long = a1 * cos(turn) + a2 * sin(turn);
    let wide = a2 * cos(turn) - a1 * sin(turn);
    // (from a birch's to a maple's)
    let big = fract(st.w * 29.0);
    let size = 0.24 + 0.40 * big * big + 0.06 * fract(st.w * 83.0);
    let u = dot(st.xyz, long) / size;
    // (its midrib is bent and its edge is lobed)
    let v = dot(st.xyz, wide) / size + 0.18 * (u * u - 0.3) * (fract(st.w * 43.0) - 0.5) * 4.0;
    let half_w = mix(0.36, 0.58, fract(st.w * 17.0)) * (1.0 - u * u) * (1.0 + 0.35 * u) * (1.0 + 0.16 * sin(u * 15.0 + st.w * 50.0) * step(0.5, fract(st.w * 5.0))) + 0.05 * bend;
    let e = (half_w - abs(v)) * step(abs(u), 1.0);
    let side = select(-1.0, 1.0, v > 0.0);
    // (folded along the midrib, one end up)
    // (and one in four is dry and curled up along its sides, or stands on edge between the others)
    let curl = step(0.74, fract(st.w * 97.0));
    let tilt = wide * (side * mix(-0.35, 0.45, fract(st.w * 7.0)) + curl * 1.5 * v / half_w) + long * ((0.7 + 0.9 * curl) * (fract(st.w * 61.0) - 0.5));
    // (side veins, slanting forward from the midrib)
    let vein = abs(fract((u - 0.7 * abs(v)) * 4.0) - 0.5) * 2.0;
    // (its shade ends beyond its tips too: it went on there in straight-edged strips, which looked like glass leaves)
    let gap = clamp((abs(v) - half_w) / 0.40 + step(1.0, abs(u)) * (abs(u) - 1.0) * 2.5, 0.0, 1.0);
    return Fallen(clamp(e / 0.4, 0.0, 1.0), st.w, gap, vein, tilt);
}

// The undersides of a wall's beds (see fs): x how deep a point lies in the shade of the bed above it, y how much sky that
// bed takes from it, z the bright worn lip itself. The beds are those `bed_tone` paints: 34 m ones, their edges where the
// colour changes, and between them thinner ones that come and go. `y` is the height in the rolling bedding.
// `fl` is the place without its height: the same all the way up a wall, so that what is read there stands upright.
// `side`: level along the wall, in the body's space.
fn overhang(wp: WPos, fl: WPos, y: f32, wander: f32, px: f32, n: vec3f, up: vec3f, side: vec3f) -> vec3f {
    // how far the wall runs out for each metre it falls, and how flat the sun comes in across it
    let ca = clamp(dot(n, up), 0.0, 1.0);
    let sa = max(sqrt(1.0 - ca * ca), 0.2);
    let out = (n - up * ca) / sa;
    let sun = G.sun_dir.xyz;
    let reach = 1.0 / max(ca / sa + dot(sun, out) / max(dot(sun, up), 0.03), 0.12);
    // the lip is broken off in blocks, and whole lengths of it have fallen
    let a = tnoise3(wp, 1, 6u, 0x741u).x;
    let c = tnoise3(wp, 1, 4u, 0x742u).x;
    let d = tnoise3(wp, 1, 2u, 0x743u).x * (1.0 - smoothstep(1.0, 3.0, px));
    // Upright joints part the wall in blocks some 16 m wide. At each the lip steps up or down, juts further out or less
    // far, or is gone where the block has dropped: unbroken from end to end the shades looked like lines on a map.
    // (a joint is a crack, not a ruled line: it swings by a metre or two on its way up)
    let jc = cells3(wpos_add(fl, side * (2.4 * c + 0.9 * d)), 1, 4u, 0x745u);
    // (and what fell out of the wall left a vault: the hollow is deepest in its middle and runs out towards both joints.
    // As deep all the way across, the shades were rows of dark rectangles, like windows)
    let vault = smoothstep(0.0, 0.16, jc.x + 0.07 * d + 0.05 * c);
    let own_far = 1.0 - smoothstep(3.0, 9.0, px);
    var res = vec3f(0.0);
    for (var k = 0; k < 2; k++) {
        let big = k == 0;
        let t = select(y * (1.0 / 9.0) + 0.6 * sin(y * 0.11) + 0.4 * wander, y * (1.0 / 34.0) + 0.45 * sin(y * 0.031) + 0.25 * wander, big) - 0.5;
        let grow = select((1.0 / 9.0) + 0.066 * cos(y * 0.11), (1.0 / 34.0) + 0.01395 * cos(y * 0.031), big);
        let bed = floor(t) + 1.0;
        // metres below the lip
        let ragged = select(0.5, 1.6, big) * (c + 0.6 * d);
        let own = hashf(i32(bed), k, 0x744u);
        let blk = fract(jc.y * 7.31 + own * 5.17);
        let blk2 = fract(blk * 9.43 + 0.37);
        let below = (bed - t) / grow + ragged + select(1.4, 4.0, big) * (blk2 - 0.5) * own_far;
        let deep = select(1.3, 4.5, big) * smoothstep(0.25, 0.9, own + 0.55 * a + 0.35 * c - 0.7 * own_far * (1.0 - smoothstep(0.16, 0.34, blk))) * mix(1.0, (0.45 + 1.1 * blk) * (0.35 + 0.65 * vault), own_far) * (1.0 - smoothstep(select(1.0, 3.0, big), select(3.0, 9.0, big), px));
        if (deep < 0.02) { continue; }
        let soft = 0.15 + 0.7 * px;
        // (the shade ends on broken rock, ragged as the lip itself)
        let len = deep * reach * max(1.0 + 0.35 * c + 0.3 * d, 0.4);
        let under = smoothstep(-soft, soft, below);
        res.x = max(res.x, under * (1.0 - smoothstep(len - soft, len + soft + 0.35 * len, below)) * min(1.0, len / soft) * mix(1.0, 0.78, clamp(below / max(len, 0.1), 0.0, 1.0)));
        res.y = max(res.y, under * exp(-max(below, 0.0) / (0.8 * deep)) * min(1.0, deep / soft));
        // (just above the lip below: the edge of the bed this point belongs to)
        let above = 1.0 / grow - below;
        res.z = max(res.z, (1.0 - smoothstep(0.0, 0.6 + 2.0 * px, above)) * min(1.0, deep));
    }
    // (and the joint itself is a dark slit, open here and shut there)
    let slit = (1.0 - smoothstep(0.02, 0.05 + 0.06 * px, jc.x)) * (1.0 - smoothstep(0.8, 3.0, px)) * smoothstep(-0.05, 0.25, c + 0.5 * a);
    res.y = max(res.y, 0.8 * slit);
    return res;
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

// Two lean programs for the ground that lies wholly within some 400 m (FAR_CODE off) or wholly beyond 160 m (NEAR_CODE off,
// see Terrain::reach): every test of `dist` they settle beforehand is a constant there, and what hangs on it is left out. The
// picture is the same; the program is smaller, and its size alone cost up to two milliseconds a frame.
// In terrain_material a fade that ends by 160 m is a near_step, one that begins at 400 m or later a far_step.
override NEAR_CODE: bool = true;
override FAR_CODE: bool = true;
fn near_step(a: f32, b: f32, dist: f32) -> f32 {
    if (NEAR_CODE) { return smoothstep(a, b, dist); }
    return 1.0;
}
fn far_step(a: f32, b: f32, dist: f32) -> f32 {
    if (FAR_CODE) { return smoothstep(a, b, dist); }
    return 0.0;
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
    // (but a wall as steep as a cliff is one, gully or not)
    let slope_all = 1.0 - dot(geo_n, up);
    let slope = slope_all - i.slow.z * (1.0 - smoothstep(0.24, 0.42, slope_all));
    let h = i.height;
    let hc = climate_height(b, h, up * rot);
    let flags = body_flags(b);
    // (a river's water level is dropped beyond some 150 km, where the grid's cells are kilometres across: a corner on
    // a river spread its level over the cells round it, drawn as squares and triangles of water or river bed on the land)
    let wl = mix(i.wl, min(i.wl, body_sea(b)), far_step(150000.0, 300000.0, dist));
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
        g_eco = 0.25 * far_step(12000.0, 80000.0, dist);
        g_eco_lava = 0.08 * far_step(10000.0, 60000.0, dist);
        g_delta = i.de.x;
        bs = biome_sample(b, i.clim, max(h - zero_level(b), 0.0), slope);
        // (and wherever a lawn can still be told from a meadow: only where the ground was wet, stony or steep, a village green
        // on good level land was lush meadow without blades past the mown ones, a sheet of bright green)
        let needed = bs.e.z > 0.0 || bs.e.x > 0.0 || slope > 0.08 || (G.wet.y > 0.02 && dist < 300.0 && slope < 0.010);
        if (needed || ((!FAR_CODE || dist < 450.0) && bs.a.w > 0.3)) {
            tended = lawn(b, wp, bs) * select(1.0 - smoothstep(300.0, 450.0, dist), 1.0, needed);
            bs = lawn_ground(bs, tended);
        }
        // (a town in a stony desert was cleared of its stones long ago: red gravel lay in patches between the houses)
        if (bs.e.x > 0.0 && (!FAR_CODE || dist < 400.0) && slope < 0.12 && bs.e.w > 0.3) { bs.e.x *= 1.0 - drained(b, wp).y * (1.0 - smoothstep(300.0, 400.0, dist)); }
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
                let gfar = far_step(1500.0, 6000.0, dist);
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
        let fp = far_step(80000.0, 250000.0, dist);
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
        let fw = far_step(100000.0, 250000.0, dist);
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
    // (they wrap by twenty far tiles, 306 m: a whole number of the widest rock tile and of the turned far sample)
    let wrap = tile_far * 20.0;
    let cam_off = G.cam_pos.xz - floor(G.cam_pos.xz / wrap) * wrap;
    var uvf = (i.rel.xz + cam_off) / tile_far;
    var dxf = dpdx(i.rel.xz) / tile_far;
    var dyf = dpdy(i.rel.xz) / tile_far;
    let near_w = 1.0 - near_step(25.0, 110.0, dist);
    g_dist = dist;
    ground_patches(wp, dist);
    let cam_off3 = G.cam_pos.xyz - floor(G.cam_pos.xyz / wrap) * wrap;
    var p3 = (i.rel + cam_off3) / tile_far;
    let d3x = dpdx(i.rel) / tile_far;
    let d3y = dpdy(i.rel) / tile_far;
    // Which way the drawn surface really faces, for laying the scans. The normal comes from finer relief than the mesh:
    // where a crag folds between two vertices the drawn triangle can stand upright while the normal still says gentle
    // slope, and a scan laid from above then ran down it in streaks.
    var lay_n = geo_n;
    // (and farther off, how steep that triangle is: where a wall meets a bench its normal runs from one to the other, and
    // turf climbed the wall in a row of pointed teeth)
    var tri_slope = 0.0;
    // (loose ground follows the smooth normal unless the triangle is far off it: else each triangle of a bank chose its own
    // way to lay the scan, and stones were cut along its straight edges)
    var lay_b = geo_n;
    if ((!FAR_CODE || dist < 4000.0)) {
        var tri = cross(d3x, d3y);
        tri /= max(length(tri), 1e-20);
        if (dot(tri, geo_n) < 0.0) { tri = -tri; }
        lay_n = normalize(mix(geo_n, tri, smoothstep(0.01, 0.06, 1.0 - dot(tri, geo_n)) * (1.0 - smoothstep(200.0, 400.0, dist))));
        if ((NEAR_CODE && dist < 70.0)) { lay_b = normalize(mix(geo_n, tri, smoothstep(0.08, 0.25, 1.0 - dot(tri, geo_n)))); }
        tri_slope = (1.0 - dot(tri, up)) * smoothstep(150.0, 300.0, dist) * (1.0 - far_step(2500.0, 4000.0, dist));
    }
    let lay_slope = max(slope, max(1.0 - dot(lay_n, up), tri_slope));
    var steep = smoothstep(0.22, 0.40, lay_slope);

    // Large-scale variation and biome masks.
    let var1 = fbm3(wp, 5, 8u, 2u, 21u) * 0.5 + 0.5;
    let var2 = fbm3(wp, 5, 5u, 2u, 22u) * 0.5 + 0.5;
    let patch_n = fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5;
    // Loose ground on a bank close by is laid from straight over the bank, not from the sky: from there round pebbles came
    // out long and thin, and from the side (`steep`) as well wherever a bank faced neither along x nor along z. One of
    // eight ways to face, so each pixel still reads its scans once; the noise lets the line between two ways wander.
    g_lu = vec3f(1.0, 0.0, 0.0);
    g_lv = vec3f(0.0, 0.0, 1.0);
    let bank_s = 1.0 - dot(lay_b, up);
    if ((NEAR_CODE && dist < 70.0) && bank_s > 0.02) {
        let lean = bank_s + 0.06 * (var2 - 0.5);
        let sky_to = 0.065 + 0.5 * near_step(45.0, 70.0, dist);   // below this it is laid from the sky
        let ask = atan2(lay_b.z, lay_b.x) * (4.0 / PI) + 0.5 * (var2 - 0.5);
        let turn = round(ask);
        // (tilted as the bank is: 37 degrees, or 58 on a steep one)
        let tl = select(1, 2, lean > 0.31) * select(0, 1, lean > sky_to);
        let own = bank_axes(turn, tl);
        // Where two ways of laying meet, the stone that stands higher wins, whichever of the two it belongs to: the line runs
        // round stones instead of through them. (Two readings more, in that seam only.) How near the seam is, 0..1:
        let s_flat = 1.0 - abs(lean - sky_to) / 0.022;
        let s_tilt = select(0.0, 1.0 - abs(lean - 0.31) / 0.05, tl > 0);
        let s_turn = select(0.0, 1.0 - (0.5 - abs(ask - turn)) / 0.16, tl > 0);
        let seam = max(s_flat, max(s_tilt, s_turn));
        var use_o = false;
        if (seam > 0.0 && (NEAR_CODE && dist < 45.0)) {
            var ot = bank_axes(turn, select(select(1, 2, lean <= 0.31), select(0, 1, tl == 0), s_flat >= seam));
            if (s_turn >= seam) { ot = bank_axes(turn + select(-1.0, 1.0, ask > turn), tl); }
            let ly = select(G_PEBBLES, G_SHINGLE, wet_world && h < wl + 3.0);
            let nt = ground_tiles(ly);
            let gp = max(length(d3x), length(d3y)) * nt * 2.0;
            let pt = select(g_pa, g_pb, g_pw > 0.5);
            let ha = textureSampleGrad(ground_a, ground_samp, vec2f(dot(p3, own.u), dot(p3, own.v)) * nt + pt, ly, vec2f(gp, 0.0), vec2f(0.0, gp)).a;
            let hb = textureSampleGrad(ground_a, ground_samp, vec2f(dot(p3, ot.u), dot(p3, ot.v)) * nt + pt, ly, vec2f(gp, 0.0), vec2f(0.0, gp)).a;
            use_o = hb - ha > 1.0 - seam;
            if (use_o) { g_lu = ot.u; g_lv = ot.v; }
        }
        if (!use_o) { g_lu = own.u; g_lv = own.v; }
        uvf = vec2f(dot(p3, g_lu), dot(p3, g_lv));
        dxf = vec2f(dot(d3x, g_lu), dot(d3x, g_lv));
        dyf = vec2f(dot(d3y, g_lu), dot(d3y, g_lv));
        // (only what stands nearly upright is still laid from the side)
        if (tl > 0) { steep = smoothstep(0.55, 0.72, lay_slope); }
    }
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
    let fpm = sqrt(fpx * min(length(dpdx(i.rel)), length(dpdy(i.rel))));
    let lump_fade = 1.0 - smoothstep(0.5, 1.25, fpx);
    // The land between the reach of the scans and the far mountains (8 m and 2 m lumps, for as long as a pixel can hold
    // them): borders between grass, stones and rock break up into tongues, islands and ledges, scrub into single
    // bushes, and the slope has relief. With the slow noises alone a hillside was blurred blots of three colours.
    // (not on level grass, which has its own patches, nor under trees: it is read for every pixel of a flight otherwise)
    let mid = near_step(40.0, 140.0, dist) * (1.0 - tended.y) * (1.0 - forest) * max(smoothstep(0.02, 0.06, slope), step(0.001, bs.f.w));
    var frayed_by = 0.0;
    var fray_r = 0.0;                // rock comes out along its beds
    var fray_g = vec3f(0.0);
    var bush = 0.5;
    if (mid > 0.0 && fpx < 5.0) {
        let wa = mid * (1.0 - smoothstep(2.0, 5.0, fpx));
        let l8 = tnoise3(wp, 1, 3u, 0x541u);
        frayed_by = 0.55 * wa * l8.x;
        fray_g = l8.yzw * (0.22 * wa);
        let wc = mid * (1.0 - smoothstep(0.5, 1.3, fpx));
        if (wc > 0.0) {
            let l2 = tnoise3(wp, 1, 1u, 0x542u);
            frayed_by += 0.6 * wc * l2.x;
            fray_g += l2.yzw * (0.20 * wc);
            bush = mix(0.5, smoothstep(-0.05, 0.25, l2.x + 0.35 * l8.x), wc);
        }
        fray_r = frayed_by + 0.4 * wa * vnoise_d(vec2f(h * 0.4, var1 * 6.0), 0x543u).x;
    }
    // Rills and ribs down the steep ground of the middle distance: 64 m and 16 m apart, strong on one hillside and faint on
    // the next, none on a sheer wall; the finer ones turned into the
    // beds of the wider. Water, stones and snow go down the beds, bedrock stands out on the ribs.
    // (what would hardly show is not worked out at all)
    let rill_w = max(1.1 * smoothstep(60.0, 220.0, dist) * (1.0 - smoothstep(10.0, 24.0, fpx)) * smoothstep(0.05, 0.16, slope) * (1.0 - smoothstep(0.30, 0.50, slope)) * (0.2 + 0.8 * smoothstep(-0.2, 0.4, moist_n)) * (1.0 - forest) * (1.0 - 0.8 * i.mesa.z) * (1.0 - 0.85 * bs.b.w) * (1.0 - tended.y) * select(0.0, 1.0, wet_world) - 0.1, 0.0);
    // Clefts and chimneys down the walls, 128 m apart and very uneven: they cut the beds into blocks.
    let cleft_w = smoothstep(200.0, 700.0, dist) * (1.0 - smoothstep(20.0, 50.0, fpx)) * smoothstep(0.24, 0.40, slope) * (1.0 - forest);
    var cleft = 0.0;                 // 1 in a cleft, about -0.4 on the buttress between two
    var bed = 0.0;                   // 1 in the bed of a rill, about -0.4 on the rib
    var cleft_g = vec2f(0.0);
    if (rill_w > 0.0 || cleft_w > 0.0) {
        let bn = transpose(rot) * geo_n;
        let bu = abs(transpose(rot) * up);
        var ax = 2u;
        if (bu.x >= bu.y && bu.x >= bu.z) { ax = 0u; } else if (bu.y >= bu.z) { ax = 1u; }
        var gg = select(select(bn.xy, bn.zx, ax == 1u), bn.yz, ax == 0u);
        gg /= max(length(gg), 1e-4);
        let d1 = vec2f(-gg.y, gg.x);
        if (cleft_w > 0.0) {
            let r0 = rill(wp, ax, 7u, d1, 0.5 * (var1 - 0.5) + 0.3 * (patch_n - 0.5), 0x713u);
            let keen = cleft_w * smoothstep(0.25, 0.65, var2 + 0.4 * moist_n);
            cleft = keen * (0.8 - 1.2 * r0.x);
            cleft_g = d1 * (0.55 * keen * r0.y);
        }
        let r1 = rill(wp, ax, 6u, d1, 1.3 * (var1 - 0.5) + 0.8 * (patch_n - 0.5), 0x711u);
        bed = 0.8 - 1.2 * r1.x;
        var g2 = d1 * (0.32 * r1.y);
        let fine = (1.0 - smoothstep(3.0, 7.0, fpx)) * smoothstep(0.1, 0.3, rill_w);
        if (fine > 0.0) {
            // (down the wall of the wider bed as well)
            let gd = normalize(gg - g2 * 0.8);
            let d2 = vec2f(-gd.y, gd.x);
            let r2 = rill(wp, ax, 4u, d2, 2.2 * (patch_n - 0.5) + 1.5 * (var2 - 0.5), 0x712u);
            bed += fine * 0.5 * (0.8 - 1.2 * r2.x);
            g2 += d2 * (0.28 * fine * r2.y);
        }
        bed = max(bed * rill_w, cleft) + min(cleft, 0.0);
        g2 = g2 * rill_w + cleft_g;
        fray_g += select(select(vec3f(g2, 0.0), vec3f(g2.y, 0.0, g2.x), ax == 1u), vec3f(0.0, g2), ax == 0u);
    }
    var lump_g = vec3f(0.0);
    var hollow = 0.0;
    var crown_w = 0.0;
    var tuss = 0.0;
    var sward_g = vec3f(0.0);
    if (lump_fade > 0.0) {
        let l1 = tnoise3(wp, 7, 4u, 17u);
        lump_g = l1.yzw * 0.18;
        // the half-metre lumps are below a pixel's reach long before the big ones
        if ((NEAR_CODE && dist < 40.0)) { lump_g += tnoise3(wp, 2, 0u, 18u).yzw * (0.05 * (1.0 - near_step(25.0, 40.0, dist))); }
        hollow = smoothstep(0.05, 0.6, -l1.x) * lump_fade;
        crown_w = smoothstep(0.25, 0.75, l1.x) * lump_fade;
        tuss = l1.x * lump_fade;
    }
    // Tufts of the sward (0.76 m): beyond the real blades the ground itself has to read as grass,
    // tuft by tuft, until a tuft is smaller than two pixels.
    let sward_w = (1.0 - smoothstep(0.16, 0.42, fpx)) * near_step(10.0, 28.0, dist);
    var sward = 0.0;
    if (sward_w > 0.0) {
        let t = tnoise3(wp, 21, 4u, 53u);
        sward = t.x * sward_w;
        sward_g = t.yzw * (0.16 * sward_w);
    }
    // Meso relief beyond the reach of the lumps: hummocks 9 m across and swells of 26 m, the
    // scale between the tussocks underfoot and the mesh. Without it a hillside seen from 150 m
    // to a few kilometres is a smooth sheet. Each scale fades before it falls below two pixels.
    let meso_fade = near_step(45.0, 150.0, dist) * (1.0 - far_step(3500.0, 6000.0, dist));
    var meso_g = vec3f(0.0);
    var meso_v = 0.0;
    if (meso_fade > 0.0) {
        let w9 = 1.0 - smoothstep(1.6, 4.2, fpx);
        let w26 = 1.0 - smoothstep(4.5, 12.0, fpx);
        if (w26 > 0.0) {
            let m2 = tnoise3(wp, 5, 7u, 52u);
            meso_g = m2.yzw * (0.22 * w26);
            meso_v = m2.x * 0.6 * w26;
        }
        if (w9 > 0.0) {
            let m1 = tnoise3(wp, 7, 6u, 51u);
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
    var turf_n = vec2f(0.5);  // a lawn's own patches: some 5 m and 1 m across, 0..1
    if (tended.y > 0.0) { turf_n = vec2f(fbm3(wp, 3, 4u, 2u, 24u), fbm3(wp, 3, 2u, 2u, 25u)) * 0.5 + 0.5; }
    var soil_w = clamp(smoothstep(0.60, 0.88, patch_n + forest * 0.03 + crown_w * 0.10 - hollow * 0.15) * mix(0.40 * (1.0 - 0.8 * smoothstep(50.0, 260.0, dist)), 0.66, forest) + smoothstep(0.10, 0.21, slope + (patch_n - 0.5) * 0.07 - 0.2 * bs.b.w) * 0.9 * (1.0 - 0.85 * tended.y), 0.0, 1.0);
    // (in sandy country the bare ground is the sand itself. Earth laid over it by height came up between the ripples of
    // a dune, dark specks far out into the desert)
    // (feet wear a lawn thin in small spots)
    soil_w = max(soil_w, (0.50 - 0.22 * near_step(20.0, 70.0, dist)) * tended.y * smoothstep(0.66, 0.84, 0.6 * turf_n.y + 0.5 * (1.0 - turf_n.x)));
    if (bio) { soil_w *= 1.0 - smoothstep(0.35, 0.65, bs.b.w) * (1.0 - smoothstep(0.2, 0.6, forest)); }
    // (biomes with rock pavement show bedrock on level ground too: lava, summits, desert floors)
    // (blown sand lies at its angle of repose: the slip face of a dune is sand, not bedrock)
    // (nor is there bedrock in the bank between a lawn and the terrace above it: that is turf, up to some 55 degrees)
    var rock_w = max(smoothstep(0.23, 0.34, slope + far_rk + (var1 - 0.5) * 0.10 - 0.12 * bs.b.w - 0.20 * tended.y), step(0.001, bs.e.y) * smoothstep(-0.08, 0.08, (var1 * 0.5 + patch_n * 0.5) * 1.3 - 0.15 - (1.0 - bs.e.y)));
    rock_w = max(rock_w, smoothstep(0.30, 0.40, tri_slope + 0.06 * (var2 - 0.5)) * (1.0 - tended.y) * (1.0 - bs.b.w));
    rock_w = frayed(rock_w, fray_r - 0.4 * bed, max(mid, rill_w));
    // (a lava field has a look of its own, laid over everything further down: nothing of the rock and scree under it shows)
    // (blown sand, gravel and crust end in tongues and thin sheets, with islands of one in the other: with a smooth outline they
    // were spilt paint, seen from the air above all)
    var tongues = 0.0;
    if (bio && (!NEAR_CODE || dist > 2.0) && (!FAR_CODE || dist < 900.0) && max(bs.b.w, bs.e.w) > 0.3) {
        tongues = (0.16 * tnoise3(wp, 1, 2u, 0x831u).x * (1.0 - smoothstep(0.8, 2.5, fpm)) + 0.13 * tnoise3(wp, 1, 0u, 0x832u).x * (1.0 - smoothstep(0.25, 0.8, fpm)) + 0.10 * tnoise3(wp, 5, 0u, 0x833u).x * (1.0 - smoothstep(0.05, 0.2, fpm))) * smoothstep(0.3, 0.6, max(bs.b.w, bs.e.w));
    }
    let under_lava = bio && i.clim.z > 0.38 && slope < 0.30 && tended.x <= 0.0 && (!VOLC_CODE || g_volc.x >= 1.0) && (!wet_world || h > wl + 1.5);
    // Crumbs, straws and blades at a rim: noise 33, 9 and 2.3 cm across. Every border below asks for it, so it is read once, and
    // here only (each further call is laid out in full in the program, and all ground pays for that).
    var cr = vec3f(0.0);
    if (bio && fpm < 0.25 && forest < 0.5 && (bs.e.w > 0.15 || abs(bs.b.w - 0.5) < 0.24 || (rock_w > 0.005 && rock_w < 0.995) || (soil_w > 0.10 && soil_w < 0.95))) {
        cr = vec3f(tnoise3(wp, 3, 0u, 0x851u).x * (1.0 - smoothstep(0.10, 0.25, fpm)), 0.0, 0.0);
        if (fpm < 0.10) { cr = vec3f(cr.x, tnoise3(wp, 11, 0u, 0x852u).x * (1.0 - smoothstep(0.03, 0.10, fpm)), tnoise3(wp, 43, 0u, 0x853u).x * (1.0 - smoothstep(0.008, 0.035, fpm))); }
    }
    // (on level ground the turf ends over bare rock in tufts and crumbs: a smooth rim was modelled in clay)
    if (rock_w > 0.005 && rock_w < 0.995 && fpm < 0.8 && slope < 0.25) {
        let e1 = tnoise3(wp, 3, 1u, 0x873u).x * (1.0 - smoothstep(0.25, 0.8, fpm));
        let e2 = tnoise3(wp, 5, 0u, 0x874u).x * (1.0 - smoothstep(0.08, 0.25, fpm));
        rock_w = mix(rock_w, smoothstep(0.34, 0.66, rock_w + 0.34 * e1 + 0.30 * e2 + 0.34 * cr.z), (1.0 - smoothstep(0.15, 0.25, slope)) * (1.0 - smoothstep(0.3, 0.8, fpm)));
    }
    if (under_lava) { rock_w = 0.0; }
    // A brook carries its own banks along: earth, gravel and stones over whatever rock lies below. Bare rock shows where the
    // bank is a wall, and along a stretch here and there.
    var alluv = 0.0;
    var verge = 0.0;
    var cut_bank = 0.0;   // how much this is the steep bank a brook has cut: bare earth in layers
    if (wet_world && h < wl + 3.5 && (!FAR_CODE || dist < 1500.0)) {
        // (none on a beach: earth under the sand came up through every dent of it as a dark pock)
        alluv = (1.0 - smoothstep(wl + 1.6, wl + 3.0, h + 1.2 * (var2 - 0.5))) * smoothstep(-0.60, -0.35, tnoise3(wp, 1, 6u, 0x791u).x) * (1.0 - tended.y) * (1.0 - smoothstep(0.03, 0.25, bs.b.w));
        // (a cliff over the sea is rock down to its foot; the wall a brook has cut is the earth it cut through)
        let inland = smoothstep(0.5, 3.0, wl - body_sea(b));
        alluv *= 1.0 - smoothstep(0.32, 0.46, slope) * (1.0 - inland);
        // (by a sea or a lagoon the plain can lie a metre or two over the water for kilometres, and that is meadow: only
        // its rim is what the water has laid down)
        let low = smoothstep(0.0003, 0.004, slope) * 0.8 + 0.2;
        alluv *= mix(1.0 - smoothstep(wl + 1.0 * low, wl + 2.6 * low, h + 1.2 * low * (var2 - 0.5)), 1.0, inland);
        cut_bank = alluv * inland * smoothstep(0.06, 0.16, slope + 0.10 * (var2 - 0.5)) * smoothstep(0.05, 0.35, h - wl + 0.4 * (var2 - 0.5));
        rock_w *= 1.0 - 0.95 * alluv;
        // (where it lies flat it is the greenest ground there is: grass, sedge and weeds, up to the water)
        if (bio && alluv * inland > 0.0 && (!FAR_CODE || dist < 900.0)) {
            // (asked at the datum under this spot, as grass.wgsl and forest.rs do: up here it is another noise altogether)
            verge = alluv * inland * brook_verge(wpos_add(wp, (up * rot) * (-h)), h - wl, lay_slope, bs.e.w) * (1.0 - bs.e.z) * (1.0 - i.de.x) * (1.0 - smoothstep(0.2, 0.5, bs.d.z)) * (1.0 - far_step(500.0, 900.0, dist));
        }
    }
    // Scree lies in patches at the angle of repose (about 33 to 40 degrees), below the rock that sheds it.
    // (biomes: a shore of mud, peat or bedrock has no strand of sand and gravel)
    let strand = select(1.0, (1.0 - smoothstep(0.08, 0.3, bs.e.z)) * (1.0 - smoothstep(0.3, 0.6, bs.e.y)), bio);
    // How high above the water a shore's stones reach, 0..1 of the usual 2.6 m. On a plain that lies a metre or two over
    // its lake that height went on for kilometres and drew it red with gravel: there, only the rim is shore. (An open
    // sandy beach keeps its width.)
    let rim = max(smoothstep(0.0003, 0.004, slope), smoothstep(0.3, 0.7, bs.b.w)) * 0.8 + 0.2;
    // The upper edge of a bank or beach comes and goes over a few hand's breadths: turf in tongues, stones washed up
    // among it. (The land's own height drew it as one cut line. Little downwards, or the meadow behind gets sand.)
    var hs = h;
    if (wet_world && (NEAR_CODE && dist < 160.0) && h > wl - 0.5 && h < wl + 5.0) {
        hs += max(0.25 + 1.5 * tnoise3(wp, 1, 1u, 0x531u).x + 0.9 * tnoise3(wp, 3, 0u, 0x532u).x * (1.0 - near_step(30.0, 70.0, dist)), -0.3) * rim * (1.0 - near_step(80.0, 160.0, dist));
    }
    hs += 2.4 * tongues * rim;
    var peb_w = clamp(smoothstep(0.15, 0.24, slope + (var2 - 0.5) * 0.1 - 0.14 * bs.b.w) * smoothstep(mix(0.50, 0.66, forest), mix(0.66, 0.78, forest), var2 + (patch_n - 0.5) * 0.4) * 0.85 * (1.0 - tended.y) + select(0.0, (1.0 - smoothstep(wl + 0.8 * rim, wl + 2.6 * rim, hs + var2 * rim)) * strand, wet_world), 0.0, 1.0);
    // scree chutes in the gullies of high ground, and scree fields above the trees
    let scree_far = smoothstep(0.42, 0.80, gul_w * (-gv) * 0.30 + alp * 0.85 + slope * 1.4 + (var2 - 0.5) * 0.3) * max(gul_w, alp) * 0.9;
    peb_w = max(peb_w, scree_far);
    peb_w = max(peb_w, 0.6 * smoothstep(0.15, 0.65, bed) * smoothstep(0.10, 0.20, slope));
    // a canyon's walls are rock, with talus at the foot and debris on the ledges: no turf on every bed
    peb_w = max(peb_w, i.mesa.z * 0.55 * smoothstep(0.10, 0.22, slope) * (1.0 - smoothstep(0.34, 0.52, slope)));
    // (and so are the feet and ledges of a dry mountain's walls: what falls off them lies there, coming and going along the
    // foot)
    if (bio && bs.e.w > 0.3) {
        peb_w = max(peb_w, 0.85 * smoothstep(0.3, 0.8, bs.e.w) * smoothstep(250.0, 450.0, h - body_sea(b)) * smoothstep(0.05, 0.13, slope) * (1.0 - smoothstep(0.26, 0.38, max(slope, tri_slope))) * smoothstep(0.30, 0.55, var2 * 0.6 + patch_n * 0.4) * (1.0 - tended.y));
    }
    // (a stony patch of a biome: from further off it is stones with grass and soil between them, so its edge
    // widens and it covers less, where the biome has grass to show between them; nobody leaves stones in a lawn)
    if (bio) {
        let pf = smoothstep(25.0, 200.0, dist) * smoothstep(0.02, 0.35, bs.a.w);
        // (in dry country it thins out over some strides, stone by stone: nothing grows there that would hold its edge)
        let peb_rim = 0.10 + 0.14 * pf + 0.20 * bs.e.w * (1.0 - pf);
        peb_w = max(peb_w, step(0.001, bs.e.x) * smoothstep(-peb_rim, peb_rim, (var2 * 0.6 + patch_n * 0.4) * 1.3 - 0.15 - (1.0 - bs.e.x) + 2.0 * tongues) * mix(0.9, 0.5, pf) * (1.0 - tended.y));
    }
    // (a coast of sand is sand down to the water, with shingle on a stretch here and there: a few stones laid over all of it
    // by their height came up in the troughs of the ripples, patches of black combs all over the beach)
    if (bio && wet_world && bs.b.w > 0.3) {
        let coast = smoothstep(0.3, 0.6, bs.b.w) * (1.0 - smoothstep(8.0, 16.0, h - wl));
        peb_w *= 1.0 - coast * (1.0 - smoothstep(0.42, 0.54, tnoise3(wp, 1, 9u, 0x748u).x));
    }
    peb_w = frayed(peb_w, frayed_by, mid * (1.0 - 0.6 * smoothstep(0.3, 0.7, bs.b.w)));
    if (under_lava) { peb_w = 0.0; soil_w = 1.0; }
    if (alluv > 0.0) {
        soil_w = max(soil_w, 0.95 * alluv);
        peb_w = max(peb_w, alluv * (0.25 + 0.6 * smoothstep(0.35, 0.60, patch_n + 0.4 * (var2 - 0.5))));
        // (no loose stone stays on it: they lie at its foot)
        peb_w *= 1.0 - 0.95 * cut_bank;
        peb_w *= 1.0 - 0.85 * verge;
        soil_w *= 1.0 - 0.88 * verge;
    }
    // Water sorts what it carries: the large stones lie in the bed and at its foot, gravel over them, and up on the crest of
    // the bank there is earth with a few stones left in it. One even cover from foot to crest looked like a paved dam.
    var peb_k = 1.0;    // how much smaller the stones are here
    if (wet_world && peb_w > 0.0 && (!FAR_CODE || dist < 400.0) && h > wl + 0.1 && h < wl + 4.0) {
        let run = smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - smoothstep(0.03, 0.25, bs.b.w)) * (1.0 - smoothstep(3.0, 4.0, h - wl)) * (1.0 - smoothstep(250.0, 400.0, dist));
        if (run > 0.0) {
            let fine_n = tnoise3(wp, 3, 0u, 0x7e4u).x * (1.0 - near_step(40.0, 90.0, dist));
            let lie = tnoise3(wp, 1, 1u, 0x7e3u).x + 0.5 * fine_n;
            let lvl = h - wl + 0.35 * tnoise3(wp, 1, 2u, 0x7e5u).x + 0.12 * fine_n;
            let keep = smoothstep(-0.30, 0.50, lie + 1.12 - 0.80 * lvl);
            // (between the two sizes there is bare earth, so that no stone is cut where one takes over from the other)
            let turn = abs(lvl - 0.95);
            peb_w *= 1.0 - run * (1.0 - keep * smoothstep(0.01, 0.07, turn));
            if (run > 0.5 && lvl > 0.95) { peb_k = 2.3; }
            soil_w *= 1.0 - 0.75 * run * smoothstep(1.0, 1.8, lvl + 0.5 * lie);
        }
    }
    // The rock of the region (rock_kind): bedrock, and the scree and shingle it breaks into.
    var rk_k = vec4f(0.0, 1.0, 0.0, 0.0);
    var rk_red = 0.0;
    var rk_tint = vec3f(1.0);
    if (rock_w > 0.0 || peb_w > 0.0) {
        let dp = wpos_add(wp, (up * rot) * (-h));
        rk_k = rock_kind(b, dp);
        // (a lava field is basalt, whatever it ran over: rock_at in procgen.rs)
        if (bio) { rk_k = mix(rk_k, vec4f(0.0, 0.0, 0.0, 1.0), smoothstep(0.30, 0.38, i.clim.z)); }
        // (canyon country is cut in bedded red sandstone, whatever the region's rock)
        rk_k = mix(rk_k, vec4f(0.0, 0.0, 1.0, 0.0), i.mesa.x);
        if (rk_k.z > 0.0) { rk_red = max(smoothstep(-0.30, 0.30, vnoise3(dp, 1, 12u, body_seed(b) ^ 0x55u).x), 0.6 * i.mesa.x); }
        // (under rain and plants iron-red stone weathers to buff and grey: red scree lay in green meadows like carpets)
        if (bio) { rk_red *= mix(0.15, 1.0, max(smoothstep(0.25, 0.65, bs.e.w), i.mesa.x)); }
        rk_tint = rock_tint(rk_k, rk_red);
        if (bio) { rk_tint = mix(rk_tint, vec3f(dot(rk_tint, vec3f(0.3, 0.6, 0.1))) * vec3f(1.04, 1.0, 0.93), 0.45 * rk_k.z * (1.0 - max(smoothstep(0.25, 0.65, bs.e.w), i.mesa.x))); }
    }
    // Sand at the waterline.
    var sand_w = select(0.0, (1.0 - smoothstep(wl + 0.2 * rim, wl + 1.3 * rim, hs + (var2 - 0.5) * 0.6 * rim)) * strand, wet_world);
    sand_w *= 1.0 - 0.95 * cut_bank;
    var thin_s = 0.0;     // where a brook's sand lies thin (above 0) or thick
    // (a brook drops its sand in bars, not all along both banks: between them lie its stones and the earth)
    if (wet_world && sand_w > 0.0 && (!FAR_CODE || dist < 1500.0)) {
        let bar = smoothstep(-0.05, 0.40, tnoise3(wp, 1, 4u, 0x7a3u).x + 0.5 * tnoise3(wp, 1, 2u, 0x7a4u).x);
        let brooks = smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - smoothstep(0.03, 0.25, bs.b.w));
        sand_w *= 1.0 - (1.0 - bar) * brooks;
        // (it settles where the bank lies flat: on a steep one it hung over the water like wet cloth over a box)
        // (by the smooth slope: by that of the drawn triangles it was cut out in sheets with straight edges)
        sand_w *= 1.0 - brooks * smoothstep(0.012, 0.050, slope + 0.010 * (patch_n - 0.5));
        // (and a hand above the water, among the grass, it leaves hardly any)
        // (ending in tongues and crumbs, with patches of the gravel under it washed free: it was one even sheet with a clean rim)
        thin_s = brooks * (1.0 - near_step(40.0, 80.0, dist)) * (0.34 * tnoise3(wp, 1, 0u, 0x7a7u).x + 0.24 * tnoise3(wp, 3, 0u, 0x7a8u).x);
        sand_w *= 1.0 - 0.9 * brooks * smoothstep(0.20, 0.50, h - wl + 0.4 * (var2 - 0.5) + thin_s);
        sand_w *= 1.0 - 0.95 * smoothstep(0.02, 0.10, thin_s);
        // (and where it is a finger thick the tops of the stones stand out of it)
        if (brooks > 0.0 && (NEAR_CODE && dist < 40.0)) { sand_w *= 1.0 - 0.66 * brooks * (1.0 - near_step(25.0, 40.0, dist)) * smoothstep(-0.02, 0.16, tnoise3(wp, 2, 0u, 0x7a9u).x + 0.6 * thin_s); }
    }
    // (sand thins out over the stones it lies on: islands of one in the other for half a metre, not an outline as on a map)
    if (sand_w > 0.02 && sand_w < 0.98 && (NEAR_CODE && dist < 120.0)) {
        let gr = tnoise3(wp, 5, 2u, 0x7a1u).x + 0.7 * tnoise3(wp, 3, 0u, 0x7a2u).x;
        sand_w = clamp(sand_w + 3.2 * gr * sand_w * (1.0 - sand_w) * (1.0 - near_step(60.0, 120.0, dist)), 0.0, 1.0);
    }
    // how much this is the bed of running water, 0..1
    let drowned = select(0.0, smoothstep(0.02, 0.18, wl - h) * smoothstep(0.5, 3.0, wl - body_sea(b)), wet_world);
    // Running water carries sand and mud off: a brook's bed is washed stones up to a ragged line at the water's edge, with a
    // bank of sand here and there.
    if (wet_world && h < wl + 0.4 && (!FAR_CODE || dist < 1500.0)) {
        var washed = smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - smoothstep(wl - 0.08, wl + 0.14, h + 0.25 * (var2 - 0.5))) * strand * smoothstep(mix(0.14, 0.04, drowned), mix(0.30, 0.42, drowned), patch_n + 0.3 * (var2 - 0.5));
        // (the edge between stones and silt is a scatter of single stones, not an outline cut with scissors)
        if (washed > 0.02 && washed < 0.98 && (NEAR_CODE && dist < 120.0)) {
            let gr = tnoise3(wp, 5, 2u, 0x7a5u).x + 0.8 * tnoise3(wp, 3, 0u, 0x7a6u).x;
            washed = clamp(washed + 3.0 * gr * washed * (1.0 - washed) * (1.0 - near_step(60.0, 120.0, dist)), 0.0, 1.0);
        }
        peb_w = max(peb_w, 0.95 * washed);
        soil_w *= 1.0 - 0.9 * washed;
        sand_w *= 1.0 - 0.9 * washed;
    }
    // (no loose stone holds on the steep sides of the bed: they are the earth it is cut into, dark and silted. Seen
    // along such a side its stones were a comb of needles.)
    var side = 0.0;
    var earth_w = 0.0;     // how much this is the bare earth of a brook's bank
    // (by the smooth slope, as long as the drawn triangle is not far off it: triangle by triangle it cut the stones of a gravel
    // bar along ruler-straight lines)
    let bank_slope = max(slope, 1.0 - dot(lay_b, up));
    if (wet_world && h < wl + 3.6 && (!FAR_CODE || dist < 1500.0)) {
        side = 0.95 * smoothstep(0.13, 0.23, bank_slope) * smoothstep(0.5, 3.0, wl - body_sea(b)) * strand * (1.0 - smoothstep(wl + 0.9, wl + 1.8, h));
        // (stones hold on a bank up to some 25 degrees. On a steeper one, mostly seen along its side, flat pictures of them were
        // a heap of slivers)
        let brk = smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - smoothstep(wl + 2.4, wl + 3.6, h)) * smoothstep(wl - 0.25, wl - 0.02, h);
        // (at the water's foot they have come to rest against each other, on somewhat steeper ground)
        let gn6 = tnoise3(wp, 3, 0u, 0x7e6u).x;
        let foot = 0.045 * (1.0 - smoothstep(0.16, 0.42, h - wl + 0.12 * gn6 + 0.16 * tnoise3(wp, 1, 0u, 0x7eau).x));
        let holds = 1.0 - brk * smoothstep(0.060 + foot, 0.110 + foot, bank_slope + 0.03 * gn6);
        soil_w = max(soil_w, 0.95 * peb_w * (1.0 - holds));
        earth_w = max(side, brk * smoothstep(0.045, 0.090, bank_slope));
        peb_w *= min(1.0 - side, holds);
        soil_w = max(soil_w, side);
    }
    // The crest of a cut bank: turf on a hand of dark earth full of roots, and under it the shade where the bank has been washed
    // out. (`sod` 1 in that dark band, `hang` 1 right under it)
    var sod = 0.0;
    var melt_w = 0.0;   // how much a brook's bank is wet with melting snow
    var hang = 0.0;
    if (side + cut_bank > 0.02 && (NEAR_CODE && dist < 60.0)) {
        let ln = 0.80 + 0.13 * tnoise3(wp, 1, 1u, 0x7e7u).x + 0.07 * tnoise3(wp, 3, 0u, 0x7e8u).x + 0.03 * tnoise3(wp, 11, 0u, 0x7e9u).x;
        let on = max(side, cut_bank) * (1.0 - near_step(35.0, 60.0, dist)) * smoothstep(0.05, 0.12, lay_slope) * smoothstep(0.5, 3.0, wl - body_sea(b));
        let y = h - wl - ln;
        sod = on * smoothstep(-0.015, 0.015, y);
        hang = on * smoothstep(-0.20, -0.02, y) * (1.0 - smoothstep(-0.015, 0.015, y));
    }
    // The wet bank just above a brook in the snow is not one even mosaic of pebbles: mud has run down between and over them in patches.
    if (wet_world && peb_w > 0.02 && (NEAR_CODE && dist < 60.0) && h > wl - 0.10 && h < wl + 2.6) {
        let mu = tnoise3(wp, 1, 0u, 0x7d3u).x + 0.8 * tnoise3(wp, 3, 0u, 0x7d4u).x + 0.35 * tnoise3(wp, 7, 0u, 0x7d5u).x;
        // (only where snow melts into it: on a dry bank it took the last stones of a spot and left it bare and brown)
        let mud = 0.94 * max(smoothstep(snow_l.x, snow_l.y, hc + var1 * 120.0), smoothstep(0.1, 0.4, bs.d.z)) * smoothstep(0.0, 0.50, mu + 1.6 * smoothstep(0.03, 0.22, h - wl) + 1.8 * smoothstep(0.02, 0.05, bank_slope) * smoothstep(0.02, 0.12, h - wl)) * max(smoothstep(0.02, 0.07, bank_slope), smoothstep(0.05, 0.20, h - wl)) * smoothstep(-0.10, 0.02, h - wl) * (1.0 - smoothstep(1.8, 2.6, h - wl)) * smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - near_step(30.0, 60.0, dist));
        // (all of them under deep mud: the last twentieth was gathered into companies again further down, slanted flat stones)
        peb_w *= 1.0 - smoothstep(0.0, 0.90, mud);
        soil_w = max(soil_w, mud);
        earth_w = max(earth_w, mud);
    }

    if (earth_w > 0.0) { melt_w = max(smoothstep(snow_l.x, snow_l.y, hc + var1 * 120.0), smoothstep(0.1, 0.4, bs.d.z)); }
    // Under running water the bed is silted smooth and the light on it comes from all sides: its ripples and stones hardly
    // shade themselves. (With the light and shade of dry ground the slopes of the bed were combs of long lines.)

    // Which rock, which stones, which bare ground lies here.
    var rk_l = G_ROCK;
    {
        var best = rk_k.x;
        if (rk_k.y > best) { best = rk_k.y; rk_l = G_LIME; }
        if (rk_k.z > best) { best = rk_k.z; rk_l = G_SANDSTONE; }
        if (rk_k.w > best) { rk_l = G_BASALT; }
    }
    // (water rounds stones: shingle on the shore and in river beds, broken scree everywhere else)
    let peb_l = select(G_PEBBLES, G_SHINGLE, wet_world && h < wl + 3.0 + var2);
    // (dry country: stones on hard sand, and mud in the flats that has cracked in the sun; dunes and beaches:
    // ripples where the wind packs the sand, loose sand elsewhere)
    // (which of them lies here is known a stride apart at best: asked with a plain threshold, sand met clay along ruled lines)
    let seam_n = (1.0 - near_step(35.0, 60.0, dist)) * dot(cr, vec3f(0.42, 0.28, 0.30));
    let arid = smoothstep(0.35, 0.65, bs.e.w + 0.5 * seam_n * (1.0 - smoothstep(0.04, 0.10, abs(bs.e.w - 0.5))));
    let flat_g = 1.0 - smoothstep(0.03, 0.09, slope);
    let sandy_g = select(0.0, 1.0, bs.b.w + seam_n * (1.0 - smoothstep(0.14, 0.24, abs(bs.b.w - 0.5))) > 0.5);
    // (a salt pan is hard crust: no ripples run over it)
    let salty = sandy_g > 0.5 && bs.e.w > 0.7 && dot(bs.b.rgb, vec3f(0.3, 0.6, 0.1)) > 0.53;
    let bare_l1 = select(select(G_SOIL, G_DESERT, arid > 0.5), select(G_SAND, G_DESERT, salty), sandy_g > 0.5);
    let bare_l2 = select(G_MUD, select(G_RIPPLES, G_DESERT, salty), sandy_g > 0.5);
    let bare_m = select(1.0, 0.0, salty) * select(arid * flat_g * smoothstep(0.50, 0.60, var2), (1.0 - smoothstep(0.08, 0.20, slope)) * smoothstep(0.42, 0.62, patch_n + 0.5 * (var2 - 0.5)) * 0.85, sandy_g > 0.5);

    var under = 0.0;      // how deep in the relief the view ray ended (0 top, 1 bottom)
    var relief_sun = 1.0; // sunlight left by the relief's own shadow
    // the view and sun directions along the surface, and how far the relief still reaches (see ground_trace)
    let rv = -i.rel / max(dist, 1e-3);
    let rvn = dot(rv, geo_n);
    let rvt = rv - geo_n * rvn;
    let rsn = dot(G.sun_dir.xyz, geo_n);
    let rst = G.sun_dir.xyz - geo_n * rsn;
    let relief_near = (1.0 - near_step(8.0, 15.0, dist)) * smoothstep(0.02, 0.12, rvn);
    // Wind turns round every rise: its ripples swing and fork, they do not run straight over a whole beach.
    if (sandy_g > 0.5 && dist < 200.0) {
        uvf += clamp(tnoise3(wp, 1, 3u, 0x751u).yw, vec2f(-1.5), vec2f(1.5)) * (0.45 / tile_far) + clamp(tnoise3(wp, 1, 1u, 0x752u).yw, vec2f(-1.5), vec2f(1.5)) * (0.05 / tile_far);
    }
    let uv_top = uvf;   // (before the relief of the ground moves it: see snow)
    if (near_w > 0.0) {
        // Bend the tile lattice (4 m waves, about 10 cm) so the near tile does not repeat in straight rows.
        let wv = tnoise3(wp, 1, 2u, 19u).yw * (0.05 / tile_far) * near_w;
        uvf += wv;
        p3 += g_lu * wv.x + g_lv * wv.y;
        // Relief of what lies on level ground (rock traces its own, below): the layer that covers this
        // spot, and less of it the less sure that is, so the depth closes at the border between two
        // materials instead of jumping there.
        if (relief_near > 0.0 && steep < 1.0) {
            var pl = select(G_TURF, select(G_LITTER, G_NEEDLES, conif > 0.5), forest > 0.5);
            var sure = smoothstep(0.0, 0.5, abs(forest - 0.5) * 2.0);
            // (in the order the layers are laid: each covers the ones before it)
            var bare_e = 0.0;
            if (bio) { let tb = bs.a.w * 1.4 - 0.2; bare_e = smoothstep(tb - 0.2, tb + 0.2, patch_n * 0.55 + var2 * 0.45); }
            // (two sands lie as deep as each other: closing the depth between them drew the line as a pale loop on a beach)
            if (bare_e > 0.5) { pl = select(bare_l1, bare_l2, bare_m > 0.5); sure = smoothstep(0.5, 0.85, bare_e) * select(smoothstep(0.0, 0.4, abs(bare_m - 0.5)), 1.0, sandy_g > 0.5); } else { sure *= 1.0 - smoothstep(0.15, 0.5, bare_e); }
            if (soil_w > 0.5) { pl = G_SOIL; sure = smoothstep(0.5, 0.85, soil_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, soil_w); }
            if (peb_w > 0.5) { pl = peb_l; sure = smoothstep(0.5, 0.85, peb_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, peb_w); }
            sure *= 1.0 - smoothstep(0.15, 0.5, rock_w);
            if (sand_w > 0.5) { pl = G_SAND; sure = smoothstep(0.5, 0.85, sand_w); } else { sure *= 1.0 - smoothstep(0.15, 0.5, sand_w); }
            // (and less on a bank seen along its side: there the search for the relief drew stones and clods out lengthwise)
            let along = smoothstep(0.08, 0.25, lay_slope) * (1.0 - smoothstep(0.25, 0.6, rvn));
            let depth = ground_relief(pl) / select(1.0, peb_k, pl == peb_l && peb_w > 0.5) * relief_near * (1.0 - steep) * sure * (1.0 - 0.85 * drowned) * (1.0 - 0.8 * along);
            if (depth > 0.001) {
                let on = clamp(depth / 0.002, 0.0, 1.0);
                let gn = ground_tiles(pl) * select(1.0, peb_k, pl == peb_l && peb_w > 0.5);
                let rl = ground_trace(pl, uvf * gn, dxf * gn, dyf * gn, gn / tile_far, vec2f(dot(rvt, g_lu), dot(rvt, g_lv)), rvn, vec2f(dot(rst, g_lu), dot(rst, g_lv)), rsn, depth);
                let shift = rl.off / gn;
                uvf += shift;
                p3 += g_lu * shift.x + g_lv * shift.y;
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
    // (a lawn's blades end at 26 m: MOWN_FAR in grass.wgsl)
    let blade_w = max(smoothstep(G.misc.y * 0.3, G.misc.y * 0.95, dist), 0.7 * tended.y * near_step(14.0, 27.0, dist)) * (1.0 - smoothstep(0.13, 0.23, slope));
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
    // Between the blades of a wild meadow one looks down on last year's dead grass in their shade, not on a second lawn
    let thatch = (1.0 - near_step(7.0, 26.0, dist)) * (1.0 - forest) * (1.0 - dry_bio) * (1.0 - tended.y) * select(0.0, 1.0, G.misc.y > 20.0);
    if (thatch > 0.0) {
        let k = dot(g.a.rgb, vec3f(0.3, 0.6, 0.1));
        // (dead grass is straw whatever the living is: the biome's tint, laid over it below, is taken back; and light
        // falls only on its topmost stalks)
        let living = select(vec3f(1.0), max(bs.a.rgb, vec3f(0.3)), bio);
        let straw = mix(vec3f(1.22, 0.98, 0.64), vec3f(0.88, 0.82, 0.50), var2) / living;
        g.a = vec4f(mix(g.a.rgb, k * straw * (0.72 + 0.50 * patch_n) * mix(0.50, 1.45, smoothstep(0.25, 0.75, g.a.a)), 0.75 * thatch), g.a.a);
    }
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
    if ((!NEAR_CODE || dist > 18.0) && G.fog.w > 0.05) {
        gust_far = wind_gust_far(G.cam_pos.xz + i.rel.xz, G.cam_pos.w) * min(G.fog.w, 1.5) * near_step(18.0, 60.0, dist);
        canopy_c = mix(canopy_c, canopy_c * vec3f(1.42, 1.38, 1.18) + vec3f(0.010, 0.010, 0.004), gust_far);
    }
    // (a far hillside too steep for the blades is still grass to the eye: the same sward, not the turf tile's green)
    g.a = vec4f(mix(g.a.rgb * mix(0.82, 1.0, near_step(2.0, 14.0, dist)), canopy_c, max(blade_w, far_w * 0.9) * 0.80), g.a.a);
    var bare_w = 0.0;
    var scrub_w = 0.0;
    var crust_g = vec3f(0.0);   // relief of a salt crust's rims and of a bog's hummocks (body space)
    if (bio) {
        g.a = vec4f(g.a.rgb * bs.a.rgb, g.a.a);
        if (verge > 0.0) { g.a = vec4f(mix(g.a.rgb, dot(g.a.rgb, vec3f(0.3, 0.6, 0.1)) * vec3f(0.95, 1.06, 0.46), 0.60 * verge), g.a.a); }
        // (a ledge in a sandstone wall holds a handful of dust: what grows there is thin, grey-green and half dead)
        let meagre = 0.75 * rk_k.z * smoothstep(80.0, 300.0, dist) * smoothstep(0.04, 0.12, max(slope, tri_slope));
        if (meagre > 0.0) { g.a = vec4f(mix(g.a.rgb, dot(g.a.rgb, vec3f(0.3, 0.6, 0.1)) * vec3f(1.45, 1.12, 0.62), meagre), g.a.a); }
        if (tended.y > 0.0) {
            // mown turf is cut to its pale stems: duller than the meadow, straw in it, uneven from one yard to the next
            let k = dot(g.a.rgb, vec3f(0.3, 0.6, 0.1));
            // (seen from further off the patches need the ragged edge that tufts give them: soft ones are watercolour)
            let off_ = near_step(25.0, 80.0, dist);
            var ragged = 0.0;
            if (off_ > 0.0) { ragged = 0.22 * off_ * tnoise3(wp, 3, 1u, 73u).x * (1.0 - smoothstep(0.3, 0.8, fpm)); }
            let dull = mix(mix(vec3f(k * 0.98, k * 1.06, k * 0.56), vec3f(k * 1.08, k * 1.05, k * 0.61), off_), vec3f(k * 1.35, k * 1.12, k * 0.62), mix(1.0, 0.25, off_) * smoothstep(0.35 + 0.12 * off_, 0.75 - 0.12 * off_, var2 * 0.6 + patch_n * 0.4 + ragged));
            // patches a stride or two across: clover, darker and bluer, dry spots, and here and there grass worn thin
            let clover = smoothstep(0.52 + 0.05 * off_, 0.66 - 0.04 * off_, turf_n.x + 0.15 * turf_n.y + ragged);
            let dry = smoothstep(0.52 + 0.07 * off_, 0.72 - 0.07 * off_, 1.0 - turf_n.x + 0.25 * (turf_n.y - 0.5) + ragged);
            var sward = dull * mix(vec3f(1.0), vec3f(0.75, 0.84, 0.74), (0.8 - 0.35 * off_) * clover);
            sward = mix(sward, vec3f(k * 1.42, k * 1.22, k * 0.70), (0.6 - 0.25 * off_) * dry) * (0.84 + 0.32 * turf_n.y);
            // tufts a hand wide and smaller, for as long as they are wider than a pixel or two
            if ((!NEAR_CODE || dist > 10.0) && fpm < 0.30) {
                let gr = 0.8 * tnoise3(wp, 3, 0u, 0x7e1u).x * (1.0 - smoothstep(0.10, 0.30, fpm)) + select(0.0, tnoise3(wp, 9, 0u, 0x7e2u).x * (1.0 - smoothstep(0.03, 0.10, fpm)), fpm < 0.10);
                sward *= 1.0 + 0.26 * gr * near_step(10.0, 24.0, dist);
            }
            g.a = vec4f(mix(g.a.rgb, sward, 0.88 * tended.y), g.a.a);
        }
        // the turf of dry grassland is cured straw and grey thatch with a little green at its roots, not a lawn
        let cured = smoothstep(1.06, 1.18, bs.a.r / max(bs.a.g, 0.05)) * smoothstep(0.2, 0.55, bs.e.w);
        g.a = vec4f(mix(g.a.rgb, dot(g.a.rgb, vec3f(0.3, 0.6, 0.1)) * vec3f(1.40, 1.12, 0.70), 0.75 * cured), g.a.a);
        // open ground that the biome leaves bare, in patches: soil or sand in the biome's colour
        let tb = bs.a.w * 1.4 - 0.2;
        // (the edge is ragged, grass thinning over a few metres rather than a cut line: var1 roughs it up)
        // (and wider still further off, where one pixel spans the whole fringe)
        let bfar = smoothstep(25.0, 200.0, dist);
        bare_w = smoothstep(tb - 0.24 - 0.12 * bfar, tb + 0.30 + 0.12 * bfar, patch_n * 0.55 + var2 * 0.45 + (var1 - 0.5) * 0.10 + 0.22 * cured * hollow + 2.2 * tongues);
        bare_w *= 1.0 - 0.85 * verge;
        // The grass of dry country stands in bunches, with bare earth under a litter of straw between them. (As an unbroken sheet
        // its thatch was a brown stain with a clean rim.) The same at the rim of any bare patch: turf, moss and peat thin out over
        // it. Not along water, where the grass is green to the ground; and nothing where the earth covers it all anyway.
        let bunchy = smoothstep(0.15, 0.45, bs.e.w) * (1.0 - 0.9 * smoothstep(0.30, 0.70, bs.a.w));
        let strewn = select(0.0, max(bunchy, 0.85 * smoothstep(0.03, 0.45, bare_w) * (1.0 - 0.5 * smoothstep(0.45, 0.80, bs.a.w)) * (1.0 - smoothstep(0.3, 0.6, bs.b.w))) * (1.0 - tended.y) * (1.0 - verge) * (1.0 - smoothstep(0.10, 0.30, fpm)) * (1.0 - smoothstep(0.65, 0.85, bare_w)), fpm < 0.30 && bare_w < 0.85);
        // (close by it is stalks that lie there, one over the other, with their shadows: spots of noise were a printed cloth)
        let lies = near_w * (1.0 - near_step(14.0, 40.0, dist)) * (1.0 - tended.y) * (1.0 - verge) * (1.0 - smoothstep(0.1, 0.4, forest));
        var stalks = vec4f(0.0, 0.0, 0.0, 1.0);
        if (NEAR_CODE && lies > 0.01 && bare_w < 0.95) {
            // (thicker in one place than in the next)
            stalks = mix(stalks, dead_stalks(uvf, dxf, dyf), lies * mix(0.72, 1.12, smoothstep(-0.35, 0.20, cr.x + 1.2 * (var2 - 0.5) + 0.3 * cr.y)));
        }
        if (strewn > 0.02) {
            let foot = smoothstep(0.02, 0.45, 0.9 * cr.x + 0.45 * cr.y + 0.25 * cr.z);
            let straw = smoothstep(0.0, 0.40, 0.8 * cr.z * (1.0 - lies) + 0.5 * cr.y + 0.55 * (stalks.w - 1.0));
            // (under a stand of green grass the earth lies in its shade)
            let earth = bs.b.rgb * ((0.62 + 0.55 * g.a.a) * (0.86 + 0.28 * var1) * (1.0 + 0.5 * cr.z * (1.0 - 0.7 * lies)));
            var t = mix(earth * mix(0.90, 0.52, smoothstep(0.22, 0.65, bs.a.w)), dot(earth, vec3f(0.3, 0.6, 0.1)) * vec3f(1.22, 1.06, 0.66), 0.55 * straw);
            t = mix(t, g.a.rgb * (1.0 + 0.7 * cr.z * (1.0 - 0.7 * lies)), 0.75 * foot);
            t *= mix(1.0, 0.45 + 0.60 * stalks.w, lies);
            crust_g += (stalks.xyz * rot) * (0.8 * strewn);
            g.a = vec4f(mix(g.a.rgb, t, 0.9 * strewn), g.a.a);
        }
        if (bare_w > 0.0) {
            var br: GroundTex;
            if (bare_m < 1.0) { br = ground_layer(bare_l1, uvf, dxf, dyf, near_w, FAR_SOFT); br.a = vec4f(bare_ratio(br.a.rgb, ground_tone(bare_l1), dist), br.a.a); }
            if (bare_m > 0.0) {
                var b2 = ground_layer(bare_l2, uvf, dxf, dyf, near_w, FAR_SOFT);
                b2.a = vec4f(bare_ratio(b2.a.rgb, ground_tone(bare_l2), dist), b2.a.a);
                if (bare_m < 1.0) {
                    // (which of the two lies on top is a matter of hands' breadths: from the air they run into each other)
                    let hb = hblend(br, b2, bare_m);
                    let k = near_step(18.0, 60.0, dist);
                    br = GroundTex(mix(hb.a, mix(br.a, b2.a, bare_m), k), mix(hb.b, mix(br.b, b2.b, bare_m), k), mix(hb.w, mix(br.w, b2.w, bare_m), k));
                } else { br = b2; }
            }
            var tone = 1.0;
            // sand: grain and wind ripples fixed in the world
            let sandy = bare_w * smoothstep(0.4, 0.6, bs.b.w);
            // a slip face is fresh, loose sand at the angle of repose: a shade deeper than the wind-packed flats
            tone *= 1.0 - 0.2 * sandy * smoothstep(0.07, 0.13, slope);
            // a salt crust is not blown sand: no ripples, but polygons a metre or two across with raised seams
            let salt = sandy * smoothstep(0.45, 0.62, dot(bs.b.rgb, vec3f(0.3, 0.6, 0.1))) * smoothstep(0.5, 0.9, bs.e.w);
            let flat_w = 1.0 - smoothstep(0.03, 0.09, slope);
            let salt_w = salt * flat_w;
            var crust = vec3f(1.0);
            if (salt_w > 0.0) {
                // The crust grows until its plates push against each other and break: along their seams stand thin shards a few
                // centimetres high, tilted every way, here in a row, there fallen flat or gone. Dust and mud dirty the plates,
                // brine comes up in damp grey stretches; only what broke lately is white.
                let s1 = tnoise3(wp, 1, 5u, 0x834u);
                let s2 = tnoise3(wp, 1, 2u, 0x835u);
                let see = 1.0 - smoothstep(0.08, 0.40, fpm);
                let damp = smoothstep(0.05, 0.50, s1.x + 0.35 * s2.x);
                crust = mix(mix(vec3f(0.95, 0.91, 0.84), vec3f(0.76, 0.68, 0.57), smoothstep(-0.35, 0.40, 0.8 * s2.x - 0.6 * s1.x)), vec3f(0.60, 0.55, 0.49), 0.8 * damp);
                if (see > 0.0) {
                    let s3 = tnoise3(wp, 5, 0u, 0x836u);
                    let close = 1.0 - smoothstep(0.010, 0.045, fpm);
                    var s4 = vec4f(0.0);
                    if (close > 0.0) { s4 = tnoise3(wp, 19, 0u, 0x838u) * close; }
                    let c = cells3n(wpos_add(wp, s2.yzw * 0.22 + s3.yzw * 0.045 + s4.yzw * 0.012), 1, 1u, 0x837u);
                    // (metres to the seam, measured straight: by the difference of two distances a seam between near cells was
                    // as wide as a path, and its shards lay there like gravel)
                    let m_ = c.b * 2.0;
                    // how near a seam, and how much of it stands
                    let stands = smoothstep(-0.10, 0.25, 0.55 * s2.x + 0.75 * s3.x + 0.5 * (fract(c.id + c.id2) - 0.45));
                    let belt = (0.03 + 0.030 * stands) * (1.0 + 0.6 * s3.x);
                    var tip = 0.0;
                    var g = s3.yzw * 0.10 + s4.yzw * 0.10;
                    if (close > 0.0 && m_ < 2.0 * belt) {
                        // the shards: pieces a hand wide, each with a lean of its own
                        let h = cells3n(wpos_add(wp, s4.yzw * 0.022), 29, 0u, 0x839u);
                        let in_belt = smoothstep(1.5 * belt, 0.9 * belt, m_ + 0.04 * (h.id - 0.5)) * stands * close;
                        let lean = vec3f(h.id, fract(h.id * 7.3), fract(h.id * 13.7)) * 2.0 - 1.0;
                        g += (c.dir * (0.95 * (h.id2 - 0.15)) + lean * 0.60 + s4.yzw * 0.30) * in_belt;
                        let gapd = (1.0 - smoothstep(0.02, 0.16 + 29.0 * fpm, h.d)) * smoothstep(0.1, 0.7, h.id2) * in_belt;
                        tip = in_belt * smoothstep(0.25, 0.8, fract(h.id * 5.1));
                        crust *= 1.0 - 0.36 * gapd - 0.10 * in_belt * (1.0 - tip);
                    }
                    // the seam itself, a crack where nothing stands
                    let wide = 0.014 + 0.014 * stands + 0.5 * fpm;
                    let seam = exp2(-pow(m_ / wide, 2.0)) * see * min(1.0, 0.06 / wide);
                    tip = max(tip, seam * stands);
                    g += c.dir * (0.9 * stands * seam);
                    crust *= 1.0 + 0.16 * (c.id - 0.5) + 0.12 * s3.x + 0.10 * s4.x;
                    crust = mix(crust, vec3f(1.03, 1.02, 1.00), 0.42 * tip);
                    crust *= 1.0 - 0.40 * seam * (1.0 - stands);
                    // (salt blooms over the plate beside its seam)
                    crust = mix(crust, vec3f(1.0, 0.98, 0.94), 0.16 * see * exp2(-m_ / 0.10) * (0.5 + 0.5 * stands));
                    crust_g = g * (see * salt_w);
                    let ub = up * rot;
                    crust_g -= ub * dot(crust_g, ub);
                }
            }
            br.a = vec4f(bs.b.rgb * clamp(mix(br.a.rgb, crust * mix(vec3f(1.0), vec3f(dot(br.a.rgb, vec3f(0.3, 0.6, 0.1))), 0.26) * 1.05, salt_w), vec3f(0.25), vec3f(2.2)) * tone * mix(0.86 + 0.28 * var1, 0.93 + 0.14 * var1, sandy), br.a.a);
            if (salt_w > 0.0) { br.w *= 1.0 - 0.45 * salt_w; }
            // Seen from further off a bare patch in grassland is not clean soil: tufts, moss and dead grass cover
            // part of it and the soil shows through in between, so its colour sits between the two and its edge is
            // soft. Up close the height blend keeps the soil and turf apart crisply; past about 30 m the patch fades
            // into the grass (the open ground of biomes with little grass cover (bs.a.w), dune seas among them, keeps its colour; sandy
            // patches in grassland fade like soil ones).
            let veil = near_step(25.0, 160.0, dist) * smoothstep(0.02, 0.35, bs.a.w);
            br.a = vec4f(mix(br.a.rgb, mix(br.a.rgb, g.a.rgb, 0.6) * vec3f(0.93, 0.96, 1.0), veil), br.a.a);
            // (sand is poured over what lies under it: it fills every hollow, so its edge is a line on the ground. Let through
            // between the ripples, dark turf made rows of black specks far out into a dune)
            let hb = hblend(g, br, mix(bare_w, smoothstep(0.15, 0.65, bare_w), smoothstep(0.4, 0.6, bs.b.w)));
            let soft_w = bare_w * (1.0 - 0.45 * veil);
            let lin = GroundTex(mix(g.a, br.a, soft_w), mix(g.b, br.b, soft_w), mix(g.w, br.w, soft_w));
            let lin_k = near_step(18.0, 60.0, dist);
            g = GroundTex(mix(hb.a, lin.a, lin_k), mix(hb.b, lin.b, lin_k), mix(hb.w, lin.w, lin_k));
        }
        // The floor of a bog is no earth but moss: hummocks a stride across, ochre and rusty red on their crowns, green on their
        // sides, pale straw where it dries out, and dark peat water standing between them. (It was one brown carpet.)
        let peaty = smoothstep(0.09, 0.24, bs.e.z) * smoothstep(1.06, 1.18, bs.a.r / max(bs.a.g, 0.05)) * (1.0 - smoothstep(0.2, 0.5, bs.e.w)) * (1.0 - bare_w) * (1.0 - near_step(45.0, 110.0, dist)) * (1.0 - tended.y);
        // (and where hardly a blade stands the turf is a worn mat: thatch, moss and short green in spots, dark between them)
        let mat = (1.0 - 0.35 * smoothstep(0.35, 0.60, bs.a.w)) * (1.0 - smoothstep(0.2, 0.5, bs.e.w)) * (1.0 - bare_w) * (1.0 - smoothstep(0.1, 0.4, forest)) * (1.0 - near_step(45.0, 110.0, dist)) * (1.0 - tended.y) * (1.0 - peaty);
        if (peaty + mat > 0.01) {
            let m1 = tnoise3(wp, 1, 2u, 0x841u);
            var m2: vec4f;
            if (peaty > 0.01) { m2 = hummocks(wp); } else { m2 = tnoise3(wp, 1, 0u, 0x842u); }
            let w3 = 1.0 - smoothstep(0.05, 0.20, fpm);
            let w4 = 1.0 - smoothstep(0.008, 0.035, fpm);
            var m3 = vec4f(0.0);
            var m4 = vec4f(0.0);
            if (w3 > 0.0) { m3 = tnoise3(wp, 5, 0u, 0x843u) * w3; }
            if (w4 > 0.0) { m4 = tnoise3(wp, 41, 0u, 0x844u) * w4; }
            // (close by it is the photographed moss: its light and dark and its relief, not its colour. Spots of noise, all of one
            // size, were a printed cloth)
            var scan = 1.0;
            if (peaty * near_w > 0.01) {
                let sc = ground_layer(G_MOSS, uvf, dxf, dyf, near_w, FAR_SOFT);
                let k = vec3f(0.3, 0.6, 0.1);
                scan = mix(1.0, clamp(pow(dot(sc.a.rgb, k) / dot(ground_tone(G_MOSS), k), 1.25), 0.30, 2.0), near_w);
                crust_g += (sc.w * rot) * (0.9 * near_w * peaty);
                m4 *= 1.0 - 0.65 * peaty;
            }
            let high = 0.5 * m1.x + 0.75 * m2.x + 0.25 * m3.x;
            let kind = m1.y * 0.5 + 0.7 * m3.x + 0.35 * m2.w;
            var c = mix(vec3f(0.062, 0.070, 0.020), vec3f(0.132, 0.112, 0.036), smoothstep(-0.10, 0.22, high + 0.3 * kind + 0.4 * m4.x));
            c = mix(c, vec3f(0.084, 0.050, 0.026), 0.50 * smoothstep(0.05, 0.40, high + 0.55 * kind - 0.10 + 0.5 * m4.x));
            c = mix(c, vec3f(0.160, 0.142, 0.074), 0.50 * smoothstep(0.15, 0.50, 0.9 * m2.y + 0.5 * m3.x - 0.4 * kind + 0.6 * m4.x));
            let low = smoothstep(mix(0.10, 0.02, peaty), mix(0.42, 0.14, peaty), -high + 0.10 * m3.x + 0.10 * peaty * m4.x);
            c = mix(c, vec3f(0.026, 0.020, 0.012), 0.85 * low);
            c *= (1.0 + 0.45 * m3.x + 0.95 * m4.x) * (0.75 + 0.5 * g.a.a);
            c *= scan;
            // (the year's dead sedge lies over the moss, thick here and gone there)
            if (lies > 0.0) { c = mix(c, vec3f(0.150, 0.122, 0.062) * (0.25 + 0.75 * stalks.w), lies * (1.0 - low) * 0.75 * smoothstep(0.9, 1.5, stalks.w + 0.9 * m3.x + 0.7 * m2.y)); }
            g.a = vec4f(mix(g.a.rgb, max(c, vec3f(0.006)), 0.90 * peaty), g.a.a);
            if (mat > 0.0) {
                let k = dot(g.a.rgb, vec3f(0.3, 0.6, 0.1));
                let t = mix(mix(k * vec3f(0.92, 1.12, 0.50), k * vec3f(1.75, 1.45, 0.86), smoothstep(-0.05, 0.40, 0.7 * m2.x + 0.6 * m3.x + 0.4 * m1.y)), k * vec3f(0.66, 0.62, 0.42), 0.8 * low);
                g.a = vec4f(mix(g.a.rgb, t * max(1.0 + 0.55 * m3.x + 0.85 * m4.x * (1.0 - 0.7 * lies), 0.25) * mix(1.0, 0.45 + 0.60 * stalks.w, lies), mat), g.a.a);
            }
            crust_g += (m1.yzw * (0.12 + 0.20 * peaty) + m2.yzw * (0.42 + 0.75 * peaty) + m3.yzw * (0.42 + 0.35 * peaty) + m4.yzw * (0.26 * (1.0 - 0.7 * lies)) + (stalks.xyz * rot) * 0.8) * ((peaty + 0.6 * mat) * (1.0 - 0.6 * low));
            crust_g -= (up * rot) * dot(crust_g, up * rot);
        }
        // Low woody cover between the grass: heather, sage, maquis, dwarf shrubs. Clumps a metre
        // or two across (the lumps of the ground are the clumps), gathered in drifts of 10 to 50 m.
        if (bs.f.w > 0.0) {
            let st = 0.5 + (0.5 - bs.f.w) * 0.6;
            // Up close a clump is a clump with a sharp edge. Further off a drift is shrubs with grass between them,
            // thinning out towards its edge: the edge widens and the drift covers about half the ground, so from
            // the air it is a soft darker tone in the grass, not a blot cut out of it.
            let sfar = near_step(20.0, 140.0, dist);
            let sedge = 0.05 + 0.17 * sfar;
            // (close by it is cushions a hand or two wide with black gaps between them, and sprigs in them: brown and dull green
            // at the root, the colour only at the tips. In one colour with a smooth outline it was felt laid on the grass.)
            var cushion = vec4f(0.0);
            var sprig = 0.0;
            let s_near = 1.0 - near_step(30.0, 70.0, dist);
            if (s_near > 0.0) {
                cushion = tnoise3(wp, 3, 0u, 0x821u) * s_near;
                sprig = (0.6 * tnoise3(wp, 13, 0u, 0x822u).x + 0.6 * tnoise3(wp, 37, 0u, 0x823u).x * (1.0 - smoothstep(0.01, 0.04, fpm))) * (1.0 - smoothstep(0.04, 0.16, fpm)) * s_near;
            }
            scrub_w = smoothstep(st - sedge, st + sedge, var1 * 0.55 + patch_n * 0.25 + (tuss * 0.5 + 0.5) * 0.2 + sward * 0.08 + 0.26 * cushion.x + 0.22 * sprig - 0.03 * s_near);
            var sc = bs.f.rgb * (0.72 + 0.56 * var2) * mix(1.0, 0.55 + 0.9 * g.a.a, near_w);
            if (s_near > 0.0) {
                let k = dot(bs.f.rgb, vec3f(0.3, 0.6, 0.1));
                let tip = smoothstep(0.05, 0.60, sprig + 0.5 * cushion.x);
                let own = mix(mix(k * vec3f(0.95, 1.05, 0.62), k * vec3f(1.55, 1.12, 0.70), smoothstep(0.35, 0.65, var2 + 0.5 * cushion.x)), bs.f.rgb * 1.4, 0.55 * tip);
                sc = mix(sc, own * (0.42 + 1.05 * smoothstep(-0.35, 0.40, cushion.x + 0.8 * sprig)), s_near);
            }
            g.a = vec4f(mix(g.a.rgb, sc, scrub_w * mix(0.82, mix(0.50, bush, mid), sfar)), g.a.a);
            lump_g *= 1.0 + 1.4 * scrub_w;
        }
    }
    // no two square metres of a wood's floor alike: dry pale leaves here, wet black ones there, trodden or mossy between
    // (out of the noise there is already: every pixel of open meadow pays for what this shader grows by)
    let drift = 2.0 * (var2 - 0.5) + 0.7 * (patch_n - 0.5);
    if (forest > 0.0) {
        var fl: GroundTex;
        if (conif < 0.98) { fl = ground_layer(G_LITTER, uvf, dxf, dyf, near_w, FAR_SOFT); }
        if (conif > 0.02) {
            let nd = ground_layer(G_NEEDLES, uvf, dxf, dyf, near_w, FAR_SOFT);
            if (conif < 0.98) { fl = hblend(fl, nd, smoothstep(0.25, 0.75, conif + (patch_n - 0.5) * 0.5)); } else { fl = nd; }
        }
        // weathered leaves are dull grey-brown: most of the orange has gone by the time they lie flat
        let fl_l = dot(fl.a.rgb, vec3f(0.3, 0.6, 0.1));
        // (last year's leaves lie flattened and damp on black mould: brown, not sand. Where the wind has piled them they are
        // deep and pale, where it has swept them off the mould shows; and in a gap the sun finds green between them)
        var brown = mix(vec3f(fl_l) * vec3f(1.26, 0.98, 0.64), fl.a.rgb, 0.45) * 0.59;
        // (only as far as the scans reach: from the air a wood is all there is to see, and its crowns lie over this)
        if (near_w > 0.0) {
            let deep = clamp(0.5 + (var1 - 0.5) * 1.3 + (var2 - 0.5) * 0.9 + 0.25 * hollow - 0.3 * crown_w, 0.0, 1.0);
            let lie = mix(0.42, 1.0, smoothstep(0.18, 0.62, fl.a.a + 0.35 * (deep - 0.5)));
            var fine = brown * mix(0.81, 1.19, deep);
            fine = mix(fine, vec3f(fl_l) * vec3f(0.62, 0.66, 0.34), 0.25 * (1.0 - conif) * smoothstep(0.55, 0.85, patch_n + 0.35 * (moist - 0.5)));
            fine *= mix(vec3f(0.60, 0.58, 0.56), vec3f(1.12, 1.04, 0.92), smoothstep(-0.42, 0.42, drift));
            // (seedlings and moss make a thin green mat under the woodland grass, in patches a few metres across)
            let mat_w = smoothstep(0.36, 0.66, patch_n) * smoothstep(-0.25, 0.35, 0.5 * drift + 0.9 * (fl.a.a - 0.4)) * (1.0 - conif);
            fine = mix(fine, vec3f(fl_l) * vec3f(0.66, 0.74, 0.34), mix(0.06, 0.40, near_step(3.0, 14.0, dist)) * mat_w);
            // (under spruces the needles lie in a rust brown felt, deep by the trunks and worn to black mould between)
            fine = mix(fine, vec3f(fl_l) * mix(vec3f(0.42, 0.31, 0.22), vec3f(1.05, 0.54, 0.25), smoothstep(-0.30, 0.35, drift + 0.6 * (fl.a.a - 0.5))), 0.85 * smoothstep(0.4, 0.9, conif));
            brown = mix(brown, fine * lie, near_w);
        }
        // (dead leaves are mid brown in full sun too: the palest of the scan came out as chopped straw, nearly white)
        let leaf_l = dot(brown, vec3f(0.3, 0.6, 0.1));
        brown = mix(brown, mix(vec3f(leaf_l) * vec3f(1.22, 0.96, 0.70), brown, 0.35) * 0.78 / (1.0 + 9.0 * leaf_l), 1.0 - conif);
        fl.a = vec4f(brown, fl.a.a);
        if (forest < 1.0) { g = hblend(g, fl, forest); } else { g = fl; }
    }
    // Bare soil (soil_w, above).
    soil_w *= 1.0 - 0.55 * forest;
    // (what the leaves have not covered shows between their drifts, not in one sheet)
    if (soil_w > 0.0 && forest > 0.0 && dist < 200.0) {
        soil_w *= 1.0 - 0.90 * forest * (1.0 - cut_bank) * smoothstep(-0.30, 0.15, tnoise3(wp, 1, 1u, 0x7f1u).x + 0.6 * tnoise3(wp, 3, 0u, 0x7f2u).x);
    }
    // (it comes through the sward crumb by crumb: cut out along the grain of the scan it lay there in black shards)
    if (soil_w > 0.10 && soil_w < 0.95 && (NEAR_CODE && dist < 20.0) && forest < 0.2) {
        soil_w = mix(soil_w, clamp(soil_w + 0.34 * cr.y + 0.40 * cr.z, 0.0, 1.0), (1.0 - 5.0 * forest) * (1.0 - near_step(12.0, 20.0, dist)) * smoothstep(0.10, 0.25, soil_w) * (1.0 - smoothstep(0.80, 0.95, soil_w)));
    }
    if (soil_w > 0.0) { var so = ground_steep(G_SOIL, ground_layer(G_SOIL, uvf, dxf, dyf, near_w, FAR_SOFT), p3, d3x, d3y, lay_n, near_w, steep, FAR_SOFT); so.a = vec4f(mix(mix(so.a.rgb, vec3f(dot(so.a.rgb, vec3f(0.3, 0.6, 0.1))), 0.35 * forest) * vec3f(0.74, 0.76, 0.80), mix(mix(vec3f(0.060, 0.070, 0.036) * (0.8 + 0.4 * var2), mix(g.a.rgb, canopy_c, 0.5) * 0.85, 0.5), vec3f(0.135, 0.115, 0.088) * (0.85 + 0.3 * var2), bare_far), smoothstep(35.0, 170.0, dist) * 0.88), so.a.a);
        // (under trees earth is mould: darker where it lies wet, a green film of moss and seedlings where it is trodden least)
        let film = vec3f(dot(so.a.rgb, vec3f(0.3, 0.6, 0.1))) * vec3f(0.86, 1.10, 0.50);
        so.a = vec4f(mix(so.a.rgb, mix(so.a.rgb * mix(0.62, 1.15, smoothstep(-0.45, 0.40, drift)), film, 0.55 * smoothstep(0.10, 0.55, -drift + 0.5 * (patch_n - 0.5))), forest * near_w), so.a.a);
        // (earth the water has cut open lies in layers: dark topsoil, paler clay, a rusty seam)
        if (cut_bank > 0.0) {
            let ly = (h + 0.10 * tnoise3(wp, 1, 1u, 0x7a3u).x) * 5.5;
            let bt = bed_tone(ly, 0x7a4u);
            so.a = vec4f(so.a.rgb * mix(vec3f(1.0), mix(vec3f(0.46, 0.42, 0.38), vec3f(1.55, 1.28, 0.98), bt), cut_bank * (1.0 - near_step(40.0, 120.0, dist))), so.a.a);
        }
        g = hblend(g, so, soil_w); }
    // Moss carpets where it is damp and shaded.
    // Moss carpets where it is damp and shaded: wet ground, hollows, the shaded side of slopes.
    // frayed edge: cushions break up into islands over the last half metre
    let fray = mix(0.5, g.a.a, near_w);   // the relief of whatever lies there already
    let moss_raw = moist * 0.35 + var2 * 0.45 + hollow * 0.20 + shady * 0.05 - slope * 0.5;
    // ragged edge: the carpet keeps to the hollows and breaks off on the crowns of the 2 m lumps;
    // closer in, the relief of the litter itself frays it into bays and outlying cushions
    var rag = -0.10 * crown_w;
    // (one octave of 80 cm noise, only in the thin band where the carpet ends and only in the middle distance)
    if ((NEAR_CODE && dist < 45.0) && abs(moss_raw - 0.75) < 0.14) { rag += vnoise3(wp, 5, 2u, 31u).x * 0.22; }
    // (moss needs living, damp ground: none on sand, salt, lava or snow)
    // (feather moss lies in cushions and mats over the needles of a spruce wood, a step to a room across)
    var feather = 0.0;
    if (forest > 0.3 && conif > 0.3 && (NEAR_CODE && dist < 160.0)) {
        feather = smoothstep(0.16, 0.30, 0.85 * tnoise3(wp, 1, 2u, 0x7f8u).x + 0.75 * tnoise3(wp, 1, 0u, 0x7f9u).x + 0.35 * tnoise3(wp, 5, 0u, 0x7fau).x + 0.25 * (var2 - 0.5) + 0.30 * (fray - 0.5)) * smoothstep(0.3, 0.8, conif) * (1.0 - near_step(90.0, 160.0, dist));
    }
    let moss_w = max(smoothstep(0.70, 0.80, moss_raw + rag + (fray - 0.5) * 0.24), feather) * (0.35 + 0.65 * forest) * select(1.0, smoothstep(0.35, 0.8, bs.a.w) * (1.0 - bs.b.w) * (1.0 - bs.d.z) * (1.0 - smoothstep(0.2, 0.6, bs.e.w)), bio);
    // ... and on the ledges and tops of damp rock
    let rock_moss = select(0.0, smoothstep(0.50, 0.75, moist * 0.6 + var2 * 0.45 + shady * 0.25 + forest * 0.1) * (1.0 - smoothstep(0.26, 0.40, slope)) * (1.0 - smoothstep(0.2, 0.6, bs.e.w)) * (1.0 - bs.d.z), rock_w > 0.0);
    var ms: GroundTex;
    if (moss_w > 0.0 || rock_moss > 0.0) {
        ms = ground_layer(G_MOSS, uvf, dxf, dyf, near_w, FAR_SOFT);
        ms.a = vec4f(mix(vec3f(dot(ms.a.rgb, vec3f(0.3, 0.6, 0.1))), ms.a.rgb, 0.6) * 0.72, ms.a.a);
        // (feather moss is a yellower green than the moss of damp hollows, and dull where it has dried)
        ms.a = vec4f(ms.a.rgb * mix(vec3f(1.0), mix(vec3f(1.05, 0.95, 0.42), vec3f(1.42, 1.02, 0.50), smoothstep(0.35, 0.65, var2)), feather), ms.a.a);
        // (in open grass moss grows between the stalks, not over them: it takes the turf's colour and lies flat in it, where
        // the carpet of a wood stood in a meadow as dark blots with cut edges)
        ms.a = vec4f(mix(ms.a.rgb, g.a.rgb * (0.80 + 0.35 * ms.a.a), 0.85 * (1.0 - forest)), ms.a.a);
        // from a distance a carpet is never clean green: fallen leaves lie all over it
        ms.a = vec4f(mix(ms.a.rgb, mix(ms.a.rgb * 1.25, g.a.rgb, 0.5), near_step(9.0, 40.0, dist) * 0.8), ms.a.a);
    }
    // height (metres) by which moss cushions and stones stand above the floor: shaded as relief below
    var proud = 0.0;
    let close = 1.0 - near_step(14.0, 30.0, dist);   // where that relief is worth shading
    var moss_m = 0.0;
    if (moss_w > 0.0) {
        let hm = hmask(g, ms, moss_w, 2.2);
        g = hproud(g, ms, hm, near_w);
        moss_m = hm.x;
        proud += clamp(hm.y * 0.45 + 0.5, 0.0, 1.0) * (0.035 + 0.03 * ms.a.a) * (0.2 + 0.8 * forest);
        // inside the carpet: cushions a hand or two across, lit on their crowns and dark between
        if (close > 0.0 && hm.x > 0.0) {
            let cu = vnoise3(wp, 3, 0u, 29u);
            lump_g += cu.yzw * (0.035 * hm.x * close);
            g.a = vec4f(g.a.rgb * mix(1.0, 0.74 + 0.5 * smoothstep(-0.6, 0.6, cu.x), hm.x * close), g.a.a);
        }
    }
    // Scree and stream gravel.
    // (peb_w, above)
    // (close by, stones on earth lie in companies with bare earth between them: spread evenly, only the crowns of most came
    // through it, flakes with ragged edges painted on the mud)
    let firm = near_w * (1.0 - forest) * (1.0 - near_step(12.0, 30.0, dist));
    if (firm > 0.0 && peb_w > 0.02 && peb_w < 0.98) {
        let co = tnoise3(wp, 1, 1u, 0x7d1u).x + 0.5 * tnoise3(wp, 3, 0u, 0x7d2u).x;
        // (in dry country the earth round them is stained by what has crumbled off them: paler with every stride)
        let stain_w = firm * smoothstep(0.2, 0.5, bs.e.w) * smoothstep(0.0, 0.55, peb_w + 0.10 * co);
        g.a = vec4f(g.a.rgb * mix(vec3f(1.0), rk_tint / max(dot(rk_tint, vec3f(0.3, 0.6, 0.1)), 0.05), 0.30 * stain_w), g.a.a);
        // (and in the open the last of them lie singly, well out on the bare earth)
        peb_w = mix(peb_w, smoothstep(0.06, 0.84, peb_w + 0.35 * co), firm);
    }
    if (peb_w > 0.0) { var pb = ground_steep(peb_l, ground_layer(peb_l, uvf * peb_k, dxf * peb_k, dyf * peb_k, near_w, FAR_SOFT * 4.0), p3 * peb_k, d3x * peb_k, d3y * peb_k, lay_n, near_w, steep, FAR_SOFT * 4.0); // damp stones under trees are dark; between the stones it is darker still (they stand a few centimetres proud)
        let gap = mix(1.0, mix(0.52, 1.08, smoothstep(0.25, 0.62, pb.a.a)), near_w);
        pb.a = vec4f(mix(pb.a.rgb * mix(0.62, 0.40, forest) * mix(vec3f(1.0), vec3f(0.92, 0.97, 0.90), forest) * gap, g.a.rgb * 0.9, smoothstep(120.0, 500.0, dist) * 0.6 * (1.0 - 0.75 * alp)), pb.a.a);
        pb.a = vec4f(pb.a.rgb * bs.c.rgb, pb.a.a);
        // (biomes: a stone pavement to the horizon must not show its tile: beyond 40 to 140 m it keeps its tone, not its stones)
        if (bio && (!NEAR_CODE || dist > 40.0)) { pb.a = vec4f(mix(pb.a.rgb, mix(ground_tone(G_PEBBLES) * mix(0.62, 0.40, forest) * bs.c.rgb, bs.b.rgb * 0.78, bs.e.w * 0.7) * (0.80 + 0.40 * var1), near_step(40.0, 140.0, dist) * 0.88), pb.a.a); pb.w *= 1.0 - 0.8 * near_step(40.0, 140.0, dist); }
        // (a river and the surf bring stones from far and wide: shingle is a mixture, greyer than the rock behind it)
        let mixed = select(0.8, 0.8 - 0.45 * smoothstep(0.8, 1.6, rk_tint.r / max(rk_tint.g, 0.05)), peb_l == G_SHINGLE);
        pb.a = vec4f(pb.a.rgb * mix(vec3f(1.0), rk_tint, mixed), pb.a.a);
        pb.b = vec4f(pb.b.xyz, pb.b.w * mix(1.0, gap, 0.7)); var hm = hmask(g, pb, peb_w, 3.0);
        // (in dry country wind and wash fill the gaps with the earth they lie on, most of all towards the rim: the colour
        // changes stone by stone, not along a line)
        let filled = firm * smoothstep(0.2, 0.5, bs.e.w) * mix(1.0, 0.45, smoothstep(0.45, 1.0, peb_w)) * (1.0 - smoothstep(0.36, 0.60, pb.a.a));
        pb.a = vec4f(mix(pb.a.rgb, g.a.rgb * 0.86, filled), pb.a.a);
        // (from further off than single stones can be told apart gravel and earth run into each other. Stone by stone, by the
        // blurred scan, they made hard-edged flakes a stride across: open land from the air was painted like camouflage)
        hm.x = mix(hm.x, peb_w, near_step(25.0, 80.0, dist));
        // (close by a stone lies on the earth or in it: half through it showed as a stone under a skin of mud)
        // (and its outline is its own: against the earth's grain it came out ragged)
        let own_h = (peb_w * 2.0 - 1.0) * (1.0 + 0.8 * smoothstep(0.2, 0.5, bs.e.w)) + (pb.a.a - 0.42) * 3.0 + 0.5 - 1.5 * (1.0 - smoothstep(0.0, 0.12, peb_w));
        if (peb_w < 1.0) {
            hm = mix(hm, vec2f(smoothstep(0.30, 0.70, own_h), own_h), firm);
            // (its foot is stained by the earth it sits in)
            let foot = firm * (1.0 - smoothstep(0.55, 1.25, own_h));
            pb.a = vec4f(mix(pb.a.rgb, g.a.rgb * 0.75, 0.65 * foot), pb.a.a);
        }
        g = hproud(g, pb, hm, near_w);
        // (its rim follows the stone's own shape: taken from the difference to the earth, each crumb of that gave a pore)
        proud = proud * (1.0 - hm.x) + clamp(hm.y * 0.45 + 0.5, 0.0, 1.0) * (0.01 + 0.04 * pb.a.a) * (1.0 - 0.4 * firm); }
    // Bedrock on steep slopes.
    // Bedrock where nothing loose can stay (from about 40 degrees).
    var strata_n = geo_n;
    var strata_w = 0.0;
    var joint_g = -crust_g;   // relief of opened rock joints and of a salt crust (body space)
    // height covered by a pixel: what the beds have to stay wider than. From the distance and the
    // angles, not from screen derivatives of the height (those are constant over each mesh triangle,
    // and everything faded by them showed the triangles as blocks).
    let bed_px = dist * 1.6 * G.screen.w * sqrt(max(slope * (2.0 - slope), 0.0));
    var bed_y = h;
    // how strongly this rock is bedded
    let rk_bed = dot(rk_k, vec4f(0.10, 1.0, 0.75, 0.15));
    // (where it lies level it is a pavement of its own: rock_pavement)
    let pave = (1.0 - smoothstep(0.07, 0.16, lay_slope)) * (1.0 - smoothstep(0.10, 0.22, slope));
    let p3_flat = p3;
    var pave_shut = 0.0;
    if (rock_w > 0.0) {
        // always projected from the sides: beds stay level whichever way the face looks
        var rk0: GroundTex;
        // Beds are never ruled lines: they dip, roll and pinch over a few metres.
        // (at every distance: a cut-off made the beds jump where the camera crossed it)
        {
            let rw = tnoise3(wp, 1, 4u, 41u).yzw * 0.55;
            p3 += vec3f(rw.x * 0.3, rw.y + rw.z * 0.5, rw.z * 0.3) / tile_far;
        }
        // (p3 wraps by whole tiles as the camera moves; the dip has to count those tiles, or every
        // 15 m of walking the beds of the whole face jumped 2.6 m)
        let tiles_gone = floor(G.cam_pos.xz / wrap) * 20.0;
        p3 = vec3f(p3.x, p3.y + (p3.x + tiles_gone.x) * 0.17 - (p3.z + tiles_gone.y) * 0.11, p3.z);
        // Stepped bedding: beds, benches and terraces, all lying
        // in one gently rolling bedding plane (see rock_strata). Done before the texture is laid:
        // the texture's own blocks and cracks then sit on the steps.
        var st_lit = 1.0;
        var st_occ = 1.0;
        var st_soil = 0.0;
        var st_side = smoothstep(0.14, 0.34, lay_slope);   // 1: rock laid from the side, 0: from above
        {
            let dipn = vnoise3(wp, 1, 6u, 45u);
            var yb = h + dipn.x * 6.0;
            // (the beds of an alpine range are folded: they dip this way and that over a kilometre or so (the slow
            // field that places the woods, already at hand), so their outcrops cross a face at an angle instead of
            // following its contours)
            yb += i.slow.x * 110.0 * i.mesa.y;
            var broken = 0.0;
            // ledges wander and break off along the face (a level pavement has none)
            if (pave < 1.0) {
                let wob = vnoise3(wp, 3, 3u, 46u);
                // (sandstone is laid flat: its beds wander a third as much, or they read as wind ripples)
                yb += wob.x * 0.30 * (1.0 - 0.65 * rk_k.z);
                broken = wob.x;
                // and their edges are chipped block by block
                if ((NEAR_CODE && dist < 60.0)) { yb += vnoise3(wp, 9, 3u, 47u).x * (0.07 * (1.0 - near_step(35.0, 60.0, dist))); }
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
            // From some way off the staircase of the beds is painted on: up close the scan has its own beds (benches of about 3 m,
            // terraces of 14 m): the eye cannot tell the parallax there, only the light and shade.
            let far_w = near_step(35.0, 110.0, dist);
            let t1 = yb * (1.0 / 3.2) + 0.35 * sin(yb * 0.37 + 1.3) + 2.7;
            let t2 = yb * (1.0 / 14.0) + 0.30 * sin(yb * 0.09 + 0.4) + 5.1;
            var s2 = rock_strata(t2, bed_px * (1.0 / 14.0), 73u, sa, ca, sa, ca, sh, su);
            var s1 = rock_strata(t1, bed_px * (1.0 / 3.2), 72u, sa, ca, sa, ca, sh, su);
            // (painted beds come in stretches, not on every face from top to bottom, and fainter on the massive
            // rock of an alpine range: unbroken, they read as the grain of wood)
            let bed_far = far_w * rk_bed * (0.35 + 0.65 * smoothstep(-0.30, 0.15, dipn.x)) * (1.0 - 0.5 * i.mesa.y);
            // (and mostly in canyon country: elsewhere the scan's own beds at 61 and 306 m do it, and ledges of one height
            // from top to bottom ruled a mountain like lined paper)
            s2.y *= bed_far * mix(0.45, 1.0, i.mesa.x);
            s1.y *= bed_far * mix(0.20, 0.8, i.mesa.x);
            bed_y = yb;
            var sn = geo_n;
            sn = mix(sn, mix(riser_n, bedn, s2.x), s2.y * 0.9);
            sn = mix(sn, mix(riser_n, bedn, s1.x), s1.y * 0.9);
            strata_n = normalize(sn);
            strata_w = rock_w;
            st_lit *= mix(1.0, s2.z, s2.y) * mix(1.0, s1.z, s1.y);
            st_occ *= (1.0 - 0.35 * s2.w * s2.y) * (1.0 - 0.45 * s1.w * s1.y);
            // wide treads hold soil and turf (a tread's run is thickness / tan of the face angle)
            let run = ca / max(sa, 0.05);
            st_soil = max(s2.x * s2.y * smoothstep(0.5, 2.0, run * 14.0), s1.x * s1.y * smoothstep(0.6, 1.6, run * 3.2)) * smoothstep(0.35, 0.50, var2 + (patch_n - 0.5) * 0.5) * 0.85 * smoothstep(90.0, 220.0, dist);
        }
        // The relief of the scan (ground_trace). One trace for each projection the rock is laid from
        // here, in that projection's own plane.
        var rk_ot = vec2f(0.0);
        var rk_ox = vec2f(0.0);
        var rk_oz = vec2f(0.0);
        var rk_h = 1.0;
        var rk_on = 0.0;
        {
            let depth = ground_relief(rk_l) * relief_near * smoothstep(0.5, 0.85, rock_w) * (1.0 - pave);
            if (depth > 0.001) {
                rk_on = clamp(depth / 0.002, 0.0, 1.0);
                let wx = side_share(lay_n);
                let w_t = 1.0 - st_side;
                let w_x = st_side * wx;
                let w_z = st_side * (1.0 - wx);
                var hs = 0.0;
                var ss = 0.0;
                var ws = 0.0;
                let gn = ground_tiles(rk_l);
                if (w_t > 0.12) {
                    let rl = ground_trace(rk_l, p3.xz * gn, d3x.xz * gn, d3y.xz * gn, gn / tile_far, rvt.xz, rvn, rst.xz, rsn, depth);
                    rk_ot = rl.off / gn; hs += rl.h * w_t; ss += rl.sun * w_t; ws += w_t;
                }
                if (w_x > 0.12) {
                    let rl = ground_trace(rk_l, p3.zy * gn, d3x.zy * gn, d3y.zy * gn, gn / tile_far, rvt.zy, rvn, rst.zy, rsn, depth);
                    rk_ox = rl.off / gn; hs += rl.h * w_x; ss += rl.sun * w_x; ws += w_x;
                }
                if (w_z > 0.12) {
                    let rl = ground_trace(rk_l, p3.xy * gn, d3x.xy * gn, d3y.xy * gn, gn / tile_far, rvt.xy, rvn, rst.xy, rsn, depth);
                    rk_oz = rl.off / gn; hs += rl.h * w_z; ss += rl.sun * w_z; ws += w_z;
                }
                if (ws > 0.0) {
                    rk_h = hs / ws;
                    relief_sun = min(relief_sun, mix(1.0, ss / ws, rk_on));
                }
            }
        }
        // on the flatter parts of a rock slab a side projection stretches into streaks:
        // there the rock is laid from above instead
        let rside = st_side;
        if (rside < 1.0 && pave < 1.0) { rk0 = ground_layer(rk_l, p3.xz + rk_ot, d3x.xz, d3y.xz, near_w, 1.0); }
        var rk = rk0;
        if (pave < 1.0) { rk = ground_steep_o(rk_l, rk0, p3, d3x, d3y, lay_n, near_w, rside, 1.0, rk_ox, rk_oz); }
        var pave_fill = 0.0;
        if (pave > 0.0) {
            let pv = rock_pavement(wp, p3_flat.xz * tile_far, wrap, fpm, G.sun_dir.xyz * rot);
            let sc = ground_layer(G_DESERT, uv_top, dxf, dyf, near_w, FAR_SOFT);
            let k = vec3f(0.3, 0.6, 0.1);
            let grain = mix(1.0, clamp(dot(sc.a.rgb, k) / dot(ground_tone(G_DESERT), k), 0.5, 1.6), 0.75 * near_w);
            // (old faces carry a dark skin: varnish in the dry, grey lichen elsewhere)
            let skin = mix(vec3f(0.80, 0.84, 0.80), vec3f(0.72, 0.62, 0.58), smoothstep(0.3, 0.8, bs.e.w));
            let col = ground_tone(rk_l) * clamp(pv.tone, 0.4, 1.6) * mix(vec3f(1.0), skin, 0.70 * pv.old) * (grain * (1.0 - 0.85 * pv.shut * select(1.0, smoothstep(wl - 0.25, wl + 0.10, h), wet_world)));
            rk = GroundTex(mix(rk.a, vec4f(col, sc.a.a), pave), mix(rk.b, vec4f(sc.b.xyz, sc.b.w * (1.0 - 0.5 * pv.shut)), pave), mix(rk.w, sc.w * 0.6, pave));
            pave_fill = pave * pv.fill;
            // (under water silt has filled the joints: they showed through a pool as if drawn on it)
            let clear = select(1.0, smoothstep(wl - 0.25, wl + 0.10, h), wet_world);
            pave_shut = pave * pv.shut * rock_w * (1.0 - pv.fill) * clear;
            let ub = up * rot;
            joint_g -= (pv.g - ub * dot(pv.g, ub)) * (pave * rock_w * (1.0 - pv.fill) * clear);
        }
        // the floor of a joint sees a slit of sky
        {
            let cav = 1.0 - 0.55 * rk_on * pow(1.0 - rk_h, 1.5);
            rk.a = vec4f(rk.a.rgb * cav, rk.a.a);
            rk.b = vec4f(rk.b.xyz, rk.b.w * cav);
        }
        // rain-washed faces are paler, sheltered and seeping ones darker and greener
        // broad weathering: darker damp bands and paler rain-washed ribs, 10 to 60 m across
        let wth = clamp(patch_n * 1.3 - var1 * 0.3, 0.0, 1.0);
        rk.a = vec4f(rk.a.rgb * mix(vec3f(0.80, 0.86, 0.80), vec3f(1.08, 1.05, 1.0), var2) * (1.0 - 0.18 * smoothstep(0.55, 0.9, moist)) * mix(0.76, 1.05, smoothstep(0.25, 0.75, wth)), rk.a.a);
        // far away the ruled beds of one 15 m tile would repeat like lined paper: keep the banding faint
        // (and from a few hundred metres its blotches are one even pattern over a whole wall: half of it goes there)
        var plain = max(mix(0.5, 0.75, rk_k.z) * smoothstep(80.0, 700.0, dist), 0.8 * far_step(1500.0, 5000.0, dist));
        // Of a sandstone wall's thick bands some stand as great smooth faces with few cracks, the others are thin beds that
        // crumble: which band this is, and how massive it is.
        var sand_band = 0.5;
        var massive = 0.0;
        if (rk_k.z > 0.0) {
            sand_band = bed_tone(bed_y * (1.0 / 34.0) + 0.45 * sin(bed_y * 0.031) + 0.25 * var1, 69u);
            massive = rk_k.z * smoothstep(0.40, 0.58, sand_band + 0.10 * var1) * smoothstep(0.16, 0.34, max(slope, tri_slope)) * smoothstep(40.0, 200.0, dist);
            plain = max(plain, 0.9 * massive);
            // Close by, thick beds of smooth stone lie between those that crumble into slabs. (The one scan from foot to
            // brim was a wall of shingles.)
            let close = rk_k.z * smoothstep(0.16, 0.34, slope) * (1.0 - smoothstep(60.0, 200.0, dist));
            if (close > 0.0) {
                let thick = bed_tone(bed_y * (1.0 / 3.7) + 0.35 * sin(bed_y * 0.23) + 0.5 * var1, 0x73au);
                let bed_w = smoothstep(0.38, 0.52, thick + 0.16 * (var2 - 0.5));
                let sound = close * bed_w;
                plain = max(plain, 0.55 * sound);
                rk.w *= 1.0 - 0.45 * sound;
                // (the thick bed stands out over the thin ones, which lie in its shade)
                rk.a = vec4f(rk.a.rgb * (1.0 - close * (0.16 * (1.0 - bed_w) + 0.9 * bed_w * (1.0 - bed_w))), rk.a.a);
                rk.b = vec4f(rk.b.xyz, mix(rk.b.w, 1.0, 0.5 * sound));
            }
        }
        // The scan's dark stains lie evenly over all of it, on a whole wall like mould. In nature they gather where water seeps:
        // under the ledge between two beds, and in a few places along it. Elsewhere they are lifted to the stone's own tone.
        let stain = smoothstep(60.0, 220.0, dist) * smoothstep(0.12, 0.28, max(slope, tri_slope));
        if (stain > 0.0) {
            let lum = dot(rk.a.rgb, vec3f(0.3, 0.6, 0.1)) / dot(ground_tone(rk_l), vec3f(0.3, 0.6, 0.1));
            let by = bed_y * (1.0 / 11.0) + 0.45 * var1 + 0.30 * sin(bed_y * 0.13);
            let under = smoothstep(0.62, 0.95, fract(by)) * step(0.35, fract(sin(floor(by) * 12.9898) * 43758.547));
            let seep = clamp(under * smoothstep(-0.25, 0.20, tnoise3(wp, 1, 5u, 0x7dcu).x) + smoothstep(0.62, 0.85, wth), 0.0, 1.0);
            rk.a = vec4f(rk.a.rgb * mix(1.0, clamp(0.94 / max(lum, 0.05), 1.0, 2.6), 0.80 * stain * (1.0 - seep)) * (1.0 - 0.22 * stain * seep), rk.a.a);
        }
        // Slickrock: where a sandstone face leans back it is one smooth skin, no blocks (the scan, laid from the side, drew them out
        // into rows of roof tiles). What is seen on it are the sheets the dune was built of, a hand or two thick, lying at another
        // tilt in every set and cut off by the next, and across them, straight down, what the rain has carried over it.
        var dome_tone = 1.0;
        let dome = rk_k.z * (1.0 - pave) * smoothstep(0.05, 0.12, slope) * (1.0 - smoothstep(0.34, 0.48, slope)) * (1.0 - near_step(90.0, 160.0, dist));
        if (NEAR_CODE && dome > 0.01) {
            plain = max(plain, 0.78 * dome);
            rk.w *= 1.0 - 0.5 * dome;
            let w1 = tnoise3(wp, 1, 3u, 0x7f1u);
            let sets = bed_y * (1.0 / 1.9) + 0.35 * w1.y;
            let own = hashf(i32(floor(sets)), 7, 0x7f2u);
            let yl = bed_y + (2.0 * own - 1.0) * 2.6 * w1.x + 0.04 * cr.x + 0.012 * cr.y;
            let f1 = 1.0 - smoothstep(0.03, 0.10, bed_px);
            let f2 = 1.0 - smoothstep(0.12, 0.40, bed_px);
            let l1 = bed_tone(yl * 11.0, 0x7f3u);
            let l2 = bed_tone(yl * 2.9, 0x7f4u);
            let cut = (1.0 - smoothstep(0.0, 0.03 + 0.8 * bed_px, fract(sets))) * f2;
            dome_tone = (1.0 + 0.30 * (l1 - 0.5) * f1 + 0.34 * (l2 - 0.5) * f2) * (1.0 - 0.22 * cut);
            let down = normalize(geo_n * dot(up, geo_n) - up) * rot;
            var run = 0.0;
            for (var k = 0; k < 4; k++) { run += tnoise3(wpos_add(wp, down * (f32(k) * 0.9 - 1.35)), 5, 1u, 0x7f5u).x; }
            run = 0.62 * run + 0.22 * w1.x;
            dome_tone *= 1.0 - 0.52 * smoothstep(0.06, 0.42, run + 0.12 * cr.x) + 0.14 * smoothstep(0.10, 0.45, -run);
            // (close by it is sand again, grain by grain, with pits: the scan of dry earth, laid from above)
            if (near_w > 0.0) {
                let sc = ground_layer(G_DESERT, uv_top, dxf, dyf, near_w, FAR_SOFT);
                let k = vec3f(0.3, 0.6, 0.1);
                dome_tone *= mix(1.0, clamp(dot(sc.a.rgb, k) / dot(ground_tone(G_DESERT), k), 0.45, 1.6), 0.60 * near_w);
                rk.w = mix(rk.w, sc.w, 0.7 * dome * near_w);
            }
            dome_tone = mix(1.0, dome_tone, dome);
            // (the sheets weather back by a finger's breadth each: a low sun finds their edges)
            joint_g += (up * rot) * ((bed_tone(yl * 11.0 + 0.2, 0x7f3u) - l1) * 1.1 * f1 * dome * rock_w);
        }
        if (plain > 0.0) { rk.a = vec4f(mix(rk.a.rgb, ground_tone(rk_l) * mix(0.76, 1.05, smoothstep(0.25, 0.75, wth)) * (0.85 + 0.3 * var2), plain), rk.a.a); }
        // beyond the reach of the outcrop meshes their ledges and shadowed undersides are painted in
        let blk_w = (1.0 - pave) * smoothstep(120.0, 260.0, dist) * (1.0 - far_step(2500.0, 5000.0, dist)) * (1.0 - 0.9 * massive);
        if (blk_w > 0.0) {
            let blk = cellular3(wpos_add(wp, (up * rot) * (h * 2.0)), 1, 3u, 44u); // flattened cells: ledges, not cobbles
            // (each ledge a shade of its own with a thin dark undercut; the cells used to be dark all
            // through with pale rims, which from above turned a bluff into a black net)
            rk.a = vec4f(rk.a.rgb * mix(1.0, mix(0.88, 1.08, blk.y) * (1.0 - 0.22 * (1.0 - smoothstep(0.0, 0.10, blk.x))), blk_w), rk.a.a);
        }
        // from a distance ledges carry grass and scrub: a face is never clean stone
        // (not in the dry: desert rock is bare from any distance)
        // (it stops where the ledge does and in clumps: with a soft edge it lay on the walls like mould)
        var ledge = (1.0 - smoothstep(0.24, 0.36, max(slope, tri_slope))) * smoothstep(40.0, 200.0, dist) * (1.0 - smoothstep(0.3, 0.8, bs.e.w));
        if (ledge > 0.0) { ledge *= smoothstep(0.54, 0.64, wth * 0.5 + var1 * 0.6 + 0.22 * tnoise3(wp, 1, 4u, 0x72du).x + 0.14 * tnoise3(wp, 1, 2u, 0x72eu).x); }
        // (in the colour of the ground around the rock: a fixed dark green turned whole river bluffs black from above)
        rk.a = vec4f(mix(rk.a.rgb, g.a.rgb * 0.85, ledge * 0.7), rk.a.a);
        // the staircase: shadowed tread backs, dark inner corners, soil and turf on wide treads
        // (painted shadow only where the face itself takes the sun: on a face already in shade it
        // darkened the rock a second time)
        st_lit = mix(1.0, st_lit, smoothstep(-0.05, 0.20, dot(geo_n, G.sun_dir.xyz)));
        rk.a = vec4f(mix(rk.a.rgb * (mix(0.62, 1.0, st_lit) * mix(1.0, st_occ, 0.45)), g.a.rgb * (0.65 + 0.3 * var1) * mix(0.6, 1.0, st_lit), st_soil * (1.0 - smoothstep(0.3, 0.8, bs.e.w))), rk.a.a);
        rk.b = vec4f(rk.b.xyz, rk.b.w * st_occ);
        // The rock's own colour and grain.
        {
            var kg = ROCK_GRANITE;
            var kl = ROCK_LIME;
            var ks = mix(ROCK_SAND_BUFF, ROCK_SAND_RED, rk_red);
            var kb = ROCK_BASALT;
            var rk_pale = 0.0;
            let b1 = bed_tone(bed_y * (1.0 / 0.9) + 0.3, 62u) - 0.5;
            let f1 = 1.0 - smoothstep(0.3, 1.2, bed_px);
            if (rk_k.x > 0.0) {
                // granite: pinker in patches
                kg *= mix(vec3f(0.94, 0.98, 1.0), vec3f(1.08, 0.97, 0.94), var1);
            }
            if (rk_k.y > 0.0) {
                // limestone: bed after bed a shade paler or greyer
                kl *= 1.0 + 0.22 * b1 * f1;
            }
            if (rk_k.z > 0.0) {
                // sandstone: beds of a metre, and bands of several metres that go from buff to red and show from
                // across a valley
                let b2 = bed_tone(bed_y * (1.0 / 6.0) + 0.25 * sin(bed_y * 0.21), 64u) - 0.5;
                let f2 = 1.0 - smoothstep(2.0, 8.0, bed_px);
                ks = mix(ROCK_SAND_BUFF, ROCK_SAND_RED, clamp(rk_red + b2 * 0.45 * f2 + b1 * 0.25 * f1, 0.0, 1.0)) * (1.0 + 0.20 * b1 * f1);
                // and the few thick ones a canyon wall is known by: smooth cream sandstone, brick red, dark mudstone
                let band = sand_band;
                let steep = smoothstep(0.16, 0.34, slope);
                rk_pale = smoothstep(0.60, 0.72, band) * steep;
                ks = mix(ks, vec3f(1.62, 1.26, 0.88), 0.75 * rk_pale);
                ks = mix(ks, vec3f(0.56, 0.35, 0.27), 0.65 * (1.0 - smoothstep(0.20, 0.32, band)) * steep);
                // Dark varnish where water runs down a wall: noise that does not change with the height hangs in stripes.
                if (steep > 0.0) {
                    let fl = wpos_add(wp, (up * rot) * (-0.96 * h));
                    let run = tnoise3(fl, 1, 3u, 0x731u).x + 0.6 * tnoise3(fl, 1, 1u, 0x732u).x;
                    let where_ = smoothstep(-0.10, 0.35, tnoise3(wp, 1, 6u, 0x733u).x);
                    ks *= 1.0 - 0.52 * steep * where_ * smoothstep(0.10, 0.55, run);
                    // and the few joints that part a massive face, straight up and tens of metres from one another
                    if (massive > 0.0) {
                        let jn = tnoise3(fl, 1, 5u, 0x734u).x;
                        let jw = 0.022 + 0.05 * bed_px;
                        ks *= 1.0 - 0.55 * massive * (1.0 - smoothstep(0.4 * jw, jw, abs(jn))) * smoothstep(-0.05, 0.15, tnoise3(wp, 1, 5u, 0x735u).x) * (1.0 - smoothstep(2.0, 6.0, bed_px));
                    }
                }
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
            // (the cream bands are smooth faces: the speckle of the scan goes there)
            rk_pale *= 0.5 * rk_k.z * smoothstep(30.0, 200.0, dist);
            if (rk_pale > 0.0) { rk.a = vec4f(mix(rk.a.rgb, ground_tone(rk_l), rk_pale), rk.a.a); }
            ks *= dome_tone;
            rk.a = vec4f(rk.a.rgb * (kg * rk_k.x + kl * rk_k.y + ks * rk_k.z + kb * rk_k.w), rk.a.a);
            rk.b = vec4f(rk.b.xy, clamp(rk.b.z + dot(rk_k, vec4f(-0.03, 0.0, 0.05, 0.25)), 0.05, 1.0), rk.b.w);
        }
        rk.a = vec4f(rk.a.rgb * bs.c.rgb, rk.a.a);
        // (bare slabs in a wet country are grey with weather and lichen; only in the dry do they keep the full colour of their stone)
        let dulled = 0.50 * pave * (1.0 - smoothstep(0.25, 0.55, bs.e.w));
        if (dulled > 0.0) { rk.a = vec4f(mix(rk.a.rgb, dot(rk.a.rgb, vec3f(0.3, 0.6, 0.1)) * vec3f(1.04, 1.0, 0.90), dulled), rk.a.a); }
        // (rock that breaks through level ground: from further off its ledges and the earth between them run into each other.
        // Chosen flake by flake, by the blurred scan, they painted open land like camouflage when seen from the air)
        let level_k = near_step(25.0, 80.0, dist) * (1.0 - smoothstep(0.08, 0.20, slope));
        let rock_u = rock_w;
        // (what gathers on a slab under a rainy sky is dark mould, and where it lies deep moss and short turf hold it: bright bare
        // earth beside pale rock was camouflage)
        let mould = pave * smoothstep(0.03, 0.30, rock_w) * (1.0 - smoothstep(0.25, 0.55, bs.e.w)) * (1.0 - 0.95 * peb_w);
        if (mould > 0.0) {
            let k = dot(g.a.rgb, vec3f(0.3, 0.6, 0.1));
            let green = smoothstep(-0.02, 0.38, tnoise3(wp, 1, 1u, 0x861u).x + 0.5 * tnoise3(wp, 7, 0u, 0x862u).x * (1.0 - smoothstep(0.03, 0.12, fpm)) - 0.15 * rock_w);
            g.a = vec4f(mix(g.a.rgb, mix(k * vec3f(0.60, 0.51, 0.36), k * vec3f(0.50, 0.58, 0.24), 0.85 * green), mould), g.a.a);
        }
        rock_w *= 1.0 - pave_fill;
        let hr = hblend(g, rk, rock_w);
        g = GroundTex(mix(hr.a, mix(g.a, rk.a, rock_w), level_k), mix(hr.b, mix(g.b, rk.b, rock_w), level_k), mix(hr.w, mix(g.w, rk.w, rock_w), level_k));
        // stones and moss cushions buried under the rock must not emboss it (bedrock looked scaly)
        rock_w = rock_u;
        proud *= 1.0 - rock_w;
        if (rock_moss > 0.0) {
            // moss in irregular cushions (0.5 to 2 m), not block by block
            let mw = rock_moss * rock_w * smoothstep(0.45, 0.70, fbm3(wp, 3, 1u, 3u, 27u) * 0.5 + 0.5 + (ms.a.a - 0.5) * 0.25) * (1.0 - 0.92 * pave);
            // (on a level slab moss keeps to the cracks and the mould: even cushions all over it were camouflage cloth)
            g = GroundTex(mix(g.a, ms.a, mw), mix(g.b, ms.b, mw), mix(g.w, ms.w, mw));
        }
    }
    // Sand at the waterline (sand_w, above).
    var sand_on = 0.0;
    if (sand_w > 0.0) {
        // (packed by the waves into ripples in places, loose above them)
        let sm = (1.0 - smoothstep(0.05, 0.14, slope)) * smoothstep(-0.10, 0.30, patch_n - 0.5 + 0.5 * (var2 - 0.5) + (wl - h) * 0.3);
        var sd: GroundTex;
        if (sm < 1.0) { sd = ground_layer(G_SAND, uvf, dxf, dyf, near_w, FAR_SOFT); }
        if (sm > 0.0) { let s2 = ground_layer(G_RIPPLES, uvf, dxf, dyf, near_w, FAR_SOFT); sd = GroundTex(mix(sd.a, s2.a, sm), mix(sd.b, s2.b, sm), mix(sd.w, s2.w, sm)); }
        if (steep > 0.0) { sd = ground_steep(G_SAND, sd, p3, d3x, d3y, lay_n, near_w, steep, FAR_SOFT); }
        // (a brook's draws up water, damp and dark for half a metre, and dries in patches above that)
        let of_brook = step(1e-6, abs(thin_s));
        let dry = smoothstep(0.42, 0.62, h - wl - 0.9 * thin_s);
        var tone = 0.6 * mix(1.0, mix(0.58, 1.04, dry), of_brook);
        // (the last flood left it in tongues and thin sheets: grey silt here, clean pale sand there, and the grass has it back
        // at a ragged edge)
        var sand_ragged = 0.0;
        if (of_brook > 0.0 && (NEAR_CODE && dist < 40.0)) {
            let s1 = tnoise3(wp, 1, 0u, 0x7c0u).x;
            let s2 = tnoise3(wp, 5, 0u, 0x7c1u).x;
            tone *= 1.0 + (0.34 * s1 + 0.20 * s2) * (1.0 - near_step(25.0, 40.0, dist));
            sand_ragged = (0.55 * s1 + 0.45 * s2) * (1.0 - near_step(25.0, 40.0, dist));
        }
        // (sand fills the hollows of what it lies on: by the height of its ripples alone, the dark shingle under a thin
        // sheet of it came up in every trough, patches of black combs over the beach)
        sd.a = vec4f(sd.a.rgb * tone, mix(sd.a.a, 0.72, 0.8));
        // (where the land is sand already it keeps its own: two sands side by side mottled the strand)
        let sw = smoothstep(0.10, 0.70, sand_w) * (1.0 - bare_w * smoothstep(0.4, 0.7, bs.b.w));
        // (stones buried under sand must not emboss it: a brook's banks looked like the skin of a fish)
        // (close by, it fills the gaps between stones first and their tops stand out of it last)
        let by_eye = near_w * smoothstep(0.0, 0.5, peb_w);
        let sk = clamp(mix(sw, clamp(sand_w * 1.15 - 0.05, 0.0, 1.0), by_eye) + sand_ragged * step(0.001, sand_w) - 0.10 * abs(sign(sand_ragged)), 0.0, 1.0);
        let sh = hmask(g, sd, sk, mix(1.2, 4.0, by_eye * (1.0 - 0.8 * drowned)));
        proud *= 1.0 - sh.x;
        sand_on = sh.x * of_brook;
        g = GroundTex(mix(g.a, sd.a, sh.x), mix(g.b, sd.b, sh.x), mix(g.w, sd.w, sh.x));
    }

    m.albedo = g.a.rgb;
    // The weed the last tide left on a beach: a dark broken line of threads and crumbs (tide_line in forest.rs lays the
    // stones and sticks along the same one).
    if (bio && wet_world && (NEAR_CODE && dist < 150.0) && h > wl + 0.6 && h < wl + 2.3 && bs.b.w > 0.3) {
        let coast = smoothstep(0.3, 0.6, bs.b.w) * (1.0 - smoothstep(0.02, 0.10, wl - body_sea(b)));
        // (the noise only where a line can be: its bend is 0.22 m at most)
        var up_by = 0.0;
        if (coast > 0.0 && (abs(h - wl - 1.05) < 0.34 || abs(h - wl - 1.75) < 0.34)) { up_by = h - wl - 0.22 * fbm3(wp, 1, 5u, 2u, 0x7e1u); }
        let lines = (1.0 - smoothstep(0.03, 0.12, abs(up_by - 1.05))) + 0.75 * (1.0 - smoothstep(0.03, 0.12, abs(up_by - 1.75)));
        var line = coast * lines;
        if (line > 0.0) { line *= 0.35 + 0.65 * smoothstep(-0.40, 0.20, fbm3(wp, 1, 3u, 2u, 0x7e2u)); }
        if (line > 0.0) {
            // (threads: the crests of two noises, each drawn out along a way of its own)
            let t1 = 1.0 - abs(tnoise3(wp, 11, 0u, 0x7e6u).x) * 2.2;
            let t2 = 1.0 - abs(tnoise3(wp, 23, 0u, 0x7e7u).x) * 2.2;
            let weed = smoothstep(0.95, 1.25, max(t1, t2) * 0.7 + 0.35 * tnoise3(wp, 3, 0u, 0x7e8u).x + 0.62 * line) * smoothstep(0.0, 0.25, line) * (1.0 - 0.6 * near_step(50.0, 150.0, dist));
            m.albedo = mix(m.albedo, vec3f(0.050, 0.038, 0.020) * (0.7 + 0.6 * g.a.a), 0.85 * weed);
        }
    }
    // (and silt lies over the slopes of the bed)
    m.albedo = mix(m.albedo, vec3f(0.130, 0.115, 0.085), 0.45 * drowned * smoothstep(0.03, 0.16, lay_slope));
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
    // (no trees hold on to a wall: the density is known at the grid's corners only, and from afar a cell with a wood at its
    // foot painted the cliff above it green, smooth as paint. In clumps, where a ledge gives them ground.)
    let wall_bare = smoothstep(0.24, 0.36, max(slope, tri_slope) + 0.16 * (var2 - 0.5) + 0.10 * (var1 - 0.5)) * near_step(40.0, 160.0, dist);
    var wood_far = vec3f(0.030, 0.062, 0.020) * (0.8 + 0.5 * var2);
    if (g_sea.x != 1.0) { wood_far = mix(season_wood(wood_far, var2, var1 - 0.5), wood_far, i.conif); }
    // (a gust turns the broadleaf crowns' pale undersides up; needles barely change)
    wood_far *= 1.0 + gust_far * 0.30 * (1.0 - 0.7 * i.conif);
    m.albedo = mix(m.albedo, mix(canopy_c * 0.75, wood_far, forest) * select(vec3f(1.0), mix(bs.a.rgb, vec3f(1.0), 0.5 * forest), bio), max(forest * near_step(45.0, 140.0, dist), edge_w * near_step(18.0, 70.0, dist)) * 0.9 * (1.0 - wall_bare));
    // (a few strides off single leaves are no longer seen, and the floor of a wood became one flat brown sheet, like bare
    // earth: what is seen there is pale drifts of leaves on dark mould, a stride and a hand's breadth across, and seedlings,
    // moss and thin grass in patches between)
    // (at one's feet the leaves of the last fall lie singly, one over the other on dark mould, each with its own brown, its
    // fold and its shade on the next: grey, tan, russet, and black where it has rotted)
    var leaf_n = vec3f(0.0);
    var leaf_ao = 1.0;
    var leaf_on = 0.0;
    // (they lie in drifts: between those the black mould shows, with moss on it. Evenly spread they were shingles on a roof)
    var mould = 0.0;
    let mould_w = forest * (1.0 - near_step(35.0, 60.0, dist)) * (1.0 - conif) * (1.0 - rock_w) * (1.0 - peb_w) * (1.0 - soil_w) * (1.0 - moss_w);
    if (mould_w > 0.01) {
        mould = smoothstep(0.05, 0.50, tnoise3(wp, 1, 0u, 0x7c5u).x + 0.55 * tnoise3(wp, 3, 0u, 0x7c6u).x + 0.30 * tnoise3(wp, 11, 0u, 0x7c7u).x - 0.05);
        let mossy = smoothstep(0.55, 0.80, var2 + 0.3 * mould - 0.1) * mould;
        m.albedo = mix(m.albedo, mix(vec3f(0.030, 0.023, 0.017), vec3f(0.040, 0.052, 0.018), mossy) * (0.6 + 0.8 * g.a.a), 0.80 * mould * mould_w);
    }
    // (some have come down on the moss too)
    let at_feet = forest * (1.0 - near_step(9.0, 18.0, dist)) * (1.0 - conif) * (1.0 - rock_w) * (1.0 - peb_w) * (1.0 - 0.72 * soil_w);
    if (at_feet > 0.01) {
        let ub = up * rot;
        let a1 = normalize(cross(ub, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(ub.x) > 0.7)));
        let a2 = cross(ub, a1);
        let bend = g.a.a - 0.5;
        m.albedo *= mix(1.0, 0.48, at_feet);
        let veins = 1.0 - near_step(2.0, 5.0, dist);
        for (var k = 0; k < 3; k++) {
            let lf = fallen(wp, 6 + k * 3, 0x7fbu + u32(k), a1, a2, bend);
            // (some places are empty; where it is trodden or blown bare more of them)
            if (fract(lf.id * 101.0) > (0.82 + 0.55 * drift) * (1.0 - 0.85 * mould) * (1.0 - 0.72 * moss_w)) { continue; }
            let hue = fract(lf.id * 7.0);
            let own = mix(mix(vec3f(0.092, 0.080, 0.066), vec3f(0.150, 0.104, 0.060), smoothstep(0.15, 0.5, hue)), vec3f(0.125, 0.064, 0.036), smoothstep(0.6, 0.9, hue)) * mix(0.34, 0.98, fract(lf.id * 19.0));
            // (each lies there or not: fading them out showed one through the other)
            let on = smoothstep(0.0, 0.10, lf.inside) * smoothstep(0.0, 0.08, at_feet * 1.5 - fract(lf.id * 53.0));
            let rib = 1.0 - smoothstep(0.86, 0.98, lf.inside);
            m.albedo = mix(m.albedo * mix(1.0, 0.45 + 0.55 * lf.gap, at_feet), own * (0.98 + 0.05 * g.a.a) * mix(0.72, 1.0, smoothstep(0.0, 0.35, lf.inside)) * mix(1.25, 1.0, rib) * (1.0 + 0.16 * smoothstep(0.80, 1.0, lf.vein) * veins), on);
            leaf_n = mix(leaf_n, lf.tilt, on);
            leaf_on = mix(leaf_on, 1.0, on);
            leaf_ao = mix(leaf_ao * mix(1.0, 0.6 + 0.4 * lf.gap, at_feet), 1.0, on);
        }
    }
    let strides = forest * near_step(5.0, 14.0, dist) * (1.0 - near_step(80.0, 160.0, dist)) * (1.0 - 0.6 * conif) * (1.0 - rock_w) * (1.0 - peb_w);
    if (strides > 0.0) {
        let heaps = tnoise3(wp, 1, 1u, 0x7f1u).x + 0.75 * tnoise3(wp, 3, 0u, 0x7f2u).x + 0.6 * tnoise3(wp, 9, 0u, 0x7f3u).x * (1.0 - near_step(30.0, 60.0, dist));
        let sprout = smoothstep(0.02, 0.30, tnoise3(wp, 1, 2u, 0x7f4u).x + 0.35 * heaps);
        m.albedo *= mix(vec3f(1.0), mix(vec3f(0.48, 0.50, 0.50), vec3f(1.30, 1.24, 1.08), smoothstep(-0.25, 0.32, heaps)), strides);
        m.albedo = mix(m.albedo, vec3f(dot(m.albedo, vec3f(0.3, 0.6, 0.1))) * vec3f(1.02, 1.12, 0.46), 0.50 * sprout * strides);
        // (and single leaves as flecks, each its own tone, curled and dark along its edge, as far as they can be made out)
        let lw = strides * (1.0 - near_step(22.0, 45.0, dist)) * near_step(5.0, 9.0, dist);
        if (lw > 0.0) {
            // (small ones and large ones by the armful, thinned out where the mould is bare)
            let small = tnoise3(wp, 1, 0u, 0x7c8u).x > 0.05;
            let lc = cells3(wp, select(9, 17, small), 0u, 0x7f5u);
            let tone = fract(lc.y * 7.0);
            let leaf = mix(mix(vec3f(0.42, 0.40, 0.40), vec3f(1.05, 0.92, 0.72), smoothstep(0.0, 0.6, lc.y)), vec3f(2.60, 2.15, 1.45), smoothstep(0.62, 1.0, lc.y));
            m.albedo *= mix(vec3f(1.0), leaf * (0.60 + 0.45 * smoothstep(0.02, 0.22, lc.x)) * (0.85 + 0.3 * tone), lw * (1.0 - 0.75 * mould));
        }
    }
    m.roughness = g.b.z;
    // turf is a mat of blades, not a surface: no sheen towards a low sun
    m.roughness = mix(m.roughness, 0.88, (1.0 - forest) * (1.0 - soil_w) * (1.0 - peb_w) * (1.0 - rock_w) * (1.0 - sand_w));
    m.ao = mix(1.0, g.b.w, near_w) * (1.0 - 0.35 * under) * leaf_ao;
    // deep between the leaves little light arrives; their own shadows fall on the ones below
    m.albedo *= 1.0 - 0.22 * under;
    // A river from far off: beyond the reach of its water mesh the bed is drawn as the water it holds
    if (wet_world && (FAR_CODE && dist > 3000.0) && wl > body_sea(b) + 0.5) {
        let rw = (1.0 - smoothstep(wl - 0.2, wl + 0.6, h)) * far_step(3000.0, 5500.0, dist);
        m.albedo = mix(m.albedo, vec3f(0.030, 0.080, 0.110), rw);
        m.roughness = mix(m.roughness, 0.14, rw);
    }
    // wet darkening near water
    // (a brook has no waves to throw water up its banks: they are dry a hand's breadth or two above it)
    let brook = smoothstep(0.5, 3.0, wl - body_sea(b)) * (1.0 - smoothstep(0.0, 0.5, bs.e.z));
    let wet = max(select(0.0, 1.0 - smoothstep(wl, wl + mix(1.5, 0.45, brook), h), wet_world), bs.d.w * (0.45 + 0.55 * smoothstep(0.35, 0.7, 1.0 - var2 + hollow * 0.3)));
    // Standing water (marsh, bog, tidal mud, thaw ponds): pools lie where the mud is barest, with a
    // rim of wet mud; the water is shallow and dark with peat and silt.
    var pool_w = 0.0;
    var pool_kind = 0.5;   // 0 open water, 1 grown over with weed and sedge
    var mud_rim = 0.0;
    if (bio && bs.e.z > 0.0) {
        // (they gather: chains of them in one hollow of the marsh, and hundreds of metres of firm ground beside it)
        // (and they string together along the lowest line of the land, which winds through it like a lost river's bed)
        // (pool_field in planet.wgsl: the grass asks the same, so that it stands beside the water and not in it)
        let pq = pool_field(wp, patch_n, var2);
        pool_kind = pq.y;
        let pf = pq.x;
        let pt = 0.80 - 0.5 * bs.e.z;
        // (far off the slope is a coarse triangle's: a flat one would be one pool from edge to edge, so there the
        // pools are read as small and scattered, a fraction of each pixel, whatever the slope)
        let pmid = far_step(3000.0, 15000.0, dist);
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
    var soaked = 0.0;
    if (wet_world) {
        let sandy_shore = max(sand_w, bare_w * bs.b.w);
        // (damp climbs a brook's bank by fits and starts: at one height all along, it was a line drawn with a ruler)
        var climb = 0.0;
        if (brook > 0.0 && (NEAR_CODE && dist < 60.0) && h < wl + 0.8) {
            climb = brook * smoothstep(0.02, 0.12, h - wl) * (0.17 * tnoise3(wp, 1, 0u, 0x7bau).x + 0.09 * tnoise3(wp, 4, 0u, 0x7bbu).x);
        }
        let wb = 1.0 - smoothstep(wl + 0.04, wl + mix(0.95, 0.30, brook), h + climb + (1.0 - 0.6 * brook) * ((var2 - 0.5) * mix(0.30, 0.12, sandy_shore) + (patch_n - 0.5) * mix(0.16, 0.05, sandy_shore)));
        wet_band = wb * sqrt(wb);
        // (turf and litter soak it up and show little of it; sand, shingle, soil and rock show it all)
        let bare_g = clamp(sand_w + peb_w + soil_w + bare_w + rock_w, 0.0, 1.0);
        // (evenly dark up to an edge a hand wide, as sand is up to the last wave's reach: fading out all the way up, the
        // strip could not be seen at noon)
        let damp = smoothstep(0.06, 0.34, wb);
        m.albedo = pow(max(m.albedo, vec3f(0.0)), vec3f(1.0 + 0.10 * bare_g * damp)) * (1.0 - (0.14 + 0.34 * bare_g) * damp);
        // (light agent) as far up as the waves run, the last one has only just left: the sand there is full to the brim,
        // darker again than the damp sand above it, and lies under a film that shines. (On a flat beach that is several
        // metres; a strip of a hand's height could not be seen from the dunes)
        // (beside a brook that is a hand's width, with a ragged edge)
        soaked = (1.0 - smoothstep(wl + mix(0.36, 0.05, brook), wl + mix(0.62, 0.17, brook), h + (var2 - 0.5) * 0.14)) * bare_g * (1.0 - smoothstep(300.0, 900.0, dist));
        m.albedo *= 1.0 - 0.38 * soaked;
    }
    // the litter of a wet forest is dark rotting leaves: sun flecks on it must not read as snow or sand
    if (bio) { m.albedo *= 1.0 - 0.8 * bs.d.w * forest; }
    m.roughness = mix(m.roughness, 0.35, wet_all * 0.7);
    if (wet_band > 0.0) {
        let bare_g = clamp(sand_w + peb_w + soil_w + bare_w + rock_w, 0.0, 1.0);
        m.roughness = mix(m.roughness, mix(mix(0.10, 0.34, brook), 0.28, smoothstep(40.0, 500.0, dist)), wet_band * (0.35 + 0.6 * bare_g));
        m.roughness = mix(m.roughness, mix(0.07, 0.30, brook), 0.8 * soaked);
        // (beside it only the stones glint, by their tops: earth and sand drink the water)
        let wet_stone = smoothstep(0.45, 0.70, g.a.a) * peb_w * (1.0 - sand_w) * (1.0 - cut_bank);
        // (what lies under the water has no shine of its own, or the sun lay on a brook's bed like molten metal)
        m.roughness = mix(m.roughness, mix(max(m.roughness, mix(0.78, 0.50, wet_stone)), 0.95, smoothstep(-0.02, 0.05, wl - h)), brook);
        // (silt lies over all of a brook's bed: bare wet earth between its stones and sand was a black hole in the water)
        if (drowned > 0.0) {
            let dk = 1.0 - smoothstep(0.006, 0.026, dot(m.albedo, vec3f(0.3, 0.6, 0.1)));
            m.albedo = mix(m.albedo, vec3f(0.036, 0.034, 0.026), 0.8 * dk * drowned);
        }
        // the film of water on it mirrors the sky at a low angle
        let fres = pow(1.0 - clamp(dot(-i.rel / max(dist, 1e-3), up), 0.0, 1.0), 4.0);
        m.albedo = mix(m.albedo, mix(vec3f(0.15, 0.20, 0.26), m.albedo, 0.35), min(wet_band * wet_band * bare_g * (0.05 + 0.45 * fres) + soaked * 0.50 * fres, 0.85) * (1.0 - 0.85 * brook));
        // (a brook's stones are wet and dark, each with a glint of its own: under the sheen of a beach the bed and the banks
        // were one milky blue, in the water and beside it)
    }
    if (pool_w > 0.0) {
        // shallow at the rim (the bed shows), dark with peat further in; at a low angle the water mirrors the sky
        let fres = pow(1.0 - clamp(dot(-i.rel / max(dist, 1e-3), up), 0.0, 1.0), 4.0);
        // (seen from above at a distance a pool is a small mirror of the sky with weed and sedge in it, a muted
        // grey-blue rather than a black hole in the grass)
        let pfar = smoothstep(30.0, 200.0, dist);
        // (from kilometres up a marsh is dark green-brown with glints, not a blue-grey sheet of sky)
        let pkm = far_step(3000.0, 15000.0, dist);
        let water = mix(mix(m.albedo * 0.45, vec3f(0.022, 0.027, 0.020), smoothstep(0.2, 1.0, pool_w)), mix(vec3f(0.15, 0.20, 0.26), vec3f(0.035, 0.050, 0.030), smoothstep(0.35, 0.75, bs.d.x)), min(0.04 + 0.55 * fres + mix(0.30, 0.12, pool_kind) * pfar * (1.0 - pkm), 1.0) * (1.0 - 0.65 * forest));
        // (weed, sedge and lily pads stand in the shallow ones, thickest along the edge: every pool open and of one blue-grey was
        // a cut-out of the sky)
        let weed = pfar * (1.0 - pkm) * smoothstep(0.55, 0.95, pool_kind * 0.55 + 0.45 * (1.0 - pool_w) + 0.9 * (var2 - 0.5) + 0.7 * (patch_n - 0.5));
        m.albedo = mix(m.albedo, mix(water, vec3f(0.058, 0.070, 0.026) * (0.75 + 0.6 * patch_n), 0.72 * weed), pool_w);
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
                // (a lawn drinks what falls on it: it has wet feet, not a flood)
                * (1.0 - 0.97 * tended.y);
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
    g_film = mix(0.1, 0.8, clamp(soil_w + bare_w + rock_w + peb_w, 0.0, 1.0)) * (1.0 - 0.6 * sand_w) * (1.0 - 0.88 * tended.y);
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
    // (how high up the mountains this is: there the snow holds on steeper ground, in couloirs and on ledges, and the wind
    // bares less of it; the lower slopes keep it in patches)
    let snow_up = smoothstep(450.0, 1050.0, h - body_sea(b));
    // (from afar: it lies longer in gully beds and on the shaded side, and the line wanders)
    let snow_far = far_w * mac * 60.0 + gul_w * (-gv) * 70.0 + (shady - sunny) * 50.0 + bed * 60.0;
    // (biomes: lying snow in patches that close up as the biome gets colder; none where the biome has no snow: the
    // peaks of the noise pass 1 and lay as white blots on lawns and in warm woods)
    // (in winter the snow line comes down the mountains, and snow lies wherever the place is cold enough:
    // lit() whitens what faces the sky, as it does for fallen snow)
    // (only on a body with plants: the airless and barren ones have no seasons)
    // (none in warm or dry country, a light dusting at most in the temperate woods: see settings::winter_snow)
    let w_temp = place_temp(bio, i.clim.x, sin_lat);
    g_place_snow = winter_snow(g_sea_winter, w_temp, select(1.0, i.clim.y, bio)) * (1.0 - pool_w) * select(0.0, 1.0, (flags & 2u) != 0u) * (1.0 - vsf.y) * (1.0 - 0.85 * i.de.x);
    // (running water melts it off its bed and the edge of its banks)
    var thaw_n = 0.3 * (var2 - 0.5);
    if (brook > 0.0 && (NEAR_CODE && dist < 60.0) && h < wl + 1.6) { thaw_n += (0.25 * tnoise3(wp, 1, 1u, 0x783u).x + 0.05 * tnoise3(wp, 3, 0u, 0x784u).x + 0.030 * tnoise3(wp, 11, 0u, 0x785u).x) * brook * (1.0 - near_step(40.0, 60.0, dist)); }
    let thawed = select(1.0, smoothstep(wl + 0.02, wl + 0.45 + 0.15 * brook, h + thaw_n), wet_world);
    // (close by, the slope of the ground itself: the drawn triangle's own cut the snow off along straight edges)
    // (and that is still only known at the grid's corners: noise of a stride and a hand's width breaks the edge up, else it
    // runs in saw teeth, one to a triangle)
    let edge_near = 1.0 - smoothstep(60.0, 220.0, dist);
    var edge_n = 0.0;
    if (edge_near > 0.0 && slope > 0.02) { edge_n = edge_near * (0.6 * tnoise3(wp, 1, 2u, 0x781u).x + 0.4 * tnoise3(wp, 1, 0u, 0x782u).x + 0.6 * (0.5 - g.a.a) * (1.0 - brook)); }
    // (over the bank of a brook it lies as a thick soft quilt right down to where the water thaws it: by the slope of the
    // drawn triangles it ended there in flaps, like torn paper)
    let quilt = brook * (1.0 - smoothstep(wl + 1.3, wl + 2.6, h)) * edge_near;
    let snow_slope = mix(slope, lay_slope, 0.2 * (1.0 - quilt) + 0.8 * near_step(40.0, 160.0, dist)) * (1.0 - (0.75 + 0.20 * (1.0 - near_step(25.0, 60.0, dist))) * quilt) + 0.14 * (1.0 - quilt) * edge_n * smoothstep(0.02, 0.12, slope);
    // (a delta's wet mud flats and reed beds hold little snow, of either kind: tide and river water thaw them)
    // Fallen snow (weather.rs Snowpack) is the same stuff: here, not in lit(), so that it has its grain, drifts and
    // edges. Under a wood the crowns keep half of it.
    let fell = select(0.0, snow_lying(), b == 0u) * (1.0 - 0.5 * forest) * (1.0 - g_indoors);
    let fresh = smoothstep(0.25, 0.8, fell);
    let snow_raw = (1.0 - vsf.y) * max(min(fell * 1.2, 1.0), max(smoothstep(sl.x, sl.y, hc + var1 * 120.0 + snow_far + g_sea_winter * winter_line(w_temp) * select(0.0, 800.0, (flags & 2u) != 0u)), smoothstep(0.0, 0.04, bs.d.z) * smoothstep(-0.12, 0.12, bs.d.z * 1.3 - 0.15 - (1.0 - (var1 * 0.6 + var2 * 0.4))))) * (1.0 - smoothstep(0.18, 0.50, snow_slope - snow_up * (0.10 + 0.14 * bed + 0.12 * gul_w * max(-gv, 0.0)) + (var2 - 0.5) * 0.16 + i.mesa.y * 0.10 * (0.5 + patch_n))) * (1.0 - pool_w) * (1.0 - 0.85 * i.de.x) * thawed;
    // On rough ground snow is not a coat of paint: it stays where the surface faces the sky and in the hollows of the
    // rock and between the stones, at every scale the ground is drawn at, and slides off what juts out. Bare rock and
    // white meet along ledges and cracks, streaked on a steep face, closed on a gentle one.
    var snow_amt = snow_raw;
    let lip = quilt * (1.0 - near_step(25.0, 60.0, dist));
    if (snow_raw > 0.0 && snow_raw < 1.0) {
        // (where the water thaws it, it thins out: the stones come through first, and what lies between them is grey slush.
        // As thick as the rest right to its end, it stopped there in a hard cut.)
        let melt = quilt * (1.0 - smoothstep(0.45, 1.0, thawed));
        let rough_g = max(rock_w, peb_w) * (1.0 - 0.7 * quilt * (1.0 - melt)) * (1.0 - lip);
        let ledge = dot(normalize(geo_n + g.w * 1.4) - geo_n, up);
        // (the wind strips it and heaps it: its edge frays into tongues and islands from tens of metres down to a stride,
        // as far as each size can still be seen. With the slow noise alone every field ended in one clean curve.)
        let fray = tnoise3(wp, 1, 5u, 0x51eu).x * (1.0 - far_step(4000.0, 9000.0, dist)) + 0.7 * tnoise3(wp, 1, 3u, 0x51fu).x * (1.0 - far_step(900.0, 2200.0, dist)) + 0.5 * tnoise3(wp, 1, 1u, 0x520u).x * (1.0 - smoothstep(180.0, 500.0, dist));
        let sm = snow_raw * 1.5 - 0.25 + 0.38 * fray + rough_g * (ledge * 1.5 * smoothstep(0.02, 0.25, slope) + (0.5 - g.a.a) * 0.8) - 0.25 * gul_w * gv + 0.45 * bed;
        snow_amt = mix(snow_raw, smoothstep(0.30 + 0.12 * edge_near * (1.0 - melt), 0.70 - 0.12 * edge_near * (1.0 - melt), sm) * (1.0 - 0.45 * melt * (1.0 - lip)), max(0.35 + 0.65 * rough_g, edge_near)) * smoothstep(0.0, 0.08, snow_raw);
    }
    // Where snow lies all over a hillside the wind and the sun bare it in places: ribs, sunny banks and steeper ground come
    // through in streaks, and the hollows and rills between them stay white.
    // (from 8 degrees up: a long snow field on a gentle flank is one white band from afar otherwise)
    let blown = snow_amt * smoothstep(0.002, 0.02, slope);
    if (blown > 0.0) {
        // (from afar a snow field is broken along the fall line: ribs and moraines the wind bares run down between tongues of
        // snow, and its lower edge is all patches. w9 is the size that is still seen from ten kilometres.)
        let w9 = tnoise3(wp, 1, 9u, 0x524u).x + 0.8 * tnoise3(wp, 1, 8u, 0x525u).x;
        let w1 = 0.9 * w9 + tnoise3(wp, 1, 7u, 0x521u).x + select(0.0, 0.7 * tnoise3(wp, 1, 5u, 0x522u).x, (!FAR_CODE || dist < 9000.0)) + select(0.0, 0.5 * tnoise3(wp, 1, 3u, 0x523u).x, (!FAR_CODE || dist < 2500.0));
        let thin = 0.45 - 0.75 * snow_up + 0.6 * edge_n;
        let hard = 0.10 * edge_near;   // (close by snow ends at an edge, it does not fade out)
        // (what has just fallen lies on all of it)
        snow_amt *= 1.0 - 0.92 * (1.0 - quilt) * (1.0 - fresh) * smoothstep(0.0, 0.02, blown) * smoothstep(0.05 + hard, 0.35 - hard, w1 + thin + 0.5 * (sunny - shady) + 1.5 * min(slope, 0.2) - 0.7 * bed + 0.4 * gul_w * gv + 0.12) * smoothstep(0.002, 0.02, slope);
    }
    // (close by lying snow has an edge, a crust that breaks off in grains and tongues. All it follows is known a stride apart at
    // best, and it faded into the rock over a metre like mist)
    let sharp = edge_near * (1.0 - lip) * (1.0 - smoothstep(0.0, 0.10, fell)) * (1.0 - fresh);
    if (sharp > 0.0 && snow_amt > 0.0 && snow_amt < 1.0) {
        // (each size of noise only where a pixel can show it and where it can still tip the scale)
        let room = 1.6 * snow_amt * (1.0 - snow_amt);
        var e1 = 0.8 * (0.5 - g.a.a);
        if (abs(snow_amt - 0.5) < 0.08 + 1.3 * room) {
            let pxs = dist * G.screen.w;
            e1 += 0.55 * tnoise3(wp, 2, 0u, 0x7ddu).x;
            if (pxs < 0.12) { e1 += 0.35 * tnoise3(wp, 7, 0u, 0x7deu).x * (1.0 - smoothstep(0.04, 0.12, pxs)); }
            if (pxs < 0.03) { e1 += 0.30 * tnoise3(wp, 29, 0u, 0x7dfu).x * (1.0 - smoothstep(0.010, 0.03, pxs)); }
        }
        snow_amt = mix(snow_amt, smoothstep(0.42, 0.58, snow_amt + e1 * room), sharp);
    }
    // Where it ends above a brook the water has eaten in under it: a lip with a clean edge, and shade on the bank below.
    var lip_shade = 0.0;
    var lip_roll = 0.0;   // its rounded, thawing edge: 1 where it turns under
    var clod = 0.0;
    var clod_n = vec3f(0.0);
    if (lip > 0.0 && snow_raw > 0.0 && snow_raw < 1.0) {
        // (old snow is coarse grain: it breaks off in crumbs, and some have rolled down the bank. Smooth noise alone let it
        // drip like wax)
        let grain_w = lip * (1.0 - near_step(10.0, 25.0, dist));
        if (grain_w > 0.0) {
            let k1 = tnoise3(wp, 13, 0u, 0x7cau).x;
            let k2 = tnoise3(wp, 37, 0u, 0x7cbu).x + 0.8 * tnoise3(wp, 89, 0u, 0x7ccu).x * (1.0 - near_step(3.0, 7.0, dist));
            snow_amt = clamp(snow_amt + grain_w * smoothstep(0.02, 0.15, snow_amt) * (1.0 - smoothstep(0.85, 0.98, snow_amt)) * (0.16 * k1 + 0.22 * k2), 0.0, 1.0);
            let cb = ball_on(wp, 11, 0x7cdu, rot, geo_n, i.rel / dist, dist * G.screen.w, 0.08, 0.30, 0.60 * smoothstep(0.03, 0.40, snow_amt), clamp(1.4 * k2, -1.0, 1.0), 0.0);
            clod = cb.on * grain_w * (1.0 - smoothstep(0.42, 0.58, snow_amt));
            clod_n = cb.n;
        }
        let cut = max(smoothstep(0.42, 0.58, snow_amt), clod);
        lip_shade = lip * smoothstep(0.02, 0.40, snow_amt) * (1.0 - cut);
        lip_roll = lip * (1.0 - smoothstep(0.50, 0.98, snow_amt));
        snow_amt = mix(snow_amt, cut, lip);
        m.albedo *= 1.0 - 0.45 * lip_shade;
    }
    var snow_n = vec3f(0.0);
    var snow_glaze = 0.0;
    var snow_dip = 0.0;   // how much a hollow or the lee of a ridge is shut in
    var snow_c = vec3f(0.85, 0.87, 0.92) * mix(0.85, 1.0, smoothstep(10.0, 700.0, dist));   // (packed by the wind; close by it leaves room for what glitters in it)
    if (snow_amt > 0.0 && near_w > 0.0) {
        let sn = ground_layer(G_SNOW, uv_top, dxf, dyf, near_w, FAR_SOFT);
        // (its light and dark only: snow has no colours of its own, and the blurred scan had pink and yellow clouds in it)
        snow_c *= mix(1.0, clamp(pow(dot(sn.a.rgb, vec3f(0.3, 0.6, 0.1)) / dot(ground_tone(G_SNOW), vec3f(0.3, 0.6, 0.1)), 1.4), 0.75, 1.08), near_w);
        // (old and wet at its edge: greyer, bluer where light goes through, and it turns down towards the water)
        snow_c *= mix(vec3f(1.0), vec3f(0.84, 0.90, 0.95), lip_roll);
        snow_n = sn.w * near_w * 0.6;   // (more of it looked like plaster off a trowel)
    }
    // What the wind makes of a snow field: long low drifts, on them keen ridges a stride or two apart that all run its way
    // (sastrugi), and in between hard crust with ripples like those of sand. Without it a slope close by was a sheet of paper.
    if (snow_amt > 0.05 && (!FAR_CODE || dist < 700.0)) {
        let upb = up * rot;
        let wd = normalize(cross(upb, vec3f(0.31, 0.22, 0.92)));
        // (on a slope too, up to where snow slides off: without them a ridge close by was a wall of plaster)
        let soft = snow_amt * (1.0 - 0.45 * smoothstep(0.10, 0.25, snow_slope)) * (1.0 - smoothstep(0.30, 0.50, snow_slope));
        // (one noise read at three places along the wind is a noise drawn out along it)
        let dr = tnoise3(wpos_add(wp, wd * 7.0), 1, 4u, 0x771u) + tnoise3(wpos_add(wp, wd * -7.0), 1, 4u, 0x771u);
        var gs = clamp(dr.yzw, vec3f(-2.0), vec3f(2.0)) * (0.16 * (1.0 - smoothstep(300.0, 700.0, dist)));
        let seen_w = dist * G.screen.w / max(abs(dot(i.rel, geo_n)) / dist, 0.02);   // metres of ground under a pixel, along the view
        let keen = smoothstep(-0.25, 0.35, dr.x) * (1.0 - near_step(50.0, 140.0, dist));
        if (keen > 0.0) {
            let sa = tnoise3(wp, 1, 1u, 0x772u) + tnoise3(wpos_add(wp, wd * 1.1), 1, 1u, 0x772u) + tnoise3(wpos_add(wp, wd * -1.1), 1, 1u, 0x772u);
            gs += clamp(sa.yzw, vec3f(-3.0), vec3f(3.0)) * ((0.27 + 0.08 * near_w) * keen * (1.0 - 0.8 * quilt) * (1.0 - 0.6 * smoothstep(0.02, 0.12, seen_w)));
            snow_dip = 0.55 * keen * (1.0 - smoothstep(-0.9, 0.1, sa.x)) * (1.0 - 0.3 * near_w) * (1.0 - 0.3 * quilt)
                * (1.0 - 0.85 * smoothstep(0.02, 0.12, seen_w));   // (more of it close by lay on the snow like stains, and seen low over the field like smoke)
        }
        // A stride away the wind's own ripples show, a hand or two apart and lying across it: a long slope up on one side, a
        // sharp crest and a short fall on the other, broken into short pieces that fork and die out. (Their number is counted
        // along a whole number of waves a metre, so that it runs on from one metre of the planet to the next. Of three ways
        // the one that lies flattest on the ground is taken; where two are alike the ripples have died out.)
        let rp0 = (1.0 - near_step(12.0, 30.0, dist)) * (1.0 - smoothstep(0.035, 0.10, seen_w)) * (1.0 - 0.45 * smoothstep(0.0, 0.6, quilt)) * (1.0 - lip_roll);
        if (rp0 > 0.0) {
            let lies = abs(vec3f(dot(upb, vec3f(5.0, 1.0, 0.0)), dot(upb, vec3f(0.0, 5.0, 1.0)), dot(upb, vec3f(1.0, 0.0, 5.0)))) * 0.196;
            let least = min(lies.x, min(lies.y, lies.z));
            let next = lies.x + lies.y + lies.z - least - max(lies.x, max(lies.y, lies.z));
            let kv = select(select(vec3f(1.0, 0.0, 5.0), vec3f(0.0, 5.0, 1.0), lies.y <= least), vec3f(5.0, 1.0, 0.0), lies.x <= least);
            let b1 = tnoise3(wp, 1, 1u, 0x776u);
            let b2 = tnoise3(wp, 5, 1u, 0x777u);
            let b3 = tnoise3(wp, 11, 0u, 0x77bu);
            let rp = rp0 * smoothstep(0.0, 0.06, next - least) * smoothstep(-0.20, 0.45, 0.7 * b1.x + 1.1 * b2.x + 0.5 * b3.x - 0.2 * dr.x + 0.26);
            let ph = fract(dot(kv, wp.f) + 1.9 * b1.x + 0.80 * b2.x + 0.16 * b3.x);
            // (sharp at the crest, and the fall runs out softly into the next trough)
            let lee = smoothstep(0.62, 0.68, ph) * (1.0 - smoothstep(0.72, 1.0, ph));
            let way = kv + 0.95 * b1.yzw + 2.0 * b2.yzw + 1.76 * b3.yzw;
            gs += way * (0.026 * rp * mix(1.3, -3.2, lee));
            snow_dip += 0.27 * rp * lee;
        }
        // (between them the crust is rough: knobs and pits the sun has melted, a hand to a pea wide. Smooth, a field with a few
        // ridges in it was a creased cloth)
        let rough_s = 1.0 - smoothstep(0.012, 0.045, seen_w);
        if (rough_s > 0.0) {
            let k0 = tnoise3(wp, 9, 0u, 0x7efu);
            let k1 = tnoise3(wp, 27, 0u, 0x7f0u);
            let k2 = tnoise3(wp, 83, 0u, 0x7f1u) * (1.0 - smoothstep(0.003, 0.012, seen_w));
            let where_ = 0.35 + 0.65 * smoothstep(-0.4, 0.4, dr.x + 0.8 * k0.x);
            gs += clamp(k0.yzw * 0.07 + k1.yzw * 0.10 + k2.yzw * 0.12, vec3f(-0.6), vec3f(0.6)) * (rough_s * where_);
            snow_c *= 1.0 + rough_s * where_ * clamp(0.05 * k0.x + 0.08 * k1.x + 0.10 * k2.x, -0.15, 0.10);
        }
        gs -= upb * dot(gs, upb);
        snow_n -= (rot * gs) * soft;
        if (lip_roll > 0.0) {
            let dn = geo_n * dot(up, geo_n) - up;
            snow_n += dn * (0.75 * lip_roll / max(length(dn), 0.05));
        }
        let crust = (1.0 - smoothstep(-0.30, 0.15, dr.x)) * near_w * (1.0 - near_step(15.0, 40.0, dist));
        if (crust > 0.0) { snow_n += ground_layer(G_RIPPLES, uv_top, dxf, dyf, near_w, FAR_SOFT).w * (0.6 * crust * soft); }
        // (hollows are lit by the blue of the sky and by the snow around them)
        let low = 1.0 - smoothstep(-0.6, 0.3, dr.x);
        snow_dip = min(snow_dip + 0.36 * low * (1.0 - smoothstep(300.0, 700.0, dist)), 0.8) * soft;
        snow_c *= mix(vec3f(1.0), vec3f(0.84, 0.91, 1.0), soft * low);
        // (and so is the lee of each ripple and ridge: grey there, snow looked dirty)
        snow_c *= mix(vec3f(1.0), vec3f(0.90, 1.0, 1.16), min(snow_dip * 1.5, 1.0) * max(near_w, 0.8 * (1.0 - smoothstep(60.0, 200.0, dist))));
        // Close by, old crust shows in torn rags, greyer and glazed, between the fresh snow that lies a finger deep over it.
        let sheet_w = near_w * soft;
        if (sheet_w > 0.0) {
            let sh = tnoise3(wp, 1, 0u, 0x773u) + tnoise3(wpos_add(wp, wd * 0.6), 1, 0u, 0x773u);
            let rag = tnoise3(wp, 4, 0u, 0x774u);
            let fine = tnoise3(wp, 13, 0u, 0x775u).x;
            // (it thins out over a hand's breadth or two and is ragged there: a keen edge all round looked like a sheet of paper)
            let on = smoothstep(-0.70, 0.55, sh.x + 1.1 * rag.x + 0.9 * fine + 0.4 * dr.x - 0.10);
            let sg = clamp(sh.yzw + 0.55 * rag.yzw, vec3f(-3.0), vec3f(3.0));
            snow_n -= (rot * (sg - upb * dot(sg, upb))) * (0.40 * on * (1.0 - on) * smoothstep(-0.2, 0.5, rag.x) * sheet_w);
            snow_c *= mix(vec3f(1.0), vec3f(0.82, 0.855, 0.90), (1.0 - on) * sheet_w);
            snow_glaze = (1.0 - on) * sheet_w;
        }
    }
    // Close by single crystals catch the sun: each grain has a face of its own, and only the few that face just right flash.
    if (snow_amt > 0.3 && (NEAR_CODE && dist < 14.0)) {
        let gl = lattice(wp, select(select(31, 63, (NEAR_CODE && dist < 7.0)), 127, (NEAR_CODE && dist < 3.5)), 0u, vec3i(0));
        let g1 = noise_corners(gl.c, 0x778u);
        let hv = normalize((G.sun_dir.xyz - normalize(i.rel)) * rot);
        let fc = normalize(vec3f(fract(g1.a.x * 7.31), fract(g1.a.y * 5.17), fract(g1.a.z * 9.73)) * 2.0 - 1.0 + 1e-3);
        snow_c += vec3f(2.2, 2.3, 2.4) * smoothstep(0.9920, 0.9975, dot(fc, hv)) * (1.0 - smoothstep(0.18, 0.42, length(gl.f - 0.5))) * (1.0 - near_step(8.0, 14.0, dist)) * smoothstep(0.3, 0.8, snow_amt);
    }
    m.albedo = mix(m.albedo, snow_c, snow_amt);
    m.roughness = mix(m.roughness, 0.6 - 0.2 * snow_glaze, snow_amt);
    // Glaciers (glacier_field): bluish-white ice, crevassed across its flow where it steepens and at its margins,
    // dark stripes of moraine along it, whiter firn up in its cirques, a dirty snout, and grey outwash gravel below.
    var ice_w = 0.0;
    var crev_n = 0.0;
    if (i.glac.w > 0.5 && i.glac.x > -0.06) {
        let gz = i.glac.y;
        let gf = i.glac.x;
        let gvv = i.glac.z;
        // (ragged edges: two noises, the finer one fading out with distance)
        let near_g = 1.0 - far_step(600.0, 3000.0, dist);
        let en = vnoise3(wp, 3, 7u, 0x9a1u).x + 0.5 * near_g * vnoise3(wp, 5, 5u, 0x9a2u).x;
        let vth = gvv - gf;
        // (on a wall the ice breaks up over ribs and ledges, and only the clefts stay white)
        let wall = lay_slope + 0.10 * en - 0.16 * bed - 0.10 * fray_r;
        ice_w = (1.0 - smoothstep(0.24, 0.34, wall)) * smoothstep(-0.004, 0.004, gf + 0.012 * en) * smoothstep(0.0, 0.05, gz + 0.04 * en) * (1.0 - pool_w) * (1.0 - vsf.x);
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
            let cf = 1.0 - far_step(1500.0, 5000.0, dist);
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
    // Ledges of bedded rock seen from afar: hard beds stand out and soft ones are eaten back, some 25 m and 8 m high and
    // no two alike, coming and going along the face. They catch the light on top and keep a dark line below.
    let shelf_w = max(1.1 * smoothstep(90.0, 300.0, dist) * rock_w * rk_bed * (1.0 - snow_amt) * (1.0 - ice_w) * smoothstep(0.06, 0.20, slope) * (1.0 - vsf.x) - 0.1, 0.0);
    if (shelf_w > 0.0) {
        let along = vec2f(1.7 * moist_n, 3.0 * var1);
        let s1 = vnoise_d(vec2f(bed_y * (1.0 / 13.0) + 1.2 * moist_n, along.x + 0.5 * along.y), 0x721u) * (1.0 - smoothstep(5.0, 12.0, bed_px));
        let s2 = vnoise_d(vec2f(bed_y * (1.0 / 4.5), along.x + along.y), 0x722u) * (1.0 - smoothstep(1.6, 4.0, bed_px));
        // (and the great bands a mountain is built of, some 20 m thick and some 150, that thin out and end along the face)
        let y0 = bed_y + 14.0 * (var2 - 0.5);
        let s0 = vnoise_d(vec2f(y0 * (1.0 / 70.0) + 1.1 * sin(y0 * (1.0 / 130.0)), 0.6 * along.x + 0.4 * along.y), 0x723u);
        // (between them stretches of massive rock with hardly a ledge)
        let few = 0.25 + 0.75 * smoothstep(-0.25, 0.25, s0.x + 0.3 * moist_n);
        let out = shelf_w * (0.26 * s0.y + few * (0.30 * s1.y + 0.24 * s2.y));
        n = normalize(n - (up - geo_n * dot(up, geo_n)) * out);
        m.albedo *= 1.0 + shelf_w * (0.30 * s0.x + few * (0.20 * s1.x + 0.16 * s2.x));
        m.ao *= 1.0 - 0.30 * clamp(out, 0.0, 1.0);
    }
    // Rock faces part along their beds and along joints that stand on them: blocks of a stride, of a room and of a house, each
    // a little turned and of its own tone, a dark crack between, the bed above throwing its shade on the one below. From 20 m
    // off the scan alone was a smear of browns.
    // (high up, frost has shattered the crowns of the ridges: grey, rough stone full of cracks. The bedded scan, laid from the
    // side on a back that is neither wall nor floor, ran over it like the grain of polished wood.)
    let frost = rock_w * (1.0 - snow_amt) * snow_up * (1.0 - near_step(40.0, 70.0, dist)) * (1.0 - smoothstep(0.30, 0.48, slope)) * (1.0 - vsf.x);
    if (frost > 0.03) {
        let fr = ground_layer(G_ROCK, uvf, dxf, dyf, near_w, FAR_SOFT);
        let gr = ground_layer(G_DESERT, uvf * 1.5, dxf * 1.5, dyf * 1.5, near_w, FAR_SOFT);
        let lw = vec3f(0.3, 0.6, 0.1);
        let l = pow(dot(fr.a.rgb, lw) / dot(ground_tone(G_ROCK), lw), 1.3) * mix(1.0, dot(gr.a.rgb, lw) / dot(ground_tone(G_DESERT), lw), 0.6);
        let own = dot(m.albedo, lw);
        let base = mix(vec3f(0.155), vec3f(own), 0.35) * mix(vec3f(1.0), clamp(m.albedo / max(own, 1e-3), vec3f(0.5), vec3f(1.7)), 0.45);
        m.albedo = mix(m.albedo, base * clamp(l, 0.22, 2.2), 0.88 * frost);
        m.roughness = mix(m.roughness, 0.88, frost);
        let fw = fr.w * 1.3 + gr.w * 0.6;
        n = normalize(n + (fw - geo_n * dot(fw, geo_n)) * frost);
    }
    let blk_face = rock_w * (1.0 - snow_amt) * (1.0 - ice_w) * (1.0 - vsf.x) * smoothstep(0.10, 0.26, max(slope, tri_slope)) * near_step(4.0, 16.0, dist);
    if (blk_face > 0.01) {
        let foot = wpos_add(wp, (up * rot) * (-h));
        let across = cross(up, geo_n);
        let climb = up - geo_n * dot(up, geo_n);
        for (var k = 0u; k < 3u; k++) {
            let size = select(select(1.0, 4.0, k == 1u), 16.0, k == 2u);
            let w0 = blk_face * (1.0 - smoothstep(0.07 * size, 0.20 * size, bed_px)) * select(1.0, 0.75, k == 2u);
            if (w0 <= 0.01) { continue; }
            // (they come and go: beside them the face is whole)
            let cov = w0 * smoothstep(-0.30, 0.12, tnoise3(wp, 1, 3u + 2u * k, 0x7e4u + k).x);
            if (cov <= 0.01) { continue; }
            // (edges are chipped, and a joint opens and closes along its way: ruled evenly they were a net thrown over the wall)
            let chip = tnoise3(wp, 5, 2u * k, 0x7e7u);
            let open_ = tnoise3(wp, 1, 2u * k, 0x7e8u);
            var y = (bed_y + size * (0.16 * open_.y + 0.05 * chip.x)) / (0.62 * size);
            y += 0.30 * sin(1.7 * y + 1.3) + 0.15 * sin(4.1 * y);
            let bed_i = floor(y);
            let f = y - bed_i;
            let c = cells3n(wpos_add(foot, chip.yzw * (0.012 * size)), 1, 2u * k, 0x7eau + 7u * (u32(i32(bed_i) + 4096) & 1023u) + k);
            let hair = max(mix(0.008, 0.050, smoothstep(-0.25, 0.45, open_.x + 0.4 * chip.x)), 1.1 * bed_px / size);
            let soft = min(1.0, 0.030 / hair + 0.10) * smoothstep(-0.32, 0.20, open_.x + 0.6 * chip.y);
            let crack = max(1.0 - smoothstep(0.3 * hair, hair, c.d), 0.8 * (1.0 - smoothstep(0.5 * hair, 1.6 * hair, min(f, 1.0 - f))));
            // (how far this bed stands back under the next)
            let back = fract(sin((bed_i + 1.0) * 12.9898) * 43758.547);
            let shade = smoothstep(1.0 - 0.45 * back, 1.0, f) * back;
            m.albedo *= mix(1.0, mix(0.80, 1.22, c.id) * (1.0 - 0.60 * soft * crack) * (1.0 - 0.42 * shade), cov);
            m.ao *= 1.0 - cov * (0.45 * soft * crack + 0.30 * shade);
            n = normalize(n + (across * (0.75 * (fract(c.id * 37.0) - 0.5)) + climb * (0.55 * (fract(c.id * 91.0) - 0.45) - 0.35 * shade)) * cov);
        }
    }
    // (how much this is a brook's cut bank. The scan's grain is drawn out down the slope there, brushed streaks: crumbs stand
    // in for it, below)
    let slip = max(side, min(earth_w, soil_w)) * (1.0 - snow_amt) * (1.0 - near_step(35.0, 80.0, dist)) * (1.0 - drowned);
    let crumb_w = slip * (1.0 - near_step(10.0, 25.0, dist));
    n = normalize(n + rot * leaf_n * (1.0 - snow_amt) + g.w * (1.15 * (1.0 - snow_amt) * (1.0 - 0.7 * drowned) * (1.0 - 0.96 * crumb_w) * (1.0 - 0.94 * leaf_on)) + snow_n * snow_amt);
    n = normalize(n + rot * joint_g * (1.0 - snow_amt));
    if (clod > 0.0) { n = normalize(mix(n, clod_n, 0.85 * clod)); }
    // The steep side of a brook has come down in clods and slips: dark hollows where a piece broke out, dry crowns on what is
    // left. Plain, it was one smooth ramp along the water.
    if (slip > 0.0) {
        // (clods with a crisp rim each: the one that stands out catches the light along its edge and shades the next below it.
        // Soft hollows alone looked brushed on.)
        // (earth is grey brown, darker and greyer still where snow melts into it: the scan's orange, wet, was varnished wood)
        let dull = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
        let even = mix(dull, 0.075 * (1.0 - 0.55 * smoothstep(0.01, 0.20, wet_band)), 0.95 * crumb_w);
        m.albedo = mix(m.albedo, even * mix(vec3f(1.24, 0.98, 0.76), vec3f(0.80, 0.70, 0.60), melt_w), slip * mix(mix(0.60, 0.80, crumb_w), 0.88, melt_w));
        m.roughness = mix(m.roughness, max(m.roughness, 0.80), slip);
        var rough_e = 0.0;
        let aslant = 1.0 - smoothstep(0.35, 0.80, -dot(i.rel, geo_n) / dist);   // 1 where the bank is seen along its side
        var dug = Dug(wp, 0.0, vec3f(0.0), 1.0, vec3f(0.0));
        if (crumb_w > 0.0) {
            // (clods and crumbs with a real depth, met by the line of sight: painted on, a bank was a smooth wall with streaks)
            // (coarse where a piece has just broken off, fine and smooth where rain has washed it)
            rough_e = smoothstep(-0.35, 0.40, tnoise3(wp, 1, 0u, 0x7c2u).x + 0.5 * (var2 - 0.5)) * (1.0 - 0.4 * melt_w);
            let fine_e = 1.0 - near_step(4.0, 9.0, dist);
            dug = earth_dug(wp, (i.rel / dist) * rot, geo_n * rot, G.sun_dir.xyz * rot, rough_e, fine_e, crumb_w);
            let gg = rot * dug.slope;
            n = normalize(n + (gg - geo_n * dot(gg, geo_n)) * 0.85);
            let g2 = tnoise3(dug.at, 53, 0u, 0x7beu);
            m.albedo *= mix(1.0, mix(1.22, 0.50, smoothstep(0.15, 0.95, dug.deep)) * (1.0 + 0.22 * fine_e * (1.0 - 0.7 * aslant) * g2.x), crumb_w);
            // (the grit in it, as far as a pixel can show it)
            let grit_w = crumb_w * (1.0 - 0.7 * aslant) * (1.0 - near_step(2.0, 5.5, dist));
            let g4 = tnoise3(dug.at, 131, 0u, 0x7d5u);
            m.albedo *= 1.0 + 0.22 * grit_w * g4.x;
            let g2l = rot * (g2.yzw * (0.09 * fine_e * crumb_w) + g4.yzw * (0.10 * grit_w));
            n = normalize(n - (g2l - geo_n * dot(g2l, geo_n)));
            // (what has broken off lies on it in clods from a fist to a pea, heaped here and washed away there. Each is a body of
            // its own with an edge: noise alone was felt from ten metres and a sponge close by)
            let heap = smoothstep(-0.18, 0.34, tnoise3(wp, 1, 0u, 0x7d6u).x + 0.55 * tnoise3(wp, 4, 0u, 0x7d7u).x);
            let ray_e = i.rel / dist;
            let px_e = dist * G.screen.w;
            // (and a fourth size, crumbs like peas, where the bank is seen along its side: what stands up looks round from there too)
            for (var k = 0; k < 4; k++) {
                let per = select(select(select(5, 13, k == 1), 31, k == 2), 47, k == 3);
                let cw0 = crumb_w * (1.0 - smoothstep(0.045, select(0.11, 0.20, k == 3), px_e * f32(per))) * select(1.0, aslant, k == 3);
                if (cw0 <= 0.01) { continue; }
                let knob = tnoise3(dug.at, per * 3, 0u, 0x7d8u);
                let cb = ball_on(dug.at, per, 0x7cfu + u32(k), rot, geo_n, ray_e, px_e, select(0.09, 0.20, k == 3), select(0.36, 0.46, k == 3), min(0.03 + 0.72 * heap + select(0.28, 0.75, k >= 2) * aslant, 0.92) * select(1.0, 0.7, k == 0), clamp(2.6 * knob.x, -1.0, 1.0), 0.12);
                let cw = cw0 * cb.on;
                let bold = select(0.0, aslant, k >= 2);
                m.albedo *= (1.0 - mix(0.22, 0.45, bold) * cw0 * cb.shade) * mix(1.0, mix(mix(0.72, 0.60, bold), mix(1.42, 1.75, bold), fract(cb.id * 37.0)) * (0.86 + 0.28 * clamp(dot(cb.n, up), 0.0, 1.0)), cw);
                m.ao *= 1.0 - 0.25 * cw0 * cb.shade;
                // (not black on their far side: light goes round something so small)
                n = normalize(mix(n, normalize(cb.n - rot * knob.yzw * 0.30), mix(select(select(0.52, 0.42, k == 1), 0.28, k >= 2), 0.62, bold) * cw));
            }
            m.ao = mix(m.ao, 1.0 - 0.6 * dug.deep, crumb_w) * mix(1.0, 0.45 + 0.55 * dug.sun, crumb_w);
            m.albedo *= mix(1.0, 0.45 + 0.55 * dug.sun, crumb_w);
        }
        // (grit, hair cracks and small stones come from the photograph of hard earth, laid from straight over the bank and
        // moved with the relief: noise alone was dough. Its own colour stays out.)
        {
            let o = rot * dug.off * (0.4 / tile_far);   // (all of the way it smears down the far side of each lump)
            let hard = ground_layer(G_DESERT, uvf + vec2f(dot(o, g_lu), dot(o, g_lv)), dxf, dyf, near_w, FAR_SOFT);
            // (A bank seen along its side shows the flanks of its clods, not what is drawn on the flat between them: foreshortened,
            // the photograph was a field of thin strokes that all ran one way, as if combed. There the clods stand in for it.)
            let hard_w = 1.0 - 0.55 * crumb_w * aslant;
            let l = dot(hard.a.rgb, vec3f(0.3, 0.6, 0.1)) / dot(ground_tone(G_DESERT), vec3f(0.3, 0.6, 0.1));
            m.albedo *= mix(1.0, clamp(pow(l, 1.25), 0.25, 2.4), slip * hard_w * (1.0 - 0.3 * melt_w));
            n = normalize(n + (hard.w - geo_n * dot(hard.w, geo_n)) * (1.2 * slip * hard_w));
        }
        let c1 = tnoise3(wp, 1, 0u, 0x7b1u);
        let c3 = tnoise3(wp, 7, 0u, 0x7b3u);
        // (further off clods alone, as tones)
        let broken = slip * (1.0 - crumb_w) * smoothstep(-0.35, 0.15, c1.x) * (1.0 - 0.5 * melt_w);
        if (broken > 0.0) {
            let cl = cells3n(wpos_add(wp, c3.yzw * 0.030), 4, 0u, 0x7b4u);
            let r1 = 1.0 - smoothstep(0.03, 0.14, cl.d);
            let o1 = clamp((cl.id - cl.id2) * 3.0, -1.0, 1.0);
            let cg = rot * (cl.dir * (r1 * max(o1, 0.0)));
            n = normalize(n + (cg - geo_n * dot(cg, geo_n)) * (0.34 * broken));
            let dark = r1 * max(-o1, 0.0);
            m.albedo *= mix(1.0, (0.80 + 0.36 * cl.id) * (1.0 - 0.30 * dark), broken);
            m.ao *= 1.0 - 0.5 * broken * dark;
        }
        let fine = 1.0 - near_step(8.0, 20.0, dist);
        m.albedo *= 1.0 + (0.14 + 0.22 * crumb_w) * slip * clamp(c1.x + 0.5 * c3.x, -1.0, 1.0);
        // (cut earth is layered: seams a finger to a hand thick, darker mould and paler loam, one running into the next;
        // stones sit in it)
        let near_e = slip * (1.0 - near_step(18.0, 35.0, dist));
        if (near_e > 0.0) {
            let ly = (h + 0.22 * c1.x + 0.05 * c3.x + 0.16 * tnoise3(wp, 1, 1u, 0x7bcu).x) * 9.0;
            let seam = fract(ly);
            let bed_i = floor(ly);
            let t0 = fract(sin(bed_i * 12.9898) * 43758.547);
            let t1 = fract(sin((bed_i + 1.0) * 12.9898) * 43758.547);
            let tone = mix(t0, t1, smoothstep(0.35, 1.0, seam));
            m.albedo *= mix(vec3f(1.0), mix(vec3f(0.62, 0.58, 0.54), vec3f(1.60, 1.45, 1.20), tone), 0.65 * near_e);
            // (rounded stones of all sizes, half sunk in the earth and dusted with it, together in the seams a flood laid down: pale
            // and evenly spread they looked like coins stuck to the bank)
            let bed_s = smoothstep(0.45, 0.80, fract(t0 * 7.0) + 0.5 * c1.x);
            let look = i.rel / dist;
            let px = dist * G.screen.w;
            for (var k = 0; k < 2; k++) {
                let big = k == 1;
                let b1 = ball_on(dug.at, select(7, 3, big), select(0x7b6u, 0x7bfu, big), rot, geo_n, look, px, select(0.07, 0.09, big), select(0.28, 0.22, big), select(0.14 + 0.50 * bed_s, 0.07 + 0.34 * bed_s, big), clamp(1.6 * c3.x + 1.2 * tnoise3(wp, 19, 0u, 0x7cdu).x, -1.0, 1.0), 0.32 * crumb_w);
                let w = near_e * select(fine, 1.0, big);
                if (w * (b1.on + b1.shade) <= 0.0) { continue; }
                m.albedo *= 1.0 - 0.40 * w * b1.shade;
                m.ao *= 1.0 - 0.45 * w * b1.shade;
                let own = mix(mix(vec3f(0.075, 0.066, 0.058), vec3f(0.19, 0.165, 0.135), fract(b1.id * 37.0)), vec3f(0.15, 0.092, 0.066), step(0.7, fract(b1.id * 53.0))) * (1.0 + 0.35 * tnoise3(wp, 61, 0u, 0x7ceu).x) * mix(1.0, 0.55, smoothstep(0.01, 0.20, wet_band));
                // (earth sticks to it, most of it below)
                let dusty = clamp(0.35 - 0.5 * dot(b1.n - geo_n, up) + 0.5 * tnoise3(wp, 31, 0u, 0x7c9u).x + 0.9 * (1.0 - smoothstep(0.05, 0.50, dot(b1.n, geo_n))), 0.0, 0.95);
                m.albedo = mix(m.albedo, mix(own, m.albedo, dusty), w * b1.on);
                n = normalize(mix(n, b1.n, 0.72 * w * b1.on));
                m.ao = mix(m.ao, max(m.ao, 0.85), w * b1.on);
            }
        }
    }
    // A brook's sand close by: grains of all colours, low ripples the last high water left, grit and a few small stones half
    // sunk in it. The scan alone was as smooth as a sheet of cardboard beside the sharp earth.
    let sandy_n = sand_on * (1.0 - snow_amt) * (1.0 - drowned) * (1.0 - slip) * (1.0 - near_step(9.0, 18.0, dist));
    if (sandy_n > 0.01) {
        let px_s = dist * G.screen.w;
        let s1 = tnoise3(wp, 5, 0u, 0x7e9u);
        let s2 = tnoise3(wp, 17, 0u, 0x7eau);
        let s3 = tnoise3(wp, 61, 0u, 0x7ebu) * (1.0 - smoothstep(0.006, 0.016, px_s));
        let s4 = tnoise3(wp, 151, 0u, 0x7ecu) * (1.0 - smoothstep(0.0025, 0.007, px_s));
        let sg = rot * (s1.yzw * 0.13 + s2.yzw * 0.05 + s3.yzw * 0.04 + s4.yzw * 0.06);
        n = normalize(n - (sg - geo_n * dot(sg, geo_n)) * sandy_n);
        // (dark grains gather in the hollows)
        m.albedo *= 1.0 + sandy_n * clamp(0.24 * s1.x + 0.08 * s2.x + 0.10 * s3.x + 0.22 * s4.x, -0.5, 0.5);
        for (var k = 0; k < 2; k++) {
            let per = select(9, 27, k == 1);
            let w0 = sandy_n * (1.0 - smoothstep(0.045, 0.11, px_s * f32(per)));
            if (w0 <= 0.01) { continue; }
            let bl = ball_on(wp, per, 0x7edu + u32(k), rot, geo_n, i.rel / dist, px_s, 0.09, 0.32, 0.12 + 0.55 * smoothstep(-0.2, 0.3, s1.x), clamp(1.6 * s2.x, -1.0, 1.0), 0.20);
            m.albedo *= 1.0 - 0.35 * w0 * bl.shade;
            m.ao *= 1.0 - 0.35 * w0 * bl.shade;
            let own = mix(vec3f(0.11, 0.095, 0.08), vec3f(0.36, 0.31, 0.25), fract(bl.id * 37.0));
            m.albedo = mix(m.albedo, own, w0 * bl.on);
            n = normalize(mix(n, bl.n, 0.65 * w0 * bl.on));
        }
    }
    // (roots hang out of the edge under the turf)
    if (hang > 0.0 && (NEAR_CODE && dist < 14.0)) {
        let rp = wpos_add(wp, (up * rot) * (-0.80 * h));
        let r1 = tnoise3(rp, 9, 0u, 0x7d9u).x + 0.25 * tnoise3(wp, 13, 0u, 0x7dau).x;
        let thin = 0.020 + 1.2 * dist * G.screen.w * 9.0;
        let root = (1.0 - smoothstep(0.4 * thin, thin, abs(r1))) * smoothstep(0.0, 0.25, tnoise3(wp, 2, 0u, 0x7dbu).x + 0.1) * hang * (1.0 - snow_amt) * (1.0 - near_step(7.0, 14.0, dist));
        m.albedo = mix(m.albedo, vec3f(0.17, 0.125, 0.085), 0.8 * root);
    }
    if (sod + hang > 0.0) {
        let bare = 1.0 - snow_amt;
        m.albedo *= mix(vec3f(1.0), vec3f(0.62, 0.60, 0.56), 0.8 * sod * bare) * (1.0 - 0.60 * hang * bare);
        m.ao *= 1.0 - 0.55 * hang * bare;
    }
    m.ao *= 1.0 - 0.2 * max(bed, 0.0);
    if (lump_fade > 0.0) {
        let dg = rot * lump_g;
        // moss swells into cushions over the lumps it grows on
        n = normalize(n - (dg - up * dot(dg, up)) * (lump_fade * (1.0 + 1.6 * moss_m)));
    }
    // (and close by into cushions a hand wide with dark clefts between: flat, a patch of moss was green paint)
    let cush_w = moss_w * forest * (1.0 - near_step(20.0, 40.0, dist)) * (1.0 - snow_amt) * (1.0 - leaf_on);
    if (cush_w > 0.01) {
        let k1 = tnoise3(wp, 4, 0u, 0x7e1u);
        let k2 = tnoise3(wp, 13, 0u, 0x7e2u);
        let kg = rot * (k1.yzw * sign(k1.x) + 0.6 * k2.yzw * sign(k2.x));
        n = normalize(n - (kg - up * dot(kg, up)) * (0.55 * cush_w));
        let cleft = 1.0 - smoothstep(0.0, 0.16, abs(k1.x) + 0.35 * abs(k2.x));
        m.albedo *= mix(1.0, (0.78 + 0.75 * min(abs(k1.x) + 0.5 * abs(k2.x), 0.6)) * (1.0 - 0.45 * cleft), cush_w);
        m.ao *= 1.0 - 0.45 * cleft * cush_w;
    }
    // hummocks and swells of open ground (crowns hide them under forest, rock has its beds)
    // (a sand sea is smooth between its dunes: wind levels what frost and roots heave up elsewhere)
    if (mid > 0.0) {
        let dg = rot * fray_g;
        n = normalize(n - (dg - up * dot(dg, up)) * (mix(0.35 + 0.5 * min(2.0 * rill_w, 1.0), 1.0, max(rock_w, 0.8 * peb_w)) * (1.0 - forest) * (1.0 - 0.6 * snow_amt) * (1.0 - 0.8 * bs.b.w)));
    }
    let meso_w = meso_fade * (1.0 - rock_w) * (1.0 - 0.75 * forest) * (1.0 - snow_amt * 0.5) * (1.0 - 0.85 * bs.b.w);
    if (meso_w > 0.0) {
        let dg = rot * meso_g;
        n = normalize(n - (dg - up * dot(dg, up)) * meso_w);
        // hollows are ranker and see less sky, crowns are drier and paler
        m.albedo *= 1.0 + meso_w * (0.15 * smoothstep(-0.1, 0.7, meso_v) - 0.22 * smoothstep(-0.1, 0.7, -meso_v));
    }
    // Tussocks, stones and bare ground between them, 1 m and 3 m across: past the reach of the scans a slope is a cover of
    // small dark and light things, not of soft colour.
    let spk_w = smoothstep(70.0, 200.0, dist) * (1.0 - smoothstep(0.7, 2.0, dist * G.screen.w)) * smoothstep(0.01, 0.05, slope) * (1.0 - forest) * (1.0 - tended.y) * (1.0 - sand_w) * (1.0 - snow_amt)
        * (1.0 - 0.9 * rock_w * smoothstep(0.18, 0.34, max(slope, tri_slope)));   // (nothing of that stands on a wall)
    if (spk_w > 0.0) {
        let s3 = tnoise3(wp, 3, 3u, 0x729u);
        let s1 = tnoise3(wp, 1, 0u, 0x72au);
        let near1 = 1.0 - smoothstep(0.25, 0.6, dist * G.screen.w);
        let sp = s3.x * 0.8 + s1.x * 0.7 * near1;
        m.albedo *= 1.0 + spk_w * (0.22 * smoothstep(0.05, 0.45, sp) - 0.42 * smoothstep(0.05, 0.40, -sp));
        n = normalize(n - (rot * (s3.yzw * 0.16 + s1.yzw * (0.10 * near1))) * spk_w);
    }
    // Boulders and single shrubs on open slopes, past the reach of the real ones and for as long as a pixel can show one:
    // each stands up out of the ground, lit on its sunny side, with its shadow beside it.
    let dot_w = smoothstep(0.015, 0.05, slope) * (1.0 - smoothstep(0.30, 0.42, slope)) * (1.0 - forest) * (1.0 - tended.y) * (1.0 - sand_w) * (1.0 - bs.b.w) * (1.0 - 0.8 * snow_amt) * select(0.0, 1.0, dist > 260.0);
    // (thickets down the gullies, where the water is; few and small on the ribs)
    let thick = smoothstep(0.25, 0.75, patch_n * 0.55 + var1 * 0.35 + 0.6 * bed);
    // (nothing to look for where none grow)
    if (dot_w * thick > 0.0) {
        // (what stands up is not drawn out as the ground is at a low angle: a pixel seen square on)
        let fpd = dist * G.screen.w;
        let crumb = tnoise3(wp, 1, 1u, 0x726u).x + 0.6 * tnoise3(wp, 1, 0u, 0x727u).x * (1.0 - smoothstep(0.5, 1.0, fpd)) + 0.8 * tnoise3(wp, 1, 3u, 0x728u).x * smoothstep(0.8, 2.0, fpd);
        // (8 m apart, and from further off clumps and outcrops 32 m apart)
        for (var k = 0; k < 2; k++) {
            let w = dot_w * select(smoothstep(260.0, 480.0, dist) * (1.0 - smoothstep(1.6, 3.6, fpd)), far_step(400.0, 900.0, dist) * (1.0 - smoothstep(6.0, 14.0, fpd)), k == 1);
            if (w <= 0.0) { continue; }
            let c = strewn(wp, 1, select(3u, 5u, k == 1), 0x724u + u32(k));
            let v = rot * c.xyz;
            // (a third of the places stay empty, and few are large: even spacing and one size look like a print)
            let size = fract(c.w * 7.0);
            let r = (0.05 + 0.29 * size * size * size) * (0.5 + 0.5 * thick) * step(1.0 - 0.85 * thick, fract(c.w * 13.0)) + 0.001;
            // a ball resting on the ground, as the line of sight passes it: it stands up at a low angle too
            let q = v - geo_n * dot(v, geo_n) + geo_n * (r * 0.6);
            let ray = i.rel / dist;
            let miss = q - ray * dot(q, ray);
            // (a ragged crown, not a disc)
            let ragged = length(miss) + r * 0.55 * crumb;
            let on = w * (1.0 - smoothstep(r * 0.65, r * 1.15, ragged)) * step(dot(q, ray), r);
            // its shadow lies on the ground, longer when the sun is low
            let sq = q - G.sun_dir.xyz * dot(q, G.sun_dir.xyz);
            let shade = w * (1.0 - on) * (1.0 - smoothstep(r * 0.6, r * 1.4, length(sq) + r * 0.4 * crumb)) * step(0.0, dot(q, G.sun_dir.xyz)) * smoothstep(0.02, 0.15, dot(G.sun_dir.xyz, up));
            let shrub = step(0.25 + 0.45 * rock_w, fract(c.w * 3.0));
            let tone = mix(ground_tone(rk_l) * rk_tint, mix(vec3f(0.030, 0.040, 0.018), bs.a.rgb * 0.2, 0.3), shrub) * (0.75 + 0.5 * c.w);
            let ball = normalize(-miss - ray * sqrt(max(r * r - dot(miss, miss), 0.0)) + geo_n * (0.2 * r));
            m.albedo = mix(m.albedo, tone, on * 0.95) * (1.0 - 0.65 * shade);
            n = normalize(mix(n, ball, on * 0.8));
        }
    }
    // gullies and ribs of far hillsides: lit and shaded walls, a darker bed
    if (gul_w > 0.0) {
        n = normalize(n - (rot * gul_g) * (0.50 * gul_w * (1.0 - 0.5 * snow_amt)));
        m.albedo *= 1.0 + gul_w * (0.12 * smoothstep(0.0, 0.8, gv) - 0.36 * smoothstep(0.1, 0.9, -gv)) * (1.0 - snow_amt);
    }
    // A mountain's rock from a few hundred metres on: thick beds and single dark or pale ones, tilted and wandering, and
    // whole faces a shade apart. The grain of the rock is one even pattern from there.
    let wall_far = smoothstep(250.0, 1200.0, dist) * rock_w * (1.0 - snow_amt) * (1.0 - i.mesa.w) * (1.0 - ice_w) * (1.0 - vsf.x);
    if (wall_far > 0.0) {
        let w8 = tnoise3(wp, 1, 8u, 0x72bu).x;
        let w6 = tnoise3(wp, 1, 6u, 0x72cu).x;
        let bt = h + 55.0 * w8 + 9.0 * w6;
        let beds = 0.62 * (bed_tone(bt * (1.0 / 46.0), 67u) - 0.5) + 0.34 * (bed_tone(bt * (1.0 / 13.0), 68u) - 0.5);
        m.albedo *= 1.0 + wall_far * (beds * (0.35 + 0.65 * rk_bed) + 0.20 * clamp(w8 + 0.7 * w6, -1.0, 1.0));
    }
    // canyon country from far off: the floors lie in the shade of their walls, the walls are darker than the
    // tableland and banded bed by bed
    if (i.mesa.w > 0.0) {
        let cf = smoothstep(150.0, 1500.0, dist) * (1.0 - snow_amt);
        m.albedo *= 1.0 - cf * (0.30 * smoothstep(0.2, 1.0, i.mesa.w) + 0.12 * i.mesa.z);
        m.albedo *= 1.0 + i.mesa.z * smoothstep(60.0, 400.0, dist) * (1.0 - snow_amt) * 0.36 * (bed_tone(h * (1.0 / 11.0) + 1.3 * sin(h * 0.037) + 1.5 * var1, 66u) - 0.5);
    }
    // open ground beyond the blades: sunlit tuft tops and the dark thatch between them
    let sward_far = blade_w * (1.0 - forest) * (1.0 - rock_w) * (1.0 - snow_amt) * (1.0 - sand_w) * (1.0 - peb_w) * (1.0 - soil_w) * (1.0 - bare_w);
    if (sward_far > 0.0) {
        let dg = rot * sward_g;
        n = normalize(n - (dg - up * dot(dg, up)) * sward_far);
        let tv = clamp(sward * 0.75 + tuss * 0.6, -1.0, 1.0);
        m.albedo *= mix(vec3f(1.0), mix(vec3f(0.62, 0.70, 0.62), vec3f(1.30, 1.24, 1.02), tv * 0.5 + 0.5), sward_far * 0.85);
        // (from some way off one sees a meadow's stalks and seed heads over its leaves: however rank and green the grass of
        // a wet place is, as a whole it is olive)
        let rank_g = 0.70 * sward_far * smoothstep(1.12, 1.60, m.albedo.g / max(m.albedo.r, 1e-3)) * near_step(25.0, 110.0, dist);
        m.albedo = mix(m.albedo, dot(m.albedo, vec3f(0.3, 0.6, 0.1)) * vec3f(1.10, 1.03, 0.58), rank_g);
        // From the air: a mosaic of tall and short grass with clear edges, and tussocks, rushes and knee-high shrubs dotted
        // over it. A meadow with nothing between the tufts and the hummocks is green paint from 100 m up. (At most
        // three noise lookups and one of the texture.)
        let aw = sward_far * smoothstep(mix(24.0, 18.0, tended.y), mix(70.0, 55.0, tended.y), dist);
        if (aw > 0.01) {
            let mo = meadow_mosaic(wp, fpm, aw, meso_v + (patch_n - 0.5) * 0.9 + (var2 - 0.5) * 0.5, tended.y, G.sun_dir.xyz * rot);
            m.albedo *= mo.tint;
            let mg = rot * mo.slope;
            n = normalize(n - (mg - up * dot(mg, up)));
        }
    }
    // Bare earth and level rock from some strides off: grit, crumbs and small stones, pale and dark, for as long as a pixel holds
    // them. (The scan has faded there, and what was left was smooth as clay.)
    // (not on the bed of standing water, which lies under silt: it speckled the whole pool)
    let gritty = (1.0 - g_puddle) * select(1.0, smoothstep(wl - 0.02, wl + 0.16, h), wet_world) * max(rock_w * (1.0 - smoothstep(0.06, 0.15, slope)), max(max(bare_w, soil_w), 0.35 * sand_w)) * (1.0 - 0.65 * sand_w) * (1.0 - snow_amt) * (1.0 - forest) * near_step(10.0, 28.0, dist) * (1.0 - smoothstep(0.12, 0.30, fpm)) * (1.0 - smoothstep(0.4, 0.7, bs.b.w));
    if (gritty > 0.01) {
        let a = tnoise3(wp, 3, 0u, 0x871u);
        let b = tnoise3(wp, 9, 0u, 0x872u);
        let fine_g = 1.0 - smoothstep(0.07, 0.18, fpm);
        let stone = smoothstep(0.34, 0.46, b.x + 0.25 * a.x + 0.25 * (var2 - 0.5)) * fine_g;
        m.albedo *= 1.0 + gritty * (0.20 * a.x + 0.20 * b.x * fine_g + 0.24 * stone - 0.14 * smoothstep(0.25, 0.50, -b.x - 0.3 * a.x) * fine_g);
        let gg = rot * (a.yzw * 0.12 + b.yzw * (0.10 * fine_g));
        n = normalize(n - (gg - up * dot(gg, up)) * gritty);
    }
    // edges of moss cushions and stones: the step up from the floor catches light and shade
    // (under running water silt fills the corner between a stone and what it lies on: shaded, the edge of every patch was an
    // outline cut with scissors)
    proud *= 1.0 - 0.95 * drowned;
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
    var lava_dip = 0.0;
    var lava_w = 0.0;
    if (bio && i.clim.z > 0.30) {
        lava_w = smoothstep(0.30, 0.38, i.clim.z) * (1.0 - vsf.x) * (1.0 - snow_amt) * (1.0 - tended.x) * (1.0 - smoothstep(0.30, 0.60, slope)) * (1.0 - sand_w);
        if (wet_world) { lava_w *= smoothstep(wl - 1.5, wl - 0.2, h); }
        if (lava_w > 0.0) {
            let lv = lava_ground(wp, fpm, 1.0 - smoothstep(0.345, 0.40, i.clim.z), up * rot);
            var lg = rot * lv.g;
            var grain = 1.0;
            if (near_w > 0.0) {
                // (close by its skin is that of the photographed stone: light and dark and relief, not its colour)
                let sc = ground_layer(G_DESERT, uv_top, dxf, dyf, near_w, FAR_SOFT);
                let k = vec3f(0.3, 0.6, 0.1);
                grain = mix(1.0, clamp(pow(dot(sc.a.rgb, k) / dot(ground_tone(G_DESERT), k), 1.1), 0.5, 1.6), near_w * mix(0.45, 1.0, lv.raw));
                lg -= sc.w * (near_w * mix(0.25, 0.6, lv.raw));
            }
            lg -= up * dot(lg, up);
            n = normalize(mix(n, normalize(geo_n - lg), lava_w));
            m.albedo = mix(m.albedo, lv.alb * (grain * (1.0 - 0.35 * wet_all)), lava_w);
            m.roughness = mix(m.roughness, lv.rough, lava_w * (1.0 - wet_band));
            lava_dip = lv.shut * lava_w;
        }
    }
    // a pool is level and smooth whatever lies under it
    if (pool_w > 0.0) { n = normalize(mix(n, up, pool_w)); }
    // (and while it rains, rings spread on them from the drops)
    if (puddle_w > 0.0 && G.wet.z > 0.005 && (NEAR_CODE && dist < 25.0)) { n = normalize(n + rain_rings_fine(wp, rot, up, G.wet.z) * (puddle_w * (1.0 - near_step(8.0, 25.0, dist)))); }
    // (vegetation) A delta's wet mud from a few hundred metres off: its fine relief is far below a pixel there, and with
    // the wet sheen each bump caught the sun, a glitter of white specks over the whole fan. The fine normal gives way to
    // the ground's own and the sheen spreads.
    if (i.de.x > 0.0) {
        let fd = i.de.x * smoothstep(60.0, 400.0, dist);
        n = normalize(mix(n, geo_n, 0.7 * fd));
        m.roughness = mix(m.roughness, max(m.roughness, 0.6), fd);
    }
    // (light agent) Wet shingle from a dozen metres off is the same case: every stone is smaller than a pixel and mirrored
    // another piece of the sky, a fine bluish grain like that of a dark photograph.
    if (soaked > 0.0 || wet_band > 0.0) {
        let fs = max(soaked, wet_band) * near_step(8.0, 35.0, dist);
        n = normalize(mix(n, geo_n, 0.80 * fs));
        m.roughness = mix(m.roughness, max(m.roughness, 0.24), fs);
    }
    // ice is smooth but for its crevasses (no rock or soil texture under it)
    if (ice_w > 0.0) { n = normalize(mix(n, geo_n, ice_w * 0.85)); }
    // (What is seen faces the eye. On a bank seen along its side the rims of stones turned the ground away from it, and such
    // spots, lit from nowhere, were black slits along the water.)
    if (close > 0.0) {
        let seen = dot(n, rv);
        let least = min(0.22, 0.7 * max(rvn, 0.0));
        if (seen < least) { n = normalize(n + rv * ((least - seen) * close)); }
    }
    m.normal = n;
    // snow and standing water fill the relief
    m.sun = mix(1.0, relief_sun, (1.0 - snow_amt) * (1.0 - pool_w));
    m.sun = mix(m.sun, 1.0, ice_w);
    // (at noon the slopes of drifts are all lit alike: what shows them is that their hollows see less light)
    m.sun = mix(m.sun, 1.0, lava_w);
    let dips = max(max(snow_dip, lava_dip), pave_shut * (1.0 - snow_amt));
    m.sun *= 1.0 - dips;
    m.ao *= 1.0 - dips;
    // A low sun does not reach the soil of a meadow: it shone gold between blades that stood in the shade themselves.
    // (near by, where the blades are drawn; further off this ground stands for their tops)
    if ((NEAR_CODE && dist < 30.0) && G.sun_dir.y < 0.6 && G.misc.y > 20.0 && m.sun > 0.02 && dot(n, G.sun_dir.xyz) > 0.0) {
        let stands = select(1.0, smoothstep(0.15, 0.6, bs.a.w) * bs.c.w, bio) * (1.0 - forest) * (1.0 - tended.y) * (1.0 - snow_amt) * (1.0 - pool_w) * (1.0 - smoothstep(0.13, 0.23, slope));
        if (stands > 0.05) { m.sun *= mix(sward_sun(0.38 * stands), 1.0, near_step(14.0, 30.0, dist)); }
    }
    // Overhanging beds of a sandstone wall: the soft rock under a thick bed is eaten back, and the bed's lip throws a
    // shade on it as deep as the sun stands high.
    let lip_w = rock_w * rk_k.z * smoothstep(0.24, 0.42, max(slope, tri_slope)) * smoothstep(60.0, 180.0, dist) * (1.0 - snow_amt) * (1.0 - ice_w) * (1.0 - vsf.x);
    if (lip_w > 0.01) {
        let lip = overhang(wp, wpos_add(wp, (up * rot) * -h), bed_y, var1, bed_px, geo_n, up, cross(geo_n, up) * rot);
        m.sun *= 1.0 - 0.92 * lip.x * lip_w;
        m.ao *= 1.0 - 0.60 * lip.y * lip_w;
        m.albedo *= 1.0 + 0.16 * lip.z * lip_w;
    }

    // Distant canopy: single crowns (6.4 m cells) in groups (25.6 m cells), each a dome lit on the sun's side with a
    // dark, shadowed gap round it, of mixed sizes and tones. Each level is drawn while its cells cover a few pixels and
    // fades to its own mean as they shrink below a pixel, so the wood keeps its tone from 4 km out to orbit.
    m.canopy = 0.0;
    // (the pixel's footprint on the ground, the mean of its width and its length, which a grazing view stretches: a
    // little aliasing along the view rather than no crowns at all; taken outside the branch, where derivatives work)
    let pix = sqrt(length(dpdx(i.rel)) * length(dpdy(i.rel)));
    if (FAR_CODE && i.canopy > 0.001) {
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
        let gap = smoothstep(0.50, 0.80, -stn + mac_c * 0.5) * far_w * (1.0 - 0.7 * far_step(1500.0, 4500.0, dist));
        // from one valley to the next the wood changes: paler and yellower where birch and aspen
        // stand, darker and bluer where the soil is deep (the same drifts as the open ground)
        leaf *= (1.0 + far_w * (0.26 * mac2 - 0.16 * mac_c)) * mix(vec3f(1.0), mix(vec3f(0.84, 0.95, 1.06), vec3f(1.20, 1.08, 0.80), smoothstep(-0.8, 0.8, mac2 * 1.4 - mac_c * 0.6)), far_w * 0.5) * (1.0 + 0.14 * stn);
        m.canopy = clamp(i.canopy * 1.4, 0.0, 1.0) * (1.0 - wall_bare);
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
    if (G.misc.w > 0.0) { return depth > 0.0 && (!NEAR_CODE || dist > 130.0); }
    // (far off the meshes of water and bed are coarse, and along a coast the bed can lie bare between them)
    if (depth < 10.0 || (FAR_CODE && dist > 8000.0)) { return false; }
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
    if (!LOWPOLY_CODE && FAR_CODE && dist > 12000.0 && hs > 0.0 && hs < min(cs.x * dist * (1.0 / 300.0), 20.0) && cs.x > 0.002 && (body_flags(i.body) & 1u) != 0u && i.wl <= body_sea(i.body) + 0.01) {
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
    // (on a far slope that lies turned from the sun its bumps lie in its shade too: they caught the light one by one,
    // yellow flecks strewn over a dark hillside at sunset)
    s.sun_occ = mat.sun * mix(1.0, smoothstep(-0.03, 0.06, dot(normalize(i.normal), G.sun_dir.xyz)), smoothstep(40.0, 140.0, dist) * (1.0 - is_canopy));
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
    // (terrain_material has laid the fallen snow on the ground already; the crowns of a far wood have theirs from lit)
    if (!LOWPOLY_CODE) { g_snow_hold = is_canopy; }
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
