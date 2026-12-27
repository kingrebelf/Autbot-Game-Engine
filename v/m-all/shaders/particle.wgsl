// Particles (src/particles.rs): smoke, steam, dust and fireballs as billowing puffs, flames, sparks, drops of water,
// chips and leaves. Every one is a quad facing the camera. The light that falls on it (sun with its shadows, sky,
// lamps and fires) and the haze before it are worked out at the corners, so that layer upon layer of smoke costs a few
// texture reads a pixel and not the shading of a whole surface each time.
// Colours are premultiplied: a particle that covers nothing adds light (fire, sparks), one with alpha 1 covers (smoke).

struct PassU { view_proj: mat4x4f, params: vec4u };
// pos: camera-relative centre; size: diameter in metres
// color: rgb albedo (or the colour of its light) and opacity
// params: x glow (light given off, times rgb), y rotation (radians), z additive 0..1, w kind (K_*)
// vel: xyz velocity in the render frame (m/s), w seconds since birth
// more: x how much of its life has passed 0..1, y its own random number 0..1, z heat 0..1 (a fireball that has not
// cooled to smoke yet), w 1 = a fireball or its smoke: `glow` is that of its heat alone
struct Part { pos: vec3f, size: f32, color: vec4f, params: vec4f, vel: vec4f, more: vec4f };
@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> parts: array<Part>;

// (particles.rs Kind)
const K_PUFF: u32 = 0u;
const K_FLAME: u32 = 1u;
const K_SPARK: u32 = 2u;
const K_DROP: u32 = 3u;
const K_DISC: u32 = 4u;
const K_CHIP: u32 = 5u;
const K_LEAF: u32 = 6u;
const K_MIST: u32 = 7u;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) uv: vec2f,                       // in the particle's own turned frame, -1..1
    @location(2) @interpolate(flat) id: u32,
    @location(3) scr: vec2f,                      // the same place in the frame of the screen (right, up)
    @location(4) sun: vec3f,                      // sunlight that reaches this corner
    @location(5) amb_up: vec3f,                   // sky light from above
    @location(6) amb_dn: vec3f,                   // and from below
    @location(7) lamp: vec3f,                     // light of lamps and fires
    @location(8) lamp_dir: vec3f,                 // the way it comes from: right, up, towards the eye
    @location(9) @interpolate(flat) sun_dir: vec3f, // towards the sun: right, up, towards the eye
    @location(10) haze: vec4f,                    // rgb light of the air before it, a what gets through
    @location(11) @interpolate(flat) fade: f32,
};

