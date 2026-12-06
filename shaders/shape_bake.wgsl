// What the terrain shape multipliers of new terrain nodes are read from (shape_cf), on a grid of 17 x 17 points each (every second
// vertex). See "shape multipliers, baked" in planet.wgsl; the renderer hands out the places in the table
// (shape::BakeSlots) and runs this for the nodes that have none yet.

@group(1) @binding(0) var<storage, read> bake_nodes: array<Node>;
@group(1) @binding(1) var<storage, read_write> bake_out: array<vec4f>;

@compute @workgroup_size(64)
fn bake(@builtin(global_invocation_id) gid: vec3u) {
    let node = bake_nodes[gid.x / SHAPE_TEXELS];
    let slot = node_slot(node);
    // (the list ends with a node that has no place: the last workgroup runs past the end)
    if (slot == SHAPE_NO_SLOT) { return; }
    let t = gid.x % SHAPE_TEXELS;
    let b = (node.info >> 4u) & 15u;
    let gp = node_grid(node, vec2f(f32(t % SHAPE_ROW), f32(t / SHAPE_ROW)) * 2.0);
    // the full recipe, as the CPU has it: what is stored must not depend on where the camera was
    g_lmin = 0.0;
    g_octcap = 99u;
    bake_out[slot * SHAPE_TEXELS + t] = vec4f(shape_cf(b, gp.wp, gp.dir, shape_land(terrain_layers(b, gp.wp, gp.dir))), 0.0);
}
