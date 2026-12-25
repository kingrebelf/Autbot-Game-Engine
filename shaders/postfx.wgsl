// Post-processing chain (see src/postfx.rs for the pass order):
//   volumetric mist + sun shafts -> temporal anti-aliasing -> screen-space
//   AO / bounce light (fed back into next frame's shading) -> bloom ->
//   auto exposure -> tonemap, grade, sharpen.
// Compiled with common.wgsl + lighting.wgsl in front.

@group(1) @binding(0) var t_a: texture_2d<f32>;
@group(1) @binding(1) var t_b: texture_2d<f32>;
@group(1) @binding(2) var t_c: texture_2d<f32>;
@group(1) @binding(3) var t_d: texture_2d<f32>;     // unfilterable (R32Float)
@group(1) @binding(4) var t_depth: texture_depth_2d;
@group(1) @binding(5) var s_clamp: sampler;

struct VOut { @builtin(position) clip: vec4f, @location(0) uv: vec2f };

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> VOut {
    let uv = vec2f(f32((vid << 1u) & 2u), f32(vid & 2u));
    var o: VOut;
    o.clip = vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(uv.x, 1.0 - uv.y);
    return o;
}

fn luma(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// Camera-relative position of the surface seen at `uv` with depth `d` (reverse Z).
fn rel_at(uv: vec2f, d: f32) -> vec3f {
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0) - G.jitter.xy;
    let p = G.inv_view_proj * vec4f(ndc, max(d, 1e-7), 1.0);
    return p.xyz / p.w;
}

// Metres from the camera along `d` to the end of the roof it stands under (src/shelter.rs), 0 in the open.
fn roof_ends(d: vec3f) -> f32 {
    let p = vec3f(G.dry[0].w, G.dry[1].w, G.dry[2].w);
    if (any(abs(p) > vec3f(1.0))) { return 0.0; }
    let v = vec3f(dot(G.dry[0].xyz, d), dot(G.dry[1].xyz, d), dot(G.dry[2].xyz, d));
    let t = (1.0 - p * sign(v)) / max(abs(v), vec3f(1e-6));
    return min(t.x, min(t.y, t.z));
}

fn depth_at(px: vec2i) -> f32 {
    let dims = vec2i(textureDimensions(t_depth));
    return textureLoad(t_depth, clamp(px, vec2i(0), dims - 1), 0);
}

// ------------------------------------------------------------ volumetrics
// Half-resolution ray march through the shadow cascades: forest mist that
// catches the sun as visible shafts. rgb = in-scattered light, a = transmittance.

fn mist_density(world_y: f32) -> f32 {
    let h = world_y - G.light3.x;
    return G.light.z * exp(-max(h, 0.0) / 45.0);
}

fn shadow_tap(rel: vec3f, view_dist: f32) -> f32 {
    var c = 0u;
    if (view_dist > G.cascade_splits.x) { c = 1u; }
    if (view_dist > G.cascade_splits.y) { c = 2u; }
    if (view_dist > G.cascade_splits.z) { c = 3u; }
    let lp = G.cascade_vp[c] * vec4f(rel, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, c, lp.z);
}

// Crepuscular rays: a radial blur of the bright sky towards the sun's place on screen. Gaps between
// clouds, and between hills and trees, let light through along each line; what blocks it (a cloud
// darker than the sky, or the ground) leaves a dark shaft. Only with a low sun, a sky with gaps and
// the sun on or near the screen; with the sun behind, a fainter set converges on the anti-sun.
// (t_a: this frame's scene, t_c: the exposure)
fn crep_rays(uv: vec2f, clip: vec2f, d0: f32) -> vec3f {
    if (G.misc.w > 0.0 || G.space.w > 0.5) { return vec3f(0.0); }
    let up = normalize(-G.planet.xyz);
    let st = normalize(G.sun_true.xyz);
    let el = dot(up, st);
    let low = smoothstep(-0.01, 0.04, el) * (1.0 - smoothstep(0.20, 0.40, el));
    let cv = G.style.z;
    let gaps = (0.35 + 0.65 * smoothstep(0.12, 0.35, cv)) * (1.0 - smoothstep(0.82, 0.97, cv));
    var gate = low * gaps * (1.0 - G.space.w) * min(G.sun_dir.w * 4.0, 1.0);
    if (gate < 0.01) { return vec3f(0.0); }
    var sp = G.view_proj * vec4f(st, 0.0);
    let anti = sp.w <= 0.0;
    if (anti) { sp = -sp; }
    let s_uv = vec2f(sp.x / sp.w * 0.5 + 0.5, 0.5 - sp.y / sp.w * 0.5);
    // on screen, or within about half a screen of its edge
    let off = max(abs(s_uv - 0.5) - 0.5, vec2f(0.0));
    gate *= (1.0 - smoothstep(0.0, 0.6, length(off))) * select(1.0, 0.3, anti);
    if (gate < 0.01) { return vec3f(0.0); }
    let e = exposure_scale();
    let dims = vec2f(textureDimensions(t_depth));
    const N: i32 = 20;
    let delta = (s_uv - uv) * (0.9 / f32(N));
    var p = uv + delta * ign(clip);
    var acc = vec3f(0.0);
    var w = 1.0;
    for (var s = 0; s < N; s++) {
        if (depth_at(vec2i(p * dims)) <= 0.0) {
            let c = textureSampleLevel(t_a, s_clamp, p, 0.0).rgb;
            let l = luma(c) * e;
            // bright sky only, and the sun's disc no brighter than the sky around it
            acc += c * (smoothstep(1.1, 3.0, l) * w * min(1.0, 4.0 / max(l, 1e-4)));
        }
        w *= 0.93;
        p += delta;
    }
    // shafts need air in front: less of them over near ground
    var air = 1.0;
    if (d0 > 0.0) { air = 0.3 + 0.7 * smoothstep(40.0, 2500.0, length(rel_at(uv, d0))); }
    return acc * (gate * air * 0.035);
}

