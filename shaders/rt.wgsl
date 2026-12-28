// ---------------------------------------------------------------------------
// Hardware ray tracing (src/raytrace.rs). Only in modules built for a GPU with ray queries: the renderer
// puts `enable wgpu_ray_query;` in front and this file in place of the stub at the end of lighting.wgsl.
//
// Two acceleration structures: `rt_tlas` holds the terrain's kept vertices (one BLAS per ground cache
// place) and the entities, all opaque; `rt_tlas_plants` the plants near the camera (one BLAS per
// archetype: bark, rock and caps opaque, leaf cards cut out by their texture). They are apart so the
// CPU rebuilds the ~15,000 plant instances only when tiles change (raytrace.rs). A ray is traced in the
// main one first, then in the plants' up to the main hit. Their frame is the render frame of the frame
// the plants were laid in: a point `rel` of this frame is `rel + G.rt_off.xyz` in it.
// ---------------------------------------------------------------------------

// `RtScene` and `RtQuery` are these plain types on a GPU that cannot tell the triangle a ray hit, and the ones that
// return its corners where it can; the lines that begin with `//RT_HITS ` are part of the shader only there
// (raytrace.rs rt_source).
alias RtScene = acceleration_structure;
alias RtQuery = ray_query;
@group(0) @binding(14) var rt_tlas: RtScene;
@group(0) @binding(20) var rt_tlas_plants: acceleration_structure;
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

// Colour and alpha of the leaf card a candidate hit lies on.
// The leaves sway in the picture but stand still in the acceleration structure: each card's cut-out is slid
// about a little with the wind instead, so the flecks of sun under a tree flicker as the crown moves.
fn rt_leaf_rgba(c: RayIntersection) -> vec4f {
    let t = rt_leaf[(c.instance_custom_data & 0x3fffffu) + c.primitive_index];
    let b = c.barycentrics;
    var uv = unpack2x16float(t.x) * (1.0 - b.x - b.y) + unpack2x16float(t.y) * b.x + unpack2x16float(t.z) * b.y;
    let ph = f32((c.instance_index * 7u + c.primitive_index / 4u) % 1024u) * 0.6137;
    let tm = G.cam_pos.w;
    uv += vec2f(sin(tm * 2.3 + ph), cos(tm * 1.7 + ph * 1.3)) * (0.012 * min(G.fog.w, 3.0));
    return textureSampleLevel(rt_leaf_tex, lin_sampler, uv, i32(t.w), 1.0);
}
fn rt_leaf_alpha(c: RayIntersection) -> f32 { return rt_leaf_rgba(c).a; }

// Is anything between `o` and `o + d * tmax` (render frame, camera-relative)?
fn rt_occluded(o_rel: vec3f, d: vec3f, tmin: f32, tmax: f32, mask: u32) -> bool {
    let o = o_rel + G.rt_off.xyz;
    // the terrain and the entities: all opaque, no candidates to test
    if ((mask & ~RT_MASK_PLANT) != 0u) {
        var rq: ray_query;
        rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, tmin, tmax, o, d));
        while (rayQueryProceed(&rq)) {}
        if (rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE) { return true; }
    }
    if ((mask & RT_MASK_PLANT) == 0u) { return false; }
    var rp: ray_query;
    rayQueryInitialize(&rp, rt_tlas_plants, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, mask, tmin, tmax, o, d));
    while (rayQueryProceed(&rp)) {
        // only the leaf cards are not opaque: test their texture
        let c = rayQueryGetCandidateIntersection(&rp);
        if (rt_leaf_alpha(c) > 0.5) {
            rayQueryConfirmIntersection(&rp);
        }
    }
    return rayQueryGetCommittedIntersection(&rp).kind != RAY_QUERY_INTERSECTION_NONE;
}

// Closest hit along a ray: x = distance (-1 when nothing), y = what was hit (instance custom data >> 22:
// 0 plant, 1 terrain, 2 entity), z = the instance's custom data, w = 0.
fn rt_closest(o_rel: vec3f, d: vec3f, tmin: f32, tmax: f32, mask: u32) -> vec4f {
    let o = o_rel + G.rt_off.xyz;
    var out = vec4f(-1.0, 0.0, 0.0, 0.0);
    var tm = tmax;
    if ((mask & ~RT_MASK_PLANT) != 0u) {
        var rq: ray_query;
        rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_NONE, mask, tmin, tmax, o, d));
        while (rayQueryProceed(&rq)) {}
        let h = rayQueryGetCommittedIntersection(&rq);
        if (h.kind != RAY_QUERY_INTERSECTION_NONE) {
            out = vec4f(h.t, f32(h.instance_custom_data >> 22u), f32(h.instance_custom_data & 0x3fffffu), 0.0);
            tm = h.t;
        }
    }
    if ((mask & RT_MASK_PLANT) == 0u) { return out; }
    // the plants, up to the main hit
    var rp: ray_query;
    rayQueryInitialize(&rp, rt_tlas_plants, RayDesc(RAY_FLAG_NONE, mask, tmin, tm, o, d));
    while (rayQueryProceed(&rp)) {
        let c = rayQueryGetCandidateIntersection(&rp);
        if (rt_leaf_alpha(c) > 0.5) {
            rayQueryConfirmIntersection(&rp);
        }
    }
    let h = rayQueryGetCommittedIntersection(&rp);
    if (h.kind == RAY_QUERY_INTERSECTION_NONE) { return out; }
    return vec4f(h.t, f32(h.instance_custom_data >> 22u), f32(h.instance_custom_data & 0x3fffffu), 0.0);
}

