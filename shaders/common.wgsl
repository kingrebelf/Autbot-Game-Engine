// ---------------------------------------------------------------------------
// Shared declarations. Prepended to every shader module by the renderer.
// The procedural world functions mirror src/noise.rs exactly.
// ---------------------------------------------------------------------------

struct Globals {
    view_proj: mat4x4f,        // camera-relative (camera at origin)
    inv_view_proj: mat4x4f,
    cascade_vp: array<mat4x4f, 4>, // camera-relative light matrices
    cam_pos: vec4f,            // xyz world position, w = time (s)
    sun_dir: vec4f,            // xyz towards sun, w = sun intensity
    sun_color: vec4f,          // rgb, w = ambient intensity
    fog: vec4f,                // x density, y height falloff, z exposure, w wind strength
    screen: vec4f,             // w, h, 1/w, 1/h
    lod: vec4f,                // x lod0->1, y lod1->2, z lod2->3, w tree max distance
    world: vec4f,              // x size, y water level, z seed (as float bits), w stamp count
    cascade_splits: vec4f,
    misc: vec4f,               // x canopy height, y grass radius, z shadow strength, w debug
    frustum: array<vec4f, 6>,
    prev_view_proj: mat4x4f,   // last frame's unjittered view-proj, relative to last frame's camera
    cam_delta: vec4f,          // xyz = camera move since last frame, w = frame index
    jitter: vec4f,             // xy = this frame's sub-pixel jitter in NDC, zw = last frame's
    post: vec4f,               // x exposure compensation, y saturation, z vignette, w output is srgb
    light: vec4f,              // x ao strength, y bounce strength, z mist density, w feedback valid
    light2: vec4f,             // x bloom, y contrast, z sharpen, w exposure adapt rate (1 = snap)
    light3: vec4f,             // x ground height under camera, y tonemapper, z taa on, w white balance
    sky_vp: mat4x4f,           // camera-relative -> top-down sky occlusion map
    sky_occ: vec4f,            // x half extent (m), y map valid, z texel size (m), w strength
};

@group(0) @binding(0) var<uniform> G: Globals;
@group(0) @binding(1) var<storage, read> stamps: array<vec4f>;   // pairs: (x,z,r,h),(kind,falloff,_,_)
@group(0) @binding(2) var shadow_map: texture_depth_2d_array;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var sky_lut: texture_2d<f32>;
@group(0) @binding(5) var lin_sampler: sampler;
@group(0) @binding(6) var fb_gi: texture_2d<f32>;     // last frame: rgb bounce light, a ambient occlusion
@group(0) @binding(7) var fb_depth: texture_2d<f32>;  // last frame: view distance per pixel
@group(0) @binding(8) var sky_map: texture_depth_2d;  // vegetation seen from straight above

const PI: f32 = 3.14159265;

fn seed() -> u32 { return bitcast<u32>(G.world.z); }

fn hash2(ix: i32, iy: i32, s: u32) -> u32 {
    var h = (bitcast<u32>(ix) * 0x8da6b343u) ^ (bitcast<u32>(iy) * 0xd8163841u) ^ (s * 0xcb1ab31fu);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    h ^= h >> 15u;
    return h;
}

fn hashf(ix: i32, iy: i32, s: u32) -> f32 {
    return f32(hash2(ix, iy, s) >> 8u) * (1.0 / 16777216.0);
}

fn vnoise_d(p: vec2f, s: u32) -> vec3f {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let ix = i32(i.x);
    let iy = i32(i.y);
    let a = hashf(ix, iy, s) * 2.0 - 1.0;
    let b = hashf(ix + 1, iy, s) * 2.0 - 1.0;
    let c = hashf(ix, iy + 1, s) * 2.0 - 1.0;
    let d = hashf(ix + 1, iy + 1, s) * 2.0 - 1.0;
    let k1 = b - a;
    let k2 = c - a;
    let k4 = a - b - c + d;
    let v = a + k1 * u.x + k2 * u.y + k4 * u.x * u.y;
    return vec3f(v, du.x * (k1 + k4 * u.y), du.y * (k2 + k4 * u.x));
}

fn rot2(p: vec2f) -> vec2f {
    return vec2f(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y);
}