@fragment
fn fs_vol(i: VOut) -> @location(0) vec4f {
    let d = depth_at(vec2i(i.clip.xy) * 2);
    let rays = crep_rays(i.uv, i.clip.xy, d);
    // no air mist when the eye is under water
    if (G.light.z <= 0.0 || G.misc.w > 0.0) { return vec4f(rays, 1.0); }
    let far = rel_at(i.uv, d);
    let len = length(far);
    let dir = far / max(len, 1e-4);
    let max_d = G.cascade_splits.w * 0.95;
    let end = select(min(len, max_d), max_d, d <= 0.0);
    const STEPS: i32 = 24;
    let noise = ign(i.clip.xy);
    let L = G.sun_dir.xyz;
    let mu = dot(dir, L);
    let g = 0.55;
    let phase = (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * mu, 1.5)) * 0.8 + 0.2 / (4.0 * PI);
    let sun = G.sun_color.rgb * G.sun_dir.w * PI;
    let amb = sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL * 0.45;
    let sun_path = 45.0 / max(dot(local_up(vec3f(0.0)), L), 0.05);
    var trans = 1.0;
    var scat = vec3f(0.0);
    // steps grow with distance so the near field is well sampled
    var t0 = 0.0;
    for (var s = 0; s < STEPS; s++) {
        let f1 = f32(s + 1) / f32(STEPS);
        let t1 = end * f1 * f1;
        let ds = t1 - t0;
        let t = t0 + ds * noise;
        t0 = t1;
        let p = dir * t;
        let sigma = mist_density(p.y + G.cam_pos.y);
        if (sigma <= 1e-7) { continue; }
        // (the clouds' shadows too: shafts fall through the gaps between them)
        // and the mist between here and the sun, a long way through when it is low
        let vis = shadow_tap(p, t) * cloud_shadow_map_at(p) * exp(-sigma * sun_path);
        let step_t = exp(-sigma * ds);
        let light = sun * phase * vis + amb;
        scat += trans * (1.0 - step_t) * light;
        trans *= step_t;
    }
    return vec4f(scat + rays, trans);
}

// Upsample and composite over the scene (blend: one, src-alpha).
@fragment
fn fs_vol_apply(i: VOut) -> @location(0) vec4f {
    let px = 1.0 / vec2f(textureDimensions(t_a));
    var v = textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(0.5, 0.5), 0.0);
    v += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(-0.5, 0.5), 0.0);
    v += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(0.5, -0.5), 0.0);
    v += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(-0.5, -0.5), 0.0);
    return v * 0.25;
}

// -------------------------------------------------------------------- TAA

fn to_ycocg(c: vec3f) -> vec3f {
    return vec3f(0.25 * c.r + 0.5 * c.g + 0.25 * c.b, 0.5 * c.r - 0.5 * c.b, -0.25 * c.r + 0.5 * c.g - 0.25 * c.b);
}
fn from_ycocg(c: vec3f) -> vec3f {
    return vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// 5-tap Catmull-Rom history fetch (sharper than bilinear, no ringing clamp needed
// because the result is clipped to the neighbourhood afterwards).
fn history_sample(uv: vec2f) -> vec3f {
    let dims = vec2f(textureDimensions(t_b));
    let sp = uv * dims;
    let tc = floor(sp - 0.5) + 0.5;
    let f = sp - tc;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let o12 = w2 / w12;
    let t0 = (tc - 1.0) / dims;
    let t3 = (tc + 2.0) / dims;
    let t12 = (tc + o12) / dims;
    var r = textureSampleLevel(t_b, s_clamp, vec2f(t12.x, t0.y), 0.0).rgb * (w12.x * w0.y);
    r += textureSampleLevel(t_b, s_clamp, vec2f(t0.x, t12.y), 0.0).rgb * (w0.x * w12.y);
    r += textureSampleLevel(t_b, s_clamp, vec2f(t12.x, t12.y), 0.0).rgb * (w12.x * w12.y);
    r += textureSampleLevel(t_b, s_clamp, vec2f(t3.x, t12.y), 0.0).rgb * (w3.x * w12.y);
    r += textureSampleLevel(t_b, s_clamp, vec2f(t12.x, t3.y), 0.0).rgb * (w12.x * w3.y);
    let wsum = w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return max(r / wsum, vec3f(0.0));
}

// Where this frame's samples sit relative to the pixel grid, in input pixels (+y down): a point of the scene
// at unjittered screen position uv was drawn at pixel coordinate uv * dims + taa_jitter_px(dims).
fn taa_jitter_px(dims: vec2f) -> vec2f { return vec2f(G.jitter.x, -G.jitter.y) * 0.5 * dims; }

// Camera-relative position of what is seen at unjittered screen position `uv` with depth `d`.
fn rel_at_unjittered(uv: vec2f, d: f32) -> vec3f {
    let p = G.inv_view_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, max(d, 1e-7), 1.0);
    return p.xyz / p.w;
}