// The light of lamps and fires on a point in the air, and in `ls_dir` the way most of it comes from.
var<private> lamp_from: vec3f;
fn lamps_at(rel: vec3f) -> vec3f {
    lamp_from = vec3f(0.0);
    var col = vec3f(0.0);
    let total = min(LL.n.x, 4096u);
    if (total == 0u) { return col; }
    let cl = select(-1, light_cluster(rel), LL.n.y == 1u);
    var first = 0u;
    var cnt = min(total, 24u);
    if (cl >= 0) {
        first = LL.grid[cl].x;
        cnt = min(LL.grid[cl].y, 32u);
    }
    for (var j = 0u; j < cnt; j++) {
        var i = j;
        if (cl >= 0) { i = LL.idx[first + j]; }
        let li = LL.l[i];
        let d = li.pos_range.xyz - rel;
        let d2 = dot(d, d);
        let range = li.pos_range.w;
        if (d2 > range * range) { continue; }
        let dist = sqrt(d2);
        let L = d / max(dist, 1e-3);
        let x = dist / range;
        let win = clamp(1.0 - x * x * x * x, 0.0, 1.0);
        // (a puff is as large as the flame that lights it: no hot spot at the light's centre)
        var att = win * win / (d2 + 1.0);
        att *= lamp_cone(li, -L);
        let c = li.color.rgb * att;
        col += c;
        lamp_from += L * dot(c, vec3f(0.3, 0.6, 0.1));
    }
    return col;
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let p = parts[ii];
    let kind = u32(p.params.w + 0.5);
    var corners = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    let c = corners[vi];
    var o: VOut;
    let dist = length(p.pos);
    let dir = p.pos / max(dist, 1e-4);
    let up_w = local_up(p.pos);
    var right = cross(dir, up_w);
    if (dot(right, right) < 1e-6) { right = vec3f(1.0, 0.0, 0.0); }
    right = normalize(right);
    var up = cross(right, dir);
    var half = vec2f(p.size * 0.5);
    var scr = c;
    o.fade = 1.0;
    if (kind == K_SPARK || kind == K_DROP) {
        // a streak: as long as it moves while the shutter is open, never thinner than a pixel (but fainter then)
        let across = p.vel.xyz - dir * dot(p.vel.xyz, dir);
        let sp = length(across);
        if (sp > 0.05) {
            up = across / sp;
            right = cross(dir, up);
        }
        let shutter = select(0.016, 0.028, kind == K_SPARK);
        let thin = 1.1 * dist * G.screen.w * 1.2;
        let w = max(p.size, thin);
        o.fade = p.size / w;
        half = vec2f(w * 0.5, w * 0.5 + 0.5 * sp * shutter);
    } else if (kind == K_FLAME) {
        // flames stand upright, taller than wide, and lean the way they are blown
        let v = p.vel.xyz;
        var lean = normalize(up_w * 2.2 + v * 0.45);
        lean -= dir * dot(lean, dir);
        if (dot(lean, lean) > 1e-3) {
            up = normalize(lean);
            right = cross(dir, up);
        }
        half = vec2f(p.size * 0.5, p.size * 0.85);
    } else if (kind == K_MIST) {
        // fine water in the air has no shape of its own to turn: it lies wide and low
        half *= vec2f(1.25, 0.75);
    } else {
        let s = sin(p.params.y);
        let co = cos(p.params.y);
        scr = vec2f(c.x * co - c.y * s, c.x * s + c.y * co);
        if (kind == K_CHIP || kind == K_LEAF) {
            // tumbling: seen now flat, now on its edge
            let tum = cos(p.params.y * 1.7 + p.more.y * 40.0);
            half.y *= max(abs(tum), 0.12);
            let q = c * half;
            scr = vec2f(q.x * co - q.y * s, q.x * s + q.y * co) / max(half.x, 1e-5);
            half = vec2f(half.x);
        }
    }
    let wp = p.pos + right * (scr.x * half.x) + up * (scr.y * half.y);
    if (kind == K_PUFF || kind == K_FLAME || kind == K_MIST) {
        // a cloud the camera is about to enter thins out before its flat picture is cut
        o.fade = smoothstep(0.10, 0.10 + 0.45 * p.size, dist - 0.05);
    }
    o.clip = P.view_proj * vec4f(wp, 1.0);
    if (o.fade <= 0.0) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
    o.rel = wp;
    o.uv = c;
    o.scr = scr;
    o.id = ii;
    // the haze is a mix towards one colour: two looks give it
    // (and the mist near the ground between it and the eye, postfx.wgsl fs_vol, which is laid on before the particles)
    let foot = G.light3.x;
    let mist = exp(-min(G.light.z * dist * atmo_mean(max(G.cam_pos.y - foot, 0.0), max(G.cam_pos.y + wp.y - foot, 0.0), 1.0 / 45.0), 20.0));
    let air = fog_glow(dir) * (1.0 - mist) * 0.6;
    let h0 = apply_fog(vec3f(0.0), wp) * mist + air;
    let h1 = apply_fog(vec3f(1.0), wp) * mist + air;
    o.haze = vec4f(h0, clamp(dot(h1 - h0, vec3f(1.0 / 3.0)), 0.0, 1.0));
    o.sun = vec3f(0.0);
    o.amb_up = vec3f(0.0);
    o.amb_dn = vec3f(0.0);
    o.lamp = vec3f(0.0);
    o.lamp_dir = vec3f(0.0);
    let L = G.sun_dir.xyz;
    o.sun_dir = vec3f(dot(L, right), dot(L, up), -dot(L, dir));
    if (kind == K_FLAME || kind == K_SPARK) { return o; }
    // sun: the shadow maps, the clouds, the planet's own shadow
    let open = smoothstep(-0.08, 0.05, dot(up_w, L)) * cloud_shadow(p.pos, up_w);
    let vis = mix(1.0, shadow_factor(wp, up_w, dist), G.misc.z);
    o.sun = G.sun_color.rgb * (G.sun_dir.w * open * vis);
    let sky = sky_visibility(wp, vec3f(0.0, 1.0, 0.0), vec2f(0.0), 1.0) * sky_day(up_w);
    let night = NIGHT_SKY * ((0.75 + 0.25 * G.sky_fx.w) * G.style.y * G.space.y);
    let flash = vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 5.0);
    o.amb_up = (sky_ambient(vec3f(0.0, 1.0, 0.0)) + night + flash) * sky;
    o.amb_dn = (sky_ambient(vec3f(0.0, -0.6, 0.8)) * 0.8 + night * 0.4 + flash * 0.3) * sky;
    o.lamp = lamps_at(wp);
    let ld = lamp_from / max(length(lamp_from), 1e-6);
    o.lamp_dir = vec3f(dot(ld, right), dot(ld, up), -dot(ld, dir));
    return o;
}