fn fbm(p_in: vec2f, octaves: u32, s: u32) -> f32 {
    var p = p_in;
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        a += b * vnoise_d(p, s + o).x;
        b *= 0.5;
        p = rot2(p);
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

fn erosion_fbm(p_in: vec2f, octaves: u32, s: u32) -> f32 {
    var p = p_in;
    var a = 0.0;
    var b = 1.0;
    var d = vec2f(0.0);
    for (var o = 0u; o < octaves; o++) {
        let n = vnoise_d(p, s + o);
        d += n.yz;
        a += b * n.x / (1.0 + dot(d, d));
        b *= 0.5;
        p = rot2(p);
    }
    return a;
}

fn terrain_height_base(p: vec2f) -> f32 {
    let s = seed();
    let wl = G.world.y;
    let continental = fbm(p / 21000.0, 3u, s ^ 0x11u);
    let mmask = smoothstep(-0.15, 0.45, fbm(p / 9000.0 + vec2f(17.3), 3u, s ^ 0x22u));
    let e = erosion_fbm(p / 2600.0, 9u, s ^ 0x33u) * 0.5 + 0.5;
    let hills = erosion_fbm(p / 420.0, 5u, s ^ 0x44u);
    let mid = erosion_fbm(p / 1500.0, 4u, s ^ 0x4au);
    let detail = fbm(p / 38.0, 3u, s ^ 0x55u);
    var h = 95.0 + continental * 120.0 + mmask * pow(max(e, 0.0), 1.7) * 1250.0
        + hills * (40.0 + 40.0 * mmask) + mid * 75.0
        + detail * 1.2;
    let r = abs(fbm(p / 7000.0 + vec2f(91.7), 4u, s ^ 0x66u));
    let carve = (1.0 - smoothstep(0.0, 0.045, r)) * (1.0 - mmask * 0.6);
    h = mix(h, wl - 5.0, carve * smoothstep(wl - 10.0, wl + 60.0, h));
    let half = G.world.x * 0.5;
    let edge = (max(abs(p.x), abs(p.y)) - half) / 3000.0;
    let border = smoothstep(-1.0, 0.6, edge);
    return mix(h, wl - 60.0, border);
}

fn terrain_height(p: vec2f) -> f32 {
    var h = terrain_height_base(p);
    let n = u32(G.world.w);
    for (var i = 0u; i < n; i++) {
        let a = stamps[i * 2u];
        let b = stamps[i * 2u + 1u];
        let d = length(p - a.xy);
        let t = 1.0 - smoothstep(a.z, a.z + max(b.y, 0.01), d);
        if (t <= 0.0) { continue; }
        if (b.x < 0.5) { h = mix(h, a.w, t); } else { h += a.w * t; }
    }
    return h;
}

fn terrain_normal(p: vec2f, eps: f32) -> vec3f {
    let hx0 = terrain_height(p - vec2f(eps, 0.0));
    let hx1 = terrain_height(p + vec2f(eps, 0.0));
    let hz0 = terrain_height(p - vec2f(0.0, eps));
    let hz1 = terrain_height(p + vec2f(0.0, eps));
    return normalize(vec3f(hx0 - hx1, 2.0 * eps, hz0 - hz1));
}

// 1 where vegetation may grow, 0 inside flatten/clear edits.
fn vegetation_mask(p: vec2f) -> f32 {
    var m = 1.0;
    let n = u32(G.world.w);
    for (var i = 0u; i < n; i++) {
        let a = stamps[i * 2u];
        let b = stamps[i * 2u + 1u];
        if (b.x > 0.5 && b.x < 1.5) { continue; }
        let extra = select(b.y * 0.5, 0.0, b.x >= 1.5);
        m = min(m, smoothstep(a.z + extra * 0.6, a.z + extra + 2.0, length(p - a.xy)));
    }
    return m;
}

// Natural clearings and glades inside the forest (1 = open ground).
fn clearing(p: vec2f) -> f32 {
    return smoothstep(0.60, 0.72, fbm(p / 170.0 + vec2f(7.7), 3u, seed() ^ 0x79u) * 0.5 + 0.5);
}

fn forest_density(p: vec2f, h: f32, slope: f32) -> f32 {
    let n = fbm(p / 1700.0 + vec2f(3.1), 4u, seed() ^ 0x77u) * 0.5 + 0.5;
    var d = smoothstep(0.30, 0.52, n);
    d *= 1.0 - smoothstep(1050.0, 1300.0, h);
    d *= smoothstep(G.world.y + 1.5, G.world.y + 5.0, h);
    d *= 1.0 - smoothstep(0.45, 0.75, slope);
    d *= 1.0 - clearing(p);
    let half = G.world.x * 0.5;
    if (abs(p.x) > half || abs(p.y) > half) { d = 0.0; }
    return d * vegetation_mask(p);
}

fn conifer_factor(p: vec2f, h: f32) -> f32 {
    let n = fbm(p / 2300.0 + vec2f(41.0), 3u, seed() ^ 0x88u);
    return clamp(smoothstep(260.0, 650.0, h) + n * 0.6, 0.0, 1.0);
}

// ----------------------------------------------------------------- lighting

fn dir_to_lut_uv(d: vec3f) -> vec2f {
    let phi = atan2(d.z, d.x);
    let theta = asin(clamp(d.y, -1.0, 1.0));
    // Upper hemisphere gets most of the resolution.
    let v = 1.0 - sqrt(max(theta, 0.0) / (PI * 0.5));
    return vec2f(phi / (2.0 * PI) + 0.5, select(v * 0.98, 0.98 + 0.02 * clamp(-theta, 0.0, 1.0), theta < 0.0));
}

fn sky_radiance(d: vec3f) -> vec3f {
    let dd = vec3f(d.x, max(d.y, 0.0), d.z);
    return textureSampleLevel(sky_lut, lin_sampler, dir_to_lut_uv(normalize(dd)), 0.0).rgb;
}

fn sky_ambient(n: vec3f) -> vec3f {
    // Cheap irradiance: blend of zenith and horizon sky, weighted by normal.
    let up = sky_radiance(vec3f(0.0, 1.0, 0.0));
    let hor = sky_radiance(normalize(vec3f(G.sun_dir.x, 0.15, G.sun_dir.z)));
    let hor2 = sky_radiance(normalize(vec3f(-G.sun_dir.x, 0.15, -G.sun_dir.z)));
    let t = n.y * 0.5 + 0.5;
    let side = mix(hor2, hor, dot(n.xz, normalize(G.sun_dir.xz + vec2f(1e-4))) * 0.5 + 0.5);
    let ground = vec3f(0.08, 0.07, 0.05) * G.sun_dir.w * max(G.sun_dir.y, 0.0);
    return mix(mix(ground, side, smoothstep(0.0, 0.5, t)), up, smoothstep(0.5, 1.0, t)) * G.sun_color.w;
}

fn shadow_factor(rel_pos: vec3f, n: vec3f, view_dist: f32) -> f32 {
    var c = 0u;
    if (view_dist > G.cascade_splits.x) { c = 1u; }
    if (view_dist > G.cascade_splits.y) { c = 2u; }
    if (view_dist > G.cascade_splits.z) { c = 3u; }
    if (view_dist > G.cascade_splits.w) { return 1.0; }
    let bias_n = n * (0.02 + 0.06 * f32(c * c + c));
    let lp = G.cascade_vp[c] * vec4f(rel_pos + bias_n, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            s += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(f32(x), f32(y)) * texel * 1.25, c, lp.z);
        }
    }
    s /= 9.0;
    let fade = smoothstep(G.cascade_splits.w * 0.85, G.cascade_splits.w, view_dist);
    return mix(mix(1.0, s, G.misc.z), 1.0, fade);
}