// Temporal resolve. t_a = this frame (internal size), t_b = the history (the size of this pass's target),
// t_depth = this frame's depth. When the target is larger than the frame (render_scale below 1, upscaler
// "taau") this is a temporal upscaler: each output pixel takes the frame's samples nearest to its centre,
// weighted by how near they fell this frame (the jitter moves them around over a cycle of frames, so every
// output pixel is hit squarely now and then), and the reprojected history fills in the rest.
@fragment
fn fs_taa(i: VOut) -> @location(0) vec4f {
    let in_dims = vec2f(textureDimensions(t_a));
    let out_dims = vec2f(textureDimensions(t_b));
    let dims = vec2i(in_dims);
    let up = any(abs(in_dims - out_dims) > vec2f(0.5));
    var cur: vec3f;
    var conf = 1.0;
    var base: vec2i;
    var sp = vec2f(0.0);
    if (up) {
        sp = i.uv * in_dims + taa_jitter_px(in_dims);
        base = vec2i(floor(sp));
        let ratio = out_dims / in_dims;
        var acc = vec3f(0.0);
        var wsum = 0.0;
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let q = clamp(base + vec2i(x, y), vec2i(0), dims - 1);
                let c = textureLoad(t_a, q, 0).rgb;
                // distance from the sample to this output pixel's centre, in output pixels
                let dd = (vec2f(base + vec2i(x, y)) + 0.5 - sp) * ratio;
                // (Gaussian fit of Blackman-Harris; bright samples count for less so a lone highlight cannot flicker)
                let w = exp(-2.29 * dot(dd, dd)) / (1.0 + luma(c));
                acc += c * w;
                wsum += w;
            }
        }
        cur = acc / max(wsum, 1e-6);
        let dn = (floor(sp) + 0.5 - sp) * ratio;
        conf = exp(-2.29 * dot(dn, dn));
    } else {
        base = vec2i(i.clip.xy);
        cur = textureLoad(t_a, base, 0).rgb;
    }
    if (G.light3.z < 0.5 || G.light.w < 0.5) { return vec4f(finite3(cur), 1.0); }
    var dmax = 0.0;
    var nearest = base;
    var m1 = vec3f(0.0);
    var m2 = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(base + vec2i(x, y), vec2i(0), dims - 1);
            let d = textureLoad(t_depth, q, 0);
            if (d > dmax) {
                dmax = d;
                nearest = q;
            }
            let c = to_ycocg(textureLoad(t_a, q, 0).rgb);
            m1 += c;
            m2 += c * c;
        }
    }
    m1 /= 9.0;
    let sigma = sqrt(max(m2 / 9.0 - m1 * m1, vec3f(0.0)));
    // (the history has no jitter in it, at any scale: this frame's samples lie to one side of the pixel or the other and
    // it is their mean. Were the history looked up where this frame's sample lies, the picture would shift with the
    // jitter in every frame.)
    let rel = rel_at_unjittered(i.uv, max(dmax, 1e-6));
    var pc: vec4f;
    if (dmax > 0.0) {
        pc = G.prev_view_proj * vec4f(rel + G.cam_delta.xyz, 1.0);
    } else {
        pc = G.prev_view_proj * vec4f(normalize(rel), 0.0);
    }
    var puv = pc.xy / pc.w * vec2f(0.5, -0.5) + 0.5;
    // (something that moved by itself says where it was: movers.rs)
    let own = textureLoad(t_c, nearest, 0).xy;
    if (own.x < 4.0) {
        puv = i.uv - own;
        pc.w = 1.0;
    }
    if (pc.w <= 0.0 || any(puv < vec2f(0.0)) || any(puv > vec2f(1.0))) { return vec4f(finite3(cur), 1.0); }
    var hist = to_ycocg(finite3(history_sample(puv)));
    // variance clipping towards the neighbourhood mean
    // Where the picture does not move, nothing is lost by trusting the history more: with a tight box the few samples
    // round a thin leaf or a glint throw it out and in again, and it flickers.
    let calm = 1.0 - smoothstep(0.02, 0.6, length((puv - i.uv) * out_dims));
    let gamma = select(mix(1.25, 2.5, calm), 1.25, up);
    let lo = m1 - sigma * gamma;
    let hi = m1 + sigma * gamma;
    let centre = 0.5 * (lo + hi);
    let ext = 0.5 * (hi - lo) + 1e-5;
    let dv = hist - centre;
    let unit = abs(dv / ext);
    let k = max(unit.x, max(unit.y, unit.z));
    if (k > 1.0) { hist = centre + dv / k; }
    let h = from_ycocg(hist);
    // upscaling: a sample that fell squarely on this pixel counts for more than one that fell between pixels
    let blend = select(mix(0.08, 0.04, calm), 0.02 + 0.2 * conf, up);
    let wc = blend / (1.0 + luma(cur));
    let wh = (1.0 - blend) / (1.0 + luma(h));
    return vec4f(max(finite3((cur * wc + h * wh) / (wc + wh)), vec3f(0.0)), 1.0);
}

// Camera motion for an external upscaler (DLSS, dlss.rs): this pixel's unjittered screen position minus where
// the same point was last frame, in uv units (the upscaler scales them to pixels). Of the world that stands still:
// what moves by itself is drawn over it (movers.rs). Swaying plants move without vectors.
@fragment
fn fs_motion(i: VOut) -> @location(0) vec4f {
    let d = textureLoad(t_depth, vec2i(i.clip.xy), 0);
    let rel = rel_at(i.uv, max(d, 1e-6));
    var pc: vec4f;
    if (d > 0.0) {
        pc = G.prev_view_proj * vec4f(rel + G.cam_delta.xyz, 1.0);
    } else {
        pc = G.prev_view_proj * vec4f(normalize(rel), 0.0);
    }
    if (pc.w <= 0.0) { return vec4f(0.0); }
    let puv = pc.xy / pc.w * vec2f(0.5, -0.5) + 0.5;
    let cur = i.uv - G.jitter.xy * vec2f(0.5, -0.5);
    return vec4f(cur - puv, 0.0, 0.0);
}

// ------------------------------------------- screen-space AO + bounce light
// t_a = this frame's resolved colour, t_b = previous result, t_d = previous
// view distance. Output 0: rgb bounce irradiance, a = AO. Output 1: view distance.

struct GiOut { @location(0) gi: vec4f, @location(1) dist: vec4f };

