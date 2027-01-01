// Lakes, rivers and oceans: the planet's sea-level sphere, drawn with the same
// cube-sphere quadtree nodes as the terrain (only nodes that dip below sea
// level). Water depth comes from the terrain recipe at each vertex.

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

struct VOut {
    @invariant @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) up: vec3f,
    @location(2) depth: f32,
    @location(3) @interpolate(flat) body: u32,
    @location(5) warm: f32,     // 0 cool seas .. 1 tropical seas (by latitude on planets with climates): clear and turquoise over shallows
    @location(4) flow: vec3f,   // rivers: which way the water runs (body space), length 0..1; zero on lakes and seas
    @location(9) reach: f32,    // 1 on a shore that lies open to deep water, 0 on a wide shelf where no wave has the depth to break
    @location(7) tarn: f32,     // 1 on a cirque lake (water far above the sea): dark, teal-blue glacial water
    @location(8) silt: vec4f,   // a river's silt off its delta: how much (g_plume in planet.wgsl), where along the coast (m) and how far out (g_plume_c), and how much of a fan this is (g_delta)
    @location(6) wave: vec4f,   // x the depth of the still water, y how far the swell and the surf lift it here (m),
                                // z how much of a waterfall's drop this is, w how much of the plunge pool below one
};

// The swell and the surf: the sea's surface moves (twin of src/swell.rs, which the player, the camera under
// water and floating bodies read). Four long-crested waves, plane waves through the body, each running at its
// deep-water speed (the phases come in G.swell); they grow with the wind and need deep water, so open sea has
// the long swell and shallow, sheltered water only the short chop. On the shores breakers run in along the
// lines of equal depth, and the swash runs up the beach and back.
const SWELL_DIR = array<f32, 12>(0.6, 0.48, 0.64, -0.70, 0.10, 0.707, 0.27, -0.66, -0.70, -0.57, -0.58, 0.58);
const SWELL_LEN = array<f32, 4>(71.0, 43.0, 29.0, 17.0);
const SWELL_AMP = array<f32, 4>(0.26, 0.16, 0.10, 0.055);
const SURF_TIMING = vec2f(7.5, 1.1);
// how far from the camera the surface moves (beyond it the waves are in the normals only)
const SWELL_FAR: f32 = 250.0;
// The whitecaps and the waterfalls' white water: off in the lean water pipeline (see TRIB_CODE in planet.wgsl),
// drawn where the wind is below the whitecaps' and no waterfall can reach the node.
override WATER_FX: bool = true;

// Cycles of a plane wave of length `len` running along `d` at a place (body space), 0..1. (Each axis on its
// own: the place's whole metres are hundreds of kilometres, too many for single precision in one sum.)
fn plane_cycles(wp: WPos, d: vec3f, len: f32) -> f32 {
    let c = fract(d.x * f32(wp.i.x) / len) + fract(d.y * f32(wp.i.y) / len) + fract(d.z * f32(wp.i.z) / len);
    return fract(c + dot(d, wp.f) / len);
}

fn swell_amp(j: u32, len: f32, amp: f32, d: vec3f, up: vec3f, depth: f32, wind: f32) -> f32 {
    let du = dot(d, up);
    let tang = sqrt(max(1.0 - du * du, 0.0));
    let w = clamp(wind, 0.0, 4.0);
    return amp * pow(w, 1.4 - 0.15 * f32(j)) * smoothstep(0.3, 0.3 + len * 0.35, depth) * smoothstep(0.3, 0.7, tang);
}

// The swell at a place: x its height, yzw its slope (body space, along the surface). `up` body space,
// `depth` of the still water, `cell`: the mesh's spacing here (each wave fades out before the mesh is too
// coarse to hold it; 0 for none).
fn swell_at(wp: WPos, up: vec3f, depth: f32, cell: f32) -> vec4f {
    var dirs = SWELL_DIR;
    var lens = SWELL_LEN;
    var amps = SWELL_AMP;
    var r = vec4f(0.0);
    for (var j = 0u; j < 4u; j++) {
        let d = vec3f(dirs[j * 3u], dirs[j * 3u + 1u], dirs[j * 3u + 2u]);
        let len = lens[j];
        let a = swell_amp(j, len, amps[j], d, up, depth, G.swell2.y) * (1.0 - smoothstep(0.18 * len, 0.35 * len, cell));
        if (a > 0.0) {
            let ph = fract(plane_cycles(wp, d, len) - G.swell[j]) * 6.2831853;
            // (sharper crests than troughs)
            r.x += a * (sin(ph) - 0.25 * cos(2.0 * ph));
            r = vec4f(r.x, r.yzw + d * (a * 6.2831853 / len * (cos(ph) + 0.5 * sin(2.0 * ph))));
        }
    }
    return vec4f(r.x, r.yzw - up * dot(r.yzw, up));
}

// A shore's own offset in the breakers' timing, so that they do not all come in at once along it.
fn surf_along(wp: WPos) -> f32 {
    return 0.15 * sin(plane_cycles(wp, vec3f(0.48, 0.6, -0.64), 37.0) * 6.2831853) + 0.10 * sin(plane_cycles(wp, vec3f(-0.8, 0.36, 0.48), 23.0) * 6.2831853);
}

// Where the breakers are at a place, 0..1 (1 on a crest).
fn surf_crest(depth: f32, along: f32) -> f32 {
    let u = fract(depth / SURF_TIMING.y + G.swell2.x + along);
    return pow(0.5 + 0.5 * cos(6.2831853 * u), 6.0);
}

// (`cell`: the mesh's spacing here; where it is too coarse for a crest the breakers stay low, or they came out as tents.)
// How far the surf lifts the water: breakers in the last few metres of depth, then the swash up the beach.
fn surf_lift(depth: f32, along: f32, cell: f32, reach: f32) -> f32 {
    let w = clamp(G.swell2.y, 0.0, 3.0);
    // (half a metre by an ordinary breeze: lower, a breaker showed the beach no face and lay on the water like paper)
    let breaker = mix(0.48, 0.18, smoothstep(0.9, 2.2, cell)) * min(w, 1.0 + 0.5 * max(w - 1.0, 0.0)) * surf_crest(depth, along) * smoothstep(0.15, 0.9, depth) * (1.0 - smoothstep(2.0, 4.0, depth));
    let v = fract(G.swell2.x + along + 0.05);
    let sw = smoothstep(0.0, 0.15, v) * (1.0 - smoothstep(0.15, 0.95, v));
    // (`reach`, WBed: a sheltered shallow bay has no breakers and only laps at its edge)
    return breaker * reach + mix(0.35, 1.0, reach) * 0.30 * w * sw * (1.0 - smoothstep(0.0, 1.0, depth)) * smoothstep(-0.5, -0.05, depth);
}

// with_bed: the colour pass wants the depth of the water everywhere. The depth pre-pass (vs_depth) does
// not, and so reads no terrain at all on nodes without a river: that is most of the water's cost.
// What a vertex of the water reads of the ground under it: the dear part of the water's vertex shader (the whole
// stack of the planet's layers per vertex, in both of the water's passes). The renderer keeps it per node between
// frames, as it does the ground's vertices (terrain.wgsl, "the ground cache"): `wc_bake` fills a node's place and
// `vs_cached` / `vs_depth_cached` draw from it; the swell and the surf, which move, are worked out every frame.
struct WBed {
    g: vec2f,       // the vertex's place on the node's grid, after the morph and the edge overlap
    k: f32,         // the morph
    bed: f32,
    wl: f32,
    bar: f32,       // how high the lowest ridge stands that a wave must cross to come here (the bed itself on an open beach)
    reach: f32,     // whether deep water lies near: only there do waves come in to break
    flow: vec3f,
    fall: vec2f,
    silt: vec4f,
}

