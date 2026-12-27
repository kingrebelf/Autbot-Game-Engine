// ---------------------------------------------------------------------------
// Global illumination: refreshing the light probes (see the end of rt.wgsl for what a probe holds and how
// the lighting reads them). Put at the end of terrain.wgsl in its ray-traced modules only, because a hit on
// the ground is coloured with the ground's own recipe (lowpoly_ground, the photoreal ground averaged out) from
// the ground cache. One workgroup per probe, one ray per thread: 64 rays over the sphere, turned a different
// way each refresh, averaged into the probe over time.
//
// What a ray brings back: the sky where it escapes; where it hits, the surface's colour times the sun on it
// (with a shadow ray) plus the probes' own light there, so light bounces again every refresh.
// ---------------------------------------------------------------------------
@group(2) @binding(9) var<storage, read> gi_grid: array<u32>;          // the ground cache's grid triangles
@group(2) @binding(10) var<storage, read_write> gi_out: array<vec4f>;  // copied over gi_probes after the pass

var<workgroup> gi_rad: array<vec4f, 64>;
var<workgroup> gi_dir: array<vec3f, 64>;

struct GiHit {
    t: f32,
    custom: u32,
    prim: u32,
    bary: vec2f,
    // rgb of the leaf card hit (a = 1), or a = 0 when the hit was not on a leaf
    leaf: vec4f,
    // the triangle hit of the ground or an entity (rt.wgsl)
    face: RtFace,
}

fn gi_trace(o_rel: vec3f, d: vec3f, tmax: f32) -> GiHit {
    let p = o_rel + G.rt_off.xyz;
    var o: GiHit;
    o.t = -1.0;
    o.face = rt_face_none(d);
    // the terrain and the entities (opaque) first, then the plants up to that hit (rt.wgsl)
    var rq: RtQuery;
    rayQueryInitialize(&rq, rt_tlas, RayDesc(RAY_FLAG_NONE, RT_MASK_ALL, 0.0, tmax, p, d));
    while (rayQueryProceed(&rq)) {}
    let hm = rayQueryGetCommittedIntersection(&rq);
    var tm = tmax;
    if (hm.kind != RAY_QUERY_INTERSECTION_NONE) {
        o.t = hm.t;
        o.custom = hm.instance_custom_data;
        o.prim = hm.primitive_index;
        o.bary = hm.barycentrics;
        //RT_HITS o.face = rt_face(getCommittedHitVertexPositions(&rq), hm.object_to_world, hm.barycentrics, d);
        o.face.pane = hm.geometry_index;
        tm = hm.t;
    }
    var rp: ray_query;
    rayQueryInitialize(&rp, rt_tlas_plants, RayDesc(RAY_FLAG_NONE, RT_MASK_ALL, 0.0, tm, p, d));
    var leaf = vec4f(0.0);
    var lt = -1.0;
    while (rayQueryProceed(&rp)) {
        let c = rayQueryGetCandidateIntersection(&rp);
        let a = rt_leaf_rgba(c);
        if (a.a > 0.5) {
            rayQueryConfirmIntersection(&rp);
            leaf = vec4f(a.rgb, 1.0);
            lt = c.t;
        }
    }
    let h = rayQueryGetCommittedIntersection(&rp);
    if (h.kind == RAY_QUERY_INTERSECTION_NONE) { return o; }
    o.t = h.t;
    o.custom = h.instance_custom_data;
    o.prim = h.primitive_index;
    o.bary = h.barycentrics;
    o.leaf = vec4f(0.0);
    if (abs(h.t - lt) <= 1e-4 * max(h.t, 1.0)) { o.leaf = leaf; }
    return o;
}

fn gi_pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Diffuse light arriving at a hit point: the probes where they reach, else the sky estimate, dimmed a little
// (a hit point is usually more closed in than open ground).
fn gi_at_hit(rel: vec3f, n: vec3f, up: vec3f) -> vec3f {
    let fall = sky_ambient(align_to_y(n, up)) * 0.6 * sky_day(up);
    let g = gi_ambient(rel, n);
    return mix(fall, g.rgb, g.w);
}