// Which way a shadow ray towards `L` starts off a surface with normal `n`, `dist` from the camera. Thin two-sided things
// are left on the side of the light. But a round thing is made of flat triangles, and where it turns away from the light
// some of them lean away already while the smooth normal they are lit with does not: rays started on the light's side of
// those begin inside the thing. On a face that left black triangles on the cheek and a jagged edge down the forehead.
// So close by, a surface that leans away only a little keeps its own side.
fn rt_lift(n: vec3f, L: vec3f, dist: f32) -> vec3f {
    return select(n, -n, dot(n, L) < -0.25 * (1.0 - smoothstep(5.0, 9.0, dist)));
}

// How far off the surface it starts. At arm's length less, or the ray misses the nose beside a cheek and hits the brow.
fn rt_bias(dist: f32) -> f32 {
    return mix(0.006, 0.02, smoothstep(1.3, 2.5, dist)) + dist * 0.0012;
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
    let n = rt_lift(n_in, L, dist);
    let bias = rt_bias(dist);
    let o = rel + n * bias + d * bias * 0.5;
    if (rt_occluded(o, d, 0.0, G.rt.w, mask)) { return 0.0; }
    return 1.0;
}

// Last frame's denoised sun visibility (denoise.wgsl): x visibility, w signed view distance (negative where only
// the terrain cast traced shadows, 0 where there was no surface). Bound to a 1 x 1 dummy outside the main pass.
@group(0) @binding(18) var rt_vis: texture_2d<f32>;

// The denoised visibility at camera-relative point `rel` (at distance `dist`), reprojected into last frame's
// image; -10 where it does not hold this surface (newly uncovered, off screen, another surface in front then).
// `near`: whether everything casts traced shadows here (else the terrain alone).
fn rt_vis_denoised(rel: vec3f, near: bool) -> f32 {
    let pc = G.prev_view_proj * vec4f(rel + G.cam_delta.xyz, 1.0);
    if (pc.w <= 0.0) { return -10.0; }
    let dims_i = vec2i(textureDimensions(rt_vis));
    let dims = vec2f(dims_i);
    let b = ((pc.xy / pc.w + G.jitter.zw) * vec2f(0.5, -0.5) + 0.5) * dims - 0.5;
    let my = length(rel + G.cam_delta.xyz);
    let b0 = vec2i(floor(b));
    let f = b - floor(b);
    var acc = 0.0;
    var wsum = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2i(k & 1, k >> 1u);
        let q = b0 + o;
        if (any(q < vec2i(0)) || any(q >= dims_i)) { continue; }
        let s = textureLoad(rt_vis, q, 0);
        if (s.w == 0.0 || (s.w > 0.0) != near || abs(abs(s.w) - my) > 0.03 * my + 0.1) { continue; }
        let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1) + 1e-3;
        acc += s.x * w;
        wsum += w;
    }
    if (wsum < 0.05) { return -10.0; }
    return acc / wsum;
}

// Sun visibility 0..1, or -1 where the shadow map alone decides (ray tracing off). Within `G.rt.y` of the
// camera everything casts traced shadows; beyond, the plants' shadows come from the cascades and the
// terrain's still from rays, so mountains shade the valleys below them at any distance.
// With the denoiser on (G.denoise.x), the denoised visibility of last frame is used wherever it reprojects onto
// this surface, and a ray is traced only where it does not.
fn rt_sun_visibility(rel: vec3f, n: vec3f, dist: f32, frag: vec2f) -> f32 {
    if (G.rt.x < 0.5) { return -1.0; }
    if (G.denoise.x > 0.5 && G.light.w > 0.5) {
        let near = dist < G.rt.y;
        let v = rt_vis_denoised(rel, near);
        if (v >= 0.0) { return select(-2.0 + v, v, near); }
        // (no history here: the ray below, without the dither, so the mode matches the denoiser's)
        if (near) { return rt_sun_ray(rel, n, dist, frag, RT_MASK_ALL); }
        return -2.0 + rt_sun_ray(rel, n, dist, frag, RT_MASK_TERRAIN);
    }
    let dd = dist * (1.0 + (ign(frag + vec2f(5.0, 11.0)) - 0.5) * 0.1);
    if (dd < G.rt.y) { return rt_sun_ray(rel, n, dist, frag, RT_MASK_ALL); }
    return -2.0 + rt_sun_ray(rel, n, dist, frag, RT_MASK_TERRAIN);
}

