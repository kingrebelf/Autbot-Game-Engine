// Rain and snow in the world (src/precip.rs): drops, flakes, splashes and far curtains, all made here from the
// instance number. Drops and flakes live in boxes that wrap round the camera, so they stay where they are in the world
// while it moves through them. Drawn in linear light before the temporal resolve, against the scene's depth.
// Colours are premultiplied. What a drop or flake covers is also taken off the target's alpha (1 everywhere else):
// fs_taa reads that as "new this frame" and does not average it away.

struct PassU { view_proj: mat4x4f, params: vec4u };
struct Precip {
    off: vec4f,    // xyz where the wind has carried the boxes, less the camera's place (m, wrapped); w rain 0..1
    fall: vec4f,   // x m the fastest drop has fallen (wrapped), y the same for a flake, z clock (s, wrapped), w snow 0..1
    wind: vec4f,   // xyz the wind (m/s), w 1 = last frame's depth can be read
    cam_v: vec4f,  // xyz the camera's velocity (m/s), w unused
    cam: vec4f,    // xy the camera's place (x and z, wrapped), zw unused
};
@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<uniform> R: Precip;

const DROP_V: f32 = 9.0;    // m/s, the largest drops (precip.rs)
const FLAKE_V: f32 = 1.6;
fn quad(i: u32) -> vec2f {
    var c = array<vec2f, 6>(vec2f(-1.0, 0.0), vec2f(1.0, 0.0), vec2f(1.0, 1.0), vec2f(-1.0, 0.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    return c[i];
}

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,                      // x across, y along (0..1), in the units the entry point says
    @location(1) @interpolate(flat) col: vec4f,  // light, opacity
    @location(2) @interpolate(flat) k: vec4f,
};

fn gone() -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, 2.0, 1.0);
    return o;
}

// Under the roof the camera stands under (src/shelter.rs)?
fn roofed(p: vec3f) -> bool {
    let q = vec4f(p, 1.0);
    return all(abs(vec3f(dot(G.dry[0], q), dot(G.dry[1], q), dot(G.dry[2], q))) < vec3f(1.0));
}

// How open the sky is over a place, by the map of the plants seen from above: 1 in the open or off the map.
fn open_sky(p: vec3f) -> f32 {
    if (G.sky_occ.y < 0.5) { return 1.0; }
    let lp = G.sky_vp * vec4f(p, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.01)) || any(uv > vec2f(0.99))) { return 1.0; }
    return textureSampleCompareLevel(sky_map, shadow_sampler, uv, lp.z);
}

// Lamps at a place: water throws their light mostly onward (a drop between the eye and a lamp glints, one lit from
// beside is dim), a flake (`white` 1) every way.
fn lamps(p: vec3f, v: vec3f, white: f32) -> vec3f {
    let total = min(LL.n.x, 4096u);
    if (total == 0u) { return vec3f(0.0); }
    var first = 0u;
    var count = min(total, 12u);
    let cl = select(-1, light_cluster(p), LL.n.y == 1u);
    if (cl >= 0) {
        first = LL.grid[cl].x;
        count = min(LL.grid[cl].y, 12u);
    }
    var sum = vec3f(0.0);
    for (var j = 0u; j < count; j++) {
        var i = j;
        if (cl >= 0) { i = LL.idx[first + j]; }
        let li = LL.l[i];
        let d = li.pos_range.xyz - p;
        let d2 = dot(d, d);
        let range = li.pos_range.w;
        if (d2 > range * range) { continue; }
        let l = d / max(sqrt(d2), 1e-4);
        let x = d2 / (range * range);
        let win = 1.0 - x * x;
        var att = win * win / (d2 + 0.25);
        // (a headlamp's peak is some hundred times a street lamp's: a drop crosses the beam in a blink)
        // (small lamps, such as the brake lamps of a car out of the picture, hardly show: only street lamps light the rain)
        let tall = mix(0.4, 3.0, smoothstep(8.0, 16.0, range));
        att *= lamp_cone(li, -l) * select(mix(tall, 1.0, white), 0.35, li.color.w > -1.5 && li.dir_inner.w > 1.5);
        let on = max(dot(v, l), 0.0);
        let on2 = on * on;
        sum += li.color.rgb * (att * mix(0.6 + 8.0 * on2 * on2 * on2, 2.2, white));
    }
    return sum;
}