@fragment
fn fs_gi(i: VOut) -> GiOut {
    var o: GiOut;
    let px = vec2i(i.clip.xy);
    let dims = vec2f(textureDimensions(t_depth));
    let d = depth_at(px);
    if (d <= 0.0) {
        o.gi = vec4f(0.0, 0.0, 0.0, 1.0);
        o.dist = vec4f(1e9);
        return o;
    }
    let p = rel_at(i.uv, d);
    let dist = length(p);
    o.dist = vec4f(dist);
    // normal from the smaller depth step on each axis
    let inv = 1.0 / dims;
    let pl = rel_at(i.uv - vec2f(inv.x, 0.0), depth_at(px - vec2i(1, 0)));
    let pr = rel_at(i.uv + vec2f(inv.x, 0.0), depth_at(px + vec2i(1, 0)));
    let pu = rel_at(i.uv - vec2f(0.0, inv.y), depth_at(px - vec2i(0, 1)));
    let pd = rel_at(i.uv + vec2f(0.0, inv.y), depth_at(px + vec2i(0, 1)));
    let dx = select(pr - p, p - pl, dot(p - pl, p - pl) < dot(pr - p, pr - p));
    let dy = select(pd - p, p - pu, dot(p - pu, p - pu) < dot(pd - p, pd - p));
    // (no area: facing the eye)
    var n = cross(dy, dx);
    n = select(-p / max(dist, 1e-6), n / max(length(n), 1e-20), dot(n, n) > 1e-20);
    if (dot(n, p) > 0.0) { n = -n; }

    // How much of the hemisphere over the surface stands open (horizon search, Jimenez 2016): along two lines through
    // the pixel, turned anew every frame, the highest thing on either side within `radius`. The steps lie close
    // together near the pixel and far apart further out, so one search finds the thin dark line where a post meets the
    // ground as well as the broad shade under eaves, in doorways and between houses.
    let radius = clamp(2.2 + dist * 0.06, 2.5, 10.0);          // metres
    let r_px = clamp(radius / (dist * G.screen.w), 6.0, 0.30 * dims.y); // pixels
    let v = -p / max(dist, 1e-6);
    let rot = ign(i.clip.xy);
    let jit = fract(ign(i.clip.xy + vec2f(23.0, 71.0)) + 0.618034 * (G.cam_delta.w % 32.0));
    let reach = min(radius, r_px * dist * G.screen.w * 1.2);
    const SLICES: i32 = 2;
    const STEPS: i32 = 5;
    var open = 0.0;
    var bounce = vec3f(0.0);
    for (var s = 0; s < SLICES; s++) {
        let a = (f32(s) + rot) * 3.14159265 / f32(SLICES);
        let dir = vec2f(cos(a), sin(a));
        // the plane through the eye's line and that line on screen
        let q = rel_at(i.uv + dir * inv * 4.0, d) - p;
        let along = normalize(q - v * dot(q, v));
        let axis = cross(along, v);
        let np = n - axis * dot(n, axis);
        let nl = max(length(np), 1e-4);
        let cn = clamp(dot(np, v) / nl, -1.0, 1.0);
        let gam = select(-1.0, 1.0, dot(along, np) >= 0.0) * acos(cn);
        for (var side = 0; side < 2; side++) {
            let sg = select(-1.0, 1.0, side == 0);
            let low = cos(gam + sg * 1.5707963);
            var hc = low;
            for (var k = 0; k < STEPS; k++) {
                let fr = (f32(k) + jit) / f32(STEPS);
                let suv = i.uv + dir * (sg * max(r_px * fr * fr, 1.0 + f32(k))) * inv;
                if (any(suv < vec2f(0.0)) || any(suv > vec2f(1.0))) { break; }
                let spx = vec2i(suv * dims);
                let sd = depth_at(spx);
                if (sd <= 0.0) { continue; }
                let sv = rel_at((vec2f(spx) + 0.5) * inv, sd) - p;
                let l = length(sv) + 1e-4;
                let lr = (l * l) / (reach * reach);
                let fall = clamp(1.0 - lr * lr, 0.0, 1.0);
                hc = max(hc, mix(low, dot(sv, v) / l, fall));
                let nv = max(dot(n, sv) / l - 0.08, 0.0) * fall;
                // (t_a may be larger than the depth: the history is kept at the window's size when upscaling)
                if (nv > 0.0) { bounce += textureSampleLevel(t_a, s_clamp, (vec2f(spx) + 0.5) * inv, 0.0).rgb * nv; }
            }
            let h = sg * acos(clamp(hc, -1.0, 1.0));
            // (never below the surface's own plane)
            let hh = gam + clamp(h - gam, -1.5707963, 1.5707963);
            open += nl * 0.25 * (cn + 2.0 * hh * sin(gam) - cos(2.0 * hh - gam));
        }
    }
    // (what is open here is lit by a sky that is itself dimmer near the ground, and what shuts it out reflects little: the
    // shade where a car or a wall stands on the street is deeper than the open share alone says)
    var ao = pow(clamp(open / f32(SLICES), 0.0, 1.0), 2.2);
    var gi = min(bounce / f32(SLICES * STEPS * 2) * 1.6, vec3f(8.0));

    // temporal accumulation
    let pc = G.prev_view_proj * vec4f(p + G.cam_delta.xyz, 1.0);
    let puv = pc.xy / pc.w * vec2f(0.5, -0.5) + 0.5;
    if (G.light.w > 0.5 && pc.w > 0.0 && all(puv >= vec2f(0.0)) && all(puv < vec2f(1.0))) {
        let ppx = vec2i(puv * dims);
        let pdist = textureLoad(t_d, ppx, 0).x;
        let my = length(p + G.cam_delta.xyz);
        if (abs(pdist - my) < 0.04 * my + 0.08) {
            let prev = textureLoad(t_b, ppx, 0);
            ao = mix(prev.a, ao, 0.1);
            gi = mix(prev.rgb, gi, 0.1);
        }
    }
    o.gi = vec4f(finite3(gi), clamp(ao, 0.0, 1.0));
    return o;
}

// ------------------------------------------------------------------ bloom

// 13-tap downsample (Jimenez 2014). The first pass uses Karis weighting so a
// single very bright pixel cannot flicker.
fn down13(uv: vec2f, karis: bool) -> vec3f {
    let px = 1.0 / vec2f(textureDimensions(t_a));
    let a = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(-2.0, -2.0), 0.0).rgb;
    let b = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(0.0, -2.0), 0.0).rgb;
    let c = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(2.0, -2.0), 0.0).rgb;
    let d = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(-2.0, 0.0), 0.0).rgb;
    let e = textureSampleLevel(t_a, s_clamp, uv, 0.0).rgb;
    let f = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(2.0, 0.0), 0.0).rgb;
    let g = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(-2.0, 2.0), 0.0).rgb;
    let h = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(0.0, 2.0), 0.0).rgb;
    let k = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(2.0, 2.0), 0.0).rgb;
    let j = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(-1.0, -1.0), 0.0).rgb;
    let l = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(1.0, -1.0), 0.0).rgb;
    let m = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(-1.0, 1.0), 0.0).rgb;
    let n = textureSampleLevel(t_a, s_clamp, uv + px * vec2f(1.0, 1.0), 0.0).rgb;
    if (karis) {
        let g0 = (a + b + d + e) * 0.25;
        let g1 = (b + c + e + f) * 0.25;
        let g2 = (d + e + g + h) * 0.25;
        let g3 = (e + f + h + k) * 0.25;
        let g4 = (j + l + m + n) * 0.25;
        let w0 = 0.125 / (1.0 + luma(g0));
        let w1 = 0.125 / (1.0 + luma(g1));
        let w2 = 0.125 / (1.0 + luma(g2));
        let w3 = 0.125 / (1.0 + luma(g3));
        let w4 = 0.5 / (1.0 + luma(g4));
        return (g0 * w0 + g1 * w1 + g2 * w2 + g3 * w3 + g4 * w4) / (w0 + w1 + w2 + w3 + w4);
    }
    return e * 0.125 + (a + c + g + k) * 0.03125 + (b + d + f + h) * 0.0625 + (j + l + m + n) * 0.125;
}

