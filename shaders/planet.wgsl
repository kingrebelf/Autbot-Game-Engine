// ---------------------------------------------------------------------------
// Planet support, appended to common.wgsl for every shader module.
//
//  - Bodies (planets/moons) with their terrain recipes, as a uniform block.
//  - Fixed-point world positions (WPos) and 3D lattice noise that is exact at
//    any planet radius. Twin of src/procgen.rs: keep the two in step.
//  - The terrain recipe interpreter, stamps, forest density.
//  - Cube-sphere node maths shared by terrain, water and grass.
//
// Frames: "render" space is a camera-relative tangent frame of the body the
// camera is on (+Y is up at the camera, to within a fraction of a degree).
// "Body" space is fixed to a body (origin at its centre, +Y = north pole).
// ---------------------------------------------------------------------------

struct Body {
    center: vec4f,   // xyz centre, camera-relative, render frame; w = datum radius (m)
    rot0: vec4f,     // columns of the body -> render rotation; rot0.w = sea level
    rot1: vec4f,     // rot1.w = seed (bits)
    rot2: vec4f,     // rot2.w = polar climate offset (m)
    cam_i: vec4i,    // camera position in body space, integer metres; w = flags (1 water, 2 vegetation, 4 atmosphere)
    cam_f: vec4f,    // fraction of the camera position; w = base terrain height
    layers: vec4u,   // x first layer, y layer count, z forest k | n << 16, w conifer k | n << 16
    biome0: vec4f,   // forest lo, forest hi, treeline lo, treeline hi
    biome1: vec4f,   // conifer lo, conifer hi, snow lo, snow hi
    tint_a: vec4f,   // surface colours of bodies without vegetation
    tint_b: vec4f,
};

struct Layer {
    u: vec4u,        // noise | remap << 8 | op << 16 | (mask + 1) << 24, k, n, octaves
    v: vec4f,        // amplitude, lo, hi, power
    w: vec4f,        // bias, mask_bias, mask_scale, target
    x: vec4f,        // blend_lo, blend_hi, seed (bits), unused
};

// One quadtree node of a cube-sphere face.
struct Node {
    center_rel: vec3f,  // node centre on the datum sphere, camera-relative, render frame
    half: f32,          // half size in face (u,v) units
    uv0: vec2f,         // face coordinates of the centre, in [-1,1]
    morph_start: f32,
    morph_end: f32,
    pos_i: vec3i,       // node centre in body space, integer metres
    info: u32,          // face | body << 4 | level << 8 | has_water << 31
    pos_f: vec3f,       // fraction of the node centre
    cell: f32,          // grid cell size in metres
};

struct Planets {
    bodies: array<Body, 8>,
    layers: array<Layer, 96>,
    grass: Node,        // reference point of the grass lattice (the camera's cell)
    grass_cell: vec4i,  // camera cell x, y on its face; w = face
};

struct StampGpu { ci: vec4i, cf: vec4f, p: vec4f }; // centre (int, body index), (fraction, radius), (height, kind, falloff, _)

@group(0) @binding(1) var<storage, read> stamps: array<StampGpu>;
@group(0) @binding(9) var<uniform> PL: Planets;

// ----------------------------------------------------------------- positions

struct WPos { i: vec3i, f: vec3f };

fn wpos_add(p: WPos, d: vec3f) -> WPos {
    let t = p.f + d;
    let fl = floor(t);
    return WPos(p.i + vec3i(fl), t - fl);
}

fn body_rot(b: u32) -> mat3x3f {
    return mat3x3f(PL.bodies[b].rot0.xyz, PL.bodies[b].rot1.xyz, PL.bodies[b].rot2.xyz);
}

// Body-space position of a camera-relative render-frame point. Use this for
// any world-anchored noise: it does not move when the camera does.
fn wpos_from_rel(b: u32, rel: vec3f) -> WPos {
    let t = PL.bodies[b].cam_f.xyz + rel * body_rot(b);
    let fl = floor(t);
    return WPos(PL.bodies[b].cam_i.xyz + vec3i(fl), t - fl);
}

