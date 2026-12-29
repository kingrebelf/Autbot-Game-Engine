// GPU skinning (src/skin.rs). One dispatch a frame (one per 1 GB of entity vertices) skins every animated entity that needs a new pose:
// each job reads a model's bind-space vertices and the instance's bone palette (world * inverse bind) and
// writes position and normal into the instance's own range of the entity vertex buffer. Colour, uv and
// flags of the destination vertex are left as they are (they were copied there with the rest pose).

struct Src {
    px: f32,
    py: f32,
    pz: f32,
    normal: u32,   // snorm8x3, high byte kept
    bones: vec2<u32>,   // 4 x u16
    weights: vec2<u32>, // 4 x unorm16
}

struct Job {
    dst: u32,   // first vertex of the instance in the part of the entity vertex buffer that is bound
    src: u32,   // first bind-space vertex of the model
    count: u32, // vertices
    pal: u32,   // first palette matrix of the instance
    wg0: u32,   // first workgroup of this job in its dispatch (its jobs are sorted by it)
    mofs: u32,  // first of the model's morph offsets (one per vertex and one more), or 0xffffffff: no morphs
    mw: u32,    // first of the instance's morph weights
    cmap: u32,  // first word of the model's cloth map (2 a vertex), or 0xffffffff
    cofs: u32,  // first word of the instance's cloth offsets (8 a proxy particle), or 0xffffffff
    p0: u32,
    p1: u32,
    p2: u32,
}

struct Morph {
    tgt: u32,
    dpx: f32,
    dpy: f32,
    dpz: f32,
    dnx: f32,
    dny: f32,
    dnz: f32,
    p0: u32,
}

struct Params {
    njobs: u32,
    wg_x: u32,  // workgroups per row of the dispatch
    total: u32, // workgroups in all
    first: u32, // this dispatch's first job
}

@group(0) @binding(0) var<storage, read> src: array<Src>;
@group(0) @binding(1) var<storage, read> pal: array<mat4x4<f32>>;
@group(0) @binding(2) var<storage, read> jobs: array<Job>;
// a window of the entity vertex buffer (skin.rs `Windows`) as words: 8 per vertex (pos.xyz, normal, colour, uv.xy, flags)
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;
@group(0) @binding(4) var<uniform> prm: Params;
@group(0) @binding(5) var<storage, read> mofs: array<u32>;
@group(0) @binding(6) var<storage, read> morphs: array<Morph>;
@group(0) @binding(7) var<storage, read> mw: array<f32>;
// cloth and hair simulation (src/cloth): models' vertex -> particle maps and instances' particle offsets
@group(0) @binding(8) var<storage, read> cloth: array<u32>;

fn cloth_at(o: u32) -> vec3<f32> {
    return vec3<f32>(bitcast<f32>(cloth[o]), bitcast<f32>(cloth[o + 1u]), bitcast<f32>(cloth[o + 2u]));
}

fn snorm8(x: u32) -> f32 {
    let b = i32(x & 0xffu);
    let s = select(b, b - 256, b > 127);
    return f32(s) / 127.0;
}

fn pack8(x: f32) -> u32 {
    // round half away from zero, like Rust's f32::round (treegen::pack_snorm)
    let v = clamp(x, -1.0, 1.0) * 127.0;
    let r = i32(sign(v) * floor(abs(v) + 0.5));
    return u32(r) & 0xffu;
}