// A pixel that is not a number would spread through every wider blur and end as a black block on the screen.
fn finite3(c: vec3f) -> vec3f {
    let bad = (bitcast<vec3u>(c) & vec3u(0x7f800000u)) == vec3u(0x7f800000u);
    return select(c, vec3f(0.0), any(bad));
}

@fragment
fn fs_bloom_first(i: VOut) -> @location(0) vec4f { return vec4f(finite3(down13(i.uv, true)), 1.0); }

@fragment
fn fs_bloom_down(i: VOut) -> @location(0) vec4f { return vec4f(down13(i.uv, false), 1.0); }

// 3x3 tent upsample, blended into the next larger mip.
@fragment
fn fs_bloom_up(i: VOut) -> @location(0) vec4f {
    let px = 1.0 / vec2f(textureDimensions(t_a));
    var c = textureSampleLevel(t_a, s_clamp, i.uv, 0.0).rgb * 4.0;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(1.0, 0.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(-1.0, 0.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(0.0, 1.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(0.0, -1.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(1.0, 1.0), 0.0).rgb;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(-1.0, 1.0), 0.0).rgb;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(1.0, -1.0), 0.0).rgb;
    c += textureSampleLevel(t_a, s_clamp, i.uv + px * vec2f(-1.0, -1.0), 0.0).rgb;
    return vec4f(c / 16.0, 0.5);
}

// ---------------------------------------------------------- auto exposure
// Centre-weighted log-average luminance of the smallest bloom mip, blended
// into a 1x1 texture (alpha = adaptation rate).

@fragment
fn fs_exposure(i: VOut) -> @location(0) vec4f {
    var sum = 0.0;
    var wsum = 0.0;
    for (var y = 0; y < 8; y++) {
        for (var x = 0; x < 8; x++) {
            let uv = (vec2f(f32(x), f32(y)) + 0.5) / 8.0;
            let l = luma(textureSampleLevel(t_a, s_clamp, uv, 0.0).rgb);
            // seen from space, the black sky is not part of the subject: meter the lit surface only
            let w = (1.0 - 0.6 * length(uv - 0.5)) * mix(1.0, smoothstep(0.004, 0.02, l), G.space.w);
            sum += log(max(l, 1e-5)) * w;
            wsum += w;
        }
    }
    if (wsum < 0.05) { return vec4f(vec3f(0.25), clamp(G.light2.w, 0.0, 1.0)); }
    return vec4f(vec3f(exp(sum / wsum)), clamp(G.light2.w, 0.0, 1.0));
}

// ---------------------------------------------------- tonemap and grading

fn aces(x: vec3f) -> vec3f {
    let a = 2.51; let b = 0.03; let c = 2.43; let d = 0.59; let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3f(0.0), vec3f(1.0));
}

fn agx_contrast(x: vec3f) -> vec3f {
    let x2 = x * x;
    let x4 = x2 * x2;
    return 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x - 0.00232;
}