// Up vector (render frame) and altitude above the datum for a camera-relative
// point, on the body the camera is on.
fn local_up(rel: vec3f) -> vec3f { return normalize(rel - G.planet.xyz); }
fn altitude(rel: vec3f) -> f32 { return length(rel - G.planet.xyz) - G.planet.w; }

// Rotate v by the smallest rotation that takes +Y to `up` (and back).
fn align_from_y(v: vec3f, up: vec3f) -> vec3f {
    let a = vec3f(up.z, 0.0, -up.x);
    return v * up.y + cross(a, v) + a * (dot(a, v) / (1.0 + max(up.y, -0.999)));
}
fn align_to_y(v: vec3f, up: vec3f) -> vec3f {
    let a = vec3f(-up.z, 0.0, up.x);
    return v * up.y + cross(a, v) + a * (dot(a, v) / (1.0 + max(up.y, -0.999)));
}

fn tangent_x(up: vec3f) -> vec3f {
    let a = select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), abs(up.y) < 0.9);
    return normalize(cross(a, up));
}

// ----------------------------------------------------------------- noise

fn hash3(c: vec3i, s: u32) -> u32 {
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u) ^ (bitcast<u32>(c.z) * 0xcb1ab31fu) ^ (s * 0x9e3779b1u);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    h ^= h >> 15u;
    return h;
}

fn hashf3(c: vec3i, s: u32) -> f32 {
    return f32(hash3(c, s) >> 8u) * (1.0 / 16777216.0);
}

struct Lattice { c: vec3i, f: vec3f };

// Cell and in-cell fraction of p on a lattice of wavelength 2^n / k metres.
fn lattice(p: WPos, k: i32, n: u32, shift: vec3i) -> Lattice {
    let fk = p.f * f32(k);
    let fi = floor(fk);
    let a = p.i * k + vec3i(fi) + shift;
    let mask = (1i << n) - 1i;
    return Lattice(a >> vec3u(n), (vec3f(a & vec3i(mask)) + (fk - fi)) * (1.0 / f32(1u << n)));
}

// 3D value noise with analytic derivatives: (value in [-1,1], gradient per cell).
fn vnoise3_raw(p: WPos, k: i32, n: u32, s: u32, shift: vec3i) -> vec4f {
    let l = lattice(p, k, n, shift);
    let c = l.c;
    let f = l.f;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let v000 = hashf3(c, s) * 2.0 - 1.0;
    let v100 = hashf3(c + vec3i(1, 0, 0), s) * 2.0 - 1.0;
    let v010 = hashf3(c + vec3i(0, 1, 0), s) * 2.0 - 1.0;
    let v110 = hashf3(c + vec3i(1, 1, 0), s) * 2.0 - 1.0;
    let v001 = hashf3(c + vec3i(0, 0, 1), s) * 2.0 - 1.0;
    let v101 = hashf3(c + vec3i(1, 0, 1), s) * 2.0 - 1.0;
    let v011 = hashf3(c + vec3i(0, 1, 1), s) * 2.0 - 1.0;
    let v111 = hashf3(c + vec3i(1, 1, 1), s) * 2.0 - 1.0;
    let x00 = v000 + (v100 - v000) * u.x;
    let x10 = v010 + (v110 - v010) * u.x;
    let x01 = v001 + (v101 - v001) * u.x;
    let x11 = v011 + (v111 - v011) * u.x;
    let y0 = x00 + (x10 - x00) * u.y;
    let y1 = x01 + (x11 - x01) * u.y;
    let v = y0 + (y1 - y0) * u.z;
    let ax = (v100 - v000) + ((v110 - v010) - (v100 - v000)) * u.y;
    let bx = (v101 - v001) + ((v111 - v011) - (v101 - v001)) * u.y;
    let dx = du.x * (ax + (bx - ax) * u.z);
    let ay = x10 - x00;
    let dy = du.y * (ay + ((x11 - x01) - ay) * u.z);
    let dz = du.z * (y1 - y0);
    return vec4f(v, dx, dy, dz);
}

fn vnoise3(p: WPos, k: i32, n: u32, s: u32) -> vec4f {
    return vnoise3_raw(p, k, n, s, vec3i(0));
}