// How thick a puff is at `c` (-1..1 in its own frame): a ball whose edge breaks into billows, more and more of it
// eaten away as it ages. (x thickness 0.., y the billows alone)
fn puff(c: vec2f, base: vec3f, grain: f32, eaten: f32, lod: f32) -> vec2f {
    let r2 = dot(c, c);
    let n = textureSampleLevel(cloud_noise, noise_sampler, base + vec3f(c * grain, 0.0), lod);
    let b = n.g * 0.52 + n.b * 0.30 + n.a * 0.18;
    let body = 1.0 - r2;
    let d = (body * 1.15 + (b - 0.60) * 2.1 - eaten) * smoothstep(1.0, 0.70, r2);
    return vec2f(max(d, 0.0), b);
}

// The fine curls on it, -1..1: noise bent by the billows it rides on, a few times finer. They fray thin smoke into
// wisps and leave its thick parts whole.
fn curls(c: vec2f, base: vec3f, grain: f32, b: f32, lod: f32) -> f32 {
    let q = vec2f(c.x + b * 0.8, c.y - b * 0.6) * (grain * 2.9);
    let n = textureSampleLevel(cloud_noise, noise_sampler, base.zxy + vec3f(q, base.z * 2.0), lod + 1.5);
    return n.g * 0.6 + n.b * 0.5 + n.a * 0.35 - 0.86;
}

// Fire's colour from its own colour and how hot it is there (0 the last dull glow, 1 the core): cooler parts redden,
// hot ones pale towards white, the way a body that glows does. Works for a flame of any colour.
fn hot(c: vec3f, h: f32) -> vec3f {
    return pow(max(c, vec3f(1e-4)), vec3f(mix(1.75, 0.50, clamp(h, 0.0, 1.0)))) * (h * h * 1.6 + 0.02 * h);
}

