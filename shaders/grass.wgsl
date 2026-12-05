// Procedural grass: no buffers at all. Each instance is a tuft of blades on a
// camera-snapped grid; position, height and density come from world functions.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;

const SPACING: f32 = 0.42;
const BLADES: u32 = 5u;
const VERTS_PER_BLADE: u32 = 21u; // 4 segments: three quads and a tip triangle (renderer draws BLADES * 21 vertices)

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) t: f32,
    @location(4) side: f32,
};

struct Tuft { a: vec4f, b: vec4f }; // a: x, h, z, amount (<0 = none); b: normal.xyz, keep
@group(2) @binding(0) var<storage, read> tufts: array<Tuft>;
@group(3) @binding(0) var<storage, read_write> tufts_w: array<Tuft>;

// Per-frame prep: one thread per grid cell, does all the expensive world queries once.
@compute @workgroup_size(64)
fn prep(@builtin(global_invocation_id) gid: vec3u) {
    let radius = G.misc.y;
    let n_side = u32(2.0 * radius / SPACING);
    let ii = gid.x + gid.y * 65535u * 64u;
    if (ii >= n_side * n_side) { return; }
    var out: Tuft;
    out.a = vec4f(0.0, 0.0, 0.0, -1.0);
    out.b = vec4f(0.0, 1.0, 0.0, 0.0);
    let gx = ii % n_side;
    let gz = ii / n_side;
    let base_cell = floor(G.cam_pos.xz / SPACING) - vec2f(f32(n_side / 2u));
    let cell = base_cell + vec2f(f32(gx), f32(gz));
    let ci = vec2i(i32(cell.x), i32(cell.y));
    let h0 = hash2(ci.x, ci.y, 0x6a55u);
    let jitter = vec2f(f32(h0 & 0xffffu), f32(h0 >> 16u)) / 65535.0;
    let p = (cell + jitter) * SPACING;
    let dist = length(p - G.cam_pos.xz);
    let keep = 1.0 - smoothstep(radius * 0.35, radius, dist);
    if (dist > radius || f32((h0 >> 7u) & 0xffu) / 255.0 > keep + 0.15) { tufts_w[ii] = out; return; }
    let h = terrain_height(p);
    let n = terrain_normal(p, 0.6);
    let slope = 1.0 - n.y;
    let dens_forest = forest_density(p, h, slope);
    var amount = (1.0 - dens_forest * 0.75) * (1.0 - smoothstep(0.3, 0.5, slope));
    amount *= smoothstep(G.world.y + 1.0, G.world.y + 2.5, h) * (1.0 - smoothstep(1100.0, 1300.0, h));
    amount *= 0.6 + 0.5 * (fbm(p * 0.05, 2u, 5u) * 0.5 + 0.5);
    if (rand_u(h0) > amount) { tufts_w[ii] = out; return; }
    out.a = vec4f(p.x, h, p.y, amount);
    out.b = vec4f(n, keep);
    tufts_w[ii] = out;
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ii: u32) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, -2.0, 1.0); // culled by default
    let tuft = tufts[ii];
    let amount = tuft.a.w;
    if (amount < 0.0) { return o; }
    let p = tuft.a.xz;
    let h = tuft.a.y;
    let n = tuft.b.xyz;
    let keep = tuft.b.w;
    let relc = vec3f(p.x, h + 0.3, p.y) - G.cam_pos.xyz;
    for (var i = 0u; i < 6u; i++) {
        let pl = G.frustum[i];
        if (dot(pl.xyz, relc) + pl.w < -1.0) { return o; }
    }
    let h0 = ii * 2654435761u + 12345u;
    let blade = vid / VERTS_PER_BLADE;
    let k = vid % VERTS_PER_BLADE;
    // fewer, wider blades with distance
    let active_blades = u32(mix(2.0, f32(BLADES) + 0.5, smoothstep(0.25, 0.8, keep)));
    if (blade >= active_blades) { return o; }
    let bseed = h0 + blade * 7919u;
    let ang = rand_u(bseed) * 6.283;
    let dir = vec2f(cos(ang), sin(ang));
    let perp = vec2f(-dir.y, dir.x);
    // blades of one tuft share a root and splay outwards: reads as a clump
    let root = p + dir * (0.015 + 0.07 * rand_u(bseed + 1u));
    let patch_n = vnoise_d(p * 0.35, 33u).x * 0.5 + 0.5;
    let height = (0.16 + 0.50 * rand_u(bseed + 2u)) * mix(0.45, 1.0, keep) * (0.45 + 0.75 * amount) * (0.6 + 0.8 * patch_n);
    let lean = 0.15 + 0.75 * rand_u(bseed + 3u);
    let width = (0.009 + 0.012 * rand_u(bseed + 4u)) * (1.0 + (1.0 - keep) * 2.5);
    // strip layout: three quads then the tip
    var seg_t = array<f32, 5>(0.0, 0.3, 0.6, 0.85, 1.0);
    var t = 1.0;
    var s = 0.0;
    if (k < 18u) {
        let q = k / 6u;
        let c = k % 6u;
        let upper = c == 2u || c == 3u || c == 5u;
        t = seg_t[q + select(0u, 1u, upper)];
        s = select(-1.0, 1.0, c == 1u || c == 4u || c == 5u);
    } else if (k < 20u) {
        t = seg_t[3];
        s = select(-1.0, 1.0, k == 19u);
    }
    let w = width * (1.0 - t * 0.8);
    // bend: own curvature plus gusty wind
    let time = G.cam_pos.w;
    let wind = (sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.5 + sin(time * 3.1 + p.x * 0.9 + f32(blade)) * 0.2 + 0.4) * G.fog.w;
    let bend = dir * lean * t * t + vec2f(1.0, 0.35) * wind * 0.22 * t * t;
    let off = perp * s * w + bend * height;
    let rise = height * (t - 0.32 * lean * t * t);
    let wp = vec3f(root.x + off.x, h + rise, root.y + off.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(dir.x, 0.0, dir.y) * (0.25 + lean * t) + vec3f(perp.x, 0.0, perp.y) * s * 0.45);
    o.color = grass_albedo(p, bseed, t);
    o.t = t;
    o.side = s;
    return o;
}

