// Procedural grass: no buffers at all. Each instance is a tuft of blades on a
// camera-snapped grid; position, height and density come from world functions.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;

const SPACING: f32 = 0.42;
const BLADES: u32 = 3u;
const VERTS_PER_BLADE: u32 = 9u; // 3 segments, last is a single triangle

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) t: f32,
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
    let ang = rand_u(h0 + blade * 31u) * 6.283;
    let dir = vec2f(cos(ang), sin(ang));
    let height = (0.35 + 0.55 * rand_u(h0 + blade * 7u + 3u)) * mix(0.4, 1.0, keep) * (0.6 + 0.6 * amount);
    let width = 0.05;
    // vertex layout: seg0 (0..6) quad, seg1 (6..? ) -> use 3 quads collapsed: indices table
    var seg_t = array<f32, 9>(0.0, 0.0, 0.45, 0.0, 0.45, 0.45, 0.45, 0.45, 1.0);
    var side = array<f32, 9>(-1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 0.0);
    let t = seg_t[k];
    let s = side[k];
    let w = width * (1.0 - t * 0.85);
    let perp = vec2f(-dir.y, dir.x);
    // bend with wind
    let time = G.cam_pos.w;
    let wind = (sin(time * 1.8 + p.x * 0.3 + p.y * 0.2) * 0.5 + sin(time * 3.1 + p.x * 0.9) * 0.2 + 0.4) * G.fog.w;
    let bend = dir * 0.15 * t * t + vec2f(1.0, 0.35) * wind * 0.25 * t * t;
    let off = perp * s * w + bend * height;
    let wp = vec3f(p.x + off.x, h + t * height * (1.0 - 0.2 * t), p.y + off.y);
    let rel = wp - G.cam_pos.xyz;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = normalize(n + vec3f(perp.x, 0.0, perp.y) * s * 0.3);
    let var1 = vnoise_d(p * 0.02, 21u).x * 0.5 + 0.5;
    let base = mix(vec3f(0.09, 0.14, 0.03), vec3f(0.16, 0.19, 0.055), var1);
    o.color = mix(base * 0.7, base * 1.2 + vec3f(0.02, 0.02, 0.0), t);
    o.t = t;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    let n = normalize(i.normal);
    let L = G.sun_dir.xyz;
    let sh = shadow_factor(i.rel, n, dist);
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let diffuse = clamp(dot(n, L) * 0.5 + 0.5, 0.0, 1.0);
    let vdir = i.rel / max(dist, 1e-3);
    let trans = pow(max(dot(vdir, L), 0.0), 3.0) * 0.5 * i.t;
    let ao = 0.65 + 0.35 * i.t;
    var col = i.color * (sky_ambient(n) * ao + sun * (diffuse + trans) * sh * ao);
    return vec4f(apply_fog(col, i.rel), 1.0);
}