// What a mirror near the camera (a puddle, lit() scene_reflection) reflects where last frame's picture cannot
// tell: the first thing along the reflected ray `d` from `o_rel` within `tmax`, roughly lit (a plain surface of the
// kind hit, facing the ray, in the light probes' light or the sky's, and the sun's unless a second ray finds it in
// shadow), a = 1; or a = 0 when the ray escapes and the sky shows.
fn rt_reflect(o_rel: vec3f, d: vec3f, tmax: f32) -> vec4f {
    if (G.rt.x < 0.5) { return vec4f(0.0); }
    // (the ground and the entities, solid, in the main TLAS: no leaf cards to cut out, so no candidates to test. rt_closest, which
    // tests the leaves, crashed lavapipe here in a fragment shader; the screen shows most trees anyway)
    var rq: RtQuery;
    rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_FORCE_OPAQUE, RT_MASK_TERRAIN | RT_MASK_ENTITY, 0.0, tmax, o_rel + G.rt_off.xyz, d));
    while (rayQueryProceed(&rq)) {}
    let hq = rayQueryGetCommittedIntersection(&rq);
    if (hq.kind == RAY_QUERY_INTERSECTION_NONE) { return vec4f(0.0); }
    let h = vec2f(hq.t, f32(hq.instance_custom_data >> 22u));
    let hp = o_rel + d * h.x;
    let up = normalize(hp - G.planet.xyz);
    var face = rt_face_none(d);
    //RT_HITS face = rt_face(getCommittedHitVertexPositions(&rq), hq.object_to_world, hq.barycentrics, d);
    face.pane = hq.geometry_index;
    var n = face.n;
    var emit = vec3f(0.0);
    // (plants dark green, the ground earth brown and level, entities as rt_entity_look says)
    var alb = vec3f(0.0);
    if (h.y > 1.5) {
        let e = rt_entity_look(hq.instance_custom_data, face, d, h.x * 0.0015, up);
        alb = e.alb;
        emit = e.emit;
    } else { n = up; }
    if (h.y < 0.5) { alb = vec3f(0.07, 0.10, 0.05); } else if (h.y < 1.5) { alb = vec3f(0.13, 0.12, 0.09); }
    let g = gi_ambient(hp + n * 0.05, n);
    var light = mix(sky_ambient(align_to_y(n, up)) * 0.6 * sky_day(up), g.rgb, g.w);
    // (in a furnished room: by its lamps and windows)
    let in_room = room_find(hp + n * 0.06, up);
    if (in_room > 0.0) { light = mix(light, room_light(hp, n, up, G.sun_color.rgb * G.sun_dir.w), in_room); }
    let L = G.sun_dir.xyz;
    let lu = dot(up, L);
    let ndl = select(0.45 * lu, max(dot(n, L), 0.0), face.known || h.y < 1.5);
    if (lu > 0.0 && ndl > 0.0 && !rt_occluded(hp + n * 0.05 + L * 0.05, L, 0.0, G.rt.w, RT_MASK_ALL)) {
        light += G.sun_color.rgb * G.sun_dir.w * ndl;
    }
    return vec4f(alb * light + emit, 1.0);
}

// ---------------------------------------------------------------------------
// Ray-traced reflections (Settings rt_reflections; G.rtr: x on, y roughness limit, z distance, w plants).
// A glossy surface near the camera (lit: wet streets, puddles, glass, car paint and its clear coat, metal, polished
// floors; water.wgsl: lakes and the sea) sends one ray a pixel along its reflection, spread over the GGX lobe of its
// roughness with a new random direction every frame so TAA averages the rough ones into a blur. What the ray hits:
// - is taken from last frame's picture where that shows the very point hit (reprojected, and the depth there is
//   that point's), so whatever is on screen reflects fully shaded, lamps, shadows and all;
// - else shaded from its kind: the ground a plain earth or sand colour, an entity its mesh's mean colour tinted by
//   its own (custom data, raytrace.rs ent_custom), its glow and, on a building, rows of windows (rt_entity_look), lit
//   on the side it really turns to the sun where the GPU returns the triangle hit; a plant its leaf texture's colour or bark; lit by the
//   light probes (or the sky) and the sun unless a second ray finds the point in shadow.
// a = 0 where the ray escapes: the caller shows the sky (or what the screen-space march finds, see lit).
// ---------------------------------------------------------------------------

// How much of a surface of roughness `rough` at distance `dist` takes the traced reflection, 0..1.
fn rt_refl_weight(rough: f32, dist: f32) -> f32 {
    if (G.rt.x < 0.5 || G.rtr.x < 0.5) { return 0.0; }
    let lim = G.rtr.y;
    return (1.0 - smoothstep(lim * 0.7, lim + 1e-4, rough)) * (1.0 - smoothstep(G.rtr.z * 0.75, G.rtr.z + 1e-3, dist));
}

// The reflected ray of a surface of normal `n` and roughness `rough` seen along `v` (towards the eye): the mirror
// direction turned by a GGX-distributed half vector (a new one each frame and pixel).
fn rt_refl_dir(n: vec3f, v: vec3f, rough: f32, frag: vec2f) -> vec3f {
    let r = reflect(-v, n);
    let a = rough * rough;
    if (a < 0.002) { return r; }
    let u1 = ign(frag + vec2f(17.0, 3.0));
    let u2 = fract(ign(frag + vec2f(41.0, 29.0)) + 0.618034 * (G.cam_delta.w % 32.0));
    let ct = sqrt((1.0 - u1) / (1.0 + (a * a - 1.0) * u1));
    let st = sqrt(max(1.0 - ct * ct, 0.0));
    let ph = u2 * 6.2831853;
    let t1 = normalize(cross(n, select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(n.y) > 0.9)));
    let t2 = cross(n, t1);
    let h = normalize(t1 * (st * cos(ph)) + t2 * (st * sin(ph)) + n * ct);
    let d = reflect(-v, h);
    // (a direction turned into the surface would only find the surface itself)
    return select(r, d, dot(d, n) > 0.02);
}