// Detail limit for the current shader invocation: noise octaves with a
// wavelength below this many metres are faded out (0 = full detail). The
// terrain vertex shader sets it from the distance to the camera, so far
// terrain does not pay for (or alias on) detail its grid cannot show.
var<private> g_lmin: f32 = 0.0;

fn octave_weight(k: i32, n: u32, o: u32) -> f32 {
    if (g_lmin <= 0.0) { return 1.0; }
    let wl = exp2(f32(n) - f32(o)) / f32(k);
    return clamp(wl / g_lmin - 1.0, 0.0, 1.0);
}

fn noise_octave(p: WPos, k: i32, n: u32, o: u32, s: u32) -> vec4f {
    var ko = k;
    var no = 0u;
    if (n >= o) { no = n - o; } else { ko = k << (o - n); }
    let unit = (1i << no) >> 4u;
    let shift = vec3i(unit * i32((o * 6u) & 15u), unit * i32((o * 11u) & 15u), unit * i32((o * 13u) & 15u));
    return vnoise3_raw(p, ko, no, s + o, shift);
}

fn fbm3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        a += b * w * noise_octave(p, k, n, o, s).x;
        b *= 0.5;
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

fn ridged3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        a += b * w * (1.0 - 2.0 * abs(noise_octave(p, k, n, o, s).x));
        b *= 0.5;
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

fn erosion3(p: WPos, k: i32, n: u32, octaves: u32, s: u32, up: vec3f) -> f32 {
    var a = 0.0;
    var b = 1.0;
    var d = vec3f(0.0);
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        let nz = noise_octave(p, k, n, o, s) * w;
        let g = nz.yzw;
        d += g - up * dot(g, up);
        a += b * nz.x / (1.0 + dot(d, d));
        b *= 0.5;
    }
    return a;
}

fn craters3(p: WPos, k: i32, n: u32, octaves: u32, s: u32) -> f32 {
    var a = 0.0;
    var b = 1.0;
    for (var o = 0u; o < octaves; o++) {
        let w = octave_weight(k, n, o);
        if (w <= 0.0) { break; }
        var ko = k;
        var no = 0u;
        if (n >= o) { no = n - o; } else { ko = k << (o - n); }
        let l = lattice(p, ko, no, vec3i(0));
        let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
        var best = 9.0;
        for (var dz = 0; dz < 2; dz++) {
            for (var dy = 0; dy < 2; dy++) {
                for (var dx = 0; dx < 2; dx++) {
                    let off = base + vec3i(dx, dy, dz);
                    let h = hash3(l.c + off, s + o);
                    let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.5 / 1023.0) + 0.25;
                    let r = 0.16 + 0.26 * f32(h >> 30u) * (1.0 / 3.0);
                    best = min(best, length(vec3f(off) + jit - l.f) / r);
                }
            }
        }
        let bowl = select(0.0, best * best - 1.0, best < 1.0);
        let rim = 0.3 * (1.0 - smoothstep(1.0, 1.5, best)) * smoothstep(0.7, 1.0, best);
        a += b * w * (bowl + rim);
        b *= 0.5;
    }
    return a;
}

// 3D cellular noise: (distance to the nearest feature point, cell id 0..1).
fn cellular3(p: WPos, k: i32, n: u32, s: u32) -> vec2f {
    let l = lattice(p, k, n, vec3i(0));
    let base = vec3i(select(vec3f(0.0), vec3f(-1.0), l.f < vec3f(0.5)));
    var best = 9.0;
    var id = 0.0;
    for (var dz = 0; dz < 2; dz++) {
        for (var dy = 0; dy < 2; dy++) {
            for (var dx = 0; dx < 2; dx++) {
                let off = base + vec3i(dx, dy, dz);
                let h = hash3(l.c + off, s);
                let jit = vec3f(f32(h & 0x3ffu), f32((h >> 10u) & 0x3ffu), f32((h >> 20u) & 0x3ffu)) * (0.7 / 1023.0) + 0.15;
                let d = length(vec3f(off) + jit - l.f);
                if (d < best) { best = d; id = f32(h >> 24u) / 255.0; }
            }
        }
    }
    return vec2f(best, id);
}