// The light a drop bends into the eye: it shows a small, wide, upside-down picture of what is behind it, most of it
// sky, so against a bright sky it hardly shows and against dark trees it is a pale streak.
fn drop_light(p: vec3f, v: vec3f) -> vec3f {
    let mean = sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL;
    let behind = sky_env_rough(normalize(v + vec3f(0.0, 0.7, 0.0)), 0.6) * G.sun_color.w;
    var c = 0.45 * mean + 0.55 * behind;
    c += NIGHT_SKY * (0.45 * G.style.y * G.space.y);
    c += vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 2.5);
    let mu = dot(v, G.sun_dir.xyz);
    let sun = G.sun_color.rgb * G.sun_dir.w;
    if (sun.g > 1e-3) {
        c += sun * ((0.10 + 1.6 * pow(max(mu, 0.0), 10.0)) * cloud_shadow_map_at(p));
    }
    return c + lamps(p, v, 0.0);
}

// The light a flake throws back: white, lit from all round.
fn flake_light(p: vec3f, v: vec3f) -> vec3f {
    var c = 0.5 * (sky_ambient(vec3f(0.0, 1.0, 0.0)) + sky_ambient(vec3f(-v.x, 0.0, -v.z)));
    c += NIGHT_SKY * (0.4 * G.style.y * G.space.y);
    c += vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 3.0);
    let sun = G.sun_color.rgb * G.sun_dir.w;
    if (sun.g > 1e-3) {
        c += sun * ((0.30 + 0.8 * pow(max(dot(v, G.sun_dir.xyz), 0.0), 6.0)) * cloud_shadow_map_at(p));
    }
    // (they stand in the light of the whole sky and of the white ground, so they are paler than the cloud behind them)
    return 1.75 * c + lamps(p, v, 1.0);
}

// The boxes: near, middle and far, taken in turn by the instance number so that any count fills all three.
fn box_of(i: u32) -> f32 {
    var sizes = array<f32, 4>(10.0, 30.0, 30.0, 90.0);
    return sizes[i & 3u];
}

// (flakes stay finer to the eye, so theirs are closer)
fn snow_box_of(i: u32) -> f32 {
    var sizes = array<f32, 4>(8.0, 16.0, 30.0, 60.0);
    return sizes[i & 3u];
}

// Where thing `i` of a box of `b` metres is, from the camera, `fallen` metres after the start: the box begins a little under the
// ground the camera stands over.
fn in_box(i: u32, b: f32, fallen: f32, shift: vec3f) -> vec3f {
    let h = vec3f(rand_u(i * 7u + 1u), rand_u(i * 7u + 2u), rand_u(i * 7u + 3u));
    let low = clamp(G.cam_pos.y - G.light3.x + 0.3, 1.0, 0.5 * b);
    let begin = vec3f(0.5 * b, low, 0.5 * b);
    let q = h * b + shift + R.off.xyz - vec3f(0.0, fallen, 0.0) + begin;
    return (q / b - floor(q / b)) * b - begin;
}

// ------------------------------------------------------------------ rain