// An entity's colour and glow from its instance custom data (raytrace.rs ent_custom).
fn rt_entity_albedo(c: u32) -> vec4f {
    let q = vec3f(f32(c & 31u) / 31.0, f32((c >> 5u) & 63u) / 63.0, f32((c >> 11u) & 63u) / 63.0);
    let g = f32((c >> 18u) & 15u) * 0.5;
    return vec4f(q * q, g * g);
}

// The triangle a ray hit: its normal (render frame, towards the ray's start), and the point hit, the middle of the
// triangle's box and the normal along the mesh's own axes, in metres, where a building stands upright on y = 0.
// `known`: false where the GPU cannot tell, and the surface is taken to face the ray. `pane`: 1 a window, 2 a shop's
// window (raytrace.rs `Panes`: known on every GPU).
struct RtFace {
    n: vec3f,
    op: vec3f,
    on: vec3f,
    mid: vec3f,
    known: bool,
    metric: bool,
    pane: u32,
}
fn rt_face_none(d: vec3f) -> RtFace { return RtFace(-d, vec3f(0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0), false, true, 0u); }
fn rt_face(v: array<vec3f, 3>, m: mat4x3f, b: vec2f, d: vec3f) -> RtFace {
    let e1 = v[1] - v[0];
    let e2 = v[2] - v[0];
    let nw = cross(m * vec4f(e1, 0.0), m * vec4f(e2, 0.0));
    let l = length(nw);
    if (l < 1e-9) { return rt_face_none(d); }
    let n = nw / l;
    // (a building near the camera is a mesh of one unit from foot to roof, drawn at its size: kit.rs `unitize`. Taken
    // for metres, no window or shop was ever found on it. The blocks of houses far off are in metres.)
    let size = vec3f(length(m[0]), length(m[1]), length(m[2]));
    let metric = size.y < 1.5;
    let foot = vec3f(0.0, select(0.5 * size.y, 0.0, metric), 0.0);
    let mid = (min(v[0], min(v[1], v[2])) + max(v[0], max(v[1], v[2]))) * 0.5;
    return RtFace(select(n, -n, dot(n, d) > 0.0), (v[0] + e1 * b.x + e2 * b.y) * size + foot, normalize(cross(e1 * size, e2 * size)), mid * size + foot, true, metric, 0u);
}

// What an entity looks like to a ray that cannot see it drawn: `alb` its colour in the light, `emit` light it adds by
// itself (its glow, the sky in its windows, rooms alight after dark).
struct RtLook {
    alb: vec3f,
    emit: vec3f,
}

// The look of the entity of custom data `c` where a ray along `d` met it. `px`: the size (m) of what the ray stands
// for there; the windows melt into their mean when they are smaller than that.
fn rt_entity_look(c: u32, f: RtFace, d: vec3f, px: f32, up: vec3f) -> RtLook {
    let e = rt_entity_albedo(c);
    var o = RtLook(e.rgb, e.rgb * e.w);
    if (f.pane == 0u && (((c >> 17u) & 1u) == 0u || abs(f.on.y) > 0.5 && f.known)) { return o; }
    // a building's wall: windows 3 m apart on floors of 3.6 m, as wide and high as most (its own are in entity.wgsl
    // `facade`, which a ray cannot ask)
    var win = 0.46;
    var lit = 0.45;
    if (f.pane > 0u) {
        // the very pane: a room behind each, alight or not
        win = 1.0;
        let id = vec3i(floor(f.mid * 4.0));
        if (f.known) { lit = mix(step(hashf(id.x * 31 + id.z, id.y, 611u), 0.45), lit, smoothstep(1.0, 3.0, px)); }
        // (a shop has its lamps on by day too; what they add by night is in rt_town_night)
        if (f.pane == 2u) { lit = 0.0; }
    } else if (f.known) {
        let q = vec2f(dot(f.op, normalize(vec3f(f.on.z, 0.0, -f.on.x))) / 3.0, f.op.y / 3.6);
        let far = smoothstep(0.35, 1.2, px);
        let aa = max(px * 0.3, 0.01);
        let g = abs(fract(q) - vec2f(0.5, 0.55));
        let pane = smoothstep(0.38 + aa, 0.38 - aa, g.x) * smoothstep(0.30 + aa, 0.30 - aa, g.y);
        win = mix(pane, win, far);
        let cell = vec2i(floor(q * vec2f(0.5, 1.0)));
        lit = mix(step(hashf(cell.x + i32(f.on.x * 7.0), cell.y, 611u), 0.45), lit, far);
    }
    let cs = clamp(-dot(f.n, d), 0.0, 1.0);
    let F = 0.09 + 0.91 * pow(1.0 - cs, 5.0);
    let r = align_to_y(reflect(d, f.n), up);
    // (a mirrored ray that points down sees the street, not the sky)
    let sky = sky_env_at(vec3f(r.x, abs(r.y), r.z)) * SKY_FILL * G.sun_color.w * sky_day(up) * select(0.35, 1.0, r.y > 0.0);
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let night = max(1.0 - smoothstep(0.0, 0.25, day), smoothstep(0.02, 0.35, G.style.y));
    o.alb = mix(o.alb, vec3f(0.03), win);
    o.emit = mix(o.emit, sky * F + vec3f(1.0, 0.80, 0.55) * (0.42 * lit * night), win);
    if (f.pane == 2u) { o.emit += vec3f(1.0, 0.88, 0.72) * 0.16; }
    return o;
}

