// Cluster culling: one thread per tile slot, run before the per-instance pass.
// A tile survives if its bounding sphere is in range and inside at least one
// view drawn this frame (and, for the camera, not hidden behind last frame's
// depth). Survivors are appended to `tile_list`; `finalize_tiles` then writes
// the indirect dispatch size for the per-instance pass.

@group(1) @binding(0) var<storage, read> tile_counts: array<u32>;
@group(1) @binding(1) var<storage, read> tile_bounds: array<vec4f>;          // sphere of each tile's instances, in the tile's local frame
@group(1) @binding(2) var<storage, read_write> tile_list: array<atomic<u32>>; // [0] = count, then tile slots
@group(1) @binding(3) var<storage, read_write> dispatch: array<u32>;          // indirect dispatch args (x, y, z)
@group(1) @binding(4) var<storage, read> tile_xf: array<TileXf>;

@compute @workgroup_size(64)
fn cull_tiles(@builtin(global_invocation_id) gid: vec3u) {
    let slot = gid.x;
    if (slot >= arrayLength(&tile_counts) || tile_counts[slot] == 0u) { return; }
    let b = tile_bounds[slot];
    let T = tile_xf[slot];
    let c = vec3f(T.r0.w, T.r1.w, T.r2.w) + mat3x3f(T.r0.xyz, T.r1.xyz, T.r2.xyz) * b.xyz;
    let r = b.w + C.lod.z;
    if (length(c) - r > C.lod.w) { return; }
    var keep = false;
    for (var v = 0u; v < C.counts.y; v++) {
        if (C.view[v].w < 0.5 || !sphere_visible(v, c, r)) { continue; }
        if (v == 0u && occluded(c, r)) { continue; }
        if (v > 0u && !shadow_matters(v, c, r)) { continue; }
        keep = true;
        break;
    }
    if (!keep) { return; }
    let k = atomicAdd(&tile_list[0], 1u);
    atomicStore(&tile_list[k + 1u], slot);
}

@compute @workgroup_size(1)
fn finalize_tiles() {
    let n = atomicLoad(&tile_list[0]);
    let groups = n * (C.counts.z / 64u);       // 64 threads per group
    let width = C.counts.w / 64u;              // groups per row
    dispatch[0] = min(groups, width);
    dispatch[1] = (groups + width - 1u) / width;
    dispatch[2] = 1u;
}