@vertex
fn vs_rain(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let b = box_of(ii);
    // big drops fall faster (sixteenths of the fastest, so the wrapped fall fits every box)
    let h = rand_u(ii * 7u + 4u);
    let k = 11.0 + floor(h * 5.99);
    let p = in_box(ii, b, R.fall.x * k / 16.0, vec3f(0.0));
    let d = length(p);
    let edge = 1.0 - smoothstep(0.40 * b, 0.5 * b, length(p.xz));
    let c = P.view_proj * vec4f(p, 1.0);
    if (d < 0.35 || edge <= 0.0 || c.w < 0.2 || any(abs(c.xy) > vec2f(c.w * 1.1 + 0.3)) || roofed(p)) { return gone(); }
    if (rand_u(ii * 7u + 5u) > 0.25 + 0.75 * open_sky(p)) { return gone(); }
    // how far it runs past the eye while the shutter is open
    let vel = R.wind.xyz - vec3f(0.0, DROP_V * k / 16.0, 0.0) - R.cam_v.xyz;
    let speed = max(length(vel), 0.1);
    let axis = vel / speed;
    let len = min(speed / 60.0, 0.9) * (0.7 + 0.6 * rand_u(ii * 7u + 6u)) * (1.0 + d * 0.012);
    let v = p / d;
    var side = cross(axis, v);
    let sl = length(side);
    // (seen end on it is a dot)
    side = select(vec3f(1.0, 0.0, 0.0), side / sl, sl > 1e-3);
    let px = G.screen.w * c.w;
    // 1 to 3.4 mm across, never drawn finer than a pixel but fainter; near the eye far out of focus, a pale smear
    let size = 0.0010 + 0.0024 * h * h;
    let blur = 0.0065 * clamp(1.0 / d - 0.22, 0.0, 1.6);
    let soft = size + blur;
    let w = max(soft, px * 1.1);
    let q = quad(vi);
    let wide = 0.5 * w + 0.7 * px;
    var o: VOut;
    o.clip = P.view_proj * vec4f(p + side * (q.x * wide) + axis * ((q.y - 0.5) * (len + px)), 1.0);
    o.uv = vec2f(q.x * wide / (0.5 * w), q.y);
    // (few catch the light well, most are next to nothing, and with distance they melt into the veil)
    let h8 = rand_u(ii * 7u + 8u);
    let a = 0.42 * (0.18 + 0.82 * h8 * h8 * h8) / (1.0 + d * 0.07) * (size / soft) * pow(soft / w, 0.62) * edge * smoothstep(0.35, 0.8, d)
        / (1.0 + 0.35 * max(w / px - 1.5, 0.0));   // (no single drop close by draws the eye)
    o.col = vec4f(drop_light(p, v), a * exp(-G.fog.x * d));
    o.k = vec4f(rand_u(ii * 7u + 9u) * 6.28, len / max(size * 24.0, px * 14.0), 0.5 * w / px, blur / soft);
    return o;
}

@fragment
fn fs_rain(i: VOut) -> @location(0) vec4f {
    let x = abs(i.uv.x);
    let bell = max(1.0 - x * x, 0.0);
    let across = mix(clamp((1.0 - x) * i.k.z + 0.5, 0.0, 1.0) * (1.0 - 0.45 * min(x * x, 1.0)), 1.6 * bell * bell, i.k.w);
    let along = smoothstep(0.0, 0.25, i.uv.y) * smoothstep(1.0, 0.70, i.uv.y);
    // a big drop wobbles as it falls: the streak is a little uneven
    let bead = 0.95 + 0.12 * sin(i.uv.y * i.k.y * 6.28 + i.k.x);
    let a = i.col.a * across * along;
    return vec4f(i.col.rgb * (a * bead), a);
}

// ------------------------------------------------------------------ snow

