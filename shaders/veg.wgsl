// Vegetation and rocks: GPU-instanced via the culled visible lists.

struct PassU { view_proj: mat4x4f, params: vec4u }; // params.x view index, y is_shadow
struct Instance { pos: vec3f, packed: u32 };
struct Arch { lod_d: vec4f, bound: vec4f, thin: vec4f };

@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> instances: array<Instance>;
@group(2) @binding(1) var<storage, read> visible: array<u32>;
@group(2) @binding(2) var<storage, read> archs: array<Arch>;

struct VIn {
    @location(0) pos: vec3f,
    @location(1) normal: vec4f,  // snorm8x4
    @location(2) color: vec4f,   // unorm8x4
    @location(3) uv: vec2f,
    @location(4) flags: u32,
};

struct VOut {
    // invariant: the depth pre-pass and the depth-equal colour pass must get identical positions
    @invariant @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) mat: u32,
    @location(5) ao: f32,
    @location(6) fade: f32,
    @location(7) @interpolate(flat) seed: u32,
};

fn wind_offset(world: vec3f, weight: f32, phase: f32) -> vec3f {
    let t = G.cam_pos.w;
    let s = G.fog.w;
    let gust = 0.6 + 0.4 * sin(t * 0.35 + world.x * 0.004 + world.z * 0.003);
    let sway = sin(t * 1.3 + phase) * 0.6 + sin(t * 2.7 + phase * 1.7) * 0.25;
    let flutter = sin(t * 7.0 + phase * 5.0 + world.y * 2.0) * 0.08;
    let dir = normalize(vec3f(1.0, 0.0, 0.35));
    return (dir * (sway * gust) + vec3f(0.0, flutter, 0.0) + dir.zxy * flutter) * weight * s;
}

@vertex
fn vs(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    let id = visible[ii];
    let inst = instances[id];
    let arch = archs[inst.packed & 0xffu];
    let d = length(inst.pos - G.cam_pos.xyz);
    let base_scale = f32(inst.packed >> 16u) / 16383.75;
    // far thinning: the surviving instances are drawn larger (see veg_thin in common.wgsl)
    let scale = base_scale * max(veg_thin(d, arch.bound.y * base_scale, arch.thin.xy, id), 1.0);
    let ang = f32((inst.packed >> 8u) & 0xffu) / 255.0 * 6.2831853;
    let cs = cos(ang);
    let sn = sin(ang);
    let lp = v.pos * scale;
    let rp = vec3f(lp.x * cs - lp.z * sn, lp.y, lp.x * sn + lp.z * cs);
    let n = vec3f(v.normal.x * cs - v.normal.z * sn, v.normal.y, v.normal.x * sn + v.normal.z * cs);
    let phase = f32(id % 97u) * 0.37;
    let world = inst.pos + rp + wind_offset(inst.pos + rp, v.color.a * (0.25 + 0.2 * scale), phase);
    let rel = world - G.cam_pos.xyz;
    var o: VOut;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = n;
    let tint = 0.88 + 0.24 * rand_u(id * 3u + 1u);
    o.color = v.color.rgb * tint;
    o.uv = v.uv;
    o.mat = v.flags & 0xffu;
    o.ao = f32((v.flags >> 8u) & 0xffu) / 255.0;
    // Far trees dissolve into the terrain canopy layer.
    o.fade = 1.0 - smoothstep(arch.lod_d.w * 0.85, arch.lod_d.w, d);
    o.seed = id;
    return o;
}

fn leaf_mask(uv: vec2f, mat: u32, seed: u32) -> f32 {
    let p = uv - 0.5;
    if (mat == 1u) {
        // cluster of 6 leaves radiating from the centre
        var m = 0.0;
        let rot = rand_u(seed) * 6.28;
        for (var i = 0u; i < 6u; i++) {
            let a = f32(i) * 1.047 + rot;
            let dir = vec2f(cos(a), sin(a));
            let q = p - dir * 0.22;
            let along = dot(q, dir);
            let across = dot(q, vec2f(-dir.y, dir.x));
            let e = (along * along) / 0.045 + (across * across) / 0.012;
            m = max(m, 1.0 - e);
        }
        return m;
    } else if (mat == 2u) {
        // needle spray: a twig with angled needles
        let x = abs(p.x);
        let r = length(p);
        if (r > 0.5) { return 0.0; }
        let stem = 1.0 - x / 0.03;
        let needle = 1.0 - abs(fract((uv.y + x * 1.2) * 11.0) - 0.5) / 0.18;
        return max(stem, needle * (1.0 - smoothstep(0.35, 0.5, r)));
    } else if (mat == 4u) {
        // fern frond: leaflets across the width
        let x = abs(uv.x - 0.5);
        let stem = 1.0 - x / 0.04;
        let leaflet = 1.0 - abs(fract(uv.y * 14.0 + x * 2.0) - 0.5) / 0.3;
        return max(stem, leaflet * (1.0 - smoothstep(0.38, 0.5, x)));
    }
    return 1.0;
}

