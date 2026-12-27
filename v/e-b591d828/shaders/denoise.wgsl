// ---------------------------------------------------------------------------
// Spatiotemporal denoiser for the ray-traced sun shadows (src/denoise.rs). Compiled with common.wgsl,
// planet.wgsl, lighting.wgsl and rt.wgsl in front, only on GPUs that ray trace.
//
// After the main pass, at the internal resolution:
//   cs_trace     one shadow ray a pixel from the surface the depth buffer saw (normal from the depth),
//                towards a random point of the sun's disc, as lit() would trace it
//   cs_temporal  reproject last frame's accumulated visibility (first and second moments, history length),
//                clamp it to what the pixel's neighbours see now, blend the new ray in; variance estimate
//   cs_atrous    three edge-aware a-trous passes (5 x 5 B-spline, steps 1, 2, 4), stopped by depth, normal
//                and by visibility differences larger than the local noise (SVGF, Schied et al. 2017)
// The last pass writes rt_vis, which the next frame's lit() reads where it reprojects (rt.wgsl
// rt_sun_visibility); where it does not (newly uncovered surfaces, things that were not on screen) lit()
// traces its own ray as before.
//
// Layout of the intermediate images (rgba16float):
//   gbuf      x raw visibility, yz octahedral normal, w signed view distance
//   moments   x mean, y second moment, z history length, w signed view distance
//   filtered  x visibility, y variance, z 0, w signed view distance
// The signed distance is negative where only the terrain casts traced shadows (beyond G.rt.y, see
// rt_sun_visibility) and 0 where there is no surface (sky).
// ---------------------------------------------------------------------------

@group(1) @binding(0) var dn_depth: texture_depth_2d;
@group(1) @binding(1) var dn_a: texture_2d<f32>;        // input image of the step
@group(1) @binding(2) var dn_b: texture_2d<f32>;        // second input (gbuf, or last frame's moments)
@group(1) @binding(3) var dn_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(4) var dn_out2: texture_storage_2d<rgba16float, write>;
@group(1) @binding(5) var<uniform> dn_step: vec4u;      // x a-trous step in pixels

fn dn_oct_encode(n: vec3f) -> vec2f {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    if (n.z >= 0.0) { return p; }
    return (1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
}

fn dn_oct_decode(e: vec2f) -> vec3f {
    var n = vec3f(e, 1.0 - abs(e.x) - abs(e.y));
    let t = max(-n.z, 0.0);
    n.x += select(t, -t, n.x >= 0.0);
    n.y += select(t, -t, n.y >= 0.0);
    return normalize(n);
}

// Camera-relative position of the surface seen at pixel `px` (this frame's jittered grid) with depth `d`.
fn dn_rel(px: vec2i, d: f32, dims: vec2f) -> vec3f {
    let uv = (vec2f(px) + 0.5) / dims;
    let ndc = vec2f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0) - G.jitter.xy;
    let p = G.inv_view_proj * vec4f(ndc, max(d, 1e-7), 1.0);
    return p.xyz / p.w;
}

fn dn_depth_at(px: vec2i, dims: vec2i) -> f32 {
    return textureLoad(dn_depth, clamp(px, vec2i(0), dims - 1), 0);
}

// Where camera-relative point `rel` of this frame was in last frame's (jittered) pixel grid, in pixels.
fn dn_prev_px(rel: vec3f, dims: vec2f) -> vec3f {
    let pc = G.prev_view_proj * vec4f(rel + G.cam_delta.xyz, 1.0);
    if (pc.w <= 0.0) { return vec3f(-1e9, -1e9, 0.0); }
    let ndc = pc.xy / pc.w + G.jitter.zw;
    return vec3f((ndc * vec2f(0.5, -0.5) + 0.5) * dims, 1.0);
}

