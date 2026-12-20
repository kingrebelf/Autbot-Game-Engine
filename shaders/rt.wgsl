// ---------------------------------------------------------------------------
// Hardware ray tracing (src/raytrace.rs). Only in modules built for a GPU with ray queries: the renderer
// puts `enable wgpu_ray_query;` in front and this file in place of the stub at the end of lighting.wgsl.
//
// The acceleration structure holds the terrain's kept vertices (one BLAS per ground cache place),
// the plants near the camera (one BLAS per archetype: bark, rock and caps opaque, leaf cards cut
// out by their texture), and the entities. Its frame is the render frame of the frame it was built
// in: a point `rel` of this frame is `rel + G.rt_off.xyz` in it.
// ---------------------------------------------------------------------------

@group(0) @binding(14) var rt_tlas: acceleration_structure;
// Instance custom data: bits 22-23 what it is (0 plant, 1 terrain, 2 entity); for a plant bits 0-21 are
// where its leaf triangles start in rt_leaf (only the leaf geometry is not opaque, so only those reach the
// candidate loops below).
// per leaf triangle of the plants' BLASes: the three uvs (unpack2x16float) and the leaf texture layer
@group(0) @binding(15) var<storage, read> rt_leaf: array<vec4u>;
@group(0) @binding(16) var rt_leaf_tex: texture_2d_array<f32>;

const RT_MASK_TERRAIN: u32 = 1u;
const RT_MASK_PLANT: u32 = 2u;
const RT_MASK_ENTITY: u32 = 4u;
const RT_MASK_ALL: u32 = 0xffu;

// Alpha of the leaf card a candidate hit lies on.
// The leaves sway in the picture but stand still in the acceleration structure: each card's cut-out is slid
// about a little with the wind instead, so the flecks of sun under a tree flicker as the crown moves.
fn rt_leaf_alpha(c: RayIntersection) -> f32 {
    let t = rt_leaf[(c.instance_custom_data & 0x3fffffu) + c.primitive_index];
    let b = c.barycentrics;
    var uv = unpack2x16float(t.x) * (1.0 - b.x - b.y) + unpack2x16float(t.y) * b.x + unpack2x16float(t.z) * b.y;
    let ph = f32((c.instance_index * 7u + c.primitive_index / 4u) % 1024u) * 0.6137;
    let tm = G.cam_pos.w;
    uv += vec2f(sin(tm * 2.3 + ph), cos(tm * 1.7 + ph * 1.3)) * (0.012 * min(G.fog.w, 3.0));
    return textureSampleLevel(rt_leaf_tex, lin_sampler, uv, i32(t.w), 1.0).a;
}

// Is anything between `o` and `o + d * tmax` (render frame, camera-relative)?
fn rt_occluded(o_rel: vec3f, d: vec3f, tmin: f32, tmax: f32, mask: u32) -> bool {
    var rq: ray_query;
    rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, tmin, tmax, o_rel + G.rt_off.xyz, d));
    while (rayQueryProceed(&rq)) {
        // only the leaf cards are not opaque: test their texture
        let c = rayQueryGetCandidateIntersection(&rq);
        if (rt_leaf_alpha(c) > 0.5) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    let h = rayQueryGetCommittedIntersection(&rq);
    return h.kind != RAY_QUERY_INTERSECTION_NONE;
}

// Closest hit along a ray: x = distance (-1 when nothing), y = what was hit (instance custom data >> 22:
// 0 plant, 1 terrain, 2 entity), z = the instance's custom data, w = 0.
fn rt_closest(o_rel: vec3f, d: vec3f, tmin: f32, tmax: f32, mask: u32) -> vec4f {
    var rq: ray_query;
    rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_NONE, mask, tmin, tmax, o_rel + G.rt_off.xyz, d));
    while (rayQueryProceed(&rq)) {
        let c = rayQueryGetCandidateIntersection(&rq);
        if (rt_leaf_alpha(c) > 0.5) {
            rayQueryConfirmIntersection(&rq);
        }
    }
    let h = rayQueryGetCommittedIntersection(&rq);
    if (h.kind == RAY_QUERY_INTERSECTION_NONE) { return vec4f(-1.0, 0.0, 0.0, 0.0); }
    return vec4f(h.t, f32(h.instance_custom_data >> 22u), f32(h.instance_custom_data & 0x3fffffu), 0.0);
}

// Sun visibility by ray tracing, 0..1, or -1 where the caller should use the shadow map.
// One ray per pixel towards a random point of the sun's disc (`G.rt.z` = tan of its angular
// radius): the penumbra is as wide as it really is, sharp where an object touches the ground
// and widening with distance. TAA averages the rays over frames.
// `mask`: what may cast the shadow (RT_MASK_TERRAIN alone beyond the plants' reach, see sun_shadow).
fn rt_sun_ray(rel: vec3f, n_in: vec3f, dist: f32, frag: vec2f, mask: u32) -> f32 {
    let L = G.sun_dir.xyz;
    // a point on the sun's disc
    let r1 = ign(frag);
    let r2 = fract(ign(frag + vec2f(31.0, 7.0)) + 0.618034 * (G.cam_delta.w % 32.0));
    let t1 = normalize(cross(L, select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(L.y) > 0.9)));
    let t2 = cross(L, t1);
    let a = r2 * 6.2831853;
    let rr = sqrt(r1) * G.rt.z;
    let d = normalize(L + (t1 * cos(a) + t2 * sin(a)) * rr);
    // off the surface by an amount that grows with distance (the vertices of far things are less exact,
    // and the leaves sway in the picture but not in the acceleration structure)
    // (thin two-sided things, leaves and blades, are pushed off towards the sun: else a leaf lit from behind
    // would shadow itself)
    let n = select(n_in, -n_in, dot(n_in, L) < 0.0);
    let bias = 0.02 + dist * 0.0012;
    let o = rel + n * bias + d * bias * 0.5;
    if (rt_occluded(o, d, 0.0, G.rt.w, mask)) { return 0.0; }
    return 1.0;
}

// Sun visibility 0..1, or -1 where the shadow map alone decides (ray tracing off). Within `G.rt.y` of the
// camera everything casts traced shadows; beyond, the plants' shadows come from the cascades and the
// terrain's still from rays, so mountains shade the valleys below them at any distance.
fn rt_sun_visibility(rel: vec3f, n: vec3f, dist: f32, frag: vec2f) -> f32 {
    if (G.rt.x < 0.5) { return -1.0; }
    let dd = dist * (1.0 + (ign(frag + vec2f(5.0, 11.0)) - 0.5) * 0.1);
    if (dd < G.rt.y) { return rt_sun_ray(rel, n, dist, frag, RT_MASK_ALL); }
    return -2.0 + rt_sun_ray(rel, n, dist, frag, RT_MASK_TERRAIN);
}