@compute @workgroup_size(64)
fn gi_update(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) li: u32) {
    let probe = (u32(G.gi.w) + wg.x) % (GI_PER * GI_CASC);
    let c = probe / GI_PER;
    let k = probe % GI_PER;
    let m = vec3i(i32(k % 32u), i32(k / 1024u), i32((k / 32u) % 32u));
    let base = gi_base(c);
    let cell = base + (((m - base) % GI_N) + GI_N) % GI_N;
    let s = gi_spacing(c);
    let rel = vec3f(cell) * s - G.cam_pos.xyz;
    let up = normalize(rel - G.planet.xyz);

    // this thread's ray: a spherical Fibonacci point, the set turned about the up axis and shifted along it anew
    // every refresh
    let hsh = gi_pcg(probe * 9781u + u32(G.cam_delta.w));
    let j0 = f32(hsh & 0xffffu) / 65536.0;
    let j1 = f32(hsh >> 16u) / 65536.0;
    let zf = 1.0 - 2.0 * (f32(li) + j0) / 64.0;
    let ph = f32(li) * 2.3999632 + j1 * 6.2831853;
    let rr = sqrt(max(1.0 - zf * zf, 0.0));
    let tx = normalize(cross(up, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), abs(up.x) > 0.9)));
    let tz = cross(tx, up);
    let d = normalize(tx * (rr * cos(ph)) + up * zf + tz * (rr * sin(ph)));

    let L = G.sun_dir.xyz;
    let sun = G.sun_color.rgb * G.sun_dir.w;
    var rad = vec3f(0.0);
    var inside = 0.0;
    let h = gi_trace(rel, d, G.rt.w);
    if (h.t < 0.0) {
        let du = align_to_y(d, up);
        if (du.y > -0.05) {
            rad = sky_env_at(du) * SKY_FILL * G.sun_color.w * sky_day(up);
        } else {
            // below the horizon with nothing in the way: ground beyond the traced terrain
            rad = vec3f(0.12, 0.11, 0.08) * (sun * max(dot(up, L), 0.0) + sky_ambient(vec3f(0.0, 1.0, 0.0)) * 0.5);
        }
    } else {
        let hp = rel + d * h.t;
        let kind = h.custom >> 22u;
        var n = -d;
        var alb = vec3f(0.35);
        var emit = vec3f(0.0);
        var sun_k = 1.0;
        if (kind == 1u) {
            // the ground: its kept vertices (terrain.wgsl vc_bake), blended by the hit's barycentrics
            let b = (h.custom >> 19u) & 7u;
            let slot = h.custom & 0x7ffffu;
            let w = vec3f(1.0 - h.bary.x - h.bary.y, h.bary.x, h.bary.y);
            var v0 = vec4f(0.0);
            var v1 = vec4f(0.0);
            var v2 = vec4f(0.0);
            var v3 = vec4f(0.0);
            var v4 = vec4f(0.0);
            var v8 = 0.0;
            for (var q = 0u; q < 3u; q++) {
                let a = (slot * VC_VERTS + gi_grid[h.prim * 3u + q]) * VC_STRIDE;
                v0 += vc_in[a] * w[q];
                v1 += vc_in[a + 1u] * w[q];
                v2 += vc_in[a + 2u] * w[q];
                v3 += vc_in[a + 3u] * w[q];
                v4 += vc_in[a + 4u] * w[q];
                v8 += vc_in[a + 8u].x * w[q];
            }
            let nb = normalize(v1.xyz);
            let ub = normalize(v2.xyz);
            n = body_rot(b) * nb;
            if (dot(n, d) > 0.0) {
                // the ground seen from below: this probe is under it
                inside = 1.0;
            }
            let slope = 1.0 - dot(nb, ub);
            let ht = v0.w;
            g_wl = v8;
            season_set(ub.y, place_temp(biome_mode(b), v3.x, ub.y));
            var bs: BiomeSample;
            if (biome_mode(b)) { bs = biome_sample(b, v3, max(ht - zero_level(b), 0.0), slope); }
            alb = lowpoly_ground(b, bs, slope, ht, v2.w, v4.w, v1.w, rock_tint(rock_kind(b, wpos_from_rel(b, hp)), 0.4));
        } else if (kind == 0u) {
            if (h.leaf.a > 0.0) {
                // a leaf: thin, so it is seen lit from both sides: what falls on the near side is reflected, what
                // falls on the far side shines through (a green leaf passes on about as much as it reflects). The
                // light diffuses down through a crown layer by layer like this, and a canopy seen from below glows.
                // (a little less saturated than the texture: the cards' green, bounced again and again inside a crown,
                // turned the whole understorey a uniform green)
                alb = mix(h.leaf.rgb, vec3f(dot(h.leaf.rgb, vec3f(0.3, 0.55, 0.15))), 0.35);
                sun_k = 0.0;
            } else {
                alb = vec3f(0.16, 0.13, 0.10);
            }
        } else {
            // a building, a car, a thing: its own colour on the side it really turns to the sun, so a red brick wall
            // warms the street before it and a street's shaded side stays in shade (windows as their mean)
            n = h.face.n;
            let e = rt_entity_look(h.custom, h.face, d, 10.0, up);
            alb = e.alb;
            emit = e.emit;
        }
        let thin = sun_k < 0.5;
        var direct = vec3f(0.0);
        let ndl = select(max(dot(n, L), 0.0), abs(dot(n, L)), thin);
        if (ndl > 0.0 && dot(up, L) > -0.08 && inside == 0.0) {
            let nn = select(n, -n, dot(n, L) < 0.0);
            let bias = 0.03 + h.t * 0.001;
            if (!rt_occluded(hp + nn * bias, L, 0.0, G.rt.w, RT_MASK_ALL)) {
                direct = sun * ndl * smoothstep(-0.08, 0.05, dot(up, L));
            }
        }
        var amb_hit = gi_at_hit(hp + n * 0.05, n, up);
        if (thin) { amb_hit += gi_at_hit(hp - n * 0.05, -n, up); }
        // (G.gi.y: the bounce setting, gi_bounce; 1 = as traced. What it adds above 1 stands for light the rays
        // miss, scattered about many times inside the crowns and off the ground; it is added grey, at the
        // brightness of what was traced: multiplying the traced colour instead doubled the leaves' and the
        // grass's green and turned everything in the shade, skin most visibly, green)
        let traced = alb * (direct + amb_hit);
        rad = traced + vec3f(dot(traced, vec3f(0.2126, 0.7152, 0.0722)) * max(G.gi.y - 1.0, 0.0));
        if (G.gi.y < 1.0) { rad = traced * G.gi.y; }
        rad += emit;
    }
    // (no single ray may swamp the average: a sliver of sun through a gap would light the whole probe)
    rad = min(rad, vec3f(max(dot(sun, vec3f(0.3333)) * 0.5 + 2.0 * G.sun_color.w, 1e-3)));
    gi_rad[li] = vec4f(rad, inside);
    gi_dir[li] = d;
    workgroupBarrier();
    if (li != 0u) { return; }

    var l0 = vec3f(0.0);
    var lr = vec3f(0.0);
    var lg = vec3f(0.0);
    var lb = vec3f(0.0);
    var back = 0.0;
    for (var i = 0u; i < 64u; i++) {
        let r = gi_rad[i];
        let dd = gi_dir[i];
        l0 += r.rgb;
        lr += r.r * dd;
        lg += r.g * dd;
        lb += r.b * dd;
        back += r.w;
    }
    l0 *= 1.0 / 64.0;
    let k3 = 3.0 / 64.0;
    var nr = vec4f(l0.r, lr * k3);
    var ng = vec4f(l0.g, lg * k3);
    var nbv = vec4f(l0.b, lb * k3);
    let slot_i = gi_slot(c, cell) * 4u;
    let o3 = gi_probes[slot_i + 3u];
    let same = o3.w > 0.0 && all(vec3i(o3.xyz) == cell);
    // a probe that sees the underside of the ground on many rays is buried: it gives no light
    let ok = back < 0.2 * 64.0;
    let hy = select(0.0, 0.85, same);
    if (same) {
        nr = mix(nr, gi_probes[slot_i], hy);
        ng = mix(ng, gi_probes[slot_i + 1u], hy);
        nbv = mix(nbv, gi_probes[slot_i + 2u], hy);
    }
    gi_out[slot_i] = nr;
    gi_out[slot_i + 1u] = ng;
    gi_out[slot_i + 2u] = nbv;
    gi_out[slot_i + 3u] = vec4f(vec3f(cell), select(0.0, 1.0, ok));
}
