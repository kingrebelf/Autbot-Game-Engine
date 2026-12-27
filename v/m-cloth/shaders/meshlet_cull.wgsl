// Cluster (meshlet) culling for entity meshes (src/meshlets.rs). One thread per cluster of every instance in a draw
// list; the visible clusters get a slot and a range in their list's part of one index buffer, then `expand` writes
// their triangles there, each index being (slot << 6) | the corner's vertex within the cluster. entity.wgsl
// `vs_cluster` reads the vertex back through the slot. Everything is camera-relative (the camera at the origin).
//
// Lists: 0 the camera's solid entities, 1 its dissolving ones, 2..4 shadow cascades 0..2.

struct Ent { model: mat4x4f, color: vec4f, params: vec4f, shade: vec4f };

struct ListP {
    planes: array<vec4f, 6>,
    // x flags (CONE, HIZ, SMALL), y the list's first index in the index buffer, z, w unused
    info: vec4u,
    // x metres added to every cluster's radius (the shadow pass moves decals 0.15 m), y, z, w unused
    pad: vec4f,
};

struct CullU {
    lists: array<ListP, 5>,
    // the camera's view-projection as drawn (jitter included), camera-relative
    main_vp: mat4x4f,
    // x, y the size drawn at in pixels
    screen: vec4f,
    // x cluster threads, y instance records, z threads per row of the dispatch, w unused
    counts: vec4u,
};

const CONE: u32 = 1u;
const HIZ: u32 = 2u;
const SMALL: u32 = 4u;
// words of a cluster's descriptor (meshlets.rs DESC_WORDS) and where its fields are
const DESC: u32 = 12u;
// args: list l's indexed draw at 5 l, the visible count at VIS_COUNT
const VIS_COUNT: u32 = 25u;
const MAX_EXPAND_GROUPS: u32 = 16384u;

@group(0) @binding(0) var<uniform> U: CullU;
// per instance and list: x entity, y word of the mesh's first descriptor, z clusters | list << 24, w first thread
@group(0) @binding(1) var<storage, read> recs: array<vec4u>;
@group(0) @binding(2) var<storage, read> ents: array<Ent>;
@group(0) @binding(3) var<storage, read> cl: array<u32>;
@group(0) @binding(4) var<storage, read_write> args: array<atomic<u32>>;
// per visible cluster: x entity, y descriptor word, z first index, w triangles
@group(0) @binding(5) var<storage, read_write> vis: array<vec4u>;
@group(0) @binding(6) var<storage, read_write> idx: array<u32>;
// the expand dispatch (x, y, z), bound only for `finalize` (a buffer cannot be bound for writing and read as
// indirect arguments in one dispatch)
@group(0) @binding(7) var<storage, read_write> disp: array<u32>;

struct HizParams {
    prev_view_proj: mat4x4f,
    delta: vec4f,
    size: vec4f,
    proj: vec4f,
};
@group(1) @binding(0) var hiz: texture_2d<f32>;
@group(1) @binding(1) var<uniform> H: HizParams;

// The sphere was hidden behind last frame's depth (anything uncertain is visible). As cull_shared.wgsl `occluded`,
// with two differences that matter for a facade cut into clusters, where a wrong answer is a hole:
// - the sphere's screen box comes from the 8 corners of its bounding cube (`proj * r / depth` is the size of a sphere
//   on the view axis and too small away from it);
// - a level's size is the base size shifted by the level: `textureDimensions(hiz, level)` with a level computed in
//   the shader gave the size of the level above on lavapipe, so the box was read from the wrong texels.
fn occluded(c_now: vec3f, r: f32) -> bool {
    if (H.delta.w < 0.5 || any(vec2f(textureDimensions(hiz, 0)) != H.size.xy)) { return false; }
    let c = c_now + H.delta.xyz;
    let clip = H.prev_view_proj * vec4f(c, 1.0);
    let near_w = clip.w - r;
    if (near_w <= H.size.w * 2.0) { return false; }
    var uv0 = vec2f(1e30);
    var uv1 = vec2f(-1e30);
    for (var k = 0u; k < 8u; k++) {
        let o = vec3f(select(-r, r, (k & 1u) != 0u), select(-r, r, (k & 2u) != 0u), select(-r, r, (k & 4u) != 0u));
        let p = H.prev_view_proj * vec4f(c + o, 1.0);
        if (p.w <= 1e-4) { return false; }
        let uv = p.xy / p.w * vec2f(0.5, -0.5) + 0.5;
        uv0 = min(uv0, uv);
        uv1 = max(uv1, uv);
    }
    if (any(uv0 < vec2f(0.0)) || any(uv1 > vec2f(1.0))) { return false; }
    // (the level from the bound pyramid's own size and mip count)
    let base = textureDimensions(hiz, 0);
    let ext = (uv1 - uv0) * vec2f(base);
    let level = u32(clamp(ceil(log2(max(max(ext.x, ext.y), 1.0))), 0.0, f32(textureNumLevels(hiz) - 1u)));
    let dims = vec2f(max(base >> vec2u(level), vec2u(1u)));
    let t0 = vec2i(uv0 * dims);
    let t1 = min(vec2i(uv1 * dims), vec2i(dims) - 1);
    let far = min(min(textureLoad(hiz, t0, level).x, textureLoad(hiz, vec2i(t1.x, t0.y), level).x),
                  min(textureLoad(hiz, vec2i(t0.x, t1.y), level).x, textureLoad(hiz, t1, level).x));
    return H.size.w / near_w < far;
}