fn water_bed(node: Node, vid: u32, with_bed: bool) -> WBed {
    let b = (node.info >> 4u) & 7u;
    g_river_off = (node.info & 0x4000u) != 0u;
    g_delta_off = (node.info & 0x10000u) != 0u;
    g_trib_off = (node.info & 8u) != 0u;
    g_mtn_off = (node.info & 0x2000u) != 0u;
    let rot = body_rot(b);
    let sea = body_sea(b);
    var g = vec2f(f32(vid % 33u), f32(vid / 33u));
    var gp = node_grid(node, g);
    let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * sea));
    let k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
    if (k > 0.0) {
        g = g - fract(g * 0.5) * 2.0 * k;
        gp = node_grid(node, g);
    }
    // Border vertices reach a little into the neighbouring node (as the terrain's do): neighbours
    // compute the shared edge from different origins and rounding would leave hairline gaps with
    // the lake bed showing through. The depth pre-pass (fs_depth, then colour at depth-equal)
    // makes sure the overlap is still blended only once.
    let g0 = vec2f(f32(vid % 33u), f32(vid / 33u));
    let edge = step(vec2f(31.5), g0) - step(g0, vec2f(0.5));
    if (edge.x != 0.0 || edge.y != 0.0) { g += edge * 0.04; gp = node_grid(node, g); }
    // The bed first: it also finds the water level here (g_wl: the sea, or a river running above it)
    // and which way a river runs (g_rflow).
    // (Only nodes a river crosses ask for that, bit 15 of info: elsewhere the level is the sea's and
    // the depth pre-pass, which needs no bed, stays as cheap as it was.)
    // (the tributaries are worked out only near the camera, as the terrain does: see trib_near)
    g_tribd = length(node.center_rel + rot * gp.off);
    g_geo_wide = geo_wide(node.center_rel + rot * gp.off);
    var w: WBed;
    w.g = g;
    w.k = k;
    w.bed = 0.0;
    w.bar = -1e6;
    w.reach = 1.0;
    w.wl = sea;
    w.flow = vec3f(0.0);
    // (the colour pass wants a delta's plume, which reaches further out than its fan)
    g_plume_on = with_bed;
    w.fall = vec2f(0.0);
    w.silt = vec4f(g_plume, g_plume_c, g_delta);
    let river = (node.info & 0x8000u) != 0u;
    if (river || with_bed || dist0 < SWELL_FAR) {
        g_flow_on = river;
        // The first look is the vertex's own. In the shallows eight more, 60 m out all round, find the deepest water near: a
        // bay a metre or two deep all over has no breakers, whose foam lay on it in flat patches. On the strip of sand that
        // the waves run up, 24 more: out to 9 m in eight directions, the highest ground on each way, and of those the
        // lowest. A hollow behind a ridge has one all round it, and filled as a round disc of water lying by itself.
        let shaped = shape_on(b);
        var q: ShapeQ;
        if (shaped) { q = shape_q_node(b, node_slot(node), g, k); }
        var way = 0.0;
        var low = 0.0;
        var open = 0.0;
        for (var j = 0; j < 33; j++) {
            var p = gp;
            if (j > 0) {
                let a = f32(select((j - 9) / 3, j, j < 9)) * 0.7853982;
                p = node_grid(node, g + vec2f(cos(a), sin(a)) * (select(3.0 * f32((j - 9) % 3 + 1), 60.0, j < 9) / node.cell));
            }
            var h: f32;
            if (shaped) { h = terrain_height_q(b, p.wp, p.dir, q); } else { h = terrain_height(b, p.wp, p.dir); }
            if (j == 0) {
                w.bed = h;
                w.bar = h;
                if (river) {
                    w.wl = g_wl;
                    w.flow = g_rflow;
                    w.fall = vec2f(g_rfall, g_rpool);
                }
                w.silt = vec4f(g_plume, g_plume_c, g_delta);
                if (h < sea - 3.5 || h > sea + 0.6 || node.cell > 12.0 || w.wl - sea >= 0.01) { break; }
                low = h;
            } else if (j < 9) {
                low = min(low, h);
                open += step(h, sea - 0.5);
                if (j < 8) { continue; }
                // (and the sea lies open that way: from a pool at the end of an inlet, one or two of the eight ways lead over water)
                w.reach = smoothstep(2.4, 3.6, sea - low) * smoothstep(1.4, 3.0, open);
                if (w.bed < sea || node.cell > 3.0) { break; }
                w.bar = 1e6;
            } else {
                if ((j - 9) % 3 == 0) { way = w.bed; }
                way = max(way, h);
                if ((j - 9) % 3 == 2) { w.bar = min(w.bar, way); }
            }
        }
    }
    return w;
}

// The vertex from what it reads of the bed: its place with the swell and the surf, and what the fragment wants.
fn water_out(node: Node, vid: u32, w: WBed) -> VOut {
    let b = (node.info >> 4u) & 7u;
    let rot = body_rot(b);
    let sea = body_sea(b);
    let gp0 = node_grid(node, vec2f(f32(vid % 33u), f32(vid / 33u)));
    let dist0 = length(node.center_rel + rot * (gp0.off + gp0.dir * sea));
    let gp = node_grid(node, w.g);
    let bed = w.bed;
    let wl = w.wl;
    // the swell and the surf (not on a river, which runs above the sea; the same in both passes)
    var lift = 0.0;
    if (dist0 < SWELL_FAR && wl - sea < 0.01) {
        let fade = 1.0 - smoothstep(0.6 * SWELL_FAR, SWELL_FAR, dist0);
        lift = (swell_at(gp.wp, gp.dir, wl - bed, node.cell * (1.0 + w.k)).x + surf_lift(wl - bed, surf_along(gp.wp), node.cell * (1.0 + w.k), w.reach)) * fade;
    }
    // (over a ridge the wave comes only when it stands higher than the ridge; else the hollow behind it stays dry)
    if (w.bar > bed) {
        let over = surf_lift(wl - w.bar, surf_along(gp.wp), node.cell * (1.0 + w.k), w.reach);
        lift = min(lift, over) - 6.0 * max(w.bar - wl - over, 0.0);
    }
    let rel = node.center_rel + rot * (gp.off + gp.dir * (wl + lift));
    var o: VOut;
    o.wave = vec4f(wl - bed, lift, w.fall);
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.up = rot * gp.dir;
    o.depth = wl - bed + lift;
    o.flow = w.flow;
    o.reach = w.reach;
    o.warm = 0.0;
    o.tarn = smoothstep(400.0, 800.0, wl - sea);
    o.silt = w.silt;
    if (biome_mode(b)) {
        o.warm = smoothstep(0.60, 0.80, 1.0 + PL.bodies[b].az2.z - pow(abs(gp.dir.y), 1.4) * 1.02 * climate_gradient(b));
    }
    o.body = b;
    return o;
}

fn water_vs(vid: u32, ni: u32, with_bed: bool) -> VOut {
    let node = nodes[ni];
    return water_out(node, vid, water_bed(node, vid, with_bed));
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_vs(vid, ni, true); }

@vertex
fn vs_depth(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_vs(vid, ni, false); }

const WC_VERTS: u32 = 1089u;     // (GRID + 1)^2
const WC_STRIDE: u32 = 4u;       // vec4f per vertex
const WC_NO_SLOT: u32 = 0xffffffffu;
@group(2) @binding(3) var<storage, read> wc_in: array<vec4f>;
// (each drawn water node's place)
@group(2) @binding(4) var<storage, read> wc_index: array<u32>;
@group(2) @binding(5) var<storage, read_write> wc_out: array<vec4f>;
// (per node to bake, in step with `nodes`: its place, and the pipeline kind that bakes it: 0 full, 1 lean)
@group(2) @binding(6) var<storage, read> wc_jobs: array<vec4u>;
override WC_KIND: u32 = 0u;

@compute @workgroup_size(64)
fn wc_bake(@builtin(global_invocation_id) gid: vec3u) {
    let j = gid.x / WC_VERTS;
    let job = wc_jobs[j];
    // (the list ends with a job without a place; every kind of pipeline is run over the whole list)
    if (job.x == WC_NO_SLOT || job.y != WC_KIND) { return; }
    let vid = gid.x % WC_VERTS;
    let w = water_bed(nodes[j], vid, true);
    let a = (job.x * WC_VERTS + vid) * WC_STRIDE;
    wc_out[a] = vec4f(w.g, w.bed, w.wl);
    wc_out[a + 1u] = vec4f(w.flow, w.k);
    wc_out[a + 2u] = vec4f(w.fall, w.bar, w.reach);
    wc_out[a + 3u] = w.silt;
}

fn water_cached(vid: u32, ni: u32) -> VOut {
    let a = (wc_index[ni] * WC_VERTS + vid) * WC_STRIDE;
    let v0 = wc_in[a];
    let v1 = wc_in[a + 1u];
    var w: WBed;
    w.g = v0.xy;
    w.bed = v0.z;
    w.wl = v0.w;
    w.flow = v1.xyz;
    w.k = v1.w;
    w.fall = wc_in[a + 2u].xy;
    w.bar = wc_in[a + 2u].z;
    w.reach = wc_in[a + 2u].w;
    w.silt = wc_in[a + 3u];
    return water_out(nodes[ni], vid, w);
}