fn apply_fog(col: vec3f, rel_pos: vec3f) -> vec3f {
    let dist = length(rel_pos);
    let dir = rel_pos / max(dist, 1e-4);
    let density = G.fog.x;
    let falloff = G.fog.y;
    let cam_h = G.cam_pos.y;
    // Analytic integral of exponential height fog along the ray.
    let dy = rel_pos.y;
    var fog_amt = density * exp(-falloff * max(cam_h - G.world.y, 0.0)) * dist;
    if (abs(dy) > 0.01) {
        fog_amt *= (1.0 - exp(-falloff * dy)) / (falloff * dy);
    }
    let ext = 1.0 - exp(-fog_amt);
    let sun_amt = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 8.0);
    let horizon = sky_radiance(normalize(vec3f(dir.x, max(dir.y, 0.02), dir.z)));
    let inscatter = mix(horizon, horizon + G.sun_color.rgb * G.sun_dir.w * 0.25, sun_amt);
    // Rayleigh-ish blue extinction at very long range (aerial perspective).
    let aerial = 1.0 - exp(-dist * vec3f(0.8e-5, 1.3e-5, 2.2e-5));
    let c = mix(col, horizon, aerial * 0.7);
    return mix(c, inscatter, ext);
}

fn rand_u(x: u32) -> f32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

// Far-distance thinning of instanced vegetation. When an instance would cover
// fewer than `thin.x` pixels, a stable random subset is dropped and the
// survivors are scaled up so the covered area stays the same. Returns the
// scale factor for a surviving instance, or 0 when it is dropped. Used by
// both the culling pass and the vertex shader, which must agree.
// Equivalent distance of an instance at the reference pixel size, with a
// per-instance jitter so a stand of trees does not switch LOD along a line.
// `dist` is the distance to the bounding-sphere centre, `lodp` = Arch.thin.zw.
// Used by the culler and by the vertex shader's cross-fade, which must agree.
fn veg_lod_ds(dist: f32, scale: f32, id: u32, lodp: vec2f) -> f32 {
    let jitter = 1.0 + lodp.y * (rand_u(id * 5u + 2u) - 0.5);
    return dist * G.screen.w * lodp.x / max(scale, 0.5) * jitter;
}

fn veg_thin(dist: f32, radius: f32, thin: vec2f, id: u32) -> f32 {
    if (thin.x <= 0.0) { return 1.0; }
    let px = 2.0 * radius / max(dist * G.screen.w, 1e-6);
    let t = px / thin.x;
    if (t >= 1.0) { return 1.0; }
    let keep = max(t * t, thin.y);
    if (rand_u(id * 7u + 3u) >= keep) { return 0.0; }
    return inverseSqrt(keep);
}