@vertex
fn vs_snow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let b = snow_box_of(ii);
    let h = rand_u(ii * 7u + 4u);
    let k = 8.0 + floor(h * 8.99);
    // each flake rides its own small eddies
    let ph = vec3f(rand_u(ii * 7u + 10u), rand_u(ii * 7u + 11u), rand_u(ii * 7u + 12u)) * 6.2831853;
    let t = R.fall.z;
    let f1 = 2.0 + floor(5.0 * h);  // turns in the clock's 2 pi x 4 s
    let calm = 1.0 + 0.12 * length(R.wind.xyz);
    let amp = (0.10 + 0.16 * rand_u(ii * 7u + 13u)) * calm;
    let w1 = f1 * 0.25;
    let w2 = (f1 + 3.0) * 0.25;
    let sway = vec3f(sin(t * w1 + ph.x) + 0.5 * sin(t * w2 * 2.0 + ph.y), 0.35 * sin(t * w2 + ph.z), cos(t * w1 + ph.y) + 0.5 * sin(t * w1 * 2.0 + ph.z)) * amp;
    let p = in_box(ii, b, R.fall.y * k / 16.0, sway);
    let d = length(p);
    let edge = 1.0 - smoothstep(0.40 * b, 0.5 * b, length(p.xz));
    let c = P.view_proj * vec4f(p, 1.0);
    if (d < 0.25 || edge <= 0.0 || c.w < 0.15 || any(abs(c.xy) > vec2f(c.w * 1.1 + 0.1)) || roofed(p)) { return gone(); }
    if (rand_u(ii * 7u + 5u) > 0.35 + 0.65 * open_sky(p)) { return gone(); }
    let vs = vec3f(cos(t * w1 + ph.x) * w1, 0.0, -sin(t * w1 + ph.y) * w1) * amp;
    let vel = R.wind.xyz + vs - vec3f(0.0, FLAKE_V * k / 16.0, 0.0) - R.cam_v.xyz;
    let v = p / d;
    let across = vel - v * dot(vel, v);
    let speed = length(across);
    let axis = select(normalize(cross(v, vec3f(0.0, 0.01, 1.0))), across / max(speed, 1e-4), speed > 0.02);
    let side = normalize(cross(axis, v));
    let px = G.screen.w * c.w;
    // 4 to 18 mm: small clumps of crystals to big wet ones; the eye is focused past the nearest
    let r0 = 0.0020 + 0.0070 * h * h;
    let blur = 0.0080 * clamp(1.0 / d - 0.45, 0.0, 2.0);
    let r = max(r0 + blur, px * 0.75);
    let run = 0.5 * min(speed / 110.0, 0.35);
    let q = vec2f(quad(vi).x, quad(vi).y * 2.0 - 1.0);
    let ext = r + px * 0.5;
    var o: VOut;
    o.clip = P.view_proj * vec4f(p + side * (q.x * ext) + axis * (q.y * (ext + run)), 1.0);
    o.uv = vec2f(q.x * ext, q.y * (ext + run)) / r;
    // (smeared over its run and its blur, a flake covers less of what is behind it)
    let thin = r0 / r;
    let a = min(1.0, 1.25 * thin * thin * 1.6 / (1.6 + run / r)) * edge * smoothstep(0.25, 0.6, d);
    let turn = 0.88 + 0.16 * sin(t * (f1 + 6.0) * 0.5 + ph.z);
    o.col = vec4f(flake_light(p, v) * turn, a * exp(-G.fog.x * d * 0.5));
    o.k = vec4f(run / r, clamp(r0 / (r0 + blur), 0.0, 1.0) * smoothstep(1.5, 4.0, r / px), ph.x, r / px);
    return o;
}

@fragment
fn fs_snow(i: VOut) -> @location(0) vec4f {
    let q = vec2f(i.uv.x, sign(i.uv.y) * max(abs(i.uv.y) - i.k.x, 0.0));
    let an = atan2(i.uv.y, i.uv.x + 1e-5);
    // a clump has a ragged edge, seen only where it is in focus and a few pixels wide
    let rag = 1.0 - i.k.y * (0.20 + 0.16 * sin(an * 3.0 + i.k.z) + 0.14 * sin(an * 7.0 + i.k.z * 5.0));
    let l = length(q) / rag;
    let a = i.col.a * (1.0 - smoothstep(mix(0.15, 0.62, i.k.y), 1.0, l));
    if (a < 0.002) { discard; }
    return vec4f(i.col.rgb * a, a);
}

// ------------------------------------------------------------------ splashes

const CELL: f32 = 0.24;
const CELLS: u32 = 84u;     // a side (precip.rs)