@compute @workgroup_size(64)
fn skin(@builtin(workgroup_id) wg: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let w = wg.x + wg.y * prm.wg_x;
    if (w >= prm.total || prm.njobs == 0u) {
        return;
    }
    // the last job that starts at or before this workgroup
    var lo = prm.first;
    var hi = prm.first + prm.njobs;
    while (hi - lo > 1u) {
        let mid = (lo + hi) / 2u;
        if (jobs[mid].wg0 <= w) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let j = jobs[lo];
    let i = (w - j.wg0) * 64u + li;
    if (i >= j.count) {
        return;
    }
    let s = src[j.src + i];
    let b = vec4<u32>(s.bones.x & 0xffffu, s.bones.x >> 16u, s.bones.y & 0xffffu, s.bones.y >> 16u);
    let wt = vec4<f32>(f32(s.weights.x & 0xffffu), f32(s.weights.x >> 16u), f32(s.weights.y & 0xffffu), f32(s.weights.y >> 16u)) / 65535.0;
    var m = mat4x4<f32>(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(0.0));
    for (var k = 0u; k < 4u; k++) {
        if (wt[k] > 0.0) {
            m += pal[j.pal + b[k]] * wt[k];
        }
    }
    // morph targets (blend shapes) first, in bind space
    var p0 = vec3<f32>(s.px, s.py, s.pz);
    var n0 = vec3<f32>(snorm8(s.normal), snorm8(s.normal >> 8u), snorm8(s.normal >> 16u));
    if (j.mofs != 0xffffffffu) {
        let a = mofs[j.mofs + i];
        let e = mofs[j.mofs + i + 1u];
        for (var k = a; k < e; k++) {
            let d = morphs[k];
            let w = mw[j.mw + d.tgt];
            p0 += vec3<f32>(d.dpx, d.dpy, d.dpz) * w;
            n0 += vec3<f32>(d.dnx, d.dny, d.dnz) * w;
        }
    }
    var p = (m * vec4<f32>(p0, 1.0)).xyz;
    // normals by the inverse transpose (the cofactor matrix, signed by the determinant), so that non-uniform
    // scale keeps them perpendicular to the surface
    let c0 = m[0].xyz;
    let c1 = m[1].xyz;
    let c2 = m[2].xyz;
    let cof = mat3x3<f32>(cross(c1, c2), cross(c2, c0), cross(c0, c1));
    let det = dot(c0, cross(c1, c2));
    var n = cof * n0 * select(1.0, -1.0, det < 0.0);
    let l = length(n);
    if (l > 1e-12) {
        n = n / l;
    } else {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    // cloth: the offsets of up to three proxy particles, weighted, after the bones (model space)
    if (j.cofs != 0xffffffffu) {
        let e0 = cloth[j.cmap + 2u * i];
        let e1 = cloth[j.cmap + 2u * i + 1u];
        if (e0 != 0xffffffffu) {
            let ids = vec3<u32>(e0 & 0xffffu, e0 >> 16u, e1 & 0xffffu);
            // (weights that add up to more than 255: counted from the other end, for what lies on this cloth: src/cloth/sim.rs `laid_over`)
            var wq = vec2<u32>((e1 >> 16u) & 0xffu, e1 >> 24u);
            let over = wq.x + wq.y > 255u;
            if (over) {
                wq = vec2<u32>(255u) - wq;
            }
            let wa = f32(wq.x) / 255.0;
            let wb = f32(wq.y) / 255.0;
            let ws = vec3<f32>(wa, wb, max(1.0 - wa - wb, 0.0));
            var dp = vec3<f32>(0.0);
            var dn = vec3<f32>(0.0);
            for (var k = 0u; k < 3u; k++) {
                let o = j.cofs + ids[k] * 8u;
                dp += cloth_at(o) * ws[k];
                dn += cloth_at(o + 4u) * ws[k];
            }
            p += dp + select(vec3<f32>(0.0), dn * 0.011, over);
            let nn = n + dn;
            if (dot(nn, nn) > 1e-8) {
                n = normalize(nn);
            }
        }
    }
    let o = (j.dst + i) * 8u;
    dst[o] = bitcast<u32>(p.x);
    dst[o + 1u] = bitcast<u32>(p.y);
    dst[o + 2u] = bitcast<u32>(p.z);
    dst[o + 3u] = pack8(n.x) | (pack8(n.y) << 8u) | (pack8(n.z) << 16u) | (s.normal & 0xff000000u);
}
