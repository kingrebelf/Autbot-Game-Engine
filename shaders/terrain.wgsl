// CDLOD terrain: one shared grid mesh, instanced per quadtree node.
// Heights are evaluated procedurally per vertex (no heightmap), and far
// forests are rendered as a raised, crown-textured canopy layer.

struct PassU { view_proj: mat4x4f, params: vec4u };
struct Node { origin: vec2f, size: f32, morph_start: f32, morph_end: f32, level: f32, pad0: f32, pad1: f32 };

@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> nodes: array<Node>;

const GRID: u32 = 32u;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) world_xz: vec2f,
    @location(3) canopy: f32,
    @location(4) density: f32,
};

fn canopy_fade(dist: f32) -> f32 {
    return smoothstep(G.lod.w * 0.8, G.lod.w * 0.97, dist);
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut {
    let node = nodes[ni];
    let gx = vid % (GRID + 1u);
    let gz = vid / (GRID + 1u);
    let cell = node.size / f32(GRID);
    var g = vec2f(f32(gx), f32(gz));
    var p = node.origin + g * cell;
    // CDLOD morph towards the next coarser grid with distance.
    let d0 = length(vec3f(p.x, G.cam_pos.y, p.y) - vec3f(G.cam_pos.x, G.cam_pos.y, G.cam_pos.z));
    let h_guess = terrain_height(p);
    let dist0 = length(vec3f(p.x, h_guess, p.y) - G.cam_pos.xyz);
    let k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
    let frac_part = fract(g * 0.5) * 2.0;
    g = g - frac_part * k;
    p = node.origin + g * cell;
    var h = select(terrain_height(p), h_guess, k == 0.0);
    var o: VOut;
    let is_shadow = P.params.y == 1u;
    var n = vec3f(0.0, 1.0, 0.0);
    if (!is_shadow) {
        n = terrain_normal(p, max(cell * (1.0 + k), 0.5));
    }
    let slope = 1.0 - n.y;
    let dist = length(vec3f(p.x, h, p.y) - G.cam_pos.xyz);
    var canopy = 0.0;
    var dens = 0.0;
    let cf = canopy_fade(dist);
    if (cf > 0.0 || !is_shadow) {
        dens = forest_density(p, h, slope);
    }
    if (cf > 0.0) {
        let conif = conifer_factor(p, h);
        canopy = dens * cf;
        h += canopy * mix(15.0, 20.0, conif) * G.misc.x;
    }
    let rel = vec3f(p.x, h, p.y) - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = n;
    o.world_xz = p;
    o.canopy = canopy;
    o.density = dens;
    return o;
}

// 2D cellular noise: returns (distance to nearest feature, cell hash).
fn cellular(p: vec2f, s: u32) -> vec2f {
    let i = floor(p);
    let f = p - i;
    var best = 9.0;
    var id = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = vec2i(i32(i.x) + x, i32(i.y) + y);
            let h = hash2(c.x, c.y, s);
            let o = vec2f(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0;
            let d = length(vec2f(f32(x), f32(y)) + o * 0.8 + 0.1 - f);
            if (d < best) { best = d; id = f32(h & 0xffu) / 255.0; }
        }
    }
    return vec2f(best, id);
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    let wp = vec3f(i.world_xz.x, i.rel.y + G.cam_pos.y, i.world_xz.y);
    var n = normalize(i.normal);
    // Close-range detail normal from small-scale noise.
    let detail_fade = 1.0 - smoothstep(60.0, 250.0, dist);
    if (detail_fade > 0.0) {
        let dn = vnoise_d(wp.xz * 0.45, 17u).yz * 0.25 + vnoise_d(wp.xz * 1.9, 18u).yz * 0.08;
        n = normalize(n + vec3f(-dn.x, 0.0, -dn.y) * detail_fade);
    }
    let slope = 1.0 - n.y;
    let h = wp.y;
    let wl = G.world.y;
    let var1 = fbm(wp.xz * 0.02, 3u, 21u) * 0.5 + 0.5;
    let var2 = fbm(wp.xz * 0.15, 2u, 22u) * 0.5 + 0.5;
    var grass = mix(vec3f(0.06, 0.10, 0.025), vec3f(0.13, 0.15, 0.05), var1);
    grass = mix(grass, vec3f(0.17, 0.15, 0.08), smoothstep(0.65, 0.9, var2) * 0.5);
    let floor_col = mix(vec3f(0.09, 0.07, 0.045), vec3f(0.13, 0.10, 0.06), var2);
    let dirt = vec3f(0.22, 0.17, 0.11);
    let rock = mix(vec3f(0.30, 0.29, 0.27), vec3f(0.42, 0.40, 0.37), var2);
    let sand = vec3f(0.30, 0.27, 0.20);
    let snow = vec3f(0.85, 0.87, 0.92);
    var albedo = mix(grass, floor_col, smoothstep(0.2, 0.7, i.density));
    albedo = mix(albedo, dirt, smoothstep(0.25, 0.4, slope) * 0.7);
    albedo = mix(albedo, rock, smoothstep(0.38, 0.55, slope + (var1 - 0.5) * 0.15));
    albedo = mix(albedo, sand, 1.0 - smoothstep(wl + 0.3, wl + 1.5, h));
    let snow_amt = smoothstep(1250.0, 1450.0, h + var1 * 120.0) * (1.0 - smoothstep(0.35, 0.6, slope));
    albedo = mix(albedo, snow, snow_amt);

    // Distant canopy: individual crowns from cellular noise.
    var ao = 1.0;
    var is_canopy = 0.0;
    if (i.canopy > 0.001) {
        let conif = conifer_factor(wp.xz, h);
        let crown = cellular(wp.xz / 5.5, 31u);
        let footprint = dist * G.screen.w * 2.0 / 5.5;
        let sharp = 1.0 - smoothstep(0.3, 1.0, footprint);
        let cov = mix(0.82, 1.0 - smoothstep(0.55, 0.85, crown.x), sharp);
        let leaf_b = vec3f(0.06, 0.125, 0.035) * (0.75 + 0.5 * crown.y);
        let leaf_c = vec3f(0.045, 0.09, 0.042) * (0.75 + 0.5 * crown.y);
        let leaf = mix(leaf_b, leaf_c, conif);
        is_canopy = clamp(i.canopy * cov * 1.4, 0.0, 1.0);
        albedo = mix(albedo, leaf, is_canopy);
        // crown dome normal
        let dome = (1.0 - crown.x) * sharp;
        n = normalize(mix(n, normalize(vec3f(0.0, 1.0, 0.0) + vec3f(var2 - 0.5, 0.0, var1 - 0.5) * 0.8), is_canopy * 0.7));
        ao = mix(1.0, 0.3 + 0.35 * dome, is_canopy);
    }

    // Material -> shared lighting model (shaders/lighting.wgsl).
    var s = surface_default();
    let wet = 1.0 - smoothstep(wl, wl + 1.5, h);
    s.albedo = albedo * (1.0 - 0.35 * wet);
    s.n = n;
    s.rough = mix(mix(0.92, 0.35, wet), 0.6, is_canopy);
    s.ao = ao;
    // Under trees the ground sees the sky only through gaps in the canopy.
    let under = i.density * (1.0 - is_canopy);
    s.sky_vis = mix(1.0, 0.22, smoothstep(0.1, 0.8, under));
    if (is_canopy > 0.0) {
        s.wrap = 0.4 * is_canopy;
        s.trans = albedo * 0.5 * is_canopy;
    }
    var col = lit(s, i.rel, i.clip.xy);
    // Beyond the shadow cascades tree shadows are not rendered: darken the forest floor instead.
    let far_shade = smoothstep(G.cascade_splits.w * 0.7, G.cascade_splits.w, dist) * under;
    col *= 1.0 - 0.4 * far_shade;
    return vec4f(apply_fog(col, i.rel), 1.0);
}

@fragment
fn fs_shadow(i: VOut) {}