// By night, what the lamps of a town add to a thing that a ray met off the screen: `light` on it, `emit` by itself.
// (The probes know neither lamps nor shops. Without this all that stood behind the camera was black, and a car's paint
// showed less of a lit street with ray tracing than without: these are the values of lighting.wgsl `street_mirror`.)
fn rt_town_night(kind: u32, custom: u32, f: RtFace, px: f32) -> RtLook {
    var o = RtLook(vec3f(0.0), vec3f(0.0));
    if (G.style.y <= 0.0 || kind == 0u) { return o; }
    // (the lamps hang at 8 m: they light the street and the foot of its houses, not the towers)
    let wall = kind == 2u && f.known;
    let foot = select(1.0, mix(1.0, 0.15, smoothstep(7.0, 22.0, f.op.y)), wall);
    o.alb = mix(NIGHT_SKY, NIGHT_TOWN, G.swell2.z * g_town) * (0.7 * G.style.y * G.space.y * foot);
    // a shop's window: the goods in it, some bright, some dark
    if (f.pane == 2u) {
        let c = vec3i(floor(vec3f(f.op.x + f.op.z, f.op.y, f.op.x - f.op.z) * vec3f(1.7, 2.6, 1.7)));
        let goods = select(1.0, mix(0.45 + 1.1 * hashf(c.x * 13 + c.z, c.y, 749u), 1.0, smoothstep(0.15, 0.6, px)), f.known);
        o.emit = vec3f(1.0, 0.86, 0.66) * (2.6 * G.style.y * goods);
        return o;
    }
    // shop windows along the foot of a town's houses far off, but for the piers between them and those that are shut
    if (f.pane > 0u || !wall || !f.metric || ((custom >> 17u) & 1u) == 0u || abs(f.on.y) > 0.5) { return o; }
    let tall = min(max(G.world.w - 1.0, 0.0) * 8.0, 1.0);
    let e = 0.03 + px;
    let shop = smoothstep(0.6 - e, 0.6 + e, f.op.y) * smoothstep(3.4 + e, 3.4 - e, f.op.y) * tall;
    if (shop <= 0.0) { return o; }
    let q = dot(f.op, normalize(vec3f(f.on.z, 0.0, -f.on.x))) / 6.2;
    let open = step(0.3, hashf(i32(floor(q)), i32(f.on.x * 7.0), 748u));
    let pier = smoothstep(0.03, 0.05 + px * 0.2, 0.5 - abs(fract(q) - 0.5));
    o.emit = vec3f(1.0, 0.86, 0.66) * (2.6 * G.style.y * shop * mix(open * pier, 0.6, smoothstep(0.5, 2.0, px)));
    return o;
}

// The point `p_rel` (camera-relative, this frame) in last frame's picture, if that shows it: rgb, a = 1; else a = 0.
fn rt_refl_screen(p_rel: vec3f) -> vec4f {
    if (G.light.w < 0.5) { return vec4f(0.0); }
    let p = p_rel + G.cam_delta.xyz;
    let pc = G.prev_view_proj * vec4f(p, 1.0);
    if (pc.w <= 0.01) { return vec4f(0.0); }
    let ndc = pc.xy / pc.w;
    if (any(abs(ndc) > vec2f(0.99))) { return vec4f(0.0); }
    let uv = ndc * vec2f(0.5, -0.5) + 0.5;
    let dims = vec2f(textureDimensions(fb_depth));
    let d = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
    let my = length(p);
    // (the acceleration structure's ground is a coarser cut of the drawn one: allow for it)
    if (d < 0.5 || abs(d - my) > 0.02 * my + 0.2) { return vec4f(0.0); }
    return vec4f(textureSampleLevel(fb_color, lin_sampler, uv, 0.0).rgb, 1.0);
}

