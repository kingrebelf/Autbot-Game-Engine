// GPU-driven vegetation culling and LOD selection.
// One thread per resident instance. Each thread tests the main camera and the
// four shadow cascades and appends its id into per-(view, archetype, LOD)
// visible lists, bumping the instance_count of matching indirect draw args.
//
// Everything is camera-relative and works on bounding spheres and projected
// size (pixels / shadow texels), so it does not depend on the world's shape
// or on particular meshes. LOD thresholds come from the archetype table.

struct Instance { pos: vec3f, packed: u32 };
struct Arch {
    lod_d: vec4f,      // distance thresholds at the reference pixel size: lod0->1, lod1->2, lod2->3, max distance
    bound: vec4f,      // x center y, y radius, z num lods, w casts shadow
    thin: vec4f,       // x thin below this many pixels (0 = never), y minimum keep fraction
};
struct SlotInfo { offset: u32, capacity: u32 };
struct CullParams {
    planes: array<vec4f, 30>,  // 5 views x 6 planes
    counts: vec4u,             // x total threads, y views, z instances per tile, w dispatch width (threads)
    view: array<vec4f, 5>,     // x metres per pixel per metre of distance (perspective), y metres per pixel (orthographic),
                               // z cull below this many pixels across, w 1 = view is drawn this frame
    lod: vec4f,                // x 1 / reference pixel angle, y LOD distance jitter (fraction)
};

@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> tile_counts: array<u32>;
@group(1) @binding(2) var<storage, read> archs: array<Arch>;
@group(1) @binding(3) var<storage, read> slots: array<SlotInfo>;
@group(1) @binding(4) var<storage, read_write> args: array<atomic<u32>>;
@group(1) @binding(5) var<storage, read_write> visible: array<u32>;
@group(1) @binding(6) var<uniform> C: CullParams;

fn sphere_visible(view: u32, c: vec3f, r: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let pl = C.planes[view * 6u + i];
        if (dot(pl.xyz, c) + pl.w < -r) { return false; }
    }
    return true;
}

// LOD for an instance seen at `mpp` metres per pixel.
fn pick_lod(a: Arch, mpp: f32, scale: f32, jitter: f32) -> u32 {
    // Equivalent distance at the reference pixel size; big trees keep detail longer.
    let ds = mpp * C.lod.x / max(scale, 0.5) * jitter;
    var lod = 0u;
    if (ds > a.lod_d.x) { lod = 1u; }
    if (ds > a.lod_d.y) { lod = 2u; }
    if (ds > a.lod_d.z) { lod = 3u; }
    return lod;
}

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) gid: vec3u) {
    let id = gid.x + gid.y * C.counts.w;
    if (id >= C.counts.x) { return; }
    let per_tile = C.counts.z;
    let tile = id / per_tile;
    if (id % per_tile >= tile_counts[tile]) { return; }

    let inst = instances[id];
    let arch_i = inst.packed & 0xffu;
    let scale = f32(inst.packed >> 16u) / 16383.75;
    let a = archs[arch_i];
    // camera-relative sphere
    let rel = inst.pos - G.cam_pos.xyz;
    let c = rel + vec3f(0.0, a.bound.x * scale, 0.0);
    let dist = length(c);
    let base_r = a.bound.y * scale;
    if (dist - base_r > a.lod_d.w) { return; }
    // Far thinning: drop a stable random subset, the survivors are drawn larger (see veg_thin).
    let boost = veg_thin(length(rel), base_r, a.thin.xy, id);
    if (boost <= 0.0) { return; }
    let r = base_r * boost;
    let nl = u32(a.bound.z);
    let jitter = 1.0 + C.lod.y * (rand_u(id * 5u + 2u) - 0.5);
    let main_lod = min(pick_lod(a, dist * C.view[0].x, scale, jitter), nl - 1u);

    for (var v = 0u; v < C.counts.y; v++) {
        let vi = C.view[v];
        if (vi.w < 0.5) { continue; }
        let mpp = dist * vi.x + vi.y;
        var l = main_lod;
        if (v > 0u) {
            if (a.bound.w < 0.5) { continue; }
            // Shadows never need more detail than the camera sees, and less when texels are coarse.
            l = min(max(main_lod, pick_lod(a, mpp, scale, 1.0)), nl - 1u);
        }
        if (2.0 * r < vi.z * mpp) { continue; } // too small to matter in this view
        if (!sphere_visible(v, c, r)) { continue; }
        var slot = (v * 8u + arch_i) * 4u + l;
        // No list for this LOD in this view. Shadow views drop LODs that cost more than the
        // finer one before them (use that one); otherwise take the next coarser LOD.
        if (slots[slot].capacity == 0u && l > 0u && slots[slot - 1u].capacity > 0u) { l--; slot--; }
        while (slots[slot].capacity == 0u && l + 1u < nl) { l++; slot++; }
        let s = slots[slot];
        let k = atomicAdd(&args[slot * 5u + 1u], 1u);
        if (k < s.capacity) {
            visible[s.offset + k] = id;
        }
    }
}

// Clamp counts to capacity after culling.
@compute @workgroup_size(64)
fn finalize(@builtin(global_invocation_id) gid: vec3u) {
    let slot = gid.x;
    if (slot >= arrayLength(&slots)) { return; }
    let cap = slots[slot].capacity;
    let n = atomicLoad(&args[slot * 5u + 1u]);
    if (n > cap) { atomicStore(&args[slot * 5u + 1u], cap); }
}