// ------------------------------------------------------------------ material
// Blade colour: meadow-scale drift, per-blade variation, dry straw, pale tips.
fn grass_albedo(p: vec2f, bseed: u32, t: f32) -> vec3f {
    let var1 = vnoise_d(p * 0.02, 21u).x * 0.5 + 0.5;
    let var2 = vnoise_d(p * 0.11, 22u).x * 0.5 + 0.5;
    var base = mix(vec3f(0.050, 0.105, 0.022), vec3f(0.115, 0.170, 0.040), var1);
    base = mix(base, vec3f(0.085, 0.150, 0.030), rand_u(bseed + 9u) * 0.6);
    let dry = smoothstep(0.80, 0.95, rand_u(bseed + 10u) + (var2 - 0.5) * 0.35);
    base = mix(base, vec3f(0.30, 0.25, 0.115), dry);
    let tip = mix(base * 1.25 + vec3f(0.02, 0.02, 0.0), vec3f(0.26, 0.23, 0.10), 0.25 * smoothstep(0.7, 1.0, t));
    return mix(base * 0.55, tip, smoothstep(0.0, 0.85, t));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    // material
    let albedo = i.color * (1.0 - 0.12 * i.side * i.side);      // faint midrib/edge shading
    let ao = 0.35 + 0.65 * smoothstep(0.0, 0.7, i.t);           // roots sit in the thatch
    let n = normalize(i.normal);
    // lighting
    let L = G.sun_dir.xyz;
    let sh = shadow_factor(i.rel, n, dist);
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let diffuse = clamp(dot(n, L) * 0.5 + 0.5, 0.0, 1.0);
    let vdir = i.rel / max(dist, 1e-3);
    let trans = pow(max(dot(vdir, L), 0.0), 3.0) * 0.5 * i.t;
    var col = albedo * (sky_ambient(n) * ao + sun * (diffuse + trans) * sh * ao);
    return vec4f(apply_fog(col, i.rel), 1.0);
}
