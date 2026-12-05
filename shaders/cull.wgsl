// GPU-driven vegetation culling and LOD selection.
// One thread per resident instance. Each thread tests the main camera and the
// four shadow cascades and appends its id into per-(view, archetype, LOD)
// visible lists, bumping the instance_count of matching indirect draw args.

struct Instance { pos: vec3f, packed: u32 };
struct Arch {
    lod_d: vec4f,      // distance thresholds: lod0->1, lod1->2, lod2->3, max distance
    bound: vec4f,      // x center y, y radius, z num lods, w shadow: 1 all cascades, 0.5 near cascades, 0 none
};
struct SlotInfo { offset: u32, capacity: u32 };
struct CullParams {
    planes: array<vec4f, 30>,  // 5 views x 6 planes
    counts: vec4u,             // x total threads, y views, z instances per tile, w dispatch width (threads)
};

@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> tile_counts: array<u32>;
@group(1) @binding(2) var<storage, read> archs: array<Arch>;
@group(1) @binding(3) var<storage, read> slots: array<SlotInfo>;
@group(1) @binding(4) var<storage, read_write> args: array<atomic<u32>>;
@group(1) @binding(5) var<storage, read_write> visible: array<u32>;
@group(1) @binding(6) var<uniform> C: CullParams;

const MAX_ARCH: u32 = 24u;   // must match renderer.rs
const LOD_BAND: f32 = 0.86;  // must match veg.wgsl

fn sphere_visible(view: u32, c: vec3f, r: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let pl = C.planes[view * 6u + i];
        if (dot(pl.xyz, c) + pl.w < -r) { return false; }
    }
    return true;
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
    let c = inst.pos - G.cam_pos.xyz + vec3f(0.0, a.bound.x * scale, 0.0);
    let r = a.bound.y * scale;
    let dist = length(c);
    // Scale distances with tree size so big trees keep detail longer.
    let ds = dist / max(scale, 0.5);
    if (dist - r > a.lod_d.w) { return; }
    let nl = u32(a.bound.z);
    var lod = 0u;
    if (ds > a.lod_d.x) { lod = 1u; }
    if (ds > a.lod_d.y) { lod = 2u; }
    if (ds > a.lod_d.z) { lod = 3u; }
    lod = min(lod, nl - 1u);

    for (var v = 0u; v < C.counts.y; v++) {
        var l = lod;
        if (v > 0u) {
            if (a.bound.w < 0.5) { continue; }
            // Shadows use cheaper LODs; cascades further out cheaper still.
            l = min(max(lod, select(select(1u, 0u, v == 1u), 2u, v >= 4u)), nl - 1u);
            if (v >= 3u && a.bound.w < 0.75) { continue; } // no ground cover in far cascades
        }
        if (!sphere_visible(v, c, r)) { continue; }
        let slot = (v * MAX_ARCH + arch_i) * 4u + l;
        let s = slots[slot];
        let k = atomicAdd(&args[slot * 5u + 1u], 1u);
        if (k < s.capacity) {
            visible[s.offset + k] = id;
        }
        // Main view: inside the cross-fade band the next LOD is drawn as well
        // (veg.wgsl dithers between the two).
        if (v == 0u && l + 1u < nl && ds > a.lod_d[l] * LOD_BAND) {
            let slot2 = slot + 1u;
            let s2 = slots[slot2];
            let k2 = atomicAdd(&args[slot2 * 5u + 1u], 1u);
            if (k2 < s2.capacity) {
                visible[s2.offset + k2] = id;
            }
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
