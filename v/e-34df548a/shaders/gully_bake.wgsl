// (vegetation) The gullies of new terrain nodes, baked order by order on the node's 33 x 33 grid, for the terrain's
// vertex to read (gully_at in terrain.wgsl). The renderer hands out the places (Renderer::gully_slots) and runs this
// for the nodes that have none yet. What is stored must not depend on where the camera was: the full recipe, as the
// CPU has it, and every order unfaded (the vertex fades them).

@group(1) @binding(0) var<storage, read> gbake_nodes: array<Node>;
@group(1) @binding(1) var<storage, read> gbake_slots: array<u32>;
@group(1) @binding(2) var<storage, read_write> gbake_out: array<vec4u>;

const GULLY_ROW: u32 = 33u;
const GULLY_TEXELS: u32 = 1089u;
// (where the texels start in the table: after the drawn nodes' places, see terrain.wgsl)
const GULLY_TEXELS_AT: u32 = 4096u;
const GULLY_NO_SLOT: u32 = 0xffffffffu;

@compute @workgroup_size(64)
fn bake(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.x / GULLY_TEXELS;
    // (the list ends with a node that has no place: the last workgroup runs past the end)
    let slot = gbake_slots[i];
    if (slot == GULLY_NO_SLOT) { return; }
    let node = gbake_nodes[i];
    let t = gid.x % GULLY_TEXELS;
    let b = (node.info >> 4u) & 7u;
    let gp = node_grid(node, vec2f(f32(t % GULLY_ROW), f32(t / GULLY_ROW)));
    g_lmin = 0.0;
    g_octcap = 99u;
    g_gully_defer = true;
    var o = GullyOut();
    // (none on bodies without a river layer, or under a slope cap)
    var rivers = false;
    for (var j = 0u; j < PL.bodies[b].layers.y; j++) {
        rivers = rivers || ((PL.layers[PL.bodies[b].layers.x + j].u.x >> 16u) & 0xffu) == 3u;
    }
    if (rivers && gully_on(b)) {
        // (terrain_layers keeps the slope the gullies follow in g_gully_g)
        let s = terrain_layers(b, gp.wp, gp.dir);
        o = gully(gp.wp, gp.dir, g_gully_g, body_seed(b) ^ GULLY_SEED);
    }
    gbake_out[GULLY_TEXELS_AT + slot * GULLY_TEXELS + t] = vec4u(bitcast<u32>(o.h.x), bitcast<u32>(o.h.y), pack2x16float(o.h.zw), pack4x8unorm(o.bed));
}