// 0 where the particle meets the ground or a wall, 1 well before it: from last frame's picture (this frame's depth is
// being drawn into).
fn meets(rel: vec3f, depth: f32) -> f32 {
    if (G.light.w < 0.5) { return 1.0; }
    let prel = rel + G.cam_delta.xyz;
    let pc = G.prev_view_proj * vec4f(prel, 1.0);
    if (pc.w <= 0.01) { return 1.0; }
    let uv = pc.xy / pc.w * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0))) { return 1.0; }
    let d = textureLoad(fb_depth, vec2i(uv * vec2f(textureDimensions(fb_depth))), 0).x;
    let gap = d - length(prel);
    // (something was in front here a frame ago and has gone: nothing is known)
    if (gap < -depth) { return 1.0; }
    return smoothstep(0.0, depth, gap);
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let p = parts[i.id];
    let kind = u32(p.params.w + 0.5);
    let r2 = dot(i.uv, i.uv);
    if (r2 >= 1.0 && kind != K_CHIP && kind != K_LEAF && kind != K_FLAME) { discard; }
    let seed = p.more.y;
    let age = p.more.x;
    let add = p.params.z;
    let glow = p.params.x;
    let dist = length(i.rel);
    let dir = i.rel / max(dist, 1e-4);
    var a = clamp(p.color.a, 0.0, 1.0) * i.fade;
    var col = vec3f(0.0);
    if (kind == K_PUFF) {
        // (each a slice of its own through the noise, sliding on as it churns)
        let base = vec3f(seed * 7.31, seed * 3.17, seed + p.vel.w * 0.022);
        let grain = 0.150 + 0.05 * fract(seed * 13.0);
        // pixels to a texel of the noise: a puff far off reads its smaller copies
        let lod = max(log2(grain * 128.0 * dist * G.screen.w / max(p.size, 0.01)) + 1.0, 0.0);
        let eaten = 0.05 + 0.75 * age;
        var d = puff(i.uv, base, grain, eaten, lod);
        if (d.x <= 0.004) { discard; }
        d.x += curls(i.uv, base, grain, d.y, lod) * (0.55 + 0.6 * age) * exp(-0.9 * d.x);
        if (d.x <= 0.004) { discard; }
        let cover = 1.0 - exp(-3.2 * d.x);
        a *= cover * meets(i.rel, clamp(p.size * 0.30, 0.05, 1.2));
        if (a <= 0.002) { discard; }
        // how much smoke the sun shines through to get here: sideways a step towards it, or right through the puff
        // when it stands behind
        let rs = sin(p.params.y);
        let rc = cos(p.params.y);
        let l2 = vec2f(i.sun_dir.x * rc + i.sun_dir.y * rs, i.sun_dir.y * rc - i.sun_dir.x * rs);
        let ds = puff(i.uv + l2 * 0.42, base, grain, eaten, lod).x;
        let front = clamp(i.sun_dir.z, 0.0, 1.0);
        let back = clamp(-i.sun_dir.z, 0.0, 1.0);
        let dense = clamp(p.color.a * 1.4, 0.15, 1.0);
        let tau = (ds + d.x * back - 0.35 * d.x * front) * 2.1 * dense;
        // (light scattered many times on its way comes deeper than the straight beam)
        let through = 0.72 * exp(-max(tau, 0.0)) + 0.28 * exp(-0.35 * max(tau, 0.0));
        // seen against the sun its edges light up
        let fwd = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 7.0) * 1.7 * exp(-1.6 * d.x * dense);
        let nz = sqrt(max(1.0 - dot(i.scr, i.scr) * 0.9, 0.0));
        let n = normalize(vec3f(i.scr + 0.0, 0.35 + nz));
        // the hollows between billows are darker
        let hollow = mix(0.60, 1.06, smoothstep(0.30, 0.78, d.y));
        let wrap = 0.55 + 0.45 * dot(n, i.sun_dir);
        col = i.sun * (through * wrap * 0.92 + fwd);
        col += mix(i.amb_dn, i.amb_up, 0.5 + 0.5 * n.y) * mix(1.0, hollow, 0.85) * (1.0 - 0.25 * dense * min(d.x, 1.0));
        col += i.lamp * (0.28 + 0.62 * max(0.35 + 0.65 * dot(n, i.lamp_dir), 0.0)) * hollow;
        col *= p.color.rgb * mix(1.0, hollow, 0.35);
        // a fireball: it glows where it is still hot, in the clefts longest, and has black crusts between
        let heat = p.more.z;
        if (heat > 0.0) {
            let h = clamp(heat * 1.5 - 0.35 + (0.60 - d.y) * 1.7, 0.0, 1.0) * smoothstep(0.0, 0.35, heat);
            let fire = hot(vec3f(1.0, 0.36, 0.07), h) * glow * cover;
            col = col * (1.0 - 0.7 * h) + fire;
        } else if (p.more.w < 0.5) {
            col = col * (1.0 - add) + p.color.rgb * glow;
        }
    } else if (kind == K_FLAME) {
        // tongues: noise that streams upwards, drawn long, cuts a drop shape whose foot is broad
        let y = i.uv.y * 0.5 + 0.5;
        let t = p.vel.w;
        let s0 = vec3f(seed * 5.3, seed * 9.1, seed * 3.7);
        let lod = max(log2(0.20 * 128.0 * dist * G.screen.w / max(p.size, 0.01)) + 1.0, 0.0);
        let w1 = textureSampleLevel(cloud_noise, noise_sampler, s0 + vec3f(i.uv.x * 0.05, i.uv.y * 0.045 - t * 0.16, t * 0.05), lod);
        let x = i.uv.x + (w1.g - 0.55) * (0.25 + 1.5 * y) * 0.9;
        let n = textureSampleLevel(cloud_noise, noise_sampler, s0.zxy + vec3f(x * 0.16, i.uv.y * 0.075 - t * 0.27, t * 0.07), lod);
        let b = n.g * 0.55 + n.b * 0.30 + n.a * 0.15;
        // (half as wide as the quad at a quarter of its height, a point at the top)
        let wide = 0.62 * smoothstep(0.0, 0.30, y) * pow(max(1.0 - y, 0.0), 0.62) + 1e-3;
        let body = 1.0 - (x * x) / (wide * wide);
        let d = clamp(body * 0.95 + (b - 0.62) * (1.1 + 1.6 * y) - 0.55 * age * (0.3 + y), 0.0, 1.0);
        if (d <= 0.004) { discard; }
        let h = d * (1.0 - 0.62 * y) * (1.0 - 0.55 * age);
        a *= smoothstep(0.0, 0.32, d) * smoothstep(0.0, 0.05, y) * meets(i.rel, 0.45 * p.size);
        col = hot(p.color.rgb, 0.18 + 0.95 * h) * glow;
    } else if (kind == K_SPARK) {
        // hottest at its head and when it is young
        let y = i.uv.y * 0.5 + 0.5;
        let body = exp(-3.5 * i.uv.x * i.uv.x) * smoothstep(1.0, 0.8, abs(i.uv.y));
        let h = (1.0 - age) * (0.45 + 0.55 * y);
        col = hot(p.color.rgb, 0.25 + 0.75 * h) * glow;
        a *= body * smoothstep(0.0, 0.25, 1.0 - age);
    } else if (kind == K_DROP) {
        // a drop of water bends the sky into the eye: bright against dark, and it flares against the sun
        a *= smoothstep(1.0, 0.35, r2);
        let fwd = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 6.0);
        col = (i.amb_up * 0.75 + i.amb_dn * 0.25 + i.sun * (0.16 + 2.2 * fwd) + i.lamp * 0.35) * p.color.rgb;
    } else if (kind == K_CHIP || kind == K_LEAF) {
        if (kind == K_LEAF) {
            // a pointed oval with a midrib
            let w = 0.55 * sqrt(max(1.0 - i.uv.y * i.uv.y, 0.0)) * (1.0 - 0.25 * i.uv.y);
            if (abs(i.uv.x) > w) { discard; }
        } else if (abs(i.uv.x) + abs(i.uv.y) * (0.5 + seed) > 0.9) { discard; }
        // (which side is up changes as it tumbles)
        let face = 0.55 + 0.45 * sin(p.params.y * 1.7 + seed * 40.0);
        let rib = select(1.0, 1.0 - 0.3 * smoothstep(0.08, 0.0, abs(i.uv.x)), kind == K_LEAF);
        col = (i.sun * (0.15 + 0.75 * face) + mix(i.amb_dn, i.amb_up, face) + i.lamp * 0.6) * p.color.rgb * rib + p.color.rgb * glow;
    } else if (kind == K_MIST) {
        // droplets too fine to see one by one: no edge and no billows, only a little unevenness, so that many run
        // together into one veil. Light goes through it, and against the sun or a lamp it shines
        let n = textureSampleLevel(cloud_noise, noise_sampler, vec3f(seed * 7.31 + i.uv.x * 0.06, seed * 3.17 + i.uv.y * 0.04, seed + p.vel.w * 0.03), 2.0);
        a *= (exp(-3.2 * r2) - 0.0408) * (0.55 + 0.75 * n.g) * meets(i.rel, clamp(p.size * 0.5, 0.05, 1.0));
        let fwd = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 6.0);
        col = (i.sun * (0.42 + 1.6 * fwd) + mix(i.amb_dn, i.amb_up, 0.65) + i.lamp * 0.6) * p.color.rgb + p.color.rgb * glow;
    } else {
        // a soft ball of light, or a flake: bright in the middle where it glows
        let shape = select(1.0 - smoothstep(0.35, 1.0, sqrt(r2)), (1.0 - r2) * (1.0 - r2) * exp(-2.5 * r2), add > 0.5);
        a *= shape;
        col = (i.sun * 0.6 + mix(i.amb_dn, i.amb_up, 0.6) + i.lamp * 0.6) * p.color.rgb * (1.0 - add);
        col += p.color.rgb * (glow * (0.35 + 1.3 * shape * shape));
    }
    if (a <= 0.0005) { discard; }
    // (what adds light is dimmed by the haze, and only what covers something shows the haze's own light)
    let cover = a * (1.0 - add);
    return vec4f(col * (a * i.haze.a) + i.haze.rgb * cover, cover);
}