// True when the sphere's screen box holds no pixel centre: none of the cluster's triangles can cover a sample.
fn misses_samples(c: vec3f, r: f32) -> bool {
    var lo = vec2f(1e30);
    var hi = vec2f(-1e30);
    for (var k = 0u; k < 8u; k++) {
        let o = vec3f(select(-r, r, (k & 1u) != 0u), select(-r, r, (k & 2u) != 0u), select(-r, r, (k & 4u) != 0u));
        let p = U.main_vp * vec4f(c + o, 1.0);
        if (p.w <= 1e-3) { return false; }
        let s = (p.xy / p.w * vec2f(0.5, -0.5) + 0.5) * U.screen.xy;
        lo = min(lo, s);
        hi = max(hi, s);
    }
    // (a sample at k + 0.5 lies in [lo, hi] when ceil(lo - 0.5) <= floor(hi - 0.5); a hair of slack either way)
    let a = ceil(lo - 0.5 - 1e-3);
    let b = floor(hi - 0.5 + 1e-3);
    return a.x > b.x || a.y > b.y;
}

// Whether cluster `d` of an instance with transform `m` can be seen in list `l` (meshlets.rs `cluster_visible` is the
// same on the CPU).
fn cluster_visible(l: u32, m: mat4x4f, d: u32) -> bool {
    let lp = U.lists[l];
    let center = vec3f(bitcast<f32>(cl[d]), bitcast<f32>(cl[d + 1u]), bitcast<f32>(cl[d + 2u]));
    let c = (m * vec4f(center, 1.0)).xyz;
    let m3 = mat3x3f(m[0].xyz, m[1].xyz, m[2].xyz);
    let sx = length(m3[0]);
    let sy = length(m3[1]);
    let sz = length(m3[2]);
    let s = max(sx, max(sy, sz));
    let r = bitcast<f32>(cl[d + 3u]) * s * 1.001 + 0.001 + lp.pad.x;
    for (var i = 0u; i < 6u; i++) {
        let pl = lp.planes[i];
        if (dot(pl.xyz, c) + pl.w < -r) { return false; }
    }
    let flags = lp.info.x;
    let cutoff = bitcast<f32>(cl[d + 7u]);
    // the normal cone: every triangle faces away (only for a rotation and one scale: a mirror or a stretch bends it)
    if ((flags & CONE) != 0u && cutoff < 1.0 && determinant(m3) > 0.0 && min(sx, min(sy, sz)) > s * 0.999) {
        let axis = normalize(m3 * vec3f(bitcast<f32>(cl[d + 4u]), bitcast<f32>(cl[d + 5u]), bitcast<f32>(cl[d + 6u])));
        if (dot(c, axis) >= cutoff * length(c) + r) { return false; }
    }
    if ((flags & SMALL) != 0u && misses_samples(c, r)) { return false; }
    // (decals come up to 0.3 m and 0.6 % of their distance towards the camera in entity.wgsl: test that much nearer)
    if ((flags & HIZ) != 0u && occluded(c, r + 0.3 + 0.006 * (length(c) + r))) { return false; }
    return true;
}

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) gid: vec3u) {
    let t = gid.y * U.counts.z + gid.x;
    if (t >= U.counts.x) { return; }
    // the record whose clusters hold thread t: the last one starting at or before it
    var lo = 0u;
    var hi = U.counts.y;
    while (hi - lo > 1u) {
        let mid = (lo + hi) / 2u;
        if (recs[mid].w <= t) { lo = mid; } else { hi = mid; }
    }
    let rec = recs[lo];
    let k = t - rec.w;
    if (k >= (rec.z & 0xffffffu)) { return; }
    let l = rec.z >> 24u;
    let d = rec.y + k * DESC;
    if (!cluster_visible(l, ents[rec.x].model, d)) { return; }
    let tris = cl[d + 10u] >> 8u;
    let slot = atomicAdd(&args[VIS_COUNT], 1u);
    let first = atomicAdd(&args[l * 5u], tris * 3u);
    vis[slot] = vec4u(rec.x, d, U.lists[l].info.y + first, tris);
}

// the expand dispatch: as many groups as visible clusters, at most MAX_EXPAND_GROUPS (each group loops)
@compute @workgroup_size(1)
fn finalize() {
    disp[0] = min(atomicLoad(&args[VIS_COUNT]), MAX_EXPAND_GROUPS);
    disp[1] = 1u;
    disp[2] = 1u;
}

// one group per visible cluster: its triangles into the index buffer
@compute @workgroup_size(64)
fn expand(@builtin(workgroup_id) wg: vec3u, @builtin(num_workgroups) nw: vec3u, @builtin(local_invocation_index) li: u32) {
    let n = atomicLoad(&args[VIS_COUNT]);
    for (var s = wg.x; s < n; s += nw.x) {
        let v = vis[s];
        let tri0 = cl[v.y + 9u];
        for (var t = li; t < v.w; t += 64u) {
            let p = cl[tri0 + t];
            let o = v.z + t * 3u;
            let hi = s << 6u;
            idx[o] = hi | (p & 255u);
            idx[o + 1u] = hi | ((p >> 8u) & 255u);
            idx[o + 2u] = hi | ((p >> 16u) & 255u);
        }
    }
}
