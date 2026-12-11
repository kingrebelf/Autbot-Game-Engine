// Lakes, rivers and oceans: the planet's sea-level sphere, drawn with the same
// cube-sphere quadtree nodes as the terrain (only nodes that dip below sea
// level). Water depth comes from the terrain recipe at each vertex.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> nodes: array<Node>;
@group(2) @binding(1) var<storage, read> shape_bake: array<vec4f>;  // see "shape multipliers, baked" in planet.wgsl

// The node's baked shape_cf (see "shape multipliers, baked" in planet.wgsl) between four grid points `st` apart, starting at i.
fn shape_bil(base: u32, i: vec2u, st: u32, f: vec2f) -> vec4f {
    let a = base + i.y * SHAPE_ROW + i.x;
    let dy = st * SHAPE_ROW;
    return mix(mix(shape_bake[a], shape_bake[a + st], f.x), mix(shape_bake[a + dy], shape_bake[a + dy + st], f.x), f.y);
}

// The multipliers at grid position g (0..32) of a node. k is the vertex's CDLOD morph: at 1 the grid
// points are read as the next coarser node has them (every second one), so that the two meet without a
// step along their shared edge, and a node that splits starts where its parent was.
fn shape_q_node(b: u32, slot: u32, g: vec2f, k: f32) -> ShapeQ {
    let base = slot * SHAPE_TEXELS;
    let t = clamp(g * 0.5, vec2f(0.0), vec2f(16.0));
    let i = min(vec2u(t), vec2u(15u));
    var cf = shape_bil(base, i, 1u, t - vec2f(i));
    if (k > 0.0) {
        let j = min(vec2u(t * 0.5), vec2u(7u)) * 2u;
        cf = mix(cf, shape_bil(base, j, 2u, (t - vec2f(j)) * 0.5), k);
    }
    return shape_q(b, cf.xyz);
}

struct VOut {
    @invariant @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) up: vec3f,
    @location(2) depth: f32,
    @location(3) @interpolate(flat) body: u32,
    @location(5) warm: f32,     // 0 cool seas .. 1 tropical seas (by latitude on planets with climates): clear and turquoise over shallows
    @location(4) flow: vec3f,   // rivers: which way the water runs (body space), length 0..1; zero on lakes and seas
};

// with_bed: the colour pass wants the depth of the water everywhere. The depth pre-pass (vs_depth) does
// not, and so reads no terrain at all on nodes without a river: that is most of the water's cost.
fn water_vs(vid: u32, ni: u32, with_bed: bool) -> VOut {
    let node = nodes[ni];
    let b = (node.info >> 4u) & 15u;
    g_river_off = (node.info & 0x4000u) != 0u;
    g_mtn_off = (node.info & 0x2000u) != 0u;
    let rot = body_rot(b);
    let sea = body_sea(b);
    var g = vec2f(f32(vid % 33u), f32(vid / 33u));
    var gp = node_grid(node, g);
    let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * sea));
    let k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
    if (k > 0.0) {
        g = g - fract(g * 0.5) * 2.0 * k;
        gp = node_grid(node, g);
    }
    // Border vertices reach a little into the neighbouring node (as the terrain's do): neighbours
    // compute the shared edge from different origins and rounding would leave hairline gaps with
    // the lake bed showing through. The depth pre-pass (fs_depth, then colour at depth-equal)
    // makes sure the overlap is still blended only once.
    let g0 = vec2f(f32(vid % 33u), f32(vid / 33u));
    let edge = step(vec2f(31.5), g0) - step(g0, vec2f(0.5));
    if (edge.x != 0.0 || edge.y != 0.0) { g += edge * 0.04; gp = node_grid(node, g); }
    // The bed first: it also finds the water level here (g_wl: the sea, or a river running above it)
    // and which way a river runs (g_rflow).
    // (Only nodes a river crosses ask for that, bit 15 of info: elsewhere the level is the sea's and
    // the depth pre-pass, which needs no bed, stays as cheap as it was.)
    var bed = 0.0;
    var wl = sea;
    var flow = vec3f(0.0);
    if ((node.info & 0x8000u) != 0u) {
        g_flow_on = true;
        if (shape_on(b)) {
            bed = terrain_height_q(b, gp.wp, gp.dir, shape_q_node(b, node_slot(node), g, k));
        } else {
            bed = terrain_height(b, gp.wp, gp.dir);
        }
        wl = g_wl;
        flow = g_rflow;
    } else if (with_bed) {
        if (shape_on(b)) {
            bed = terrain_height_q(b, gp.wp, gp.dir, shape_q_node(b, node_slot(node), g, k));
        } else {
            bed = terrain_height(b, gp.wp, gp.dir);
        }
    }
    let rel = node.center_rel + rot * (gp.off + gp.dir * wl);
    var o: VOut;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.up = rot * gp.dir;
    o.depth = wl - bed;
    o.flow = flow;
    o.warm = 0.0;
    if (biome_mode(b)) {
        o.warm = smoothstep(0.60, 0.80, 1.0 + PL.bodies[b].az2.z - pow(abs(gp.dir.y), 1.4) * 1.02 * climate_gradient(b));
    }
    o.body = b;
    return o;
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_vs(vid, ni, true); }

