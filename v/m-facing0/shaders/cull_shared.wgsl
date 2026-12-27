// Shared by cull_tiles.wgsl (per tile) and cull.wgsl (per instance); the renderer
// prepends this file to both. Camera-relative bounding spheres only.

struct CullParams {
    planes: array<vec4f, 30>,  // 5 views x 6 planes
    counts: vec4u,             // x total threads, y views, z instances per tile, w dispatch width (threads)
    view: array<vec4f, 5>,     // x metres per pixel per metre of distance (perspective), y metres per pixel (orthographic),
                               // z cull below this many pixels across, w 1 = view is drawn this frame
    lod: vec4f,                // x 1 / reference pixel angle, y LOD distance jitter (fraction),
                               // z extra tile radius (thinned instances grow), w largest view distance of any archetype
    // shadow casters (shadows.rs CasterCull), by cascade
    sun: vec4f,                // xyz towards the sun, w bit c set: cascade c leaves out casters whose shadow is not seen
    reach: array<vec4f, 4>,    // x lowest ground (camera-relative), y how far off its shadows are looked up, z sine of the turn, w metres of movement allowed for
    inner: array<vec4f, 4>,    // x radius inside which smaller cascades are read, y lowest ground in there
};

@group(1) @binding(6) var<uniform> C: CullParams;

// Per-tile transform: instances and tile bounds are stored in their streaming
// tile's local frame (+Y = local up on the planet). Columns of the tile ->
// render rotation in xyz, camera-relative tile origin in w.
struct TileXf { r0: vec4f, r1: vec4f, r2: vec4f };

struct HizParams {
    prev_view_proj: mat4x4f,  // last frame's view-projection, relative to last frame's camera
    delta: vec4f,             // xyz camera now - camera then, w 1 = pyramid usable
    size: vec4f,              // base width, height, mip count, near plane
    proj: vec4f,              // projection scale x, y
};
@group(2) @binding(0) var hiz: texture_2d<f32>;
@group(2) @binding(1) var<uniform> H: HizParams;

// True when the sphere (camera-relative centre) was completely hidden behind
// last frame's depth buffer. Conservative: anything uncertain counts as visible.
fn occluded(c_now: vec3f, r: f32) -> bool {
    if (H.delta.w < 0.5) { return false; }
    let clip = H.prev_view_proj * vec4f(c_now + H.delta.xyz, 1.0);
    let near_w = clip.w - r;                       // view depth of the sphere's nearest point
    if (near_w <= H.size.w * 2.0) { return false; }
    let ndc = clip.xy / clip.w;
    let rad = H.proj.xy * (r / near_w);
    let lo = (ndc - rad) * vec2f(0.5, -0.5) + 0.5;
    let hi = (ndc + rad) * vec2f(0.5, -0.5) + 0.5;
    let uv0 = min(lo, hi);
    let uv1 = max(lo, hi);
    // partly outside last frame's view: no information there
    if (any(uv0 < vec2f(0.0)) || any(uv1 > vec2f(1.0))) { return false; }
    let ext = (uv1 - uv0) * H.size.xy;
    let level = u32(clamp(ceil(log2(max(max(ext.x, ext.y), 1.0))), 0.0, H.size.z - 1.0));
    let dims = vec2f(textureDimensions(hiz, level));
    let t0 = vec2i(uv0 * dims);
    let t1 = min(vec2i(uv1 * dims), vec2i(dims) - 1);
    let far = min(min(textureLoad(hiz, t0, level).x, textureLoad(hiz, vec2i(t1.x, t0.y), level).x),
                  min(textureLoad(hiz, vec2i(t0.x, t1.y), level).x, textureLoad(hiz, t1, level).x));
    // reverse-Z with an infinite far plane: depth = near / view depth
    return H.size.w / near_w < far;
}

// Whether a caster's shadow can be seen and is read from cascade `v - 1`: the same test as CasterCull::matters in
// shadows.rs (the sphere, swept away from the sun down to the lowest ground, against the camera's view).
fn shadow_matters(v: u32, c: vec3f, r: f32) -> bool {
    let k = v - 1u;
    if ((u32(C.sun.w) & (1u << k)) == 0u) { return true; }
    let q = C.reach[k];
    // the part of the sweep that is near enough for the cascade to be read there
    let along = dot(c, C.sun.xyz);
    let t0 = max(along - q.y - r, 0.0);
    let t1 = min(max((c.y + r - q.x) / C.sun.y, 0.0), along + q.y + r);
    if (t1 < t0) { return false; }
    let a = c - C.sun.xyz * t0;
    let b = c - C.sun.xyz * t1;
    let la = length(a) * q.z;
    let lb = length(b) * q.z;
    for (var i = 0u; i < 5u; i++) {
        let pl = C.planes[i];
        if (max(dot(pl.xyz, a) + la, dot(pl.xyz, b) + lb) + pl.w < -(r + q.w)) { return false; }
    }
    let n = C.inner[k];
    let e = c - C.sun.xyz * max((c.y + r - n.y) / C.sun.y, 0.0);
    return !(max(length(c), length(e)) + r < n.x);
}

fn sphere_visible(view: u32, c: vec3f, r: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let pl = C.planes[view * 6u + i];
        if (dot(pl.xyz, c) + pl.w < -r) { return false; }
    }
    return true;
}