// AgX (minimal fit) with the contrast and the calm colours of a photograph. Returns display-linear.
fn agx(c: vec3f) -> vec3f {
    let m = mat3x3f(0.842479062253094, 0.0423282422610123, 0.0423756549057051,
                    0.0784335999999992, 0.878468636469772, 0.0784336,
                    0.0792237451477643, 0.0791661274605434, 0.879142973793104);
    let mi = mat3x3f(1.19687900512017, -0.0528968517574562, -0.0529716355144438,
                     -0.0980208811401368, 1.15190312990417, -0.0980434501171241,
                     -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    var v = m * max(c, vec3f(0.0));
    v = clamp(log2(max(v, vec3f(1e-10))), vec3f(min_ev), vec3f(max_ev));
    v = (v - min_ev) / (max_ev - min_ev);
    v = agx_contrast(v);
    // look: slope / power / saturation
    let l = luma(v);
    v = pow(max(v, vec3f(0.0)), vec3f(1.30));
    v = l + 1.12 * (v - l);
    v = mi * v;
    return pow(clamp(v, vec3f(0.0), vec3f(1.0)), vec3f(2.2));
}

// how far each part of the picture gets its own exposure (0 none .. 1 all flat)
const LOCAL_EXPOSURE: f32 = 0.28;

fn exposure_scale() -> f32 {
    let avg = max(textureLoad(t_c, vec2i(0), 0).r, 1e-4);
    // Partial adaptation: dark scenes stay darker than bright ones. At full night the key is low, so a
    // moonlit forest reads as night (dim, blue, the moonlit side lighter) instead of a grey day.
    let key = mix(0.33, mix(0.15, 0.24, G.swell2.z), G.style.y);
    // Snow and bright cloud are white, not the middle grey a meter takes them for: a scene brighter than the season's
    // ordinary ground can be keeps part of it.
    let ground = 0.52 * (1.0 - 0.5 * smoothstep(0.8, 1.0, G.style.z));
    let auto_e = key / pow(avg, 0.85) * pow(max(avg / ground, 1.0), 0.45) * select(1.0, 0.75, G.misc.w > 0.0);
    return clamp(auto_e, 0.05, 40.0) * G.post.x;
}

fn display(hdr_in: vec3f, e: f32) -> vec3f {
    var c = hdr_in * e;
    // white balance (warm/cool) in linear light
    let wb = G.light3.w;
    c *= vec3f(1.0 + 0.06 * wb, 1.0, 1.0 - 0.06 * wb);
    // A camera (and the eye) sets its white by the light of the hour, but only part of the way: a low sun paints
    // everything it reaches gold, and the shade beside it is blue.
    let low = clamp(G.sun_color.rgb / max(luma(G.sun_color.rgb), 1e-3), vec3f(0.12), vec3f(3.0));
    let own = pow(low, vec3f(-0.16 * (1.0 - G.style.y) * G.space.y));
    c *= own / luma(own);
    if (G.light3.y < 0.5) { c = aces(c); } else { c = agx(c); }
    return c;
}

// ---------------------------------------------------------------- art styles
// The same world drawn another way (G.style.x). Everything here works on the finished picture
// and its depth, so it applies to terrain, plants, water and sky alike.

fn style_src(uv: vec2f, e: f32) -> vec3f {
    let bloom = textureSampleLevel(t_b, s_clamp, uv, 0.0).rgb;
    return display(mix(textureSampleLevel(t_a, s_clamp, uv, 0.0).rgb, bloom, G.light2.x), e);
}

// 0..1 outline strength at a pixel. Reverse-Z depth is linear across a flat surface on screen, so
// its second difference is zero on any plane and large at silhouettes and creases.
fn style_edge(px: vec2i, r: i32) -> f32 {
    let c = depth_at(px);
    let l = depth_at(px - vec2i(r, 0));
    let rr = depth_at(px + vec2i(r, 0));
    let u = depth_at(px - vec2i(0, r));
    let d = depth_at(px + vec2i(0, r));
    let m = max(max(c, max(l, rr)), max(u, d));
    if (m <= 0.0) { return 0.0; }
    let lap = abs(l + rr - 2.0 * c) + abs(u + d - 2.0 * c);
    return smoothstep(0.02, 0.07, lap / m);
}

// Painterly: of four neighbourhoods around the pixel, take the mean of the calmest one. Detail
// melts into flat dabs while edges stay crisp.
fn style_paint(uv: vec2f, px: vec2f, e: f32) -> vec3f {
    var best = vec3f(0.0);
    var best_v = 1e9;
    for (var q = 0; q < 4; q++) {
        let sg = vec2f(select(-1.0, 1.0, (q & 1) == 1), select(-1.0, 1.0, (q & 2) == 2));
        var m = vec3f(0.0);
        var m2 = 0.0;
        for (var y = 0; y < 3; y++) {
            for (var x = 0; x < 3; x++) {
                let c = style_src(uv + sg * vec2f(f32(x), f32(y)) * px * 2.0, e);
                m += c;
                m2 += dot(c, c);
            }
        }
        m /= 9.0;
        let v = m2 / 9.0 - dot(m, m);
        if (v < best_v) { best_v = v; best = m; }
    }
    return best;
}

fn bayer4(p: vec2i) -> f32 {
    let x = u32(p.x) & 3u;
    let y = u32(p.y) & 3u;
    let m = array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u);
    return (f32(m[y * 4u + x]) + 0.5) / 16.0;
}

