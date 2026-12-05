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
    @location(5) conif: f32,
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
    var conif = 0.0;
    if (!is_shadow) { conif = conifer_factor(p, h); }
    if (cf > 0.0) {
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
    o.conif = conif;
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
};

struct GroundTex { a: vec4f, b: vec4f };

// One ground layer at two scales: a detailed tile near the camera and a
// larger one further out. `uvf` is in far-tile units.
fn ground_layer(layer: i32, uvf: vec2f, dxf: vec2f, dyf: vec2f, near_w: f32) -> GroundTex {
    var t: GroundTex;
    // the far sample is rotated so its repetition never lines up with the near one
    let ruv = vec2f(uvf.x * 0.8 - uvf.y * 0.6, uvf.x * 0.6 + uvf.y * 0.8);
    let rdx = vec2f(dxf.x * 0.8 - dxf.y * 0.6, dxf.x * 0.6 + dxf.y * 0.8);
    let rdy = vec2f(dyf.x * 0.8 - dyf.y * 0.6, dyf.x * 0.6 + dyf.y * 0.8);
    let fa = textureSampleGrad(ground_a, ground_samp, ruv, layer, rdx, rdy);
    t.a = fa;
    t.b = vec4f(0.5, 0.5, 0.85, 1.0);
    if (near_w > 0.0) {
        let na = textureSampleGrad(ground_a, ground_samp, uvf * TILE_FAR_MUL, layer, dxf * TILE_FAR_MUL, dyf * TILE_FAR_MUL);
        let nb = textureSampleGrad(ground_b, ground_samp, uvf * TILE_FAR_MUL, layer, dxf * TILE_FAR_MUL, dyf * TILE_FAR_MUL);
        // keep the large-scale colour variation of the far tile under the near detail
        let far_avg = textureSampleLevel(ground_a, ground_samp, ruv, layer, 5.0);
        let near_avg = textureSampleLevel(ground_a, ground_samp, uvf * TILE_FAR_MUL, layer, 9.0);
        let tinted = vec4f(na.rgb * clamp(far_avg.rgb / max(near_avg.rgb, vec3f(0.01)), vec3f(0.6), vec3f(1.6)), na.a);
        t.a = mix(fa, tinted, near_w);
        t.b = mix(t.b, nb, near_w);
    }
    return t;
}

// Height-aware blend: the layer whose surface is higher wins near the boundary.
fn hblend(base: GroundTex, top: GroundTex, w: f32) -> GroundTex {
    let k = smoothstep(0.0, 1.0, clamp((w * 2.0 - 1.0) * 1.4 + (top.a.a - base.a.a) * 1.2 + 0.5, 0.0, 1.0));
    let m = select(k, w, w <= 0.0 || w >= 1.0);
    return GroundTex(mix(base.a, top.a, m), mix(base.b, top.b, m));
}

