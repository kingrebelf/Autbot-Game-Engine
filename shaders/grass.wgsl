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
    // The grass lattice lives on the camera's cube face (see Planets.grass),
    // so tufts stay put on the planet as the camera moves.
    if ((body_flags(0u) & 2u) == 0u) { tufts_w[ii] = out; return; }
    let node = PL.grass;
    // offset from the lattice origin cell (the origin is snapped so it rarely moves; the
    // camera's offset from it rides in the node's two morph fields)
    let go = vec2i(i32(ii % n_side), i32(ii / n_side)) - vec2i(i32(n_side / 2u)) + vec2i(i32(node.morph_start), i32(node.morph_end));
    let ci = PL.grass_cell.xy + go;
    let h0 = hash3(vec3i(ci, PL.grass_cell.w), 0x6a55u);
    let jitter = vec2f(f32(h0 & 0xffffu), f32(h0 >> 16u)) / 65535.0;
    let sp = sphere_point(node.uv0, node.info & 15u, (vec2f(go) + jitter) * node.half);
    let off = sp.off * PL.bodies[0].center.w;
    let wp = wpos_add(WPos(node.pos_i, node.pos_f), off);
    let rot = body_rot(0u);
    let flat = node.center_rel + rot * off;
    let dist = length(flat.xz);
    let keep = 1.0 - smoothstep(radius * 0.35, radius, dist);
    if (dist > radius || f32((h0 >> 7u) & 0xffu) / 255.0 > keep + 0.15) { tufts_w[ii] = out; return; }
    let h = terrain_height(0u, wp, sp.dir);
    let t1 = tangent_x(sp.dir);
    let t2 = cross(sp.dir, t1);
    let nb = normalize(sp.dir * 1.2
        + t1 * (terrain_height(0u, wpos_add(wp, -t1 * 0.6), sp.dir) - terrain_height(0u, wpos_add(wp, t1 * 0.6), sp.dir))
        + t2 * (terrain_height(0u, wpos_add(wp, -t2 * 0.6), sp.dir) - terrain_height(0u, wpos_add(wp, t2 * 0.6), sp.dir)));
    let slope = 1.0 - dot(nb, sp.dir);
    let dens_forest = forest_density(0u, wp, sp.dir, h, slope);
    var amount = (1.0 - dens_forest * 0.75) * (1.0 - smoothstep(0.3, 0.5, slope)) * vegetation_mask(0u, wp);
    let tl = PL.bodies[0].biome0.zw;
    amount *= smoothstep(body_sea(0u) + 1.0, body_sea(0u) + 2.5, h) * (1.0 - smoothstep(tl.x + 50.0, tl.y, climate_height(0u, h, sp.dir)));
    amount *= 0.6 + 0.5 * (fbm3(wp, 3, 6u, 2u, 5u) * 0.5 + 0.5);
    if (rand_u(h0) > amount) { tufts_w[ii] = out; return; }
    // stored in the camera's tangent frame (x, height, z), like G.cam_pos
    out.a = vec4f(flat + rot * (sp.dir * h) + G.cam_pos.xyz, amount);
    out.b = vec4f(rot * nb, keep);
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
