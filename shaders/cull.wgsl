// GPU-driven vegetation culling and LOD selection.
// One thread per instance of every visible tile (see cull_tiles.wgsl). Each thread tests the main camera and the
// four shadow cascades and appends its id into per-(view, archetype, LOD)
// visible lists, bumping the instance_count of matching indirect draw args.
//
// Everything is camera-relative and works on bounding spheres and projected
// size (pixels / shadow texels), so it does not depend on the world's shape
// or on particular meshes. LOD thresholds come from the archetype table.

struct Instance { pos: vec3f, packed: u32 };
struct Arch {
    lod_d: vec4f,      // distance thresholds at the reference pixel size: lod0->1, lod1->2, lod2->3, max distance
    bound: vec4f,      // x center y, y radius, z num lods, w shadow: 1 all cascades, 0.5 near cascades, 0 none
    thin: vec4f,       // x thin below this many pixels (0 = never), y minimum keep fraction, z 1 / reference pixel angle, w LOD jitter
    season: vec4f,     // what the seasons do to the plant (veg.wgsl)
};
struct SlotInfo { offset: u32, capacity: u32 };

@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> tile_counts: array<u32>;
@group(1) @binding(2) var<storage, read> archs: array<Arch>;
@group(1) @binding(3) var<storage, read> slots: array<SlotInfo>;
@group(1) @binding(4) var<storage, read_write> args: array<atomic<u32>>;
@group(1) @binding(5) var<storage, read_write> visible: array<u32>;
@group(1) @binding(7) var<storage, read> tile_list: array<u32>;   // [0] = number of visible tiles, then their slots
@group(1) @binding(8) var<storage, read> tile_xf: array<TileXf>;
@group(1) @binding(9) var<storage, read_write> draws: array<u32>; // the draw arguments in the order they are drawn, see finalize
@group(1) @binding(10) var<storage, read> draw_order: array<u32>; // the slot of each

const MAX_ARCH: u32 = 80u;   // must match renderer.rs
const LOD_BAND_FAR: f32 = 0.92; // impostor to impostor (see veg.wgsl)
const LOD_BAND: f32 = 0.72;  // must match veg.wgsl
const TREE_LOD0: f32 = 0.84; // must match veg.wgsl

// Distance at which LOD `l` hands over to the next. Trees (meshes with impostor LODs) give up their
// full-detail mesh a little sooner: it carries the leaf-by-leaf foliage of the near tier.
fn lod_out(a: Arch, l: u32) -> f32 {
    if (l == 0u && a.bound.z >= 3.0) { return a.lod_d.x * TREE_LOD0; }
    return a.lod_d[l];
}

// LOD for an instance at equivalent distance `ds` (see veg_lod_ds in common.wgsl).
fn pick_lod(a: Arch, ds: f32) -> u32 {
    var lod = 0u;
    if (ds > lod_out(a, 0u)) { lod = 1u; }
    if (ds > a.lod_d.y) { lod = 2u; }
    if (ds > a.lod_d.z) { lod = 3u; }
    return lod;
}