fn terrain_material(i: VOut) -> GroundMat {
    let dist = length(i.rel);
    let wp = vec3f(i.world_xz.x, i.rel.y + G.cam_pos.y, i.world_xz.y);
    let geo_n = normalize(i.normal);
    let slope = 1.0 - geo_n.y;
    let h = wp.y;
    let wl = G.world.y;
    var m: GroundMat;

    // Texture coordinates are built from the camera-relative position so they
    // keep sub-millimetre precision anywhere in an 80 km world.
    let tile_far = TILE_NEAR * TILE_FAR_MUL;
    let cam_off = G.cam_pos.xz - floor(G.cam_pos.xz / tile_far) * tile_far;
    let uvf = (i.rel.xz + cam_off) / tile_far;
    let dxf = dpdx(i.rel.xz) / tile_far;
    let dyf = dpdy(i.rel.xz) / tile_far;
    let near_w = 1.0 - smoothstep(18.0, 70.0, dist);

    // Large-scale variation and biome masks.
    let var1 = fbm(wp.xz * 0.02, 3u, 21u) * 0.5 + 0.5;
    let var2 = fbm(wp.xz * 0.15, 2u, 22u) * 0.5 + 0.5;
    let patch_n = fbm(wp.xz * 0.045 + vec2f(9.0), 3u, 23u) * 0.5 + 0.5;
    let moist = clamp(fbm(wp.xz / 310.0 + vec2f(5.7), 3u, seed() ^ 0xa1u) * 0.6 + 0.5 + (1.0 - smoothstep(wl + 1.0, wl + 14.0, h)) * 0.6, 0.0, 1.0);
    let forest = smoothstep(0.12, 0.6, i.density);
    let conif = i.conif;

    // Forest floor: broadleaf litter or needle carpet; open ground: turf.
    var g = ground_layer(G_TURF, uvf, dxf, dyf, near_w);
    // dry/lush colour drift across meadows
    g.a = vec4f(g.a.rgb * mix(vec3f(0.34, 0.50, 0.44), vec3f(0.52, 0.60, 0.50), var1) * mix(vec3f(1.0), vec3f(1.2, 1.08, 0.8), smoothstep(0.62, 0.9, var2) * 0.5), g.a.a);
    if (forest > 0.0) {
        var fl: GroundTex;
        if (conif < 0.98) { fl = ground_layer(G_LITTER, uvf, dxf, dyf, near_w); }
        if (conif > 0.02) {
            let nd = ground_layer(G_NEEDLES, uvf, dxf, dyf, near_w);
            if (conif < 0.98) { fl = hblend(fl, nd, smoothstep(0.25, 0.75, conif + (patch_n - 0.5) * 0.5)); } else { fl = nd; }
        }
        fl.a = vec4f(fl.a.rgb * 1.25, fl.a.a);
        g = hblend(g, fl, forest);
    }
    // Bare soil: worn patches, steep earth banks, thin ground under dense canopy.
    let soil_w = clamp(smoothstep(0.60, 0.88, patch_n + forest * 0.12) * mix(0.55, 0.9, forest) + smoothstep(0.22, 0.38, slope) * 0.8, 0.0, 1.0);
    if (soil_w > 0.0) { g = hblend(g, ground_layer(G_SOIL, uvf, dxf, dyf, near_w), soil_w); }
    // Moss carpets where it is damp and shaded.
    let moss_w = smoothstep(0.58, 0.80, moist * 0.7 + var2 * 0.35 + forest * 0.18 - slope * 0.5) * (0.35 + 0.65 * forest);
    if (moss_w > 0.0) { var ms = ground_layer(G_MOSS, uvf, dxf, dyf, near_w); ms.a = vec4f(mix(vec3f(dot(ms.a.rgb, vec3f(0.3, 0.6, 0.1))), ms.a.rgb, 0.7) * 0.62, ms.a.a); g = hblend(g, ms, moss_w); }
    // Scree and stream gravel.
    let peb_w = clamp(smoothstep(0.30, 0.42, slope + (var2 - 0.5) * 0.1) * 0.8 + (1.0 - smoothstep(wl + 0.8, wl + 2.6, h + var2)) , 0.0, 1.0);
    if (peb_w > 0.0) { var pb = ground_layer(G_PEBBLES, uvf, dxf, dyf, near_w); pb.a = vec4f(pb.a.rgb * 0.62, pb.a.a); g = hblend(g, pb, peb_w); }
    // Bedrock on steep slopes.
    let rock_w = smoothstep(0.40, 0.56, slope + (var1 - 0.5) * 0.15);
    if (rock_w > 0.0) { g = hblend(g, ground_layer(G_ROCK, uvf, dxf, dyf, near_w), rock_w); }
    // Sand at the waterline.
    let sand_w = 1.0 - smoothstep(wl + 0.2, wl + 1.3, h + (var2 - 0.5) * 0.6);
    if (sand_w > 0.0) { var sd = ground_layer(G_SAND, uvf, dxf, dyf, near_w); sd.a = vec4f(sd.a.rgb * 0.6, sd.a.a); g = hblend(g, sd, sand_w); }

    m.albedo = g.a.rgb;
    // From far away the eye sees understorey and crowns rather than litter.
    m.albedo = mix(m.albedo, vec3f(0.030, 0.062, 0.020) * (0.8 + 0.5 * var2), forest * smoothstep(70.0, 260.0, length(i.rel)) * 0.85);
    m.roughness = g.b.z;
    m.ao = mix(1.0, g.b.w, near_w);
    // wet darkening near water
    let wet = 1.0 - smoothstep(wl, wl + 1.5, h);
    m.albedo *= 1.0 - 0.35 * wet;
    m.roughness = mix(m.roughness, 0.35, wet * 0.7);
    // snow
    let snow_amt = smoothstep(1250.0, 1450.0, h + var1 * 120.0) * (1.0 - smoothstep(0.35, 0.6, slope));
    m.albedo = mix(m.albedo, vec3f(0.85, 0.87, 0.92), snow_amt);
    m.roughness = mix(m.roughness, 0.6, snow_amt);

    // Detail normal from the texture (tangent frame of a mostly-flat surface),
    // plus low-frequency lumps so the floor is not a billiard table.
    var n = geo_n;
    let tn = (g.b.xy * 2.0 - 1.0) * (1.0 - snow_amt * 0.7);
    n = normalize(n + (vec3f(1.0, 0.0, 0.0) * tn.x + vec3f(0.0, 0.0, 1.0) * tn.y) * 1.15 * near_w);
    let lump_fade = 1.0 - smoothstep(60.0, 250.0, dist);
    if (lump_fade > 0.0) {
        let dn = vnoise_d(wp.xz * 0.45, 17u).yz * 0.18 + vnoise_d(wp.xz * 1.9, 18u).yz * 0.05;
        n = normalize(n + vec3f(-dn.x, 0.0, -dn.y) * lump_fade);
    }
    m.normal = n;

    // Distant canopy: individual crowns from cellular noise.
    m.canopy = 0.0;
    if (i.canopy > 0.001) {
        let crown = cellular(wp.xz / 5.5, 31u);
        let footprint = dist * G.screen.w * 2.0 / 5.5;
        let sharp = 1.0 - smoothstep(0.3, 1.0, footprint);
        let cov = mix(0.82, 1.0 - smoothstep(0.55, 0.85, crown.x), sharp);
        let leaf_b = vec3f(0.050, 0.105, 0.028) * (0.72 + 0.56 * crown.y);
        let leaf_c = vec3f(0.028, 0.062, 0.030) * (0.75 + 0.5 * crown.y);
        let leaf = mix(leaf_b, leaf_c, conif);
        m.canopy = clamp(i.canopy * cov * 1.4, 0.0, 1.0);
        m.albedo = mix(m.albedo, leaf, m.canopy);
        // crown dome normal
        let dome = (1.0 - crown.x) * sharp;
        m.normal = normalize(mix(m.normal, normalize(vec3f(0.0, 1.0, 0.0) + vec3f(var2 - 0.5, 0.0, var1 - 0.5) * 0.8), m.canopy * 0.7));
        m.ao = mix(m.ao, 0.3 + 0.35 * dome, m.canopy);
        m.roughness = mix(m.roughness, 0.6, m.canopy);
    }
    return m;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    let mat = terrain_material(i);
    let albedo = mat.albedo;
    let n = mat.normal;
    let ao = mat.ao;
    let is_canopy = mat.canopy;
    let h = i.rel.y + G.cam_pos.y;
    let wl = G.world.y;

    // Material -> shared lighting model (shaders/lighting.wgsl).
    var s = surface_default();
    s.albedo = albedo;
    s.n = n;
    s.rough = mat.roughness;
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