@vertex
fn vs_depth(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut { return water_vs(vid, ni, false); }

fn wave_normal(wp: WPos, rot: mat3x3f, up: vec3f, dist: f32) -> vec3f {
    let t = G.cam_pos.w;
    let fade = 1.0 - smoothstep(200.0, 2500.0, dist);
    // every octave fades out before its wavelength shrinks below a pixel
    var d = vnoise3(wpos_add(wp, vec3f(t * 0.6, 0.0, t * 0.4)), 5, 6u, 61u).yzw * 0.045 * (1.0 - smoothstep(600.0, 6000.0, dist));
    d += vnoise3(wpos_add(wp, vec3f(-t * 0.3, 0.0, t * 0.2)), 3, 3u, 62u).yzw * 0.03 * fade;
    d += vnoise3(wpos_add(wp, vec3f(t * 0.21, 0.0, t * 0.15)), 3, 1u, 63u).yzw * 0.018 * fade;
    // wind raises the chop: a calm day is nearly a mirror, a gale is rough (1 = the default breeze)
    let dr = rot * (d * clamp(0.45 + 0.55 * G.fog.w, 0.45, 2.2));
    return normalize(up - (dr - up * dot(dr, up)));
}

// Ripples of running water: the same small waves as a lake's, carried downstream. `flow` is the
// river's direction (body space, length 0..1 = how fast). The pattern is drawn twice, half a period
// apart, and the two are cross-faded, so that it never stretches however long the water runs.
fn flow_ripples(wp: WPos, rot: mat3x3f, up: vec3f, dist: f32, flow: vec3f) -> vec3f {
    let fade = 1.0 - smoothstep(150.0, 1200.0, dist);
    if (fade <= 0.0) { return vec3f(0.0); }
    let period = 3.0;
    var d = vec3f(0.0);
    for (var j = 0; j < 2; j++) {
        let ph = fract(G.cam_pos.w / period + 0.5 * f32(j));
        let q = wpos_add(wp, flow * (-(ph - 0.5) * period * 1.7) + vec3f(3.7, 1.9, 2.3) * f32(j));
        d += (1.0 - abs(2.0 * ph - 1.0)) * (vnoise3(q, 3, 3u, 64u).yzw * 0.050 + vnoise3(q, 3, 1u, 65u).yzw * 0.028);
    }
    let dr = rot * (d * (fade * (0.4 + 0.6 * length(flow))));
    return dr - up * dot(dr, up);
}

// What the reflected ray hits, found in last frame's picture: shores, trees, hills and clouds
// mirrored in the lake. rgb colour, a = how much to trust it (0 where the ray leaves the screen
// or passes behind things).
fn reflect_scene(rel: vec3f, r: vec3f, px: vec2f) -> vec4f {
    if (G.light.w < 0.5) { return vec4f(0.0); }
    let dims = vec2f(textureDimensions(fb_depth));
    let noise = fract(52.9829189 * fract(0.06711056 * px.x + 0.00583715 * px.y));
    let dist = length(rel);
    var t = max(dist * 0.02, 0.3) * (0.6 + 0.8 * noise);
    var t_prev = 0.0;
    for (var k = 0; k < 20; k++) {
        let p = rel + r * t + G.cam_delta.xyz;
        let pc = G.prev_view_proj * vec4f(p, 1.0);
        if (pc.w <= 0.01) { return vec4f(0.0); }
        let ndc = pc.xy / pc.w;
        if (any(abs(ndc) > vec2f(1.0))) { return vec4f(0.0); }
        let uv = ndc * vec2f(0.5, -0.5) + 0.5;
        let d = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
        let my = length(p);
        // behind what was on screen there: a hit if the surface is not far in front of the ray
        if (d > 0.5 && d < my) {
            if (my - d > (t - t_prev) * 2.5 + my * 0.05) { return vec4f(0.0); }
            let edge = min(1.0 - abs(ndc.x), 1.0 - abs(ndc.y));
            let c = textureSampleLevel(fb_color, lin_sampler, uv, 0.0).rgb;
            return vec4f(c, smoothstep(0.0, 0.12, edge));
        }
        t_prev = t;
        t *= 1.45;
    }
    return vec4f(0.0);
}

@fragment
fn fs_depth() -> @location(0) vec4f { return vec4f(0.0); }

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let up = normalize(i.up);
    let dist = length(i.rel);
    let v = i.rel / max(dist, 1e-3);
    // low-poly art style: flat water, no ripples
    var n = up;
    if (!(G.style.x > 1.5 && G.style.x < 2.5)) {
        n = wave_normal(wpos_from_rel(i.body, i.rel), body_rot(i.body), up, dist);
        if (dot(i.flow, i.flow) > 0.0004) { n = normalize(n - flow_ripples(wpos_from_rel(i.body, i.rel), body_rot(i.body), up, dist, i.flow)); }
        // rain: rings spread from the drops close by (further off they are finer than a pixel; steeper than on a
        // puddle, since open water shows them only in what it mirrors)
        let rr = G.style.w * (1.0 - smoothstep(12.0, 35.0, dist)) * select(1.0, 0.0, G.misc.w > 0.0);
        if (rr > 0.005) { n = normalize(n + rain_rings(wpos_from_rel(i.body, i.rel), body_rot(i.body), up, G.style.w) * (2.0 * min(rr * 4.0, 1.0))); }
    }
    if (G.misc.w > 0.0) {
        // The surface from below: inside Snell's window the world above shows through, outside
        // it the surface is a mirror of the water itself.
        // Seen from below, ripples bend the edge of the window far more than they bend a reflection.
        let nu = normalize(up + (n - up) * 2.5);
        let dn = dot(v, nu);
        let cu = abs(dn);
        let s2 = (1.0 - cu * cu) * 1.7689;
        var refl_w = 1.0;
        var rim = 0.0;
        var sky = vec3f(0.0);
        if (s2 < 1.0) {
            let ct = sqrt(1.0 - s2);
            refl_w = 0.02 + 0.98 * pow(1.0 - ct, 5.0);
            // The whole sky is squeezed into the window: towards its rim the refracted ray runs
            // along the horizon, which is the pale ring around the window.
            let nn = nu * sign(dn);
            let tl = align_to_y(normalize(1.333 * (v - nn * cu) + nn * ct), up);
            sky = sky_radiance(normalize(vec3f(tl.x, max(tl.y, 0.01), tl.z)));
            rim = smoothstep(0.45, 1.0, s2);
        }
        let under = water_glow() * 0.55;
        let a = 1.0 - (1.0 - refl_w) * (1.0 - rim);
        let src = (refl_w * under + (1.0 - refl_w) * rim * sky) / max(a, 1e-3);
        return vec4f(water_fog(src, i.rel), a);
    }
    let r = reflect(v, n);
    let fres = 0.02 + 0.98 * pow(1.0 - max(dot(-v, n), 0.0), 5.0);
    // sky lookups expect +Y up: express the reflection in this point's own frame
    let rl = align_to_y(r, up);
    let sd = sky_day(up);
    var refl = sky_radiance(normalize(vec3f(rl.x, max(rl.y, 0.01), rl.z))) * sd;
    let hit = reflect_scene(i.rel, r, i.clip.xy);
    refl = mix(refl, hit.rgb, hit.a);
    let lit = smoothstep(-0.08, 0.05, dot(up, G.sun_dir.xyz));
    let sun = G.sun_color.rgb * G.sun_dir.w * lit;
    let sh = shadow_factor(i.rel, up, dist);
    // (flat low-poly water mirrors the whole sun disc at once: a small plain highlight instead of a glare)
    let spec = pow(max(dot(r, G.sun_dir.xyz), 0.0), 600.0) * select(30.0, 1.2, G.style.x > 1.5 && G.style.x < 2.5) * sh;
    // Light travels down to the bed and back up along the refracted ray: what is left of the bed
    // falls off with that path, not with the plain depth, so shallows stay clear and the bed is
    // gone within a few metres (lake water, not a swimming pool).
    let cos_i = max(dot(-v, up), 0.0);
    let cos_t = sqrt(1.0 - (1.0 - cos_i * cos_i) * 0.5653); // 1 / 1.33^2
    let path = max(i.depth, 0.0) * (1.0 + 1.0 / cos_t);
    // light scattered back out of the water body: greener and brighter in the shallows
    var scatter = mix(vec3f(0.030, 0.066, 0.054), vec3f(0.008, 0.031, 0.041), clamp(1.0 - exp(-i.depth * 0.10), 0.0, 1.0));
    // warm seas are clear: pale sand shows through metres of water and the shallows glow turquoise,
    // shading to deep blue over tens of metres (the band of colour round a tropical coast from the air)
    if (i.warm > 0.0) {
        // (from high up the whole shallow shelf shows its colour, as the Bahamas banks do from orbit)
        let shelf = exp(-max(i.depth, 0.0) * mix(0.045, 0.012, smoothstep(30000.0, 300000.0, dist)));
        scatter = mix(scatter, mix(vec3f(0.006, 0.030, 0.060), vec3f(0.035, 0.170, 0.150), shelf), i.warm);
    }
    let deep = scatter * (sky_ambient(vec3f(0.0, 1.0, 0.0)) * sd + sun * max(dot(up, G.sun_dir.xyz), 0.0) * 0.8 * mix(0.35, 1.0, sh));
    var col = mix(deep, refl * mix(1.0, lit, smoothstep(30000.0, 300000.0, dist)), fres) + sun * spec;
    let alpha = clamp(1.0 - exp(-path * mix(0.42, 0.11, i.warm)), 0.0, 1.0);
    var a = max(alpha, fres);
    // Shore: a broken line of foam where water meets land, and thin lines of it that small waves
    // carry in over the shallows and leave behind as they run out.
    if (i.depth < 1.3 && dist < 1500.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let wp = wpos_from_rel(i.body, i.rel);
        let t = G.cam_pos.w;
        let fine = vnoise3(wpos_add(wp, vec3f(t * 0.12, 0.0, t * 0.08)), 3, 1u, 71u).x;
        let lump = vnoise3(wpos_add(wp, vec3f(t * 0.05, 0.0, -t * 0.04)), 5, 5u, 72u).x;
        let ph = i.depth * 8.0 + t * 0.8 + lump * 3.0;
        let band = pow(0.5 + 0.5 * sin(ph), 8.0) * (1.0 - smoothstep(0.08, 1.0, i.depth)) * smoothstep(-0.3, 0.4, lump);
        // lace: foam is a net of bubbles with holes; along the waterline it comes and goes and
        // swells and thins with each small wave, with a faint wash of it reaching further out
        let gap = smoothstep(-0.35, 0.30, vnoise3(wp, 5, 3u, 73u).x);
        let pulse = 0.5 + 0.5 * sin(t * 0.8 + lump * 3.0);
        let lace = smoothstep(-0.20, 0.30, fine);
        let edge = (1.0 - smoothstep(0.0, 0.015 + 0.11 * gap * pulse, i.depth)) * (0.15 + 0.60 * gap) * (0.35 + 0.65 * lace);
        let wash = (1.0 - smoothstep(0.0, 0.22, i.depth)) * 0.22 * lace * gap;
        // (a river has no swell running up its banks, and its depth is only known per vertex of a
        // coarse water mesh, so these lines came out as long straight white streaks along a bank:
        // running water has no shore foam)
        let still = 1.0 - smoothstep(0.0004, 0.01, dot(i.flow, i.flow));
        var foam = max(max(edge, wash), band * 0.8 * (0.3 + 0.7 * lace)) * still;
        foam *= 1.0 - smoothstep(500.0, 1500.0, dist);
        if (foam > 0.0) {
            let foam_col = 0.80 * (sun * max(dot(up, G.sun_dir.xyz), 0.0) * mix(0.3, 1.0, sh) + sky_ambient(up) * sd);
            col = mix(col, foam_col, foam);
            a = max(a, foam);
        }
    }
    // Whitecaps: above a fresh breeze, crests on open water break into short streaks of foam that
    // drift downwind and fade. More wind, more of them.
    let wcap = smoothstep(1.05, 2.5, G.fog.w);
    if (wcap > 0.0 && i.depth > 0.6 && dist < 4000.0 && !(G.style.x > 1.5 && G.style.x < 2.5)) {
        let wp = wpos_from_rel(i.body, i.rel);
        let t = G.cam_pos.w;
        // crests run across the wind about 7 m apart and move with it; only short pieces of a crest
        // break at any moment (dashes a few metres long), and the foam itself is a lace of bubbles
        let q = G.cam_pos.xz + i.rel.xz;
        let along = dot(q, vec2f(0.9439, 0.3304)) - t * 1.8;
        let bend = vnoise3(wpos_add(wp, vec3f(-t * 1.2, 0.0, -t * 0.4)), 5, 6u, 74u).x;
        let line = pow(0.5 + 0.5 * sin(along * 0.9 + bend * 5.5), 12.0);
        let brk = vnoise3(wpos_add(wp, vec3f(-t * 1.7, 0.0, -t * 0.6)), 5, 4u, 75u).x * 0.5 + 0.5;
        let lace = smoothstep(-0.25, 0.25, vnoise3(wpos_add(wp, vec3f(-t * 1.2, 0.0, -t * 0.4)), 3, 0u, 76u).x);
        let thr = 0.78 - 0.20 * wcap;
        let cap = smoothstep(thr, thr + 0.10, brk) * line * (0.35 + 0.65 * lace)
            * smoothstep(1.2, 4.0, i.depth) * (1.0 - smoothstep(1200.0, 4000.0, dist));
        if (cap > 0.0) {
            let foam_col = 0.80 * (sun * max(dot(up, G.sun_dir.xyz), 0.0) * mix(0.3, 1.0, sh) + sky_ambient(up) * sd);
            col = mix(col, foam_col, cap * 0.9);
            a = max(a, cap);
        }
    }
    return vec4f(apply_fog(col, i.rel), a);
}