// ----------------------------------------------------------------- terrain recipes

fn body_sea(b: u32) -> f32 { return PL.bodies[b].rot0.w; }
fn body_seed(b: u32) -> u32 { return bitcast<u32>(PL.bodies[b].rot1.w); }
fn body_flags(b: u32) -> u32 { return u32(PL.bodies[b].cam_i.w); }

// Height above the datum radius at p (a point on the datum sphere of body b,
// in body space) with up = normalize(p). Twin of BodyData::height_base.
fn terrain_height_base(b: u32, p: WPos, up: vec3f) -> f32 {
    var h = PL.bodies[b].cam_f.w;
    let sea = body_sea(b);
    let first = PL.bodies[b].layers.x;
    let count = PL.bodies[b].layers.y;
    var reg: array<f32, 12>;
    for (var i = 0u; i < count; i++) {
        let l = PL.layers[first + i];
        let noise = l.u.x & 0xffu;
        let remap = (l.u.x >> 8u) & 0xffu;
        let op = (l.u.x >> 16u) & 0xffu;
        let mask = l.u.x >> 24u;
        var mf = 1.0;
        if (mask > 0u) { mf = l.w.y + l.w.z * reg[mask - 1u]; }
        if (mf == 0.0) { continue; }
        let k = i32(l.u.y);
        let n = l.u.z;
        let oct = l.u.w;
        let s = bitcast<u32>(l.x.z);
        var v = 0.0;
        if (noise == 1u) { v = erosion3(p, k, n, oct, s, up); }
        else if (noise == 2u) { v = ridged3(p, k, n, oct, s); }
        else if (noise == 3u) { v = craters3(p, k, n, oct, s); }
        else { v = fbm3(p, k, n, oct, s); }
        if (remap == 1u) { v = smoothstep(l.v.y, l.v.z, v); }
        else if (remap == 2u) { v = max(v * 0.5 + 0.5, 0.0); }
        else if (remap == 3u) { v = 1.0 - smoothstep(l.v.y, l.v.z, abs(v)); }
        if (l.v.w != 1.0) { v = pow(max(v, 0.0), l.v.w); }
        if (op == 1u) {
            reg[i] = v * mf;
        } else if (op == 2u) {
            reg[i] = v;
            var t = v * mf;
            if (l.x.y > l.x.x) { t *= smoothstep(sea + l.x.x, sea + l.x.y, h); }
            h = mix(h, sea + l.w.w, clamp(t, 0.0, 1.0));
        } else {
            reg[i] = v;
            h += l.v.x * (v + l.w.x) * mf;
        }
    }
    return h;
}

fn terrain_height(b: u32, p: WPos, up: vec3f) -> f32 {
    var h = terrain_height_base(b, p, up);
    let n = u32(G.world.w);
    for (var i = 0u; i < n; i++) {
        let st = stamps[i];
        if (st.ci.w != i32(b)) { continue; }
        let d = length(vec3f(p.i - st.ci.xyz) + (p.f - st.cf.xyz));
        let t = 1.0 - smoothstep(st.cf.w, st.cf.w + max(st.p.z, 0.01), d);
        if (t <= 0.0) { continue; }
        if (st.p.y < 0.5) { h = mix(h, st.p.x, t); } else if (st.p.y < 1.5) { h += st.p.x * t; }
    }
    return h;
}

// 1 where vegetation may grow, 0 inside flatten/clear edits.
fn vegetation_mask(b: u32, p: WPos) -> f32 {
    var m = 1.0;
    let n = u32(G.world.w);
    for (var i = 0u; i < n; i++) {
        let st = stamps[i];
        if (st.ci.w != i32(b) || (st.p.y > 0.5 && st.p.y < 1.5)) { continue; }
        let extra = select(st.p.z * 0.5, 0.0, st.p.y >= 1.5);
        let d = length(vec3f(p.i - st.ci.xyz) + (p.f - st.cf.xyz));
        m = min(m, smoothstep(st.cf.w + extra * 0.6, st.cf.w + extra + 2.0, d));
    }
    return m;
}