// A plant along a ray (acceleration structure frame) within `tmax`, the first the traversal accepts (not always the
// nearest): rgb its colour (the leaf texture's, or bark brown), w the distance, or w = -1 for none. This is the query
// the shadow rays make (rt_occluded): a closest-hit query that tests the leaf cards (rt_closest) crashed the software
// Vulkan driver in a fragment shader, and so did these queries in a loop.
fn rt_plant_any(o: vec3f, d: vec3f, tmax: f32) -> vec4f {
    var rp: ray_query;
    rayQueryInitialize(&rp, rt_tlas_plants, RayDesc(RAY_FLAG_TERMINATE_ON_FIRST_HIT, RT_MASK_PLANT, 0.0, tmax, o, d));
    var col = vec3f(0.16, 0.13, 0.10);
    while (rayQueryProceed(&rp)) {
        let c = rayQueryGetCandidateIntersection(&rp);
        let a = rt_leaf_rgba(c);
        if (a.a > 0.5) {
            col = a.rgb;
            rayQueryConfirmIntersection(&rp);
        }
    }
    let h = rayQueryGetCommittedIntersection(&rp);
    if (h.kind == RAY_QUERY_INTERSECTION_NONE) { return vec4f(0.0, 0.0, 0.0, -1.0); }
    return vec4f(col, h.t);
}

// The nearest plant along a ray, or near it: any hit, then any short of that one.
fn rt_plant_hit(o: vec3f, d: vec3f, tmax: f32) -> vec4f {
    let h1 = rt_plant_any(o, d, tmax);
    if (h1.w < 0.0) { return h1; }
    let h2 = rt_plant_any(o, d, h1.w * 0.999);
    return select(h1, h2, h2.w >= 0.0);
}

// The reflection along `d` from `o_rel` (camera-relative, already off the surface) within `tmax`; see above.
// `ground_gap`: how far (m) the ray must have risen over its start before the ground can stop it (0: at once).
fn rt_reflection(o_rel: vec3f, d: vec3f, tmax: f32, ground_gap: f32) -> vec4f {
    if (G.rt.x < 0.5) { return vec4f(0.0); }
    let o = o_rel + G.rt_off.xyz;
    var t = -1.0;
    var custom = 0u;
    var leaf = vec4f(0.0);
    var face = rt_face_none(d);
    // the ground and the entities: solid
    var rq: RtQuery;
    rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_FORCE_OPAQUE, RT_MASK_TERRAIN | RT_MASK_ENTITY, 0.0, tmax, o, d));
    while (rayQueryProceed(&rq)) {}
    let hm = rayQueryGetCommittedIntersection(&rq);
    if (hm.kind != RAY_QUERY_INTERSECTION_NONE) {
        t = hm.t;
        custom = hm.instance_custom_data;
        //RT_HITS face = rt_face(getCommittedHitVertexPositions(&rq), hm.object_to_world, hm.barycentrics, d);
        face.pane = hm.geometry_index;
    }
    // (the ground in the acceleration structure is a coarser cut of the drawn one, and stands a little above it in
    // places: a ray leaving a puddle at a low angle met it within a metre or two and mirrored the grass beside the
    // puddle. So the ground counts only once the ray has risen `ground_gap` over its start; a hit on it before that
    // is passed and the ray goes on from there.)
    let rise = dot(d, normalize(o_rel - G.planet.xyz));
    let tmin_g = min(ground_gap / max(rise, 0.03), 30.0);
    if (t > 0.0 && t < tmin_g && (custom >> 22u) == 1u) {
        t = -1.0;
        var rq2: RtQuery;
        rayQueryInitialize(&rq2, rt_tlas, RayDesc(RAY_FLAG_FORCE_OPAQUE, RT_MASK_TERRAIN | RT_MASK_ENTITY, tmin_g, tmax, o, d));
        while (rayQueryProceed(&rq2)) {}
        let h2 = rayQueryGetCommittedIntersection(&rq2);
        if (h2.kind != RAY_QUERY_INTERSECTION_NONE) {
            t = h2.t;
            custom = h2.instance_custom_data;
            //RT_HITS face = rt_face(getCommittedHitVertexPositions(&rq2), h2.object_to_world, h2.barycentrics, d);
            face.pane = h2.geometry_index;
        }
    }
    // the plants, up to that hit: the leaf cards cut out by their texture
    if (G.rtr.w > 0.5) {
        let ph = rt_plant_hit(o, d, select(tmax, t, t > 0.0));
        if (ph.w > 0.0) {
            t = ph.w;
            custom = 0u;
            leaf = vec4f(ph.rgb, 1.0);
        }
    }
    if (t < 0.0) { return vec4f(0.0); }
    let p = o_rel + d * t;
    let scr = rt_refl_screen(p);
    if (scr.a > 0.0) { g_rtr_src = 1u; return scr; }
    g_rtr_src = 2u;
    // off screen or hidden there: a plain surface of the kind hit
    let kind = custom >> 22u;
    let up = normalize(p - G.planet.xyz);
    var n = -d;
    var alb = vec3f(0.16, 0.13, 0.10);
    var emit = vec3f(0.0);
    let solid = kind == 1u || (kind == 2u && face.known);
    if (kind == 2u) {
        n = face.n;
        let e = rt_entity_look(custom, face, d, t * 0.0015, up);
        alb = e.alb;
        emit = e.emit;
    } else if (kind == 1u) {
        // the ground (seen from above: lit as level ground): earth and grass, sand by the water, darker when wet
        n = up;
        let h = altitude(p) - G.world.y;
        alb = mix(vec3f(0.30, 0.27, 0.19), vec3f(0.11, 0.12, 0.07), smoothstep(0.5, 2.5, h));
        alb = mix(alb, vec3f(0.86, 0.88, 0.92), min(max(G.season_c.y, snow_lying()) * 1.6, 1.0) * 0.8);
        alb *= 1.0 - 0.4 * G.wet.x;
    } else if (leaf.a > 0.0) {
        alb = leaf.rgb;
    }
    let g = gi_ambient(p + n * 0.05, n);
    var light = mix(sky_ambient(align_to_y(n, up)) * 0.6 * sky_day(up), g.rgb, g.w);
    // (in a furnished room: by its lamps and windows)
    let in_room = room_find(p + n * 0.06, up);
    if (in_room > 0.0) { light = mix(light, room_light(p, n, up, G.sun_color.rgb * G.sun_dir.w), in_room); }
    let town = rt_town_night(kind, custom, face, t * 0.0015);
    light += town.alb * (1.0 - in_room);
    emit += town.emit * (1.0 - in_room);
    let L = G.sun_dir.xyz;
    let lu = dot(up, L);
    let ndl = select(0.45 * lu, max(dot(n, L), 0.0), solid);
    if (lu > 0.0 && ndl > 0.0 && !rt_occluded(p + n * (0.05 + t * 0.001) + L * 0.05, L, 0.0, G.rt.w, select(RT_MASK_TERRAIN | RT_MASK_ENTITY, RT_MASK_ALL, G.rtr.w > 0.5))) {
        light += G.sun_color.rgb * G.sun_dir.w * ndl * cloud_shadow(p, up);
    }
    return vec4f(alb * light + emit, 1.0);
}