@fragment
fn fs_final(i: VOut) -> @location(0) vec4f {
    let e0 = exposure_scale();
    let dims = vec2f(textureDimensions(t_a));
    let px = 1.0 / dims;
    let style = i32(G.style.x + 0.5);
    var uv = i.uv;
    var ipx = vec2i(i.clip.xy);
    // (the depth is at the internal resolution, which differs from the output's when render_scale is not 1)
    let ddims = vec2f(textureDimensions(t_depth));
    // pixel art: the picture is made of big square pixels (about 240 rows)
    let cell = max(floor(dims.y / 180.0), 1.0);
    if (style == 3) {
        let cpx = (floor(i.clip.xy / cell) + 0.5) * cell;
        uv = cpx * px;
    }
    ipx = vec2i(uv * ddims);
    let bloom = textureSampleLevel(t_b, s_clamp, uv, 0.0).rgb;
    let k = G.light2.x;
    let centre = mix(textureSampleLevel(t_a, s_clamp, uv, 0.0).rgb, bloom, k);
    // Local exposure: the eye settles on each part of a scene. Where the surroundings (the wide blur of the bloom) are
    // darker than the picture's mean they are opened up a little, brighter ones held back.
    let avg = max(textureLoad(t_c, vec2i(0), 0).r, 1e-4);
    // (at night hardly so, and the whole picture is opened up instead: a lamp's glow held back would stand in a black ring)
    let le = clamp(pow(avg / max(luma(bloom), 1e-5), mix(LOCAL_EXPOSURE, 0.10, G.style.y) * (1.0 - G.space.w)), 0.90, 2.2) * mix(1.0, 1.5, G.style.y * (1.0 - G.space.w));
    let e = e0 * le;
    var c = display(centre, e);
    if (style == 5) { c = style_paint(uv, px * max(dims.y / 1080.0, 1.0), e); }
    // contrast-adaptive sharpen in display space
    let sharp = select(0.0, G.light2.z, style == 0 || style == 2);
    if (sharp > 0.0) {
        let n0 = display(mix(textureSampleLevel(t_a, s_clamp, i.uv + vec2f(px.x, 0.0), 0.0).rgb, bloom, k), e);
        let n1 = display(mix(textureSampleLevel(t_a, s_clamp, i.uv - vec2f(px.x, 0.0), 0.0).rgb, bloom, k), e);
        let n2 = display(mix(textureSampleLevel(t_a, s_clamp, i.uv + vec2f(0.0, px.y), 0.0).rgb, bloom, k), e);
        let n3 = display(mix(textureSampleLevel(t_a, s_clamp, i.uv - vec2f(0.0, px.y), 0.0).rgb, bloom, k), e);
        let mn = min(c, min(min(n0, n1), min(n2, n3)));
        let mx = max(c, max(max(n0, n1), max(n2, n3)));
        let amp = sqrt(clamp(min(mn, 1.0 - mx) / max(mx, vec3f(1e-4)), vec3f(0.0), vec3f(1.0)));
        let w = -amp * (0.125 + 0.075 * sharp) * sharp;
        c = clamp((c + (n0 + n1 + n2 + n3) * w) / (1.0 + 4.0 * w), vec3f(0.0), vec3f(1.0));
    }
    // contrast around mid grey, then saturation
    let ct = G.light2.y;
    c = pow(c, vec3f(1.0 / 2.2));
    let dk = G.style.y;
    // How far away this pixel is, for the night lift below: distant moonlit land is seen through
    // moonlit air and reads lighter, while the shade under a nearby canopy stays dark. Sky counts as far.
    let fd = depth_at(vec2i(i.uv * vec2f(textureDimensions(t_depth))));
    var far = 1.0;
    if (fd > 0.0) { far = smoothstep(40.0, 400.0, length(rel_at(i.uv, fd))); }
    let lift = dk * mix(0.3, 1.0, far);
    if (ct > 1.0) {
        // more contrast as a smooth S-curve: shadows deepen and highlights roll off without
        // clipping either end (a straight line through mid grey crushes both)
        let sc = (ct - 1.0) * 4.67 * (1.0 - 0.35 * lift);
        c = mix(c, c * c * (3.0 - 2.0 * c), min(sc, 1.0));
        c = clamp((c - 0.5) * (1.0 + max(sc - 1.0, 0.0) * 0.25) + 0.5, vec3f(0.0), vec3f(1.0));
    } else {
        c = clamp((c - 0.5) * ct + 0.5, vec3f(0.0), vec3f(1.0));
    }
    // at night the eye's own toe: what moonlight shows sits in the bottom few percent, where a
    // display curve crushes it to black. Lift only the darkest tones; the sky and moonlit cloud stay put.
    // (true black stays black: the deepest shade under a canopy is still dark)
    c = c + lift * 1.5 * c * pow(1.0 - c, vec3f(8.0)) * (c / (c + 0.005));
    if (style == 0) {
        // the photoreal look: the greens and blues of a sunlit scene are held back a little, as a camera's profile
        // does (a lawn at noon is a dull yellow green), muted colours gain a touch, highlights lean a little warm
        let day = 1.0 - dk;
        let mx = max(c.r, max(c.g, c.b));
        let mn = min(c.r, min(c.g, c.b));
        let sat = (mx - mn) / max(mx, 1e-4);
        let l0 = luma(c);
        c = l0 + (c - l0) * (1.0 + day * (0.06 * (1.0 - sat) - 0.22 * smoothstep(0.35, 0.85, sat) * smoothstep(-0.02, 0.10, max(c.g, c.b) - c.r)));
        let hi = l0 * l0 * l0;
        // (the curve strengthens what little blue the shade holds, most of all in the darkest tones, where it read as navy)
        let navy = day * smoothstep(0.0, 0.25, c.b - c.r) * (1.0 - smoothstep(0.15, 0.55, l0));
        c = mix(c, l0 * vec3f(0.96, 1.0, 1.07), 0.65 * navy);
        c = clamp(c + day * hi * vec3f(0.008, 0.003, -0.006), vec3f(0.0), vec3f(1.0));
    }
    let l = luma(c);
    // in the dark the eye loses colour and what is left leans blue; what lamps and windows light keeps its own
    let rods = dk * (1.0 - smoothstep(0.16, 0.42, max(c.r, max(c.g, c.b))));
    c = mix(vec3f(l), c, G.post.y * (1.0 - 0.55 * rods));
    c *= mix(vec3f(1.0), vec3f(0.80, 0.92, 1.12), rods);
    // rain: drops caught by the shutter as short streaks, in four sheets at their own distances. What stands nearer
    // than a sheet hides it, the far sheets are fine and dense, and every streak has its own place, length and light.
    let rn = G.style.w * (1.0 - G.space.w);
    if (rn > 0.0 && G.misc.w <= 0.0) {
        var acc = 0.0;
        var scene_d = 1.0e6;
        if (fd > 0.0) { scene_d = length(rel_at(i.uv, fd)); }
        let roof = roof_ends(normalize(rel_at(i.uv, max(fd, 1e-5))));
        // the wind leans them, a little differently as gusts pass
        let lean = 0.05 + 0.05 * clamp(G.fog.w, 0.0, 4.0) + 0.02 * sin(G.cam_pos.w * 0.7);
        for (var layer = 0; layer < 4; layer++) {
            let lf = f32(layer);
            let dl = 1.6 * exp2(lf * 1.25);                     // metres to the sheet
            let seen = select(0.0, smoothstep(dl * 0.8, dl * 1.3, scene_d), dl > roof);
            if (seen <= 0.0) { continue; }
            // columns a few centimetres apart at the sheet; a drop falls about 8 m/s
            let cols = 16.0 * exp2(lf * 0.95);
            let q = vec2f((i.uv.x * dims.x / dims.y + i.uv.y * lean) * cols, i.uv.y);
            let ci = floor(q.x);
            let h = fract(sin(ci * 127.1 + lf * 31.7) * 43758.5453);
            let rows = 1.1 + 0.75 * lf;
            let y = q.y * rows - G.cam_pos.w * (6.5 + 2.0 * h) * rows / (dl * 1.15) + h * 17.0;
            let ri = floor(y);
            let h2 = fract(sin((ci + ri * 57.0) * 91.7 + lf * 13.0) * 43758.5453);
            let h3 = fract(h2 * 57.31 + 0.17);
            if (h2 > 0.25 + 0.65 * rn) { continue; }
            let len = (0.16 + 0.12 * h3) * rows / (dl * 0.62);
            let fy = (fract(y) - 0.02 - h3 * max(0.96 - len, 0.0)) / len;
            if (fy <= 0.0 || fy >= 1.0) { continue; }
            let px_c = cols / dims.y;                           // one pixel, in columns
            let w = max(0.022 * cols / (dl * 14.0), 0.55 * px_c);
            let x = (fract(q.x) - 0.5 - (h3 - 0.5) * 0.8) / w;
            acc += exp(-x * x) * smoothstep(0.0, 0.3, fy) * smoothstep(1.0, 0.6, fy) * seen * (0.4 + 0.6 * h3) * (0.42 - 0.045 * lf);
        }
        // a drop bends the bright sky into the eye: it lightens what is dark behind it and hardly shows on the sky
        c = mix(c, max(c, vec3f(0.62, 0.66, 0.71) * (0.25 + 0.75 * (1.0 - dk))), min(acc, 0.6));
    }
    // Snow: flakes on seven sheets from arm's length to some thirty metres, each at its true size and speed on its
    // sheet: a few large blurred ones close by, a fine curtain far off. Whatever stands nearer than a sheet hides it.
    let sn = snow_fall() * (1.0 - G.space.w);
    if (sn > 0.0 && G.misc.w <= 0.0) {
        var clear = 1.0;
        let tt = G.cam_pos.w;
        var scene_d = 1.0e6;
        if (fd > 0.0) { scene_d = length(rel_at(i.uv, fd)); }
        let roof = roof_ends(normalize(rel_at(i.uv, max(fd, 1e-5))));
        let vel = vec2f(-0.9 * G.fog.w, 1.2); // m/s across and down the picture
        let run = normalize(vel);
        for (var layer = 0; layer < 7; layer++) {
            let lf = f32(layer);
            let dl = 1.0 * exp2(lf * 0.8);
            let seen = select(0.0, smoothstep(dl * 0.8, dl * 1.3, scene_d), dl > roof);
            if (seen <= 0.0) { continue; }
            let sc = 5.0 * exp2(lf * 0.62);        // cells in the picture's height
            let m = sc / (dl * 1.15);              // cells in a metre of the sheet
            var p = vec2f(i.uv.x * dims.x / dims.y, i.uv.y) * sc - vel * (tt * m) + vec2f(lf * 3.7, lf * 1.9);
            p.x += 0.22 * sin(tt * 0.9 + floor(p.y) * 1.7 + lf);
            let id = floor(p);
            let h = fract(sin(dot(id, vec2f(127.1, 311.7)) + lf * 17.0) * 43758.5453);
            if (fract(h * 7.31) > 0.25 + 0.70 * sn) { continue; }
            let h2 = fract(h * 91.345 + 0.37);
            let f = fract(p) - 0.5 - (vec2f(h, h2) - 0.5) * 0.6;
            // (out of focus close by; never finer than a pixel, but fainter)
            let r0 = (0.0025 + 0.0035 * h2 * h2) * m * (1.0 + 1.2 / (dl * dl));
            let r = max(r0, 0.7 * sc / dims.y);
            let len = r + length(vel) * 0.008 * m;
            let e = vec2f(dot(f, run) / len, dot(f, vec2f(-run.y, run.x)) / r);
            let edge = smoothstep(0.5, 0.4, max(abs(fract(p.x) - 0.5), abs(fract(p.y) - 0.5)));
            clear *= 1.0 - exp(-dot(e, e)) * edge * seen * min(1.6 * r0 / len, 1.0) * (0.55 + 0.35 * h) / (1.0 + 0.7 / dl);
        }
        // (a flake is lit by the whole sky: white on what is dark, hardly seen on bright cloud)
        c = mix(c, max(c, vec3f(0.90, 0.92, 0.96) * (0.25 + 0.75 * (1.0 - dk))), 1.0 - clear);
    }
    let line_r = i32(max(round(ddims.y / 1080.0), 1.0));
    if (style == 1) {
        // toon: a few flat tones per colour, richer colour, ink outlines
        let lt = luma(c);
        let bands = 5.0;
        let q = (floor(lt * bands) + smoothstep(0.42, 0.58, fract(lt * bands))) / bands;
        c = c / max(lt, 1e-3) * (q + 0.5 / bands) * 0.95;
        c = mix(vec3f(luma(c)), c, 1.3);
        c = mix(c, vec3f(0.03, 0.03, 0.05), style_edge(ipx, line_r) * 0.9);
    } else if (style == 2) {
        // low-poly: the facets come from the shading; here only a cleaner, slightly brighter palette
        c = mix(vec3f(luma(c)), c, 1.15);
    } else if (style == 3) {
        // pixel art: a small palette, ordered dither between its steps
        let levels = 7.0;
        let dth = bayer4(vec2i(floor(i.clip.xy / cell))) - 0.5;
        c = mix(vec3f(luma(c)), c, 1.25);
        c = floor(c * levels + 0.5 + dth * 0.25) / levels;
    } else if (style == 4) {
        // pencil sketch: outlines and cross-hatching on paper; darker tones get more strokes
        var lt = luma(c);
        if (depth_at(ipx) <= 0.0) { lt = mix(lt, 1.0, 0.55); } // the sky stays mostly paper
        let sp = i.clip.xy / max(dims.y / 1080.0, 1.0);
        let h1 = smoothstep(0.35, 0.65, abs(fract((sp.x + sp.y) / 7.0) - 0.5) * 2.0);
        let h2 = smoothstep(0.35, 0.65, abs(fract((sp.x - sp.y) / 7.0) - 0.5) * 2.0);
        let h3 = smoothstep(0.35, 0.65, abs(fract((sp.x + sp.y * 0.3) / 5.0) - 0.5) * 2.0);
        var ink = (1.0 - h1) * smoothstep(0.52, 0.36, lt);
        ink = max(ink, (1.0 - h2) * smoothstep(0.32, 0.20, lt));
        ink = max(ink, (1.0 - h3) * smoothstep(0.16, 0.06, lt));
        ink = max(ink * 0.75, style_edge(ipx, line_r));
        let paper = vec3f(0.95, 0.93, 0.87);
        c = mix(paper, mix(vec3f(0.13, 0.13, 0.16), c * 0.4, 0.25), ink);
    } else if (style == 5) {
        c = mix(vec3f(luma(c)), c, 1.2);
    }
    c = clamp(c, vec3f(0.0), vec3f(1.0));
    let d = length(i.uv - 0.5);
    c *= 1.0 - G.post.z * d * d;
    // dither against banding
    let n = fract(sin(dot(i.clip.xy, vec2f(12.9898, 78.233))) * 43758.5453) - 0.5;
    c = clamp(c + n / 255.0, vec3f(0.0), vec3f(1.0));
    if (G.post.w > 0.5) { c = pow(c, vec3f(2.2)); }
    // an HDR window: the curve goes on above paper white to the display's peak (hdr.wgsl)
    if (G.hdr.x > 0.5) { c = hdr_from_display(c, G.hdr.x, G.hdr.y, G.hdr.z); }
    return vec4f(c, 1.0);
}