@compute @workgroup_size(8, 8)
fn cs_trace(@builtin(global_invocation_id) gid: vec3u) {
    let dims_i = vec2i(textureDimensions(dn_depth));
    let px = vec2i(gid.xy);
    if (any(px >= dims_i)) { return; }
    let dims = vec2f(dims_i);
    let d = dn_depth_at(px, dims_i);
    if (d <= 0.0) {
        textureStore(dn_out, px, vec4f(1.0, 0.0, 0.0, 0.0));
        return;
    }
    let p = dn_rel(px, d, dims);
    let dist = length(p);
    // the face normal from the smaller depth step on each axis (as the screen-space AO does)
    let pl = dn_rel(px - vec2i(1, 0), dn_depth_at(px - vec2i(1, 0), dims_i), dims);
    let pr = dn_rel(px + vec2i(1, 0), dn_depth_at(px + vec2i(1, 0), dims_i), dims);
    let pu = dn_rel(px - vec2i(0, 1), dn_depth_at(px - vec2i(0, 1), dims_i), dims);
    let pd = dn_rel(px + vec2i(0, 1), dn_depth_at(px + vec2i(0, 1), dims_i), dims);
    let dx = select(pr - p, p - pl, dot(p - pl, p - pl) < dot(pr - p, pr - p));
    let dy = select(pd - p, p - pu, dot(p - pu, p - pu) < dot(pd - p, pd - p));
    var n = normalize(cross(dy, dx));
    if (dot(n, p) > 0.0) { n = -n; }
    let near = dist < G.rt.y;
    let v = rt_sun_ray(p, n, dist, vec2f(px) + 0.5, select(RT_MASK_TERRAIN, RT_MASK_ALL, near));
    textureStore(dn_out, px, vec4f(v, dn_oct_encode(n), select(-dist, dist, near)));
}

// dn_a = gbuf (this frame), dn_b = last frame's moments. dn_out = moments, dn_out2 = filtered (input of the
// first a-trous pass).
@compute @workgroup_size(8, 8)
fn cs_temporal(@builtin(global_invocation_id) gid: vec3u) {
    let dims_i = vec2i(textureDimensions(dn_depth));
    let px = vec2i(gid.xy);
    if (any(px >= dims_i)) { return; }
    let dims = vec2f(dims_i);
    let g = textureLoad(dn_a, px, 0);
    if (g.w == 0.0) {
        textureStore(dn_out, px, vec4f(1.0, 1.0, 0.0, 0.0));
        textureStore(dn_out2, px, vec4f(1.0, 0.0, 0.0, 0.0));
        return;
    }
    let raw = g.x;
    let sd = g.w;
    let dist = abs(sd);
    // what the neighbours see this frame (same kind of shadow, about the same distance)
    var nm = 0.0;
    var nm2 = 0.0;
    var nw = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = textureLoad(dn_a, clamp(px + vec2i(x, y), vec2i(0), dims_i - 1), 0);
            if (q.w * sd <= 0.0 || abs(abs(q.w) - dist) > 0.05 * dist + 0.1) { continue; }
            nm += q.x;
            nm2 += q.x * q.x;
            nw += 1.0;
        }
    }
    nm /= nw;
    let nsig = sqrt(max(nm2 / nw - nm * nm, 0.0));
    // last frame's moments where this surface was then: bilinear over the taps that saw the same surface
    var hist = vec3f(0.0);
    var hw = 0.0;
    if (G.light.w > 0.5) {
        let d = textureLoad(dn_depth, px, 0);
        let rel = dn_rel(px, d, dims);
        let my = length(rel + G.cam_delta.xyz);
        let pp = dn_prev_px(rel, dims);
        if (pp.z > 0.0) {
            let b = pp.xy - 0.5;
            let b0 = vec2i(floor(b));
            let f = b - floor(b);
            for (var k = 0; k < 4; k++) {
                let o = vec2i(k & 1, k >> 1u);
                let q = b0 + o;
                if (any(q < vec2i(0)) || any(q >= dims_i)) { continue; }
                let m = textureLoad(dn_b, q, 0);
                if (m.w * sd <= 0.0 || abs(abs(m.w) - my) > 0.03 * my + 0.1) { continue; }
                let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1) + 1e-4;
                hist += m.xyz * w;
                hw += w;
            }
        }
    }
    var mean = raw;
    var m2 = raw * raw;
    var len = 1.0;
    if (hw > 1e-3) {
        hist /= hw;
        // the history may not stray further from what the neighbourhood sees now than its own spread (a
        // shadow that moved, a leaf that swayed): where all nine neighbours agree, it follows at once
        let lo = nm - 1.5 * nsig - 0.05;
        let hi = nm + 1.5 * nsig + 0.05;
        let hm = clamp(hist.x, lo, hi);
        let hm2 = hist.y + (hm * hm - hist.x * hist.x);
        len = min(hist.z + 1.0, 32.0);
        let a = max(1.0 / len, G.denoise.y);
        mean = mix(hm, raw, a);
        m2 = mix(max(hm2, hm * hm), raw * raw, a);
    }
    // variance: from the moments once there is history enough, else from the neighbourhood
    var variance = max(m2 - mean * mean, 0.0);
    if (len < 4.0) { variance = max(variance, nsig * nsig); }
    textureStore(dn_out, px, vec4f(mean, m2, len, sd));
    textureStore(dn_out2, px, vec4f(mean, variance, 0.0, sd));
}