// ---------------------------------------------------------------------------
// Global illumination: light probes lit by ray tracing (gi_update in shaders/gi_update.wgsl, Renderer::render).
// Three cascades of 32 x 16 x 32 probes around the camera (2.5 m, 10 m and 40 m apart; the grid's floor sits a
// little under the ground below the camera). A probe is a lattice point of the render frame; the grid scrolls
// with the camera and each lattice point keeps its place in the buffer (toroidal addressing), so moving only
// refreshes the probes that came into the grid. Per probe four vec4f: the incoming light as a linear (L1)
// spherical harmonic per colour (x mean radiance, yzw 3 x the mean of radiance times direction), then the
// lattice point it belongs to and its weight (0 = none yet, or inside the ground).
// ---------------------------------------------------------------------------
@group(0) @binding(17) var<storage, read> gi_probes: array<vec4f>;
const GI_N: vec3i = vec3i(32, 16, 32);
const GI_PER: u32 = 16384u;
const GI_CASC: u32 = 3u;

fn gi_spacing(c: u32) -> f32 { return G.gi.z * f32(1u << (2u * c)); }

// The lowest lattice corner of cascade `c` this frame.
fn gi_base(c: u32) -> vec3i {
    let s = gi_spacing(c);
    let h = f32(GI_N.y) * s;
    let centre = vec3f(G.cam_pos.x, G.light3.x + 0.2 * h, G.cam_pos.z);
    return vec3i(floor(centre / s)) - GI_N / 2;
}

fn gi_slot(c: u32, cell: vec3i) -> u32 {
    let m = ((cell % GI_N) + GI_N) % GI_N;
    return c * GI_PER + u32((m.y * GI_N.z + m.z) * GI_N.x + m.x);
}

// Diffuse light (as the ambient term of lit: irradiance / pi) from one cascade at render-frame point `pw`
// (relative to the frame, not the camera) for normal `n`; w = how much of it to trust (0 outside the grid).
fn gi_cascade(c: u32, pw: vec3f, n: vec3f) -> vec4f {
    let s = gi_spacing(c);
    let base = gi_base(c);
    let local = pw / s - vec3f(base);
    let c0 = vec3i(floor(local));
    if (any(c0 < vec3i(0)) || any(c0 > GI_N - 2)) { return vec4f(0.0); }
    let f = local - vec3f(c0);
    let e = min(local, vec3f(GI_N - 1) - local);
    let fade = smoothstep(0.5, 3.0, min(e.x, min(e.y, e.z)));
    var acc = vec3f(0.0);
    var sw = 0.0;
    var st = 0.0;
    for (var k = 0u; k < 8u; k++) {
        let o = vec3i(vec3u(k & 1u, (k >> 1u) & 1u, k >> 2u));
        let cell = base + c0 + o;
        let i = gi_slot(c, cell) * 4u;
        let p3 = gi_probes[i + 3u];
        if (p3.w <= 0.0 || any(vec3i(p3.xyz) != cell)) { continue; }
        let ofs = vec3f(o);
        let tri = (ofs.x * f.x + (1.0 - ofs.x) * (1.0 - f.x)) * (ofs.y * f.y + (1.0 - ofs.y) * (1.0 - f.y)) * (ofs.z * f.z + (1.0 - ofs.z) * (1.0 - f.z));
        // probes behind the surface count for less (they see the other side of it)
        let to = normalize(vec3f(cell) * s - pw + n * 1e-3);
        let wd = 0.5 + 0.5 * dot(to, n);
        let w = tri * (wd * wd + 0.05) * p3.w;
        let r = gi_probes[i];
        let g = gi_probes[i + 1u];
        let b = gi_probes[i + 2u];
        let e3 = vec3f(r.x + dot(r.yzw, n) * (2.0 / 3.0), g.x + dot(g.yzw, n) * (2.0 / 3.0), b.x + dot(b.yzw, n) * (2.0 / 3.0));
        acc += max(e3, vec3f(0.0)) * w;
        sw += w;
        st += tri * p3.w;
    }
    if (sw < 1e-5) { return vec4f(0.0); }
    return vec4f(acc / sw, fade * min(st * 4.0, 1.0));
}