@vertex
fn vs_cached(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_cached(vid, ni); }

@vertex
fn vs_depth_cached(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_cached(vid, ni); }

// Foam's own texture, 0..1: a lace of bubbles with soft holes. Three value noises on lattices of
// different sizes (3, 5 and 7 cells per 2^n m, so their cells never line up) and the finer two
// warped by the coarse one's slope: one noise alone, thresholded, shows its square cells.
// `drift` moves it (with the wind or the flow).
fn foam_lace(wp: WPos, drift: vec3f) -> f32 {
    let a = vnoise3(wpos_add(wp, drift), 3, 2u, 76u);
    let w = a.yzw * 0.30;
    let b = vnoise3(wpos_add(wp, drift * 1.15 + w), 5, 2u, 77u).x;
    let c = vnoise3(wpos_add(wp, drift * 0.9 - w * 0.6), 7, 1u, 78u).x;
    return smoothstep(-0.50, 0.40, 0.55 * a.x + 0.35 * b + 0.25 * c);
}

// Foam as it breaks up: `f` how much of it there is, 0..1, `lace` its texture. Thick foam is white all over, thinner
// foam opens into a net and then into flecks, each with a crisp edge; close to the eye down to bubbles of a hand's width.
fn foam_break(f: f32, lace: f32, wp: WPos, drift: vec3f, dist: f32) -> f32 {
    if (f <= 0.01) { return 0.0; }
    var l = lace;
    let near = 1.0 - smoothstep(25.0, 90.0, dist);
    if (near > 0.0) {
        let q = wpos_add(wp, drift * 0.95);
        let net = abs(vnoise3(q, 5, 1u, 95u).x + 0.5 * vnoise3(q, 11, 1u, 96u).x);
        let grain = vnoise3(q, 13, 0u, 97u).x;
        l = mix(l, clamp(0.55 * l + 0.62 - 1.5 * net + 0.22 * grain, 0.0, 1.0), near);
    }
    let soft = mix(0.45, 0.16, near);
    return smoothstep(0.0, soft, f - (1.0 - l) * 0.85) * min(f * 2.5, 1.0);
}

// How squarely the sun meets foam: its heaps of bubbles catch a low sun that only grazes the water, or foam at sunset had no
// light but the mauve of the sky.
fn foam_sun(up: vec3f) -> f32 {
    let c = dot(up, G.sun_dir.xyz);
    return max(c, 0.0) + 0.22 * smoothstep(0.0, 0.10, c) * (1.0 - smoothstep(0.1, 0.7, c));
}

// The white water round the sea stacks near the camera at `rel` (G.stacks, filled by the engine), 0..1.
fn stack_surf(rel: vec3f, up: vec3f, wp: WPos) -> f32 {
    let dist = length(rel);
    let e = clamp(G.swell2.y, 0.0, 3.0);
    let t = G.cam_pos.w;
    var f = 0.0;
    for (var k = 0u; k < 12u; k++) {
        let b = G.stacks[2u * k + 1u];
        if (b.w <= 0.0) { break; }
        let a = G.stacks[2u * k];
        let r = a.w;
        var q = rel - a.xyz;
        q -= up * dot(q, up);
        let d = length(q);
        let reach = r * (1.6 + 3.0 * e) + 6.0 + 4.0 * e + 0.005 * dist;
        if (d > r + reach) { continue; }
        let sea = b.xyz;
        let has_sea = dot(sea, sea) > 0.25;
        let dir = q / max(d, 1e-3);
        let face = select(0.5, 0.5 + 0.5 * dot(dir, sea), has_sea);
        // the waves come in from the sea: each surges up the seaward face and falls back (one every ~8 s)
        let along = select(0.0, dot(q, sea), has_sea);
        let wave = fract(t * 0.125 + along * 0.012 + r * 0.37);
        let surge = 0.45 + 0.55 * pow(1.0 - wave, 3.0) * smoothstep(0.0, 0.05, wave);
        let lump = vnoise3(wpos_add(wp, vec3f(t * 0.07, 0.0, -t * 0.05)), 3, 4u, 91u).x;
        // the collar: a band of broken water off the rock, from a metre or two in a calm to many in a gale
        // (and never under a few pixels: from 400 m the white ring is what marks the stack against the shore)
        let w = (1.2 + (1.5 + 0.35 * r) * e * (0.35 + 0.65 * face * surge)) * (0.8 + 0.4 * (lump * 0.5 + 0.5)) + 0.005 * dist;
        let collar = (1.0 - smoothstep(0.0, w, d - r * 0.9)) * (0.35 + 0.65 * face) * (0.55 + 0.45 * surge);
        // the wake: behind the stack, a line down its lee where the wrapped waves meet, drifting off and thinning
        var wake = 0.0;
        if (has_sea) {
            let lee = -along;
            let off = length(q + sea * lee);
            let len = r * (1.5 + 2.5 * e) + 8.0;
            let wig = lump * (0.6 + 0.05 * lee);
            wake = smoothstep(r * 0.4, r * 1.1, lee) * (1.0 - smoothstep(0.0, len, lee - r))
                * (1.0 - smoothstep(0.3 + 0.06 * lee, 0.9 + 0.12 * lee, abs(off - wig))) * smoothstep(0.1, 0.6, e);
        }
        let lace = foam_lace(wp, vec3f(t * 0.1, 0.0, t * 0.06)) * 0.75 + 0.25;
        f = max(f, max(collar, 0.7 * wake) * lace * (0.45 + 0.35 * min(e, 1.5)));
    }
    return clamp(f, 0.0, 1.0);
}

// The small waves (src/waves.rs): one moment of a tiling, looping square of wind sea, read at three sizes (four near the eye).
const WAVE_TILE: f32 = 24.0;
const WAVE_LOOP: f32 = 12.0;
const WAVE_T: f32 = 48.0;

// The slope at `q` (metres on a plane, wrapped to 1440 m) of the waves on a tile `size` times as large, xy; z the
// height (tile radians), w the mean square slope: xy fall towards zero in the coarser mips a far pixel reads, w does not.
fn wave_tap(q: vec2f, size: f32, foot: f32) -> vec4f {
    let uv = q / (WAVE_TILE * size);
    let lod = max(log2(foot * 128.0 / (WAVE_TILE * size)), 0.0);
    // (deep water: waves n times as long take the square root of n as much time)
    let ph = fract(G.cam_pos.w / (WAVE_LOOP * sqrt(size))) * WAVE_T;
    let l0 = floor(ph);
    let a = textureSampleLevel(water_waves, noise_sampler, uv, i32(l0) % i32(WAVE_T), lod);
    let b = textureSampleLevel(water_waves, noise_sampler, uv, i32(l0 + 1.0) % i32(WAVE_T), lod);
    return mix(a, b, ph - l0);
}

// On one of the body's axis planes: three sizes whose tiles never line up, the smaller two turned a little so
// that no pattern repeats. `s`: how steep each is.
// `s4`: the ripples, 5 cm to half a metre long, on a fourth tile where a pixel is small enough to hold them (0 elsewhere).
fn wave_plane(q: vec2f, foot: f32, s: vec3f, s4: f32) -> vec4f {
    let a = wave_tap(q, 4.0, foot) * vec4f(s.xxx, s.x * s.x);
    let b0 = wave_tap(vec2f(q.x * 0.8 - q.y * 0.6, q.x * 0.6 + q.y * 0.8), 1.0, foot) * vec4f(s.yyy, s.y * s.y);
    let c0 = wave_tap(vec2f(q.x * 0.6 + q.y * 0.8, -q.x * 0.8 + q.y * 0.6), 0.1875, foot) * vec4f(s.zzz, s.z * s.z);
    let b = vec2f(b0.x * 0.8 + b0.y * 0.6, -b0.x * 0.6 + b0.y * 0.8);
    let c = vec2f(c0.x * 0.6 - c0.y * 0.8, c0.x * 0.8 + c0.y * 0.6);
    var d = vec2f(0.0);
    var dw = 0.0;
    if (s4 > 0.0) {
        // (they gather on the backs of the waves that carry them, which also hides that their tile is small)
        let k = s4 * clamp(1.0 + 0.45 * (c0.x + b0.x) / max(s.z, 1e-4), 0.35, 1.7);
        let d0 = wave_tap(vec2f(q.x * 0.8 + q.y * 0.6, -q.x * 0.6 + q.y * 0.8), 0.0625, foot) * vec4f(k, k, k, k * k);
        d = vec2f(d0.x * 0.8 - d0.y * 0.6, d0.x * 0.6 + d0.y * 0.8);
        dw = d0.w;
    }
    return vec4f(a.xy + b + c + d, a.z * 4.0 + b0.z, a.w + b0.w + c0.w + dw);
}