fn beast_lod(ds: f32) -> u32 { return u32(ds > BZ_LOD.x) + u32(ds > BZ_LOD.y) + u32(ds > BZ_LOD.z); }

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) gid: vec3u) {
    // Threads are laid out over the tiles that survived cull_tiles.wgsl.
    let thread = gid.x + gid.y * C.counts.w;
    let per_tile = C.counts.z;
    let li = thread / per_tile;
    if (li >= tile_list[0]) { return; }
    let tile = tile_list[li + 1u];
    let local = thread % per_tile;
    if (local >= tile_counts[tile]) { return; }
    let id = tile * per_tile + local;

    let inst = instances[id];
    // packed: arch 0-5, yaw 6-11, tilt 12-25, scale 26-31 (see forest.rs)
    let arch_i = inst.packed & 0x3fu;
    let scale = 0.25 * exp2(f32(inst.packed >> 26u) / 15.75);
    let a = archs[arch_i];
    // camera-relative sphere (instances are stored in their tile's local frame)
    let T = tile_xf[tile];
    let trot = mat3x3f(T.r0.xyz, T.r1.xyz, T.r2.xyz);
    let rel = vec3f(T.r0.w, T.r1.w, T.r2.w) + trot * inst.pos;
    let c = rel + trot * vec3f(0.0, a.bound.x * scale, 0.0);
    let dist = length(c);
    let base_r = a.bound.y * scale;
    if (dist - base_r > a.lod_d.w) { return; }
    // animals: each kind ends at its own distance (a butterfly long before a heron)
    let tiny = arch_i == ARCH_FAUNA && fauna_tiny(inst.packed);
    if (arch_i == ARCH_FAUNA && dist > fauna_far((inst.packed >> 12u) & 7u, a.lod_d.w)) { return; }
    if (tiny) {
        // falling leaves and motes: only those in the air now (must match fauna_pose in veg.wgsl)
        let sp = (inst.packed >> 12u) & 7u;
        if (dist > tiny_far(sp, a.lod_d.w)) { return; }
        let sid0 = veg_seed(inst.pos, inst.packed);
        let gp = G.cam_pos.xz + rel.xz;
        if (sp == 0u) {
            // (a tree's leaves: none fall from late autumn to early summer; the shader says which are in the air)
            if (leaf_rate(1.0) <= 0.0) { return; }
        } else if (mote_rate(wind_gust(gp, G.cam_pos.w), dot(G.sun_true.xyz, trot[1])) * 1.2 < rand_u(sid0 * 71u + 9u)) { return; }
    // (fireflies only fly in the dark: by day they cost nothing; must match fauna_pose in veg.wgsl)
    } else if (arch_i == ARCH_FAUNA && ((inst.packed >> 12u) & 7u) == 2u && dot(G.sun_true.xyz, trot[1]) > 0.05) { return; }
    // Far thinning: drop a stable random subset, the survivors are drawn larger (see veg_thin).
    let boost = veg_thin(length(rel), base_r, a.thin.xy, veg_seed(inst.pos, inst.packed));
    if (boost <= 0.0) { return; }
    // trees vary in build from one instance to the next (veg.wgsl): up to 1.42 times as wide as the archetype
    var r = base_r * boost * select(1.0, 1.12, a.bound.z >= 3.0);
    // (hunters and the herd they hunt range far from their places: fauna.rs hunted, veg.wgsl gz_hunt)
    if (arch_i == ARCH_FAUNA && ((inst.packed >> 12u) & 7u) == 6u && ((inst.packed >> 19u) & 127u) != 0u) { r += select(55.0, 135.0, ((inst.packed >> 15u) & 15u) >= 11u); }
    // (a large animal has lists and levels of its own: beasts.rs)
    let beast = arch_i == ARCH_FAUNA && ((inst.packed >> 12u) & 7u) == 6u;
    let list = select(arch_i, ARCH_BEAST + ((inst.packed >> 15u) & 15u), beast);
    let nl = select(u32(a.bound.z), 4u, beast);
    let ds = veg_lod_ds(dist, scale, veg_seed(inst.pos, inst.packed), a.thin.zw);
    // (the leaves and motes are in the small mesh only: the large one is the animals' near mesh)
    var main_lod = select(min(pick_lod(a, ds), nl - 1u), min(1u, nl - 1u), tiny);
    if (beast) { main_lod = beast_lod(ds); }

    for (var v = 0u; v < C.counts.y; v++) {
        let vi = C.view[v];
        if (vi.w < 0.5) { continue; }
        let mpp = dist * vi.x + vi.y;
        var l = main_lod;
        var pair = false;
        if (v > 0u) {
            if (a.bound.w < 0.5 || tiny) { continue; }
            // Shadows never need more detail than the camera sees, and less when texels are coarse.
            let sds = mpp * C.lod.x / max(scale, 0.5);
            l = min(max(main_lod, select(pick_lod(a, sds), beast_lod(sds), beast)), nl - 1u);
            // trees (meshes with impostor LODs) cast their shadow from the reduced mesh: a shadow never shows
            // single leaves, and the full mesh is the most expensive thing drawn into the cascades
            if (nl >= 3u) { l = max(l, 1u); }
            // beyond the near cascades the crown card facing the sun casts the same shadow as ten thousand
            // triangles; near and far are told apart per tree, with a band in which both are drawn
            // (veg_shadow_card in common.wgsl)
            if (nl >= 4u && !beast) {
                let ts = veg_shadow_card(dist, veg_seed(inst.pos, inst.packed));
                if (ts >= 1.0 || main_lod >= 2u) { l = max(l, 2u); } else { l = 1u; pair = ts > 0.0; }
            }
            if (v >= 3u && a.bound.w < 0.75) { continue; } // no ground cover in far cascades
        }
        if (2.0 * r < vi.z * mpp) { continue; } // too small to matter in this view
        if (!sphere_visible(v, c, r)) { continue; }
        if (v > 0u && !shadow_matters(v, c, r)) { continue; }
        // nearby instances are few and would pop visibly when they come out from behind something
        if (v == 0u && main_lod > 0u && occluded(c, r)) { continue; }
        var slot = (v * MAX_ARCH + list) * 4u + l;
        // No list for this LOD in this view. Shadow views drop LODs that cost more than the
        // finer one before them (use that one); otherwise take the next coarser LOD.
        if (slots[slot].capacity == 0u && l > 0u && slots[slot - 1u].capacity > 0u) { l--; slot--; }
        while (slots[slot].capacity == 0u && l + 1u < nl) { l++; slot++; }
        let s = slots[slot];
        let k = atomicAdd(&args[slot * 5u + 1u], 1u);
        if (k < s.capacity) {
            visible[s.offset + k] = id;
        }
        // Shadow views: the card twin of a tree whose shadow is changing from mesh to card.
        if (pair && l == 1u && slots[slot + 1u].capacity > 0u) {
            let s2 = slots[slot + 1u];
            let k2 = atomicAdd(&args[(slot + 1u) * 5u + 1u], 1u);
            if (k2 < s2.capacity) {
                visible[s2.offset + k2] = id;
            }
        }
        // Main view: inside the cross-fade band the next LOD is drawn as well
        // (veg.wgsl dithers between the two).
        let band = select(lod_out(a, l) * select(LOD_BAND, LOD_BAND_FAR, l == 2u), BZ_LOD[min(l, 2u)] * LOD_BAND, beast);
        if (v == 0u && l == main_lod && l + 1u < nl && ds > band && slots[slot + 1u].capacity > 0u) {
            let slot2 = slot + 1u;
            let s2 = slots[slot2];
            let k2 = atomicAdd(&args[slot2 * 5u + 1u], 1u);
            if (k2 < s2.capacity) {
                visible[s2.offset + k2] = id;
            }
        }
    }
}

// After culling: clamp counts to capacity, and lay the draw arguments out in drawing order, so that each pass is one
// multi-draw over a run of them (VegDraws in renderer.rs) instead of a draw call per list.
@compute @workgroup_size(64)
fn finalize(@builtin(global_invocation_id) gid: vec3u) {
    let slot = gid.x;
    if (slot >= arrayLength(&slots)) { return; }
    let from_slot = draw_order[slot];
    if (from_slot < arrayLength(&slots)) {
        draws[slot * 5u] = atomicLoad(&args[from_slot * 5u]);
        draws[slot * 5u + 1u] = min(atomicLoad(&args[from_slot * 5u + 1u]), slots[from_slot].capacity);
        draws[slot * 5u + 2u] = atomicLoad(&args[from_slot * 5u + 2u]);
        draws[slot * 5u + 3u] = atomicLoad(&args[from_slot * 5u + 3u]);
        draws[slot * 5u + 4u] = atomicLoad(&args[from_slot * 5u + 4u]);
    }
    // (min: another thread may be reading it)
    atomicMin(&args[slot * 5u + 1u], slots[slot].capacity);
}