// The place on last frame's picture straight over or under `p`: its height from the camera, or a number over 1e8.
fn surface_y(p: vec3f, dims: vec2f) -> f32 {
    let q = p + G.cam_delta.xyz;
    let c = G.prev_view_proj * vec4f(q, 1.0);
    if (c.w < 0.2) { return 1e9; }
    let uv = c.xy / c.w * vec2f(0.5, -0.5) + 0.5;
    if (any(uv <= vec2f(0.0)) || any(uv >= vec2f(1.0))) { return 1e9; }
    let d = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
    if (d > 40.0) { return 1e9; }
    return q.y * d / length(q) - G.cam_delta.y;
}

@vertex
fn vs_splash(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    if (R.wind.w < 0.5) { return gone(); }
    // a square of cells of the world round the camera; in each, one drop after another lands
    let cam = R.cam.xy;
    let half = f32(CELLS) * 0.5;
    let base = floor(cam / CELL);
    let g = vec2f(f32(ii % CELLS), f32(ii / CELLS)) - half;
    // (wrapped with the offsets, 1440 m)
    let id = vec2i(base + g);
    let seed = u32((id.x % 6000 + 6000) % 6000) * 6007u + u32((id.y % 6000 + 6000) % 6000);
    let h0 = rand_u(seed);
    let beat = R.fall.z * 3.183098 + h0;   // 80 in the clock's 8 pi seconds: one every 0.31 s
    let n = floor(beat);
    let f = beat - n;
    let s2 = seed * 31u + u32(n) % 80u;
    let h1 = rand_u(s2 + 1u);
    if (h1 > R.off.w) { return gone(); }
    let place = (base + g + vec2f(rand_u(s2 + 2u), rand_u(s2 + 3u))) * CELL - cam;
    let far = length(place);
    if (far > CELL * half) { return gone(); }
    let dims = vec2f(textureDimensions(fb_depth));
    var p = vec3f(place.x, G.light3.x - G.cam_pos.y, place.y);
    for (var k = 0; k < 4; k++) {
        let y = surface_y(p, dims);
        if (y > 1e8) { return gone(); }
        p.y = y;
    }
    // settled, and on something fairly level: the ground, a roof, a bonnet, not a wall or a tuft of grass
    let y0 = surface_y(p, dims);
    let y1 = surface_y(p + vec3f(0.07, 0.0, 0.0), dims);
    let y2 = surface_y(p + vec3f(0.0, 0.0, 0.07), dims);
    if (abs(y0 - p.y) > 0.02 || abs(y1 - p.y) > 0.05 || abs(y2 - p.y) > 0.05) { return gone(); }
    let d = length(p);
    if (d < 0.5 || roofed(p) || open_sky(p + vec3f(0.0, 0.5, 0.0)) < h1) { return gone(); }
    let v = p / d;
    let up = normalize(vec3f(0.0, 1.0, 0.0) - v * (v.y * 0.6));
    let right = normalize(cross(v, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-4, 0.0, 0.0));
    let h2 = rand_u(s2 + 4u);
    // (most are a few millimetres of spatter; one in many throws up a real crown)
    let size = 0.010 + 0.028 * h2 * h2 * h2;
    let q = vec2f(quad(vi).x * 1.2, quad(vi).y * 1.7 - 0.1);
    var o: VOut;
    let w = p * (1.0 - min(0.04 / d, 0.2)) + (right * q.x + up * q.y) * size;
    o.clip = P.view_proj * vec4f(w, 1.0);
    o.uv = q;
    let px = G.screen.w * d / size;
    let fade = (1.0 - smoothstep(0.55, 1.0, far / (CELL * half))) * exp(-G.fog.x * d);
    let h6 = rand_u(s2 + 6u);
    o.col = vec4f(drop_light(p, v) * 0.85, (0.07 + 0.30 * h6 * h6 * h6) * fade);
    o.k = vec4f(f, rand_u(s2 + 5u) * 6.28, px, clamp(-v.y, 0.0, 1.0));
    return o;
}