// Height used for the tree line and snow line: colder towards the poles.
fn climate_height(b: u32, h: f32, up: vec3f) -> f32 {
    return h + PL.bodies[b].rot2.w * smoothstep(0.6, 0.97, abs(up.y));
}

// Forest density in [0,1]; slope = 1 - dot(normal, up). `up` is in body space.
fn forest_density(b: u32, p: WPos, up: vec3f, h: f32, slope: f32) -> f32 {
    if ((body_flags(b) & 2u) == 0u) { return 0.0; }
    let kn = PL.bodies[b].layers.z;
    let bi = PL.bodies[b].biome0;
    let n = fbm3(p, i32(kn & 0xffffu), kn >> 16u, 4u, body_seed(b) ^ 0x77u) * 0.5 + 0.5;
    var d = smoothstep(bi.x, bi.y, n);
    d *= 1.0 - smoothstep(bi.z, bi.w, climate_height(b, h, up));
    d *= smoothstep(body_sea(b) + 1.5, body_sea(b) + 5.0, h);
    d *= 1.0 - smoothstep(0.45, 0.75, slope);
    // natural clearings and glades inside the forest
    d *= 1.0 - smoothstep(0.60, 0.72, fbm3(p, 3, 9u, 3u, body_seed(b) ^ 0x79u) * 0.5 + 0.5);
    return d * vegetation_mask(b, p);
}

fn conifer_factor(b: u32, p: WPos, up: vec3f, h: f32) -> f32 {
    let kn = PL.bodies[b].layers.w;
    let bi = PL.bodies[b].biome1;
    let n = fbm3(p, i32(kn & 0xffffu), kn >> 16u, 3u, body_seed(b) ^ 0x88u);
    return clamp(smoothstep(bi.x, bi.y, climate_height(b, h, up)) + n * 0.6, 0.0, 1.0);
}

// ----------------------------------------------------------------- cube sphere

fn face_n(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, -1.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 0.0, -1.0));
    return t[f];
}
fn face_u(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(0.0, 0.0, -1.0), vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(-1.0, 0.0, 0.0));
    return t[f];
}
fn face_v(f: u32) -> vec3f {
    var t = array<vec3f, 6>(vec3f(0.0, 1.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, -1.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 1.0, 0.0));
    return t[f];
}

struct SpherePoint {
    off: vec3f,   // offset from the reference point on the unit sphere (body space), computed without cancellation
    dir: vec3f,   // unit direction from the body centre
};

// The point at face coordinates uv0 + duv, relative to the point at uv0.
// Faces use a tangent warp (cube point = N + tan(u pi/4) U + tan(v pi/4) V),
// which keeps cells nearly uniform; all differences are formed analytically
// so a 1 m grid stays exact on a planet of any size.
fn sphere_point(uv0: vec2f, face: u32, duv: vec2f) -> SpherePoint {
    let q = 0.78539816;
    let n = face_n(face);
    let u = face_u(face);
    let v = face_v(face);
    let t0 = tan(uv0 * q);
    let c0 = n + u * t0.x + v * t0.y;
    let dt = sin(duv * q) / (cos((uv0 + duv) * q) * cos(uv0 * q));
    let d = u * dt.x + v * dt.y;
    let l0sq = dot(c0, c0);
    let l0 = sqrt(l0sq);
    let e = (2.0 * dot(c0, d) + dot(d, d)) / l0sq;
    let s = sqrt(1.0 + e);
    let delta = (d - c0 * (e / (1.0 + s))) / (l0 * s);
    return SpherePoint(delta, normalize(c0 / l0 + delta));
}

struct GridPoint {
    off: vec3f,   // metres from the node centre on the datum sphere (body space)
    dir: vec3f,   // up, body space
    wp: WPos,     // position on the datum sphere, body space
};

// Vertex g (0..32 on each axis) of a node's shared grid.
fn node_grid(node: Node, g: vec2f) -> GridPoint {
    let b = (node.info >> 4u) & 15u;
    let sp = sphere_point(node.uv0, node.info & 15u, (g.yx / 16.0 - 1.0) * node.half);
    let off = sp.off * PL.bodies[b].center.w;
    return GridPoint(off, sp.dir, wpos_add(WPos(node.pos_i, node.pos_f), off));
}