// dn_a = filtered input, dn_b = gbuf (normals). dn_out = filtered output.
@compute @workgroup_size(8, 8)
fn cs_atrous(@builtin(global_invocation_id) gid: vec3u) {
    let dims_i = vec2i(textureDimensions(dn_depth));
    let px = vec2i(gid.xy);
    if (any(px >= dims_i)) { return; }
    let c = textureLoad(dn_a, px, 0);
    if (c.w == 0.0) {
        textureStore(dn_out, px, c);
        return;
    }
    let step = i32(dn_step.x);
    let n = dn_oct_decode(textureLoad(dn_b, px, 0).yz);
    let dist = abs(c.w);
    // the noise around here: the variance blurred over 3 x 3
    var vblur = 0.0;
    var vw = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = textureLoad(dn_a, clamp(px + vec2i(x, y), vec2i(0), dims_i - 1), 0);
            if (q.w * c.w <= 0.0) { continue; }
            let k = select(0.25, 0.5, x == 0) * select(0.25, 0.5, y == 0);
            vblur += q.y * k;
            vw += k;
        }
    }
    let sigma_l = 4.0 * sqrt(max(vblur / max(vw, 1e-4), 0.0)) + 1e-3;
    // depth: a neighbour further than this from the surface (relative) is another surface; grows with the step
    // because a slanted surface spans more distance across a wider footprint
    let ztol = (0.006 + 0.008 * f32(step)) * dist + 0.02;
    var h = array<f32, 3>(0.375, 0.25, 0.0625);
    var sum = c.x * 0.140625;
    var vsum = c.y * 0.140625 * 0.140625;
    var wsum = 0.140625;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            if (x == 0 && y == 0) { continue; }
            let q = px + vec2i(x, y) * step;
            if (any(q < vec2i(0)) || any(q >= dims_i)) { continue; }
            let s = textureLoad(dn_a, q, 0);
            if (s.w * c.w <= 0.0) { continue; }
            let wz = exp(-abs(abs(s.w) - dist) / ztol);
            let ns = dn_oct_decode(textureLoad(dn_b, q, 0).yz);
            let wn = pow(max(dot(n, ns), 0.0), 64.0);
            let wl = exp(-abs(s.x - c.x) / sigma_l);
            let w = h[abs(x)] * h[abs(y)] * wz * wn * wl;
            sum += s.x * w;
            vsum += s.y * w * w;
            wsum += w;
        }
    }
    textureStore(dn_out, px, vec4f(clamp(sum / wsum, 0.0, 1.0), vsum / (wsum * wsum), 0.0, c.w));
}