@fragment
fn fs_splash(i: VOut) -> @location(0) vec4f {
    let f = i.k.x;
    let px = i.k.z;
    var a = 0.0;
    // the crown: a ring that opens, seen from as steep as the eye looks down, and thin jets that lean out of it
    let tilt = i.k.w;
    let open = 0.12 + 0.50 * sqrt(f);
    let grow = 1.0 - smoothstep(0.22, 0.50, f);
    let e = length(vec2f(i.uv.x, i.uv.y / max(tilt, 0.12))) - open;
    let thick = 0.05 + 0.9 * px;
    a += 0.35 * exp(-e * e / (thick * thick)) * (1.0 - smoothstep(0.2, 0.7, f)) * min(0.05 / thick * 2.0, 1.0);
    if (grow > 0.0) {
        let wide = 0.035 + 0.6 * px;
        let slim = min(0.035 / wide * 1.6, 1.0);
        for (var k = 0; k < 7; k++) {
            let g = i.k.y + f32(k) * 0.8976 + 0.5 * sin(i.k.y * 7.0 + f32(k) * 2.3);
            let u = fract(sin(g * 47.3) * 2375.21);
            let foot = vec2f(cos(g), sin(g) * tilt) * open;
            // (never a whole crown: some jets are missing, the rest lean the way the drop came)
            if (fract(u * 7.31 + i.k.y) < 0.4) { continue; }
            let jet = vec2f(cos(g) * 0.35 + 0.3 * sin(i.k.y * 3.0), 0.15 + 0.95 * u * u) * sin(min(f * 3.0 + 0.15, 1.0) * PI * 0.6);
            let w = i.uv - foot;
            let h = clamp(dot(w, jet) / max(dot(jet, jet), 1e-4), 0.0, 1.0);
            let off = length(w - jet * h) / (wide * (1.0 - 0.5 * h));
            a += 0.48 * slim * grow * exp(-off * off) * (1.0 - 0.7 * h);
        }
    }
    // and the droplets it throws
    let r = max(0.032, 0.70 * px);
    let thin = min(0.032 / r, 1.0);
    let fly = thin * smoothstep(0.03, 0.12, f);
    for (var k = 0; k < 6; k++) {
        let g = i.k.y + f32(k) * 2.399963;
        let u = fract(sin(g * 91.7) * 4375.85);
        let c = vec2f(cos(g) * (0.45 + 0.7 * u) * f + 0.12 * cos(g), (2.6 + 2.0 * u) * f - 4.2 * f * f);
        if (c.y < -0.05) { continue; }
        let q = (i.uv - c) / vec2f(r, r * 1.35);
        a += fly * (0.4 + 0.6 * u) * exp(-dot(q, q) * 1.6);
    }
    a = min(a, 1.0) * i.col.a * (1.0 - smoothstep(0.75, 1.0, f));
    if (a < 0.004) { discard; }
    return vec4f(i.col.rgb * a, a);
}

// ------------------------------------------------------------------ far curtains

// Past the boxes single drops are too fine to see and only their sheets show, drifting with the gusts: three tubes round the
// camera, each cut off by whatever stands in front of it.
struct VeilOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) @interpolate(flat) r: vec2f,   // radius, number
};
const VEIL_SIDES: u32 = 48u;    // (precip.rs)