// Lamps from afar. A street lamp some hundred metres off is smaller than a pixel, but bright enough to be the
// brightest thing there: without this its lens is lost between the pixels, and a city at night shows lit pavements
// under no lamps. One small disc per light, as bright as the lamp's lens is over the pixels it is spread on; the
// bloom does the rest. Close by the lamp's own model shows.
struct GOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) col: vec3f,
    // a car's lamp: how sharp its core is; 0 for every other lamp
    @location(2) @interpolate(flat) core: f32,
};

// How far the glare of a car's lamp reaches, in radii of the lens.
const GLARE_REACH: f32 = 9.0;

@vertex
fn vs_glare(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> GOut {
    var corners = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    let c = corners[vi];
    var o: GOut;
    o.clip = vec4f(0.0, 0.0, -1.0, 1.0);
    o.uv = c;
    let li = LL.l[ii];
    let dist = length(li.pos_range.xyz);
    // (a car's head and fog lamps blind long before that: they are aimed at whoever comes towards them)
    let car = li.dir_inner.w > 1.5;
    let near = select(smoothstep(35.0, 90.0, dist), smoothstep(12.0, 60.0, dist), car);
    if (ii >= LL.n.x || near <= 0.0 || G.misc.w > 0.0) { return o; }
    // (a lamp that points down shows its lens to the side only under the rim of its housing)
    var face = 1.0;
    if (li.color.w > -1.5) {
        let k = dot(-li.pos_range.xyz / dist, li.dir_inner.xyz);
        face = 0.10 + 0.90 * smoothstep(li.color.w - 0.45, li.dir_inner.w, k);
        if (car) { face = smoothstep(0.35, 0.98, k); }
    }
    // the lens: 0.2 m across, drawn at least a pixel and a half wide and dimmed by as much as that spreads it
    let px = dist * G.screen.w;
    let r = max(select(0.12, 0.07, car), 0.85 * px);
    let lum = min(face * near / (3.14159 * r * r), 6.0);
    // (nudged towards the eye, out of the lamp's own housing)
    let clip = P.view_proj * vec4f(li.pos_range.xyz * (1.0 - min(0.8 / dist, 0.02)), 1.0);
    // the disc is drawn twice as wide as the lens, for its soft edge; a car's lamp has its glare round it
    // (its core no narrower than a pixel, or it would twinkle)
    o.core = select(0.0, mix(1.2, 5.0, smoothstep(1.0, 4.0, r / px)), car);
    let half = select(2.0, GLARE_REACH, car) * r / px * vec2f(G.screen.z, 1.0 / G.screen.y) * clip.w;
    o.clip = vec4f(clip.xy + c * half * 2.0, clip.zw);
    o.col = apply_fog(li.color.rgb * lum, li.pos_range.xyz) - apply_fog(vec3f(0.0), li.pos_range.xyz);
    return o;
}

@fragment
fn fs_glare(i: GOut) -> @location(0) vec4f {
    let d2 = dot(i.uv, i.uv);
    if (d2 >= 1.0) { discard; }
    if (i.core > 0.0) {
        // A headlamp is a thousand times brighter than the street: any soft edge that ends at the lens was still white
        // there, a flat disc with a sharp rim. Light scattered in air, lens and eye falls off with the square of the
        // distance, so a small core stands in a glow that has no end one can see.
        let q = d2 * GLARE_REACH * GLARE_REACH;
        let fade = (1.0 - d2) * (1.0 - d2);
        return vec4f(i.col * (exp(-q * i.core) + 0.007 / (1.0 + 4.0 * q)) * fade, 0.0);
    }
    return vec4f(i.col * (exp(-d2 * 4.0) - 0.0183), 0.0);
}