struct FOut { @location(0) color: vec4f };

fn shade(i: VOut, front: bool) -> vec3f {
    let dist = length(i.rel);
    var n = normalize(i.normal);
    let foliage = i.mat == 1u || i.mat == 2u || i.mat == 3u || i.mat == 4u || i.mat == 6u;
    var albedo = i.color;
    if (i.mat == 0u) {
        // procedural bark
        let b = fbm(vec2f(i.uv.x * 6.0, i.uv.y * 1.5), 3u, 7u);
        albedo *= 0.75 + 0.35 * b;
    } else if (i.mat == 5u) {
        let wp = i.rel + G.cam_pos.xyz;
        let b = fbm(wp.xz * 1.3 + vec2f(wp.y), 3u, 9u);
        albedo *= 0.8 + 0.3 * b;
        // moss on top
        albedo = mix(albedo, vec3f(0.16, 0.24, 0.07), smoothstep(0.55, 0.9, n.y) * 0.7);
    }
    let L = G.sun_dir.xyz;
    var sh = shadow_factor(i.rel, n, dist);
    if (foliage) { sh = mix(0.3, 1.0, sh); } // light leaks through foliage
    var ndl = dot(n, L);
    var diffuse: f32;
    var trans = 0.0;
    if (foliage) {
        diffuse = clamp(ndl * 0.6 + 0.4, 0.0, 1.0);
        let vdir = -i.rel / max(dist, 1e-3);
        trans = pow(max(dot(-vdir, L), 0.0), 4.0) * 0.6;
    } else {
        diffuse = max(ndl, 0.0);
    }
    let sun = G.sun_color.rgb * G.sun_dir.w;
    // Under-canopy ambient: bark and low foliage see mostly leaves, not sky.
    let height01 = clamp(i.ao, 0.0, 1.0);
    let canopy_occ = select(1.0, mix(0.35, 1.0, height01 * height01), i.mat == 0u || i.mat == 4u);
    let leaf_bounce = vec3f(0.6, 0.85, 0.45);
    let amb = sky_ambient(n) * i.ao * canopy_occ * mix(leaf_bounce, vec3f(1.0), height01);
    let sun_occ = select(mix(0.6, 1.0, i.ao), 0.2 + 0.8 * i.ao, foliage);
    var col = albedo * (amb + sun * (diffuse * sh * sun_occ));
    col += albedo * vec3f(0.9, 1.1, 0.5) * sun * trans * sh * i.ao * 0.7;
    return apply_fog(col, i.rel);
}

// Coverage of a fragment. The one place that decides which pixels vegetation
// covers: used by the colour pass and by the depth pre-pass, which must agree.
fn veg_alpha(i: VOut) -> f32 {
    var a = leaf_mask(i.uv, i.mat, i.seed);
    if (i.mat == 1u || i.mat == 2u || i.mat == 4u) {
        if (G.misc.w > 0.5) {
            // sharpen for alpha-to-coverage
            a = clamp((a - 0.0) / max(fwidth(a), 1e-4) + 0.5, 0.0, 1.0);
        } else {
            a = select(0.0, 1.0, a > 0.0);
        }
    }
    return a * i.fade;
}

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    let a = veg_alpha(i);
    if (a < 0.02) { discard; }
    return FOut(vec4f(shade(i, front), a));
}

// Depth pre-pass: coverage only (colour writes are masked off by the pipeline).
@fragment
fn fs_depth(i: VOut) -> FOut {
    let a = veg_alpha(i);
    if (a < 0.02) { discard; }
    return FOut(vec4f(0.0, 0.0, 0.0, a));
}

// Colour pass after the pre-pass: depth test is EQUAL, so coverage is already decided.
@fragment
fn fs_equal(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    return FOut(vec4f(shade(i, front), 1.0));
}

@fragment
fn fs_shadow(i: VOut) {
    let a = leaf_mask(i.uv, i.mat, i.seed);
    if (a < 0.0 || i.fade < 0.5) { discard; }
}