@vertex
fn vs_veil(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VeilOut {
    let r = 40.0 * exp2(f32(ii));
    let q = quad(vi % 6u);
    let a = (f32(vi / 6u) + q.x * 0.5 + 0.5) * (6.2831853 / f32(VEIL_SIDES));
    var o: VeilOut;
    let y = mix(-0.6, 1.3, q.y) * r;
    o.rel = vec3f(cos(a) * r, y, sin(a) * r);
    o.clip = P.view_proj * vec4f(o.rel, 1.0);
    o.r = vec2f(r, f32(ii));
    return o;
}

@fragment
fn fs_veil(i: VeilOut) -> @location(0) vec4f {
    if (roofed(i.rel)) { discard; }
    let r = i.r.x;
    let n = i.r.y;
    let snow = R.fall.w;
    let rain = R.off.w;
    let around = atan2(i.rel.z, i.rel.x) * r;
    let y = i.rel.y - R.off.y;
    // sheets: broad gusts that travel round with the wind and lean as they fall
    let t = R.fall.z;
    let gust = vnoise_d((i.rel.xz + vec2f(0.45, -0.3) * i.rel.y) / (r * 0.38) + n * 7.3 + vec2f(cos(t * 0.25), sin(t * 0.25)) * 1.4, 911u).x;
    let sheet = smoothstep(-0.45, 0.55, gust);
    let ends = smoothstep(-0.6, -0.3, i.rel.y / r) * smoothstep(1.3, 0.4, i.rel.y / r);
    let v = normalize(i.rel);
    var a = 0.0;
    var col = sky_env_rough(normalize(vec3f(v.x, max(v.y, 0.0) + 0.25, v.z)), 0.6) * G.sun_color.w + NIGHT_SKY * (0.28 * G.style.y * G.space.y) + vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 2.0);
    let px = G.screen.w * r;
    let ring = 6.2831853 * r;
    if (rain > 0.0) {
        // threads of rain, two sizes
        var th = 0.0;
        for (var k = 0; k < 2; k++) {
            let cols = floor(ring / max(0.22 + 0.25 * f32(k), px * 4.0));   // (a whole number round, so there is no seam)
            let cw = ring / cols;
            let speed = 13.0 + f32(k) * 2.0;
            let lean = length(R.wind.xz) / DROP_V * dot(normalize(R.wind.xz + vec2f(1e-4)), vec2f(-i.rel.z, i.rel.x) / r);
            let ux = (around + i.rel.y * lean) / cw + f32(k) * 13.0;
            let ci = i32(floor(ux - cols * floor(ux / cols)));
            let h = hashf(ci, i32(n) * 5 + k, 77u);
            let vy = (y + R.fall.x * speed / 16.0) / 2.5 + h * 9.0;
            let h2 = hashf(ci, i32(floor(vy)), 78u + u32(k));
            let fx = (fract(ux) - 0.25 - 0.5 * h2) * cw / max(px, 0.012);
            let fy = fract(vy);
            th += exp(-fx * fx) * step(h2, 0.5) * (0.3 + 1.0 * hashf(ci, i32(n) + 11, 79u)) * smoothstep(0.0, 0.35, fy) * smoothstep(1.0, 0.5, fy);
        }
        // (looking up, the drops close by hide what is far)
        let low = smoothstep(0.75, 0.15, i.rel.y / r);
        a = rain * (0.13 * th * low * (0.25 + 0.75 * sheet) + 0.10 * sheet);
    }
    if (snow > 0.0) {
        var th = 0.0;
        for (var k = 0; k < 2; k++) {
            let cols = floor(ring / max(0.45 + 0.35 * f32(k), px * 5.0));
            let cw = ring / cols;
            let side = R.off.x * (-i.rel.z / r) + R.off.z * (i.rel.x / r);
            let q = vec2f(around - side, y + R.fall.y * (12.0 + f32(k)) / 16.0) / cw + f32(k) * 5.0;
            let id = vec2i(floor(vec2f(q.x - cols * floor(q.x / cols), q.y)));
            let h = hashf(id.x, id.y, 81u + u32(k) + u32(n) * 7u);
            let h2 = hashf(id.x, id.y, 91u + u32(k));
            let e = (fract(q) - 0.12 - 0.76 * vec2f(h, hashf(id.x, id.y, 97u))) * cw / max(px * 0.8, 0.02);
            th += exp(-dot(e, e)) * step(h2, 0.45);
        }
        let low = smoothstep(0.55, 0.1, i.rel.y / r);
        let thick = snow * snow;    // (a blizzard hides the end of the street)
        a = snow * (0.26 * th * low * (0.3 + 0.7 * sheet) + 0.02 + 0.12 * thick + (0.05 + 0.34 * thick) * sheet);
        col *= 1.3;
    }
    a = clamp(a * ends, 0.0, 0.8);
    return vec4f(col * a, a);
}