// The slope of the small waves (body space, along the surface) and w: the mean square slope of those too small to
// see from here. `cosv`: how squarely the surface is seen.
fn sea_slopes(wp: WPos, ub: vec3f, dist: f32, cosv: f32, open: f32) -> vec4f {
    // (a pixel's footprint: long away from the eye, short across it)
    let foot = dist * G.screen.w / pow(max(cosv, 0.02), 0.7);
    // Cox and Munk's mean square slope for the wind (1 = a breeze of 5 m/s); sheltered, shallow water has no long waves
    let mss = 0.003 + 0.022 * clamp(G.swell2.y, 0.0, 4.0);
    // cat's paws: gusts roughen the water in moving patches, with smoother lanes between them
    let tg = G.cam_pos.w;
    let gust = vnoise3(wpos_add(wp, vec3f(-tg * 3.0, 0.0, -tg * 1.1)), 8, 3u, 0x3c1u).x + 0.5 * vnoise3(wpos_add(wp, vec3f(-tg * 2.0, 0.0, -tg * 0.8)), 6, 3u, 0x3c2u).x;
    let gu = clamp(1.0 + 0.9 * gust, 0.35, 2.0);
    var s = sqrt(mss * vec3f(0.36 * open, 0.36, 0.28) * gu);
    // the ripples: drawn near the eye, and only how rough they make the water from where a pixel is wider than they are
    let rip = 1.0 - smoothstep(0.05, 0.10, foot);
    s.z *= 1.0 + 0.3 * rip;
    // (steeper than their share of the open sea's slope: close by the eye sees every one of them)
    let s4 = sqrt(mss * 0.70 * gu * rip);
    var w = pow(abs(ub), vec3f(6.0));
    w /= w.x + w.y + w.z;
    // (1440 m holds whole tiles of all four, turned as they are by a 3-4-5 triangle: no seam where it wraps)
    let q = vec3f(wp.i % vec3i(1440)) + wp.f;
    var sl = vec3f(0.0);
    var sq = 0.0;
    if (w.y > 0.02) { let t = wave_plane(q.xz, foot, s, s4); sl += vec3f(t.x, 0.0, t.y) * w.y; sq += t.w * w.y; }
    if (w.x > 0.02) { let t = wave_plane(q.zy, foot, s, s4); sl += vec3f(0.0, t.y, t.x) * w.x; sq += t.w * w.x; }
    if (w.z > 0.02) { let t = wave_plane(q.xy, foot, s, s4); sl += vec3f(t.x, t.y, 0.0) * w.z; sq += t.w * w.z; }
    sl -= ub * dot(sl, ub);
    // (far off the tiles would show their repeats: their slope joins the waves too small to see)
    sl *= 1.0 - 0.8 * smoothstep(500.0, 3000.0, dist);
    // (and some of the ripples, the finest above all, are always too small to see: without them the water near the eye
    // mirrored the clouds in clean contour lines, like oil)
    return vec4f(sl, max(sq - dot(sl, sl), 0.0) + mss * (0.34 - 0.20 * rip) * gu);
}

// Ripples of running water: the same small waves as a lake's, carried downstream. `flow` is the
// river's direction (body space, length 0..1 = how fast). The pattern is drawn twice, half a period
// apart, and the two are cross-faded, so that it never stretches however long the water runs.
fn flow_ripples(wp: WPos, rot: mat3x3f, up: vec3f, dist: f32, flow: vec3f) -> vec3f {
    let fade = 1.0 - smoothstep(150.0, 1200.0, dist);
    if (fade <= 0.0) { return vec3f(0.0); }
    let period = 3.0;
    var d = vec3f(0.0);
    for (var j = 0; j < 2; j++) {
        let ph = fract(G.cam_pos.w / period + 0.5 * f32(j));
        let q = wpos_add(wp, flow * (-(ph - 0.5) * period * 1.7) + vec3f(3.7, 1.9, 2.3) * f32(j));
        d += (1.0 - abs(2.0 * ph - 1.0)) * (vnoise3(q, 3, 3u, 64u).yzw * 0.050 + vnoise3(q, 3, 1u, 65u).yzw * 0.028);
    }
    let dr = rot * (d * (fade * (0.4 + 0.6 * length(flow))));
    return dr - up * dot(dr, up);
}

// (reflect_scene, the reflection found in last frame's picture, is in lighting.wgsl: puddles use it too)

// The lights of a far bank by night. Each spot of the water holds facets of every slope, and some of them always send the
// eye to the lit windows low over the horizon: so a light is drawn out into a long streak towards the eye, and is not
// only where a flat mirror would show it. Looks at twelve heights over the horizon, each weighed by the share of facets
// that point there (a normal spread round the mirror ray `m`) and by their own Fresnel term, set against `fres`. The
// heights move from frame to frame, so the streaks run together. No marching: at most of these heights the first thing
// met is far off, and its distance is read from the picture itself.
const STREAK_TOP: f32 = 0.26;
const STREAK_GAIN: f32 = 3.0;
fn night_streaks(sky: vec3f, rel: vec3f, up: vec3f, v: vec3f, m: vec3f, sig: f32, fres: f32, k: f32, px: vec2f) -> vec3f {
    if (G.light.w < 0.5) { return sky; }
    let dims = vec2f(textureDimensions(fb_depth));
    let dist = length(rel);
    let at = dot(m, up);
    let side = normalize(m - up * at);
    let down = max(dot(-v, up), 0.0);
    // (a facet turns the ray by twice its own slope; seen this low the steep ones hide behind the others, which keeps the
    // light together)
    // (nearer the eye nothing hides them any more, and they carry the lights on most of the way to it)
    let near = smoothstep(0.03, 0.30, down);
    let spread = min(0.5 * sig, 0.12) + 0.05 + 0.16 * near;
    let gain = STREAK_GAIN * (1.0 + 2.5 * near);
    let q = px + 5.588238 * (G.cam_delta.w % 64.0);
    let j = fract(52.9829189 * fract(0.06711056 * q.x + 0.00583715 * q.y));
    var out = sky;
    var t = 800.0;
    for (var i = 0; i < 12; i++) {
        // (closer together near the horizon, where the lights are)
        let s = (f32(i) + j) / 12.0;
        let e = STREAK_TOP * s * s + 0.004;
        let x = (e - at) / spread;
        let w = k * min(exp(-0.5 * x * x) * STREAK_TOP * 2.0 * s / (12.0 * spread * 2.5066), 1.0);
        let r = normalize(side + up * e);
        // how far off is what stands there: guessed from the look before, then read
        var hit = vec4f(0.0);
        for (var n = 0; n < 3; n++) {
            let p = rel + r * t + G.cam_delta.xyz;
            let pc = G.prev_view_proj * vec4f(p, 1.0);
            if (pc.w <= 0.01) { break; }
            let ndc = pc.xy / pc.w;
            if (any(abs(ndc) > vec2f(1.0))) { break; }
            let uv = ndc * vec2f(0.5, -0.5) + 0.5;
            let d = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
            if (d < 0.5) { break; }
            let far = length(p);
            // (what stands before the spot itself is not what it mirrors)
            if (d < dist * 1.02) { break; }
            if (abs(d - far) < far * 0.12) {
                hit = vec4f(textureSampleLevel(fb_color, lin_sampler, uv, 0.0).rgb, smoothstep(0.0, 0.2, 1.0 - abs(ndc.x)) * smoothstep(0.0, 0.1, 1.0 - abs(ndc.y)));
                break;
            }
            t = clamp(t + d - far, 2.0, 20000.0);
        }
        let f = 0.02 + 0.98 * pow(1.0 - min(0.5 * (down + e), 1.0), 5.0);
        // (lamps and windows are brighter than a picture made for the screen holds them)
        out += (hit.rgb * (min(f / max(fres, 0.01), 6.0) * gain) - sky) * (w * hit.a);
    }
    return max(out, vec3f(0.0));
}