// Diffuse light at camera-relative point `rel` (render frame) with normal `n`, from the finest cascade that
// covers it; w = 0 where no probe does (the caller keeps its own estimate there).
fn gi_ambient(rel: vec3f, n: vec3f) -> vec4f {
    if (G.gi.x < 0.5) { return vec4f(0.0); }
    let pw = rel + G.cam_pos.xyz;
    let v = -normalize(rel + vec3f(0.0, 1e-4, 0.0));
    var rgb = vec3f(0.0);
    var a = 0.0;
    for (var c = 0u; c < GI_CASC; c++) {
        let s = gi_spacing(c);
        // off the surface a little, and towards the eye, so a probe just behind it does not leak through
        let r = gi_cascade(c, pw + n * (0.3 * s) + v * (0.1 * s), n);
        let k = r.w * (1.0 - a);
        rgb += r.rgb * k;
        a += k;
        if (a > 0.999) { break; }
    }
    if (a < 1e-4) { return vec4f(0.0); }
    return vec4f(rgb / a, a);
}

// Shadows of local lights (lighting.wgsl local_shadow, src/local_shadows.rs): whether light at `lp` (camera-relative,
// its glowing part `radius` metres across) reaches the point `rel` with normal `n_in`: 1 or 0, or -1 where the GPU does
// not trace this frame. One ray to a random point of the light's disc as seen from the point, so the penumbra is as
// wide as the light makes it; TAA averages the rays over frames. A light that looks large from the point (a hearth, a
// campfire) has a penumbra metres wide, where one ray a frame left grain that crawled: near the camera such a light
// gets 3 rays spread evenly over its disc, turned anew each frame, and 3 more between them where the first do not agree.
// Inside a furnished room no ray looks for plants outdoors. The ray stops short of the light (by `housing` metres,
// more for a large one), so the bulb, lamp head or lantern the light sits in does not shadow it.
fn rt_local_visibility(rel: vec3f, n_in: vec3f, lp: vec3f, radius: f32, housing: f32, frag: vec2f) -> f32 {
    if (G.lshadow.x < 0.5 || G.lshadow.x > 1.5) { return -1.0; }
    let to = lp - rel;
    let dist = length(to);
    let L = to / max(dist, 1e-4);
    let r1 = ign(frag);
    let t1 = normalize(cross(L, select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(L.y) > 0.9)));
    let t2 = cross(L, t1);
    let eye = length(rel);
    let n = rt_lift(n_in, L, eye);
    let bias = rt_bias(eye);
    let o = rel + n * bias;
    let stop = max(housing, radius * 1.5);
    // (a fire is wider than its flames: the embers, and the bricks it lights)
    let disc = radius * select(1.0, 1.1, radius > 0.3);
    let wide = disc / max(dist, 1e-4);
    let mask = select(RT_MASK_ALL, RT_MASK_TERRAIN | RT_MASK_ENTITY, rm_n > 0u);
    if (wide < 0.03 || eye > 20.0) {
        let a = fract(ign(frag + vec2f(31.0, 7.0)) + 0.618034 * (G.cam_delta.w % 32.0)) * 6.2831853;
        let seg = lp + (t1 * cos(a) + t2 * sin(a)) * (sqrt(r1) * disc) - o;
        let len = length(seg);
        if (len - stop <= bias) { return 1.0; }
        return select(1.0, 0.0, rt_occluded(o, seg / len, bias * 0.5, len - stop, mask));
    }
    // (six rings of the disc, each the same area of it: the first three rays take every other ring, a third of a turn
    // apart, the rest the rings between)
    let r2 = fract(ign(frag.yx + vec2f(17.0, 43.0)) + 0.754878 * (G.cam_delta.w % 32.0));
    var seen = 0.0;
    for (var k = 0u; k < 6u; k++) {
        if (k == 3u && (seen < 0.5 || seen > 2.5)) { return seen / 3.0; }
        let second = f32(k / 3u);
        let turn = f32(k % 3u);
        let a = (r1 + turn / 3.0 + second / 6.0) * 6.2831853;
        let seg = lp + (t1 * cos(a) + t2 * sin(a)) * (sqrt((turn * 2.0 + 1.0 - second + r2) / 6.0) * disc) - o;
        let len = length(seg);
        // (the plants with the first ray alone: leaves are grainy as they are, and their test is the dear one)
        if (len - stop <= bias || !rt_occluded(o, seg / len, bias * 0.5, len - stop, select(RT_MASK_TERRAIN | RT_MASK_ENTITY, mask, k == 0u))) { seen += 1.0; }
    }
    return seen / 6.0;
}