// Does something stand in the water at this point (1) or not (0)? By last frame's picture: what is seen there is nearer
// than the water, and close to this very point: what merely hides it from the eye does not count.
fn stands_in(rel: vec3f) -> f32 {
    let p = rel + G.cam_delta.xyz;
    let pc = G.prev_view_proj * vec4f(p, 1.0);
    if (pc.w <= 0.01) { return 0.0; }
    let ndc = pc.xy / pc.w;
    if (any(abs(ndc) > vec2f(0.999))) { return 0.0; }
    let d = textureLoad(fb_depth, vec2i((ndc * vec2f(0.5, -0.5) + 0.5) * vec2f(textureDimensions(fb_depth))), 0).x;
    let my = length(p);
    let gap = my - d;
    if (d < 0.5 || gap <= 0.0) { return 0.0; }
    return smoothstep(0.004, 0.03, gap - 0.0012 * my) * (1.0 - smoothstep(0.10, 0.22, gap));
}

@fragment
fn fs_depth() -> @location(0) vec4f { return vec4f(0.0); }

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let up = normalize(i.up);
    let dist = length(i.rel);
    let v = i.rel / max(dist, 1e-3);
    // low-poly art style: flat water, no ripples
    var n = up;
    // the mean square slope of the waves too small to see from here
    var rough2 = 0.0005;
    // how high the swell stands here (the whitecaps break on its crests)
    var swh = i.wave.y;
    if (!(G.style.x > 1.5 && G.style.x < 2.5)) {
        let brot = body_rot(i.body);
        let ws = sea_slopes(wpos_from_rel(i.body, i.rel), up * brot, dist, max(dot(-v, up), 0.0), smoothstep(1.0, 8.0, i.wave.x));
        n = normalize(up - brot * ws.xyz);
        rough2 = ws.w;
        if (dot(i.flow, i.flow) > 0.0004) { n = normalize(n - flow_ripples(wpos_from_rel(i.body, i.rel), body_rot(i.body), up, dist, i.flow)); }
        // the swell's slopes (out past where the surface itself moves, fading before they would shimmer)
        if (dist < 1500.0 && i.wave.x > 1.5 && G.swell2.y > 0.05 && dot(i.flow, i.flow) <= 0.0004) {
            let rot = body_rot(i.body);
            let sw = swell_at(wpos_from_rel(i.body, i.rel), up * rot, i.wave.x, dist * 0.004);
            n = normalize(n - rot * sw.yzw * (1.0 - smoothstep(800.0, 1500.0, dist)));
            swh = sw.x;
        }
        // rain: rings spread from the drops close by (further off they are finer than a pixel; steeper than on a
        // puddle, since open water shows them only in what it mirrors)
        let rr = G.style.w * (1.0 - smoothstep(12.0, 35.0, dist)) * select(1.0, 0.0, G.misc.w > 0.0);
        if (rr > 0.005) { n = normalize(n + rain_rings(wpos_from_rel(i.body, i.rel), body_rot(i.body), up, G.style.w) * (2.0 * min(rr * 4.0, 1.0))); }
    }
    if (G.misc.w > 0.0) {
        // The surface from below: inside Snell's window the world above shows through, outside
        // it the surface is a mirror of the water itself.
        // Seen from below, ripples bend the edge of the window far more than they bend a reflection.
        let nu = normalize(up + (n - up) * 2.5);
        let dn = dot(v, nu);
        let cu = min(abs(dn), 1.0);
        let s2 = (1.0 - cu * cu) * 1.7689;
        var refl_w = 1.0;
        var rim = 0.0;
        var sky = vec3f(0.0);
        if (s2 < 1.0) {
            let ct = sqrt(1.0 - s2);
            refl_w = 0.02 + 0.98 * pow(max(1.0 - ct, 0.0), 5.0);
            // The whole sky is squeezed into the window: towards its rim the refracted ray runs
            // along the horizon, which is the pale ring around the window.
            let nn = nu * sign(dn);
            let tl = align_to_y(normalize(1.333 * (v - nn * cu) + nn * ct), up);
            sky = sky_radiance(normalize(vec3f(tl.x, max(tl.y, 0.01), tl.z)));
            rim = smoothstep(0.45, 1.0, s2);
        }
        let under = water_glow() * 0.55;
        let a = 1.0 - (1.0 - refl_w) * (1.0 - rim);
        let src = (refl_w * under + (1.0 - refl_w) * rim * sky) / max(a, 1e-3);
        return vec4f(water_fog(src, i.rel), a);
    }
    // (a steep swell can tip the reflection below the horizon: it would mirror the water itself, so keep it just above)
    let r0 = reflect(v, n);
    // (waves too small to see still turn the mean reflection up from the horizon, and those facing away hide)
    let sig = sqrt(rough2);
    let r = normalize(r0 + up * (max(0.03 - dot(r0, up), 0.0) + sig * 0.9 * pow(1.0 - max(dot(-v, up), 0.0), 3.0)));
    // (Bruneton's fit of the Fresnel term over a rough sea: far water does not climb to a mirror)
    let fres = 0.02 + 0.98 * pow(1.0 - max(dot(-v, n), 0.0), 5.0 * exp(-2.69 * sig)) / (1.0 + 22.7 * pow(sig, 1.5));
    // sky lookups expect +Y up: express the reflection in this point's own frame
    let rl = align_to_y(r, up);
    let sd = sky_day(up);
    // (waves too small to see draw the reflection out up and down)
    let sm = min(sig * 1.4, 0.35);
    // (and to the sides, so that a cloud's edge is a soft band in the water and not a line drawn round a patch)
    let sj = 1.2 * sig;
    let ra = vec3f(rl.x + sj, max(rl.y + sj * 0.4, 0.01), rl.z - sj * 0.7);
    let rb = vec3f(rl.x - sj, max(rl.y - sj * 0.2, 0.01), rl.z + sj * 0.7);
    let rm = vec3f(rl.x, max(rl.y, 0.01), rl.z);
    let rd = vec3f(rl.x, max(rl.y - sm * 0.6, 0.01), rl.z);
    let ru = vec3f(rl.x, max(rl.y, 0.01) + sm, rl.z);
    // (the clouds from their blurred maps: read sharp, five times over, their edges lay on near water as thin pale outlines,
    // one inside the other like the contour lines of a map)
    let blur = log2(max(sig, 1e-3) / 0.05) + 1.5;
    let refl_air = 0.36 * sky_radiance(rm) + 0.16 * (sky_radiance(ra) + sky_radiance(rb) + sky_radiance(rd) + sky_radiance(ru));
    let refl_cl = 0.2 * (sky_clouds_soft(rm, blur) + sky_clouds_soft(ra, blur) + sky_clouds_soft(rb, blur) + sky_clouds_soft(rd, blur) + sky_clouds_soft(ru, blur));
    var refl = max(refl_air + refl_cl, vec3f(0.0)) * sd;
    // (at night the lit windows and lamps on the far bank are all there is to mirror: the ray keeps low, as the mirror
    // ray of the swell itself, instead of the lifted mean, and every wave draws the lights out towards the eye)
    let nt = G.style.y;
    // (far off a wave tilts the ray further than a whole skyline is high: it is flattened, so the lights stay in columns)
    let rn = reflect(v, normalize(mix(up, n, mix(1.0, 0.22, smoothstep(20.0, 160.0, dist)))));
    let hit = reflect_scene(i.rel, normalize(mix(r, rn + up * max(0.012 - dot(rn, up), 0.0), nt)), i.clip.xy);
    // (last frame's picture is only a fair mirror for a near-level surface: on the steep faces of a big swell it
    // smeared into grey slabs with straight edges, so there the sky alone is reflected)
    let tilt = length(n - up * dot(n, up));
    // (nor for the open sea in a strong wind, whose faces are all steep)
    let rough = smoothstep(1.5, 3.0, G.swell2.y) * smoothstep(3.0, 10.0, i.wave.x);
    // (both limits are wider at night, when lights show even in rough water)
    refl = mix(refl, mix(hit.rgb, max(hit.rgb * 1.5, refl), nt), hit.a * (1.0 - smoothstep(0.05 + 0.07 * nt, 0.16 + 0.24 * nt, tilt)) * (1.0 - smoothstep(0.03 + 0.07 * nt, 0.10 + 0.20 * nt, sig)) * (1.0 - rough) * (1.0 - nt));
    if (nt > 0.02) { refl = night_streaks(refl, i.rel, up, v, rn, sig, fres, nt * (1.0 - rough), i.clip.xy); }
    // near the camera, on GPUs that ray trace (rt_reflections), the reflected ray itself: exact on the swell's faces
    // too, and it finds what the screen does not show (the far side of a car, the trees behind the camera)
    let rtw = rt_refl_weight(0.02, dist);
    if (rtw > 0.0) {
        let th = rt_reflection(i.rel + up * (0.05 + dist * 0.001), r, G.rt.w, 0.0);
        refl = mix(refl, th.rgb, th.a * rtw);
    }
    let lit = smoothstep(-0.08, 0.05, dot(up, G.sun_dir.xyz));
    let sun = G.sun_color.rgb * G.sun_dir.w * lit;
    // (and the clouds' shadows drifting over the water)
    let sh = shadow_factor(i.rel, up, dist) * cloud_shadow_map_at(i.rel);
    // (flat low-poly water mirrors the whole sun disc at once: a small plain highlight instead of a glare)
    var spec = pow(max(dot(r, G.sun_dir.xyz), 0.0), 600.0) * 1.2 * sh;
    if (!(G.style.x > 1.5 && G.style.x < 2.5)) {
        // the sun's glitter: as wide as the unseen waves are steep (and the disc itself on a calm)
        let L = G.sun_dir.xyz;
        let h = normalize(L - v);
        let al = clamp(sqrt(2.0 * rough2 + 0.0004), 0.02, 0.6);
        let nl = max(dot(n, L), 0.0);
        let f = 0.02 + 0.98 * pow(1.0 - max(dot(-v, h), 0.0), 5.0);
        spec = min(PI * d_ggx(max(dot(n, h), 0.0), al) * v_smith(max(dot(-v, n), 0.03), nl, al) * f * nl, 60.0) * sh;
    }
    // Light travels down to the bed and back up along the refracted ray: what is left of the bed
    // falls off with that path, not with the plain depth, so shallows stay clear and the bed is
    // gone within a few metres (lake water, not a swimming pool).
    let cos_i = max(dot(-v, up), 0.0);
    let cos_t = sqrt(1.0 - (1.0 - cos_i * cos_i) * 0.5653); // 1 / 1.33^2
    let path = max(i.depth, 0.0) * (1.0 + 1.0 / cos_t);
    // light scattered back out of the water body: greener and brighter in the shallows
    var scatter = mix(vec3f(0.030, 0.066, 0.054), vec3f(0.006, 0.021, 0.027), clamp(1.0 - exp(-i.depth * 0.10), 0.0, 1.0));
    // warm seas are clear: pale sand shows through metres of water and the shallows glow turquoise,
    // shading to deep blue over tens of metres (the band of colour round a tropical coast from the air)
    if (i.warm > 0.0) {
        // (from high up the whole shallow shelf shows its colour, as the Bahamas banks do from orbit)
        let shelf = exp(-max(i.depth, 0.0) * mix(0.085, 0.012, smoothstep(30000.0, 300000.0, dist)));
        scatter = mix(scatter, mix(vec3f(0.004, 0.019, 0.038), vec3f(0.027, 0.088, 0.082), shelf), i.warm);
    }
    // a cirque lake: dark teal, the glacial flour in it scattering a little blue-green out of the depths
    if (i.tarn > 0.0) { scatter = mix(scatter, mix(vec3f(0.018, 0.062, 0.066), vec3f(0.004, 0.024, 0.032), clamp(1.0 - exp(-i.depth * 0.15), 0.0, 1.0)), i.tarn); }
    // a river's silt off its delta: khaki-brown, cloudy water fanning out from the mouths and along the coast, in
    // feathered streaks drawn out along it (the plume's own frame: metres along the coast, and how far out), solid
    // near the mouths, broken into streaks towards its edges
    var silt = 0.0;
    if (DELTA_CODE && i.silt.x > 0.0) {
        let q = vec2f(i.silt.y * (1.0 / 420.0), i.silt.z * 18.0);
        let st = 0.6 * vnoise_d(q, 0x5117u).x + 0.4 * vnoise_d(q * vec2f(2.3, 2.1) + vec2f(5.3, 1.7), 0x5118u).x;
        silt = 0.85 * i.silt.x * smoothstep(-0.6, 0.5, st + 0.5 * i.silt.x);
        // (in a fan's channels and lagoons the silt comes and goes in patches along them, so no channel is an even band)
        if (i.silt.w > 0.0) {
            let fwp = wpos_from_rel(i.body, i.rel);
            let fp = 0.6 * vnoise3(fwp, 1, 6u, 0x511au).x + 0.4 * vnoise3(fwp, 1, 4u, 0x511bu).x;
            silt = clamp(silt * (1.0 + i.silt.w * (0.5 * fp - 0.1)), 0.0, 1.0);
        }
        scatter = mix(scatter, vec3f(0.080, 0.062, 0.034), silt);
    }
    // (sunlight through the back of a wave between the eye and the sun)
    let thru = pow(max(dot(v, G.sun_dir.xyz), 0.0), 4.0) * clamp(0.5 + swh, 0.0, 1.5) * (1.0 - max(dot(-v, up), 0.0));
    // (by night the glow of the sky, a town's above all, still lights the water from within a little)
    let glow = mix(NIGHT_SKY, NIGHT_TOWN, G.swell2.z) * ((0.75 + 0.25 * G.sky_fx.w) * G.style.y * G.space.y * 0.12 * night_seen());
    let deep = scatter * (glow + sun * (1.5 * thru * sh) + sky_ambient(vec3f(0.0, 1.0, 0.0)) * sd + sun * max(dot(up, G.sun_dir.xyz), 0.0) * 0.8 * mix(0.35, 1.0, sh));
    var col = mix(deep, refl * mix(1.0, lit, smoothstep(30000.0, 300000.0, dist)), fres) + sun * spec;
    var alpha = clamp(1.0 - exp(-path * mix(mix(mix(0.42, 0.11, i.warm), 0.70, i.tarn), 1.2, silt)), 0.0, 1.0);
    // (what shows through is where the straight ray meets the bed, not the bent one: seen low over deeper water that is a
    // pale bed hundreds of metres further on, which drew a second edge under the horizon. There only the water shows)
    alpha = max(alpha, smoothstep(0.5, 2.5, i.depth) * (1.0 - smoothstep(0.015, 0.06, cos_i)));
    var a = max(alpha, fres);
    // Where a wave runs up the sand its edge is a row of tongues and bays, not the smooth line in which a level plane meets
    // the slope: the last centimetres of it are missing here and there. `film`: how deep it is counted from that edge.
    var film = i.depth;
    if (i.wave.x < 0.25 && i.depth < 0.12 && dist < 160.0 && i.tarn <= 0.0 && dot(i.flow, i.flow) <= 0.0004 && G.swell2.y > 0.05) {
        let ewp = wpos_from_rel(i.body, i.rel);
        let e1 = vnoise3(ewp, 3, 1u, 92u);
        let e2 = vnoise3(wpos_add(ewp, e1.yzw * 0.15), 5, 1u, 93u).x;
        let e3 = vnoise3(ewp, 7, 0u, 94u).x;
        film -= 0.030 * clamp(0.5 + 0.7 * e1.x + 0.5 * e2 + 0.25 * e3, 0.0, 1.3) * (1.0 - smoothstep(0.05, 0.25, i.wave.x)) * (1.0 - smoothstep(0.05, 0.12, i.depth));
        if (film <= 0.0) { return vec4f(0.0); }
        a = max(alpha, fres * smoothstep(0.0, 0.006, film));
    }
    // Running water thins out between the stones of its bank: an uneven line, with no sheen on the last of it. (The sheen
    // went on to where the two meshes cross, a straight, hard edge like that of a sheet of glass.)
    if (dot(i.flow, i.flow) > 0.0004 && i.depth < 0.30 && dist < 160.0) {
        let ewp = wpos_from_rel(i.body, i.rel);
        let e1 = vnoise3(ewp, 3, 0u, 95u);
        let e2 = vnoise3(wpos_add(ewp, e1.yzw * 0.08), 7, 0u, 96u).x;
        film -= 0.11 * clamp(0.5 + 0.7 * e1.x + 0.6 * e2, 0.0, 1.3) * (1.0 - smoothstep(0.08, 0.25, i.depth));
        if (film <= 0.0) { return vec4f(0.0); }
        a = mix(a, max(alpha, a * smoothstep(0.0, 0.10, film)), 1.0 - smoothstep(110.0, 160.0, dist));
    }
    // Shore: a broken line of foam where water meets land, and thin lines of it that small waves
    // carry in over the shallows and leave behind as they run out.
    if (min(i.depth, i.wave.x) < select(1.3, 3.2, G.swell2.y > 0.3 && i.wave.x - i.depth < 2.0) && dist < 1500.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        // (a river has no swell running up its banks, and its depth is only known per vertex of a
        // coarse water mesh, so these lines came out as long straight white streaks along a bank:
        // running water has no shore foam)
        // (nor in a delta's channels and lagoons, sheltered and too shallow for the surf: its lines came out as even
        // white dashes along them)
        let still = (1.0 - smoothstep(0.0004, 0.01, dot(i.flow, i.flow))) * (1.0 - smoothstep(180.0, 800.0, dist)) * (1.0 - smoothstep(0.2, 0.6, i.silt.w * f32(DELTA_CODE)));
        if (still > 0.0) {
            let wp = wpos_from_rel(i.body, i.rel);
            let t = G.cam_pos.w;
            let lump = vnoise3(wpos_add(wp, vec3f(t * 0.05, 0.0, -t * 0.04)), 5, 5u, 72u).x;
            // the breakers (surf_lift): a line of foam where each one tips over, and the broken water it drags
            // shorewards behind it, thinning out; more of them and whiter in a stronger wind
            let u = fract(i.wave.x / SURF_TIMING.y + G.swell2.x + surf_along(wp) + lump * 0.06);
            let crest = pow(0.5 + 0.5 * cos(6.2831853 * u), 10.0);
            let trail = (1.0 - smoothstep(0.0, 0.22, u)) * smoothstep(-0.3, 0.3, lump + 0.25);
            // (from afar and above they close up into a pale seam at the shore, not white scribble out in the bay)
            let brk = i.reach * smoothstep(0.1, 0.5, i.wave.x) * (1.0 - smoothstep(1.6, 3.0, i.wave.x)) * smoothstep(0.15, 1.2, G.swell2.y) * (1.0 - smoothstep(120.0, 420.0, dist) * smoothstep(0.5, 1.1, i.wave.x)) * mix(1.0, 0.35, smoothstep(150.0, 600.0, dist));
            let band = max(crest, trail * 0.75) * brk * smoothstep(-0.4, 0.2, lump);
            // (the lace below is the costly part: between the breakers, out past the waterline, there is no
            // foam for it to break up)
            if (band > 0.004 || crest * brk > 0.02 || i.depth < 0.30) {
                let fine = vnoise3(wpos_add(wp, vec3f(t * 0.12, 0.0, t * 0.08)), 3, 1u, 71u).x;
                // lace: foam is a net of bubbles with holes; along the waterline it comes and goes and
                // swells and thins with each small wave, with a faint wash of it reaching further out
                let gap = smoothstep(-0.35, 0.30, vnoise3(wp, 5, 3u, 73u).x);
                let pulse = 0.5 + 0.5 * sin(t * 0.8 + lump * 3.0);
                let lace = foam_lace(wp, vec3f(t * 0.12, 0.0, t * 0.08)) * 0.8 + 0.2 * smoothstep(-0.3, 0.4, fine);
                // (the lip of the water that runs up the sand is white all along it, and behind it lies a net of foam that
                // thins out: a beach shows that line on the calmest day. Not round a pond, which has no surf)
                let surf = smoothstep(0.10, 0.35, G.swell2.y) * (1.0 - i.tarn) * mix(0.10, 1.0, i.reach);
                let lip = (1.0 - smoothstep(0.0, 0.014 + 0.03 * gap, film)) * mix(0.15 + 0.60 * gap, 0.95, surf);
                let edge = max(lip * (0.35 + 0.65 * lace), (1.0 - smoothstep(0.0, 0.015 + 0.11 * gap * pulse, film)) * (0.15 + 0.60 * gap) * (0.35 + 0.65 * lace)) * mix(0.20, 1.0, i.reach);
                let net = foam_break((1.0 - smoothstep(0.02, 0.22, film)) * (0.35 + 0.40 * gap), lace, wp, vec3f(t * 0.12, 0.0, t * 0.08), dist);
                let wash = max((1.0 - smoothstep(0.0, 0.22, film)) * 0.22 * lace * gap, 0.75 * net * surf);
                // (a breaker falls as one white wall and leaves a sheet of foam shorewards, torn into a net as it ages: in
                // gaps and half clear, the waves that feed the wash were not to be seen)
                let fall = smoothstep(-0.75, -0.15, lump) * brk;
                // (its edges are torn: the line it falls along wanders by a metre with the finer noises)
                let uf = fract(u + 0.045 * fine + 0.07 * (lace - 0.5));
                let crestf = pow(0.5 + 0.5 * cos(6.2831853 * uf), 10.0);
                let trailf = (1.0 - smoothstep(0.0, 0.24, uf)) * smoothstep(-0.3, 0.3, lump + 0.25);
                let white = foam_break(clamp(max(crestf * 1.2, trailf * (0.95 - uf * 3.2)) * fall, 0.0, 1.0), lace, wp, vec3f(t * 0.12, 0.0, t * 0.08), dist);
                // the front of the wave under its crest, on the side of the shore: a steep wall that mirrors no sky, green
                // with the light that comes through it, and darkest where it bends up out of the flat
                let front = smoothstep(0.66, 0.90, uf) * (1.0 - smoothstep(0.985, 1.0, uf)) * fall * still * smoothstep(0.02, 0.2, i.wave.x);
                col = mix(col, deep * mix(0.50, 1.0, smoothstep(0.80, 0.97, uf)), 0.85 * front);
                a = max(a, 0.8 * front);
                // the falling water shades itself: grey along its foot, white on top, dull again where the foam lies thin
                let foot = smoothstep(0.80, 0.93, uf) * (1.0 - smoothstep(0.965, 1.0, uf)) * white;
                // (and the water that runs up the sand is full of air: milky, not a clear pool)
                let milk = surf * 0.30 * (1.0 - smoothstep(0.05, 0.30, film)) * smoothstep(0.0, 0.03, film) * (0.4 + 0.6 * lace);
                let foam = max(max(max(edge, wash), milk), max(band * 0.8 * (0.3 + 0.7 * lace), white * mix(0.45 + 0.40 * lace, 0.95, crestf * crestf))) * still;
                if (foam > 0.0) {
                    // (froth is lumpy: the light and dark of its heaps, a hand to a forearm across)
                    let still_near = 1.0 - smoothstep(25.0, 70.0, dist);
                    var bub = 0.5;
                    if (still_near > 0.0) { bub = clamp(0.5 + 0.7 * vnoise3(wpos_add(wp, vec3f(t * 0.11, 0.0, t * 0.07)), 7, 0u, 98u).x + 0.5 * vnoise3(wpos_add(wp, vec3f(t * 0.12, 0.0, t * 0.08)), 17, 0u, 99u).x, 0.0, 1.0); }
                    // (heaped bubbles shade one another: thin foam and the hollows of thick foam are greyer than its crown)
                    let foam_col = (0.62 + 0.18 * smoothstep(0.2, 0.9, lace) + (0.10 + 0.12 * white) * clamp(fine, -0.9, 0.5)) * (1.0 - 0.50 * foot) * mix(1.0, 0.72 + 0.5 * bub, still_near)
                        * (sun * foam_sun(up) * mix(0.3, 1.0, sh) + sky_ambient(up) * sd);
                    col = mix(col, foam_col, foam);
                    a = max(a, foam);
                }
            }
        }
    }
    // Whitecaps: above a fresh breeze, crests on open water break into short streaks of foam that
    // drift downwind and fade. More wind, more of them.
    let wcap = smoothstep(1.05, 2.5, G.fog.w);
    if (WATER_FX && wcap > 0.0 && i.depth > 0.6 && dist < 4000.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let wp = wpos_from_rel(i.body, i.rel);
        let t = G.cam_pos.w;
        // crests run across the wind about 7 m apart and move with it; only short pieces of a crest
        // break at any moment (dashes a few metres long), and the foam itself is a lace of bubbles
        let q = G.cam_pos.xz + i.rel.xz;
        let along = dot(q, vec2f(0.9439, 0.3304)) - t * 1.8;
        let drift = vec3f(-t * 1.2, 0.0, -t * 0.4);
        let bend = vnoise3(wpos_add(wp, drift), 5, 6u, 74u);
        let bend2 = vnoise3(wpos_add(wp, drift * 1.1 + bend.yzw * 2.0), 3, 4u, 79u).x;
        // (soft lines: a sharp sine power gave each dash straight sides)
        let line = pow(0.5 + 0.5 * sin(along * 0.9 + bend.x * 5.5 + bend2 * 2.5), 5.0);
        // which pieces of a crest break: two noises on unaligned lattices, warped, with a soft threshold
        let b1 = vnoise3(wpos_add(wp, drift * 1.4 + bend.yzw * 1.5), 5, 4u, 75u).x;
        let b2 = vnoise3(wpos_add(wp, drift * 1.6 - bend.yzw * 1.0), 7, 4u, 80u).x;
        let brk = (0.6 * b1 + 0.4 * b2) * 0.6 + 0.5;
        let lace = foam_lace(wp, drift);
        let thr = 0.74 - 0.20 * wcap;
        // on the swell, the foam rides the crests and not the troughs
        let amp = 0.57 * pow(clamp(G.swell2.y, 0.0, 4.0), 1.3) + 0.05;
        let ridge = mix(1.0, smoothstep(-0.1, 0.8, swh / amp), smoothstep(0.3, 1.0, G.swell2.y));
        var cap = smoothstep(thr - 0.10, thr + 0.22, brk) * line * ridge
            * smoothstep(1.2, 4.0, i.depth) * (1.0 - smoothstep(1200.0, 4000.0, dist));
        cap = foam_break(cap * 1.25, lace, wp, drift, dist);
        if (cap > 0.0) {
            let foam_col = 0.80 * (sun * max(dot(up, G.sun_dir.xyz), 0.0) * mix(0.3, 1.0, sh) + sky_ambient(up) * sd);
            col = mix(col, foam_col, cap * (0.55 + 0.25 * lace));
            a = max(a, cap);
        }
    }
    // The surf round the sea stacks (and the piers of sea arches): a collar of broken water at the foot that is
    // widest and whitest on the seaward face, where each wave breaks against it in turn, and a wake line on the lee
    // side where the waves wrapping round it meet; all of it grows with the wind that raises the swell.
    // (in the lean pipeline too: calm open sea takes it, and the stacks have no other white water)
    if (G.stacks[1].w > 0.0 && dist < 3000.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let sf = stack_surf(i.rel, up, wpos_from_rel(i.body, i.rel));
        if (sf > 0.0) {
            let foam_col = 0.82 * (sun * max(dot(up, G.sun_dir.xyz), 0.0) * mix(0.3, 1.0, sh) + sky_ambient(up) * sd);
            col = mix(col, foam_col, sf);
            a = max(a, sf);
        }
    }
    // Waterfalls (river_steps): the drop is a sheet of white water, streaked down its face and running fast, and
    // the plunge pool below it churns with foam that spreads out and thins.
    if (WATER_FX && i.wave.z + i.wave.w > 0.01 && dist < 3000.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let wp = wpos_from_rel(i.body, i.rel);
        let t = G.cam_pos.w;
        let rot = body_rot(i.body);
        let fl = select(vec3f(0.0), i.flow / max(length(i.flow), 1e-4), dot(i.flow, i.flow) > 1e-8);
        let flr = rot * fl;
        let across = normalize(cross(up, flr) + vec3f(1e-5, 0.0, 0.0));
        let q = G.cam_pos.xyz + i.rel;
        // (a brook runs over its stones in broken white, not in one sheet)
        let shoal = 1.0 - smoothstep(0.6, 1.2, i.wave.x);
        // The pattern is carried downstream twice, half a period apart, and the two are cross-faded, as the ripples are.
        // Carried on for ever it was drawn out wherever the river bends, a little more with every second of play, until
        // the foam lay on a brook like a folded sheet.
        let period = 3.0;
        var wf = 0.0;
        for (var j = 0; j < 2; j++) {
            let ph = fract(t / period + 0.5 * f32(j));
            let gone = (ph - 0.5) * period;
            let wq = wpos_add(wp, vec3f(5.3, 2.9, 3.7) * f32(j));
            let lump = vnoise3(wpos_add(wq, fl * (-gone * 5.0)), 3, 3u, 81u).x;
            let fine = vnoise3(wpos_add(wq, fl * (-gone * 7.0)), 3, 1u, 82u).x;
            // (streaks down the face: across the flow they are thin, along it they run long)
            let stripes = 0.5 + 0.5 * sin(dot(q, across) * 3.0 + lump * 3.0 + fine * 1.5);
            var sheet = i.wave.z * (0.70 + 0.30 * smoothstep(0.2, 0.9, stripes));
            // the pool's foam runs off downstream in soft streaks along the flow (a churn noise alone
            // came out as a checkerboard of its cells)
            // (three taps along the flow draw each fleck of foam out into a streak)
            let dr = fl * (-gone * 3.0);
            let lace = (foam_lace(wq, dr) + foam_lace(wpos_add(wq, fl * 1.6), dr) + foam_lace(wpos_add(wq, fl * -1.6), dr)) * (1.0 / 3.0);
            if (shoal > 0.0) { sheet = mix(sheet, 0.85 * foam_break(clamp(i.wave.z * 1.2, 0.0, 1.0), lace, wq, dr, dist), shoal); }
            let streak = 0.5 + 0.5 * sin(dot(q, across) * 3.2 + lump * 2.5 + fine * 1.2);
            let boil = i.wave.w * smoothstep(0.15, 0.85, 0.7 * lace + 0.3 * streak) * 0.8;
            wf += clamp(max(sheet, boil), 0.0, 1.0) * (1.0 - abs(2.0 * ph - 1.0));
        }
        wf *= 1.0 - smoothstep(1500.0, 3000.0, dist);
        if (wf > 0.0) {
            let foam_col = 0.85 * (sun * max(dot(up, G.sun_dir.xyz), 0.2) * mix(0.4, 1.0, sh) + sky_ambient(up) * sd);
            col = mix(col, foam_col, wf);
            a = max(a, wf);
        }
    }
    // Stones that stand in a brook: the current breaks on them in a thin broken line and runs off to both sides in a wake.
    // (Where they are is read from last frame's depth: something there stands before the water.)
    // (in the lean pipeline too: a quiet brook takes it)
    if (dist < 40.0 && i.wave.x < 1.5 && i.depth > 0.10 && i.wave.z + i.wave.w < 0.02 && dot(i.flow, i.flow) > 0.0004 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let fl = normalize(i.flow);
        let flr = body_rot(i.body) * fl;
        let side = normalize(cross(up, flr) + vec3f(1e-5, 0.0, 0.0));
        let ring = max(max(stands_in(i.rel + flr * 0.07), stands_in(i.rel - flr * 0.05)), max(stands_in(i.rel + side * 0.05), stands_in(i.rel - side * 0.05)));
        var wake = 0.0;
        // (another place every frame: four fixed ones drew the stone's outline four times)
        let jit = ign(i.clip.xy);
        for (var j = 0; j < 4; j++) {
            let s = 0.08 + 0.16 * (f32(j) + jit);
            let arm = max(stands_in(i.rel - flr * s + side * (0.35 * s)), stands_in(i.rel - flr * s - side * (0.35 * s)));
            wake = max(wake, arm * (1.0 - s * 1.3));
        }
        let some = max(ring, wake) * smoothstep(0.10, 0.20, i.depth) * (1.0 - smoothstep(25.0, 40.0, dist));
        if (some > 0.0) {
            let wp = wpos_from_rel(i.body, i.rel);
            var lace = 0.0;
            for (var j = 0; j < 2; j++) {
                let ph = fract(G.cam_pos.w / 1.5 + 0.5 * f32(j));
                let q = wpos_add(wp, fl * (-(ph - 0.5) * 0.9) + vec3f(2.3, 4.1, 1.7) * f32(j));
                lace += (1.0 - abs(2.0 * ph - 1.0)) * (0.5 + 0.6 * vnoise3(q, 5, 0u, 0x7b1u).x + 0.5 * vnoise3(q, 6, 0u, 0x7b2u).x + 0.35 * vnoise3(q, 7, 0u, 0x7b3u).x);
            }
            let foam_col = 0.85 * (sun * max(dot(up, G.sun_dir.xyz), 0.2) * mix(0.4, 1.0, sh) + sky_ambient(up) * sd);
            let w = some * mix(0.35, 0.6, ring) * smoothstep(0.35, 1.0, lace + 0.12 * ring) * clamp(0.6 + 1.5 * length(i.flow), 0.0, 1.0);
            col = mix(col, foam_col, w);
            a = max(a, w);
        }
    }
    return vec4f(apply_fog(col, i.rel), a);
}
