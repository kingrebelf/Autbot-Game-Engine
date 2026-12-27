// The sky: a clear atmosphere with every order of scattering, baked into a small lat-long table each frame (bake),
// the same sky with its clouds for reflections (bake_env), the light it sheds (bake_irr), and the sky dome (fs).
// The two tables of the air are worked out once by src/skyatmo.rs, which holds the twins of these constants.

@group(1) @binding(0) var lut_out: texture_storage_2d<rgba16float, write>;
@group(1) @binding(1) var air_trans: texture_2d<f32>;  // sunlight left at a height for a sun angle (trans_uv)
@group(1) @binding(2) var air_multi: texture_2d<f32>;  // light scattered twice and more: sun cosine, height
@group(1) @binding(3) var env_in: texture_2d<f32>;     // bake_irr: the sky with its clouds

const R_GROUND: f32 = 6360000.0;
const R_ATMO: f32 = 6460000.0;
const BETA_R: vec3f = vec3f(5.802e-6, 13.558e-6, 33.1e-6);
// the haze of a fair day: what it scatters and what it takes out
const BETA_MS: f32 = 1.6e-5;
const BETA_ME: f32 = 1.8e-5;
const H_R: f32 = 8000.0;
const H_M: f32 = 1200.0;
// Ozone absorbs orange and green light high up: it keeps the sky overhead blue when the sun is low.
const BETA_O: vec3f = vec3f(0.650e-6, 1.881e-6, 0.085e-6);
// how much brighter twilight is held per degree the sun is down (e-folds), and the moonlit sky against the moonlit land
const TWILIGHT: f32 = 0.55;
const MOON_SKY: f32 = 0.60;
const ENV_SLICES: u32 = 16u;
fn ozone(h: f32) -> f32 { return max(1.0 - abs(h - 25000.0) / 15000.0, 0.0); }

fn ray_sphere(o: vec3f, d: vec3f, r: f32) -> vec2f {
    let b = dot(o, d);
    let c = (length(o) - r) * (length(o) + r);
    let disc = b * b - c;
    if (disc < 0.0) { return vec2f(-1.0, -1.0); }
    let s = sqrt(disc);
    return vec2f(-b - s, -b + s);
}

// (skyatmo.rs trans_texel, the other way round)
fn trans_uv(h: f32, mu: f32) -> vec2f {
    let r = R_GROUND + h;
    let hh = sqrt((R_ATMO - R_GROUND) * (R_ATMO + R_GROUND));
    let rho = sqrt(max(h * (r + R_GROUND), 0.0));
    let d = max(-r * mu + sqrt(max(r * r * (mu * mu - 1.0) + R_ATMO * R_ATMO, 0.0)), 0.0);
    let dmin = R_ATMO - r;
    let x = (d - dmin) / (rho + hh - dmin);
    let dims = vec2f(textureDimensions(air_trans));
    return (clamp(vec2f(x, rho / hh), vec2f(0.0), vec2f(1.0)) * (dims - 1.0) + 0.5) / dims;
}

// Light from the clear sky along `dir` for a sun or moon of strength `lum` (irradiance / PI, as everywhere).
fn scatter(dir: vec3f, sun: vec3f, lum: f32) -> vec3f {
    // the table is baked for the lower atmosphere; the sky pass fades it out towards space
    let o = vec3f(0.0, R_GROUND + 300.0 + clamp(G.space.x, 0.0, 9000.0), 0.0);
    var t_end = ray_sphere(o, dir, R_ATMO).y;
    let tg = ray_sphere(o, dir, R_GROUND);
    if (tg.x > 0.0) { t_end = tg.x; }
    let mu = dot(dir, sun);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.80;
    let phase_m = 3.0 / (8.0 * PI) * ((1.0 - g * g) * (1.0 + mu * mu)) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    let steps = 32u;
    var trans = vec3f(1.0);
    var sum = vec3f(0.0);
    var t0 = 0.0;
    let mdims = vec2f(textureDimensions(air_multi));
    for (var i = 0u; i < steps; i++) {
        // (short steps near the eye, where the air is thickest along a low ray)
        let f = f32(i + 1u) / f32(steps);
        let t1 = t_end * f * f;
        let ds = t1 - t0;
        let p = o + dir * (0.5 * (t0 + t1));
        t0 = t1;
        let r = length(p);
        let h = max(r - R_GROUND, 0.0);
        let dr = BETA_R * exp(-h / H_R);
        let dm = exp(-h / H_M);
        let sm = BETA_MS * dm;
        let ext = dr + vec3f(BETA_ME * dm) + BETA_O * ozone(h);
        let mus = dot(p, sun) / r;
        // the planet's own shadow (eased over the sun's disc)
        let hor = -sqrt(max(1.0 - (R_GROUND / r) * (R_GROUND / r), 0.0));
        let lit = smoothstep(-0.0047, 0.0047, mus - hor);
        let ts = textureSampleLevel(air_trans, lin_sampler, trans_uv(h, max(mus, hor)), 0.0).rgb * lit;
        let muv = (clamp(vec2f(mus * 0.5 + 0.5, h / (R_ATMO - R_GROUND)), vec2f(0.0), vec2f(1.0)) * (mdims - 1.0) + 0.5) / mdims;
        let ms = textureSampleLevel(air_multi, lin_sampler, muv, 0.0).rgb;
        let src = ts * (dr * phase_r + vec3f(sm * phase_m)) + ms * (dr + vec3f(sm));
        let st = exp(-ext * ds);
        sum += trans * src * (1.0 - st) / ext;
        trans *= st;
    }
    return sum * (PI * lum);
}

// Three wavelengths stand for the spectrum, and a screen's colours each cover a band of it (skyatmo.rs
// screen_colour): without this dusk turns violet and the last sun a pure red.
fn screen_colour(t: vec3f) -> vec3f {
    return vec3f(t.x * 0.96 + t.y * 0.04, t.x * 0.17 + t.y * 0.83, t.x * 0.05 + t.y * 0.17 + t.z * 0.78);
}

// The direction of a texel of the look-up (common.wgsl dir_to_lut_uv the other way round).
fn lut_dir(uv: vec2f) -> vec3f {
    let phi = (uv.x - 0.5) * 2.0 * PI;
    var theta: f32;
    if (uv.y < 0.98) {
        let t = 1.0 - uv.y / 0.98;
        theta = t * t * PI * 0.5;
    } else {
        theta = -(uv.y - 0.98) / 0.02 * 0.2;
    }
    return vec3f(cos(theta) * cos(phi), sin(theta), cos(theta) * sin(phi));
}

@compute @workgroup_size(8, 8)
fn bake(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let dir = lut_dir((vec2f(gid.xy) + 0.5) / vec2f(dims));
    // the real sun, also when it is under the horizon: that is what makes twilight
    // From space the look-up lights the whole visible half of the planet, not the camera's spot:
    // there it holds a plain daytime sky, and each surface dims it by its own sun height (sky_day).
    let st = G.sun_true.xyz;
    let sb = normalize(mix(st, normalize(vec3f(st.x, 0.75, st.z)), G.space.w));
    let dh = normalize(vec3f(dir.x, max(dir.y, 0.003), dir.z));
    var c = scatter(dh, sb, G.sun_true.w);
    // Twilight fades by a factor of a million between sunset and full night, and the eye follows it down. The moon
    // here is far brighter against the sun than the real one, so the dusk is held up to stay above it for as long as
    // it does outdoors: deep blue overhead, the glow low where the sun went.
    let down = degrees(asin(clamp(-sb.y, 0.0, 1.0)));
    c *= exp(min(down, 14.0) * TWILIGHT);
    // the moon lights the air as the sun does
    if (dot(G.sun_dir.xyz, st) < 0.9 && G.space.w < 1.0) {
        c += scatter(dh, G.sun_dir.xyz, G.sun_dir.w * MOON_SKY) * (1.0 - G.space.w);
    }
    c = screen_colour(c);
    // Along the horizon of the real Earth one looks through so much air that every colour is scattered to the full and
    // the day sky pales to white. The air over a small planet curves away eight times sooner: what its horizon lacks is
    // made up here.
    let small = (1.0 - smoothstep(1.0e6, 5.0e6, G.planet.w)) * (1.0 - G.space.w);
    let pale = 0.80 * exp(-max(dir.y, 0.0) * 6.0) * small * smoothstep(0.10, 0.45, st.y);
    c = mix(c, dot(c, vec3f(0.2126, 0.7152, 0.0722)) * vec3f(2.30, 2.52, 2.80), pale);
    // overcast: the air under the clouds gets its light through them, grey and dimmer
    // (a fog is bright: it lies thin under the open sky, and the sun gets into it)
    let foggy = smoothstep(0.0015, 0.006, G.fog.x) * mix(0.45, 1.0, smoothstep(0.10, 0.40, G.sun_true.y));
    let oc = max(smoothstep(0.55, 0.95, G.style.z), foggy) * (1.0 - G.space.w);
    let bright = foggy * (1.0 - clamp(G.style.w * 4.0, 0.0, 1.0));
    c = mix(c, vec3f(dot(c, vec3f(0.2126, 0.7152, 0.0722))) * mix(vec3f(0.60, 0.62, 0.66), vec3f(0.88, 0.89, 0.91), bright), oc);
    c *= G.space.y; // airless bodies have a black sky
    // moon/night floor
    c += vec3f(0.0015, 0.002, 0.004) * max(G.space.y, 0.15);
    // a town's lamps light the haze over it: a dull orange grey, strongest low down
    c += vec3f(0.0620, 0.0425, 0.0290) * (night_seen() * G.swell2.z * G.style.y * (0.22 + 0.78 * exp(-max(dir.y, 0.0) * 5.0)));
    textureStore(lut_out, gid.xy, vec4f(c, 1.0));
}

// The sky with its clouds, a share of the rows a frame (what mirrors see; the sun's disc is not in it).
@compute @workgroup_size(8, 8)
fn bake_env(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    let px = vec2u(gid.x, gid.y * ENV_SLICES + u32(G.cam_delta.w) % ENV_SLICES);
    if (px.x >= dims.x || px.y >= dims.y) { return; }
    let dir = lut_dir((vec2f(px) + 0.5) / vec2f(dims));
    let d = normalize(vec3f(dir.x, max(dir.y, 0.003), dir.z));
    var c = sky_radiance(d);
    let cl = cloud_march(align_from_y(d, local_up(vec3f(0.0))), 1.0e9, 0.5);
    c = c * cl.a + cl.rgb;
    textureStore(lut_out, px, vec4f(c, 1.0));
}

// The clouds alone (what they add to the clear sky, or take from it) at half the size, then at a quarter and an eighth:
// a rough mirror such as the sea shows a cloud as a soft patch, while the clear sky behind it stays as fine as it is.
fn env_quarter(gid: vec2u) -> vec3f {
    let p = vec2i(gid) * 2;
    return 0.25 * (textureLoad(env_in, p, 0).rgb + textureLoad(env_in, p + vec2i(1, 0), 0).rgb
        + textureLoad(env_in, p + vec2i(0, 1), 0).rgb + textureLoad(env_in, p + vec2i(1, 1), 0).rgb);
}

@compute @workgroup_size(8, 8)
fn bake_env_clouds(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    if (any(gid.xy >= dims)) { return; }
    let dir = lut_dir((vec2f(gid.xy) + 0.5) / vec2f(dims));
    let d = normalize(vec3f(dir.x, max(dir.y, 0.003), dir.z));
    textureStore(lut_out, gid.xy, vec4f(env_quarter(gid.xy) - sky_radiance(d), 1.0));
}

@compute @workgroup_size(8, 8)
fn bake_env_blur(@builtin(global_invocation_id) gid: vec3u) {
    if (any(gid.xy >= textureDimensions(lut_out))) { return; }
    textureStore(lut_out, gid.xy, vec4f(env_quarter(gid.xy), 1.0));
}

// The light all of the sky sheds on a surface facing each way, over PI (so a white one in shade shows this value),
// with the sunlit ground filling the lower half.
@compute @workgroup_size(8, 8)
fn bake_irr(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let uv = (vec2f(gid.xy) + 0.5) / vec2f(dims);
    let th = uv.y * PI;
    let ph = (uv.x - 0.5) * 2.0 * PI;
    let n = vec3f(sin(th) * cos(ph), cos(th), sin(th) * sin(ph));
    const NP: i32 = 20;
    const NT: i32 = 8;
    var sum = vec3f(0.0);
    var up = vec3f(0.0);
    var below = 0.0;
    for (var j = 0; j < NT; j++) {
        // even steps in height are even steps of solid angle
        let y = (f32(j) + 0.5) / f32(NT);
        let s = sqrt(1.0 - y * y);
        for (var i = 0; i < NP; i++) {
            let a = (f32(i) + 0.5 * f32(j & 1)) / f32(NP) * 2.0 * PI;
            let d = vec3f(s * cos(a), y, s * sin(a));
            let l = textureSampleLevel(env_in, lin_sampler, dir_to_lut_uv(d), 0.0).rgb;
            sum += l * max(dot(d, n), 0.0);
            up += l * y;
            below += max(dot(vec3f(d.x, -d.y, d.z), n), 0.0);
        }
    }
    // (2 PI of solid angle over the samples, over PI)
    let k = 2.0 / f32(NP * NT);
    let ground = vec3f(0.12, 0.11, 0.08) * (up * k + G.sun_color.rgb * (G.sun_dir.w * max(G.sun_dir.y, 0.0)));
    textureStore(lut_out, gid.xy, vec4f(sum * k + ground * (below * k), 1.0));
}

// ---------------------------------------------------------------- the marched clouds at half size
// (src/sky_clouds.rs) One ray per 2x2 block of pixels, through another corner of the block each frame. Blocks hidden
// behind last frame's depth are not marched and hold alpha -1: a sky pixel beside one marches its own ray.

struct HalfHiz {
    prev_view_proj: mat4x4f,  // last frame's view-projection, relative to last frame's camera
    delta: vec4f,             // w 1 = the pyramid is usable
    size: vec4f,              // base width, height, mip count, near plane
    proj: vec4f,
};
@group(2) @binding(0) var half_hiz: texture_2d<f32>;
@group(2) @binding(1) var<uniform> HH: HalfHiz;
@group(2) @binding(2) var half_clouds: texture_2d<f32>;

// The pixel of its 2x2 block (0 or 1 each way) whose ray a half-size pixel marches this frame.
fn half_corner() -> vec2f {
    let f = u32(G.cam_delta.w) % 4u;
    return vec2f(f32((f ^ (f >> 1u)) & 1u), f32(f & 1u));
}

// Whether what lies at infinity along `dir` was well inside something solid last frame.
fn sky_hidden(dir: vec3f) -> bool {
    if (HH.delta.w < 0.5) { return false; }
    let c = HH.prev_view_proj * vec4f(dir, 0.0);
    if (c.w <= 1e-4) { return false; }
    let uv = c.xy / c.w * vec2f(0.5, -0.5) + 0.5;
    if (any(uv <= vec2f(0.0)) || any(uv >= vec2f(1.0))) { return false; }
    // (the depth is 0 where there is only sky, and the pyramid keeps the farthest of each block)
    let hi = vec2i(HH.size.xy) - 1;
    let p = vec2i(uv * HH.size.xy);
    var d = textureLoad(half_hiz, p, 0).x;
    d = min(d, textureLoad(half_hiz, clamp(p + vec2i(-1, -1), vec2i(0), hi), 0).x);
    d = min(d, textureLoad(half_hiz, clamp(p + vec2i(1, -1), vec2i(0), hi), 0).x);
    d = min(d, textureLoad(half_hiz, clamp(p + vec2i(-1, 1), vec2i(0), hi), 0).x);
    d = min(d, textureLoad(half_hiz, clamp(p + vec2i(1, 1), vec2i(0), hi), 0).x);
    return d > 0.0;
}

@compute @workgroup_size(8, 8)
fn clouds_half(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let px = vec2f(gid.xy) * 2.0 + half_corner() + 0.5;
    let ndc = px / G.screen.xy * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0);
    let wp = G.inv_view_proj * vec4f(ndc, 1e-6, 1.0);
    let dir = normalize(wp.xyz / wp.w);
    if (sky_hidden(dir)) {
        textureStore(lut_out, gid.xy, vec4f(0.0, 0.0, 0.0, -1.0));
        return;
    }
    let cq = vec2f(gid.xy) + 0.5 + 5.588238 * (G.cam_delta.w % 64.0);
    let jit = fract(52.9829189 * fract(0.06711056 * cq.x + 0.00583715 * cq.y));
    textureStore(lut_out, gid.xy, cloud_march_near(dir, 1.0e9, jit));
}

// The marched clouds at the pixel `frag` (its centre), from the rays round it; alpha -1 where one of the nearest four
// is missing.
fn clouds_from_half(frag: vec2f) -> vec4f {
    let hi = vec2i(textureDimensions(half_clouds)) - 1;
    let h = (frag - 0.5 - half_corner()) * 0.5;
    let b = vec2i(floor(h));
    let w = h - floor(h);
    let c00 = textureLoad(half_clouds, clamp(b, vec2i(0), hi), 0);
    let c10 = textureLoad(half_clouds, clamp(b + vec2i(1, 0), vec2i(0), hi), 0);
    let c01 = textureLoad(half_clouds, clamp(b + vec2i(0, 1), vec2i(0), hi), 0);
    let c11 = textureLoad(half_clouds, clamp(b + vec2i(1, 1), vec2i(0), hi), 0);
    if (min(min(c00.a, c10.a), min(c01.a, c11.a)) < 0.0) { return vec4f(0.0, 0.0, 0.0, -1.0); }
    // A ray that grazes the edge of a cloud meets it or misses it by where its steps happen to fall: alone, that
    // shows as speckle the temporal filter cannot settle. Those places are spread evenly over any 3x3 rays, so a
    // small tent (1 2 1 each way) over the four between them gives the edge its true, soft cover.
    let kx = vec4f(1.0 - w.x, 2.0 - w.x, 1.0 + w.x, w.x);
    let ky = vec4f(1.0 - w.y, 2.0 - w.y, 1.0 + w.y, w.y);
    var sum = vec4f(0.0);
    var weight = 0.0;
    for (var j = 0; j < 4; j++) {
        for (var i = 0; i < 4; i++) {
            let c = textureLoad(half_clouds, clamp(b + vec2i(i - 1, j - 1), vec2i(0), hi), 0);
            let k = select(0.0, kx[i] * ky[j], c.a >= 0.0);   // (a ray left out counts for nothing)
            sum += c * k;
            weight += k;
        }
    }
    return sum / weight;
}

// ---------------------------------------------------------------- sky dome

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) ndc: vec2f,
    // the four nearest bird flocks, worked out once per frame here instead of once per sky pixel (see bird_flock)
    @location(1) @interpolate(flat) fa0: vec4f,
    @location(2) @interpolate(flat) fb0: vec4f,
    @location(3) @interpolate(flat) fa1: vec4f,
    @location(4) @interpolate(flat) fb1: vec4f,
    @location(5) @interpolate(flat) fa2: vec4f,
    @location(6) @interpolate(flat) fb2: vec4f,
    @location(7) @interpolate(flat) fa3: vec4f,
    @location(8) @interpolate(flat) fb3: vec4f,
};
struct Flock { a: vec4f, b: vec4f }; // a: lead bird from the eye (m), phase; b: kind (0 none, 1 skein, 2 raptor), turn sense, two random numbers

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> VOut {
    let uv = vec2f(f32((vid << 1u) & 2u), f32(vid & 2u));
    let p = uv * 2.0 - 1.0;
    var o: VOut;
    o.clip = vec4f(p, 0.0, 1.0);
    o.ndc = p;
    let f0 = bird_flock(0, 0);
    let f1 = bird_flock(1, 0);
    let f2 = bird_flock(0, 1);
    let f3 = bird_flock(1, 1);
    o.fa0 = f0.a; o.fb0 = f0.b; o.fa1 = f1.a; o.fb1 = f1.b;
    o.fa2 = f2.a; o.fb2 = f2.b; o.fa3 = f3.a; o.fb3 = f3.b;
    return o;
}

// ---------------------------------------------------------------- birds
// Life in the sky: skeins of birds crossing in a V and single raptors circling on still wings,
// drawn as dark shapes against the sky. They live in 450 m cells of the world around the camera,
// so they stay where they are when the camera moves. Returns how much of the pixel a bird covers.

fn bird_hash(c: vec2f, k: f32) -> f32 {
    return fract(sin(dot(c, vec2f(127.1, 311.7)) + k * 74.7) * 43758.5453);
}

// A jagged line: straight runs between random points, the way a lightning channel kinks.
fn jag(x: f32, seed: f32) -> f32 {
    // (whole-number hashes: a sine is not the same number on both sides of a kink on every GPU, and the channel tore)
    let i = floor(x);
    let k = i32(i);
    let a = jag_hash(k, seed);
    let b = jag_hash(k + 1, seed);
    return mix(a, b, x - i) - 0.5;
}
fn jag_hash(i: i32, seed: f32) -> f32 {
    var h = bitcast<u32>(i) * 0x9E3779B1u ^ (u32(i32(round(seed * 64.0))) * 0x85EBCA77u);
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    h = (h ^ (h >> 12u)) * 0x297A2D39u;
    return f32((h ^ (h >> 15u)) >> 8u) / 16777216.0;
}

// ---------------------------------------------------------------- lightning
// A stroke stands in the world: at its own distance, from the base of the cloud to the ground (engine.rs `strike`).
// It is drawn on an upright sheet facing the eye, in metres: x across, y above the ground.

// Sideways wander of a channel at `y`: kinks of every size from a few hundred metres down to a few.
fn bolt_wander(y: f32, seed: f32, big: f32) -> f32 {
    return big * jag(y / 430.0, seed) + 0.40 * big * jag(y / 140.0, seed + 3.1) + 0.15 * big * jag(y / 47.0, seed + 7.7) + 0.055 * big * jag(y / 15.0, seed + 11.3);
}

fn bolt_hash(k: f32, seed: f32) -> f32 { return fract(sin(k * 91.7 + seed * 7.13) * 43758.5453); }

// The trunk, over its foot.
fn bolt_trunk(y: f32, seed: f32) -> f32 { return bolt_wander(y, seed, 230.0) - bolt_wander(0.0, seed, 230.0); }

// Light of a thin channel `d` metres away, seen with pixels `pix` metres wide: the hot core and the glow the eye
// and the damp air spread round it.
fn bolt_line(d: f32, w: f32, pix: f32) -> f32 {
    let r = max(w, 0.65 * pix);
    let q = d / r;
    return exp(-q * q) * min(w / r * 1.8, 1.0) + 0.030 * w / (d + 2.0 * r) * exp(-d / 160.0);
}

// All of a stroke at the place (x, y) of its sheet, `base` metres high. `first` 0..1: the first stroke, whose
// leader still lights its branches (those after it run down the trunk alone).
fn bolt(x: f32, y: f32, base: f32, seed: f32, first: f32, pix: f32) -> f32 {
    if (y < -60.0 || y > base * 1.05 || abs(x) > base * 0.95) { return 0.0; }
    let e = max(1.5, 0.7 * pix);
    let c0 = bolt_trunk(y, seed);
    let sl = (bolt_trunk(y + e, seed) - c0) / e;
    var out = bolt_line(abs(x - c0) / sqrt(1.0 + sl * sl), 1.7, pix) * 1.0;
    if (first <= 0.01) { return out; }
    // branches leave the trunk downwards and outwards, thinner and dimmer the farther they get, and fork again
    for (var k = 0; k < 11; k++) {
        let fk = f32(k);
        let h1 = bolt_hash(fk + 1.0, seed);
        let h2 = bolt_hash(fk + 21.0, seed);
        let h3 = bolt_hash(fk + 41.0, seed);
        let y0 = base * (0.16 + 0.80 * (fk + h1) / 11.0);
        let long = base * (0.07 + 0.42 * h2 * h2) * min(y0 / base + 0.25, 1.0);
        let down = y0 - y;
        if (down < -4.0 || down > long + 4.0) { continue; }
        let side = select(-1.0, 1.0, bolt_hash(fk + 61.0, seed) > 0.5);
        let lean = side * (0.30 + 0.80 * h3);
        let sd = seed + 17.0 + fk * 5.3;
        let x0 = bolt_trunk(y0, seed);
        let cx = x0 + lean * down * (1.0 - 0.25 * down / long) + (bolt_wander(y, sd, 120.0) - bolt_wander(y0, sd, 120.0));
        let cx1 = x0 + lean * (down - e) * (1.0 - 0.25 * (down - e) / long) + (bolt_wander(y + e, sd, 120.0) - bolt_wander(y0, sd, 120.0));
        let s1 = (cx1 - cx) / e;
        let u = clamp(down / long, 0.0, 1.0);
        let dim = first * (0.16 + 0.34 * h2) * pow(1.0 - u, 0.8) * smoothstep(-4.0, 4.0, down);
        out += dim * bolt_line(abs(x - cx) / sqrt(1.0 + s1 * s1), 1.0, pix);
        for (var j = 0; j < 2; j++) {
            let fj = fk * 2.0 + f32(j) + 100.0;
            let d1 = long * (0.15 + 0.6 * bolt_hash(fj, seed));
            let l2 = long * (0.18 + 0.35 * bolt_hash(fj + 50.0, seed));
            let dn = down - d1;
            if (dn < -3.0 || dn > l2) { continue; }
            let yb = y0 - d1;
            let xb = x0 + lean * d1 * (1.0 - 0.25 * d1 / long) + (bolt_wander(yb, sd, 120.0) - bolt_wander(y0, sd, 120.0));
            let l3 = lean + (bolt_hash(fj + 90.0, seed) - 0.5) * 1.8;
            let sj = sd + 31.0 + f32(j) * 9.0;
            let cj = xb + l3 * dn + (bolt_wander(y, sj, 70.0) - bolt_wander(yb, sj, 70.0));
            let u2 = clamp(dn / l2, 0.0, 1.0);
            out += first * 0.20 * (1.0 - u2) * (1.0 - 0.6 * u) * smoothstep(-3.0, 3.0, dn) * bolt_line(abs(x - cj) / sqrt(1.0 + l3 * l3), 0.7, pix);
        }
    }
    return out;
}

// What a stroke adds to the sky in the direction `dir`. `clear`: how much of the sky behind the cloud shows here.
fn lightning_sky(dir: vec3f, clear: f32) -> vec3f {
    let fl = G.inertial0.w;
    let az = G.inertial1.w;
    let dist = max(abs(G.shade.w), 200.0);
    let seed = floor(G.swell2.w);
    let age = fract(G.swell2.w);
    let above = max(G.cam_pos.y - G.light3.x, 0.0);
    let base = max(CLOUD_BASE - max(G.light3.x, 0.0), 500.0);
    let sdir = vec2f(sin(az), -cos(az));
    let hl = max(length(dir.xz), 1e-4);
    let hd = dir.xz / hl;
    let ca = dot(hd, sdir);
    let blue = vec3f(0.72, 0.82, 1.0);
    var col = vec3f(0.0);
    // The cloud lit from inside round the stroke: thick billows stay dark in front of it, thin places glow.
    if (dir.y > 0.0) {
        let reach = min((base - above) / max(dir.y, 0.03), 40000.0);
        let hit = dir.xz * reach;
        let foot = sdir * dist;
        let r = length(hit - foot);
        let pw = wpos_from_rel(0u, dir * reach);
        let a = textureSampleLevel(cloud_noise, noise_sampler, tile_uvw(wpos_add(pw, vec3f(seed * 37.0, 0.0, seed * 11.0)), 13u), 0.0);
        let b = textureSampleLevel(cloud_noise, noise_sampler, tile_uvw(pw, 11u), 1.0);
        let thin = 1.0 - a.r * 0.62 - b.r * 0.32 - (b.g - 0.4) * 0.08;
        // where in the cloud it burns: a few places along its way, not one round lamp
        let c1 = foot + (vec2f(bolt_hash(3.0, seed), bolt_hash(4.0, seed)) - 0.5) * 3600.0;
        let c2 = foot + (vec2f(bolt_hash(5.0, seed), bolt_hash(6.0, seed)) - 0.5) * 6000.0;
        let k1 = length(hit - c1);
        let k2 = length(hit - c2);
        let inside = 1.2 * exp(-r * r / 1.6e6) + 0.9 * exp(-k1 * k1 / 2.6e6) + 0.6 * exp(-k2 * k2 / 4.0e6) + 0.30 * exp(-r / 5000.0);
        let hush = exp(-length(hit) / 16000.0) * smoothstep(0.0, 0.05, dir.y);
        col += blue * (fl * 6.0 * inside * (0.12 + 1.5 * thin * thin * thin) * hush * (1.0 - 0.75 * clear));
    }
    // all of the sky and the rain in it pale for the moment
    let near = 0.5 + 0.5 * ca;
    col += blue * (fl * (0.22 + 0.75 * near * near * near * exp(-dist / 7000.0)) * (0.35 + 0.65 * smoothstep(0.6, 0.0, abs(dir.y - 0.08))));
    if (G.shade.w > 0.0 && ca > 0.05) {
        let x = dist * (hd.x * sdir.y - hd.y * sdir.x) / ca;
        let far = dist / ca;
        let y = above + far * dir.y / hl;
        let pix = G.screen.w * far;
        let first = select(0.10, 1.0, age < 0.10);
        // (rain hides the far ones, and takes their blue)
        let veil = exp(-dist * (0.00010 + 0.00016 * G.style.w));
        let tint = mix(vec3f(1.0, 0.72, 0.52), vec3f(0.86, 0.90, 1.0), smoothstep(0.15, 0.75, veil));
        // it comes out of the ragged base of the cloud
        let frayed = 1.0 - smoothstep(0.80, 0.99, y / base + 0.10 * jag(x / 90.0, seed + 5.0));
        col += tint * (fl * veil * 90.0 * bolt(x, y, base, seed, first, pix) * frayed);
        // its glow in the falling rain
        let gd = abs(x - bolt_trunk(clamp(y, 0.0, base), seed));
        col += tint * (fl * veil * frayed * (0.55 * exp(-gd / 260.0) + 1.6 * exp(-gd / 45.0)) * smoothstep(-200.0, 100.0, y));
    }
    return col;
}

// One bird at `pb` (metres from the eye) flying along `hd`, wings `span` metres across at flap angle `flap`.
fn bird_shape(dir: vec3f, pb: vec3f, hd: vec3f, span: f32, flap: f32) -> f32 {
    let d = length(pb);
    let bd = pb / d;
    let ca = dot(dir, bd);
    let half = span * 0.5;
    if (ca < 1.0 - 0.6 * (half * half) / (d * d) - 1e-7) { return 0.0; }
    let up = vec3f(0.0, 1.0, 0.0);
    let wing = normalize(cross(hd, up));
    let q = (dir * (d / ca) - pb) / half;
    let u = dot(q, wing);
    let side = normalize(cross(wing, bd));
    let v = dot(q, side);
    let au = abs(u);
    if (au > 1.0) { return 0.0; }
    let aa = G.screen.w * d / half;
    // wings: a line from the body out to each tip, raised or lowered by the flap, thinner at the tip;
    // seen from below or above their depth front to back shows as well
    let rise = au * flap * dot(up, side) * (1.0 - 0.35 * au);
    let chord = 0.07 + 0.20 * abs(dot(hd, side)) * (1.0 - 0.75 * au);
    var cov = 1.0 - smoothstep(chord, chord + aa, abs(v - rise));
    // body: longer than wide, along the heading
    let bl = dot(q, hd - bd * dot(hd, bd));
    cov = max(cov, 1.0 - smoothstep(0.10, 0.10 + aa, length(vec2f(u, v * 0.45 + 0.0 * bl))));
    // smaller than a pixel: fade instead of flickering
    return cov * clamp(1.6 / aa, 0.0, 1.0) * 0.92;
}

fn bird_flock(k: i32, j: i32) -> Flock {
    var f: Flock;
    f.a = vec4f(0.0);
    f.b = vec4f(0.0);
    let amount = G.space.y * (1.0 - G.space.w) * (1.0 - G.style.y) * (1.0 - 0.8 * G.style.w);
    if (amount < 0.05 || G.misc.w > 0.0 || G.space.x > 3000.0) { return f; }
    let t = G.cam_pos.w;
    let cs = 450.0;
    let cam = G.cam_pos.xyz;
    let base = floor(cam.xz / cs);
    // only the four cells nearest the camera: a flock further off is too small to see, and fades out before it could pop
    let nb = sign(cam.xz / cs - base - 0.5);
    let cell = base + nb * vec2f(f32(k), f32(j));
    let h1 = bird_hash(cell, 2.0);
    let h2 = bird_hash(cell, 3.0);
    let h3 = bird_hash(cell, 4.0);
    let raptor = h3 > 0.72;
    // the skeins migrate: more of them in spring and autumn, few in deep winter where it is cold (the camera's
    // place: its season, how far the seasons go there and how cold it is). A flock fades in or out as its cell's
    // share passes its number, so a slowly turning season never pops one.
    var share = 0.7 * amount;
    if (!raptor) {
        let s = G.season.x;
        let tk = G.season_c.z;
        let mig = smoothstep(0.0, 0.3, s) * (1.0 - smoothstep(0.6, 0.9, s)) + smoothstep(1.8, 2.1, s) * (1.0 - smoothstep(2.6, 2.9, s));
        let deep = smoothstep(2.5, 2.9, s) * (1.0 - smoothstep(3.55, 3.9, s)) * (1.0 - smoothstep(0.30, 0.45, G.season_c.w));
        share *= (1.0 + 0.5 * mig * tk) * (1.0 - 0.85 * deep * tk);
    }
    let hs = bird_hash(cell, 1.0);
    if (hs > share) { return f; }
    let vis = smoothstep(0.0, 0.05, share - hs);
    let rad = select(110.0, 45.0, raptor);
    let om = select(0.075, 0.16, raptor) * select(1.0, -1.0, h2 > 0.5);
    let ph = h1 * 6.283 + t * om;
    let ctr = vec3f((cell.x + 0.25 + 0.5 * h1) * cs, G.light3.x + select(25.0 + 85.0 * h2, 80.0 + 120.0 * h2, raptor), (cell.y + 0.25 + 0.5 * h3) * cs) - cam;
    let pc = ctr + vec3f(cos(ph), 0.0, sin(ph)) * rad;
    if (length(pc) > 235.0) { return f; }
    f.a = vec4f(pc, ph);
    f.b = vec4f(select(vis, 2.0, raptor) * smoothstep(0.05, 0.3, amount), sign(om), h1, h3);
    return f;
}

fn bird_cover(dir: vec3f, a: vec4f, b: vec4f) -> f32 {
    if (b.x <= 0.0 || dir.y < -0.25) { return 0.0; }
    let pc = a.xyz;
    let ph = a.w;
    let t = G.cam_pos.w;
    // nothing of this flock near this pixel
    let dc = length(pc);
    if (dot(dir, pc) < dc * cos(min(22.0 / dc, 1.2))) { return 0.0; }
    let far = (1.0 - smoothstep(185.0, 230.0, dc)) * min(b.x, 1.0);
    let hd = vec3f(-sin(ph), 0.0, cos(ph)) * b.y;
    let right = vec3f(hd.z, 0.0, -hd.x);
    var cov = 0.0;
    if (b.x > 1.0) {
        cov = bird_shape(dir, pc, hd, 2.0, 0.10 * sin(t * 0.7 + b.z * 9.0));
    } else {
        let n = 4 + i32(b.w * 7.0);
        for (var q = 0; q < n; q++) {
            let fb = f32(q);
            let row = floor((fb + 1.0) * 0.5);
            let sd = select(-1.0, 1.0, (q & 1) == 0);
            let wob = vec3f(sin(t * 0.9 + fb * 2.1), sin(t * 1.3 + fb * 1.7) * 0.6, cos(t * 0.7 + fb * 3.3)) * 0.5;
            let pb = pc - hd * row * 2.6 + right * sd * row * 2.0 + wob;
            cov = max(cov, bird_shape(dir, pb, hd, 1.5, 0.85 * sin(t * 7.0 + fb * 1.9 + b.z * 20.0)));
        }
    }
    return cov * far;
}

// A rainbow's colours across its width: u 0 at the violet edge .. 1 at the red edge, each edge fading out.
fn bow_spec(u: f32) -> vec3f {
    let hue = clamp(u, 0.0, 1.0);
    let spec = clamp(vec3f(1.5 - abs(hue - 0.95) * 3.2, 1.4 - abs(hue - 0.52) * 3.4, 1.5 - abs(hue - 0.12) * 3.4), vec3f(0.0), vec3f(1.0));
    return spec * smoothstep(-0.25, 0.1, u) * (1.0 - smoothstep(0.9, 1.25, u));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let wp = G.inv_view_proj * vec4f(i.ndc, 1e-6, 1.0);
    let dir = normalize(wp.xyz / wp.w);
    // (from under water, through so much of it that not even the sun's disc comes through)
    if (G.misc.w > 0.0 && water_path(dir, 1.0e5) > 200.0) { return vec4f(water_fog(vec3f(0.0), dir * 1.0e5), 1.0); }
    let sp = G.space.w; // 0 on the ground, 1 in space or on an airless body
    // the visible horizon dips below the horizontal with altitude: measure elevation from it
    let rr = G.planet.w / (G.planet.w + max(G.space.x, 0.0));
    let sin_dip = sqrt(max(1.0 - rr * rr, 0.0));
    let ey = (dir.y + sin_dip) / (1.0 + sin_dip);
    let hz = dir.xz / max(length(dir.xz), 1e-5);
    var col = sky_radiance(vec3f(hz.x * sqrt(max(1.0 - ey * ey, 0.0)), ey, hz.y * sqrt(max(1.0 - ey * ey, 0.0)))) * (1.0 - sp);
    if (ey < 0.0) { col = sky_radiance(vec3f(hz.x, 0.0, hz.y)) * 0.6 * (1.0 - sp); }
    // atmosphere seen from outside: a thin sunlit rim around the planet
    if (sp > 0.0 && G.space.y > 0.0) {
        let c = G.planet.xyz;
        let tca = dot(c, dir);
        if (tca > 0.0) {
            let hgt = sqrt(max(dot(c, c) - tca * tca, 0.0)) - G.planet.w;
            let lit = smoothstep(-0.2, 0.3, dot(normalize(dir * tca - c), G.sun_dir.xyz));
            col += vec3f(0.25, 0.5, 1.0) * exp(-max(hgt, 0.0) / 9000.0) * lit * G.sun_dir.w * 0.3 * G.space.y * sp;
        }
    }
    // sun disk
    let mu = dot(dir, G.sun_dir.xyz);
    let disk = smoothstep(0.99985, 0.99993, mu);
    col += G.sun_color.rgb * G.sun_dir.w * disk * 40.0;
    // stars, fixed to the star system (cube-mapped so they cover the whole sphere)
    // stars, fixed to the star system (cube-mapped so they cover the whole sphere): one per cell at
    // most, at a random spot in it, with far more faint ones than bright ones
    // (over a big city's glow only a handful show)
    let star_vis = max(select(0.0, G.style.y * G.style.y * (1.0 - 0.93 * smoothstep(0.0, 0.6, G.swell2.z)), dir.y > -0.02), sp);
    if (star_vis > 0.0) {
        let di = vec3f(dot(G.inertial0.xyz, dir), dot(G.inertial1.xyz, dir), dot(G.inertial2.xyz, dir));
        let ad = abs(di);
        var s2 = di.xz / ad.y;
        var fid = select(0u, 1u, di.y < 0.0);
        if (ad.x >= ad.y && ad.x >= ad.z) { s2 = di.yz / ad.x; fid = select(2u, 3u, di.x < 0.0); }
        else if (ad.z >= ad.y) { s2 = di.xy / ad.z; fid = select(4u, 5u, di.z < 0.0); }
        let s = s2 * 220.0;
        let cell = floor(s);
        let h = hash2(i32(cell.x), i32(cell.y), 77u + fid);
        if ((h & 0xffu) < 26u) {
            let sp_xy = vec2f(f32((h >> 8u) & 0xffu), f32((h >> 16u) & 0xffu)) / 255.0 * 0.6 + 0.2;
            let d = (s - cell - sp_xy) * (1.0 + 0.0 * ad.x);
            let m = f32((h >> 24u) & 0xffu) / 255.0;
            // brightness: most are faint, a few stand out
            let mag = (0.005 + 0.20 * pow(m, 14.0)) * (1.0 + 2.0 * sp);
            let r = 0.085 + 0.03 * pow(m, 14.0);
            let tint = mix(vec3f(1.0, 0.86, 0.72), vec3f(0.78, 0.88, 1.0), f32((h >> 12u) & 0xfu) / 15.0);
            // air near the horizon hides them
            let haze = mix(smoothstep(-0.02, 0.25, dir.y), 1.0, sp);
            col += tint * mag * exp(-dot(d, d) / (r * r)) * star_vis * haze;
        }
        // the Milky Way: a faint, uneven band of light around the whole sky, brighter and wider towards
        // the galaxy's centre, split by dark dust lanes
        let gp = vec3f(0.42, 0.55, 0.72);
        let lat = dot(di, gp);
        if (abs(lat) < 0.45) {
            let ex = normalize(cross(gp, vec3f(0.0, 1.0, 0.0)));
            let ey = cross(gp, ex);
            let cl2 = dot(di, ex);
            let sl2 = dot(di, ey);
            let core = 0.5 + 0.5 * cl2;
            let wid = 0.010 + 0.022 * core * core;
            // noise in the band's own longitude and latitude (the seam lies opposite the centre, where it is faintest)
            let q = vec2f(atan2(sl2, cl2), lat);
            let n1 = fbm(q * 5.0 + vec2f(3.0, 7.0), 4u, 91u);
            let n2 = fbm(q * 11.0 + vec2f(1.0, 4.0), 4u, 92u);
            let dust = smoothstep(-0.30, 0.30, n2 * 0.8 + abs(lat - 0.035 * n1) * 9.0 - 0.10);
            let band = exp(-lat * lat / wid) * (0.6 + 0.5 * n1) * (0.30 + 0.95 * core * core) * mix(0.30, 1.0, dust) * smoothstep(3.14, 2.5, abs(q.x));
            let haze2 = mix(smoothstep(0.0, 0.35, dir.y), 1.0, sp);
            col += vec3f(0.80, 0.84, 1.0) * max(band, 0.0) * 0.017 * star_vis * haze2;
        }
    }
    // the aurora: on dark nights from poleward of about 55 degrees (behind any cloud), and faintly from orbit
    let slat = abs(dot(local_up(vec3f(0.0)) * body_rot(0u), vec3f(0.0, 1.0, 0.0)));
    let aur_v = (smoothstep(0.766, 0.829, slat) * G.style.y * (1.0 - sp) + AUR_ORBIT * sp) * G.space.y * (1.0 - smoothstep(0.05, 0.3, G.style.w));
    let cq = i.clip.xy + 5.588238 * (G.cam_delta.w % 64.0);
    let jit = fract(52.9829189 * fract(0.06711056 * cq.x + 0.00583715 * cq.y));
    if (aur_v > 0.0) { col += aurora(dir, 1.0e9, jit) * aur_v * AUR_SKY; }
    var marched = clouds_from_half(i.clip.xy);
    if (marched.a < 0.0) { marched = cloud_march_near(dir, 1.0e9, jit); }
    let cl = cloud_layers(marched, dir, 1.0e9);
    col = col * cl.a + cl.rgb;
    // Rainbow: rain in the air, falling or just fallen (the air stays wet some minutes: G.sky_fx.x), with the sun
    // out behind you and under about 42 degrees. The primary bow is a 42 degree circle around the point opposite
    // the sun, red outside, violet inside, with the sky a little brighter within it; the secondary, fainter, at
    // 51 degrees with its colours the other way round; between the two the sky is a little darker (Alexander's
    // band). Heavy rain hides the sun, and the bow fades as the wet air clears.
    let wet = max(G.style.w, G.sky_fx.x);
    let shower = smoothstep(0.10, 0.35, wet) * (1.0 - smoothstep(0.30, 0.55, G.style.w));
    let bow_i = shower * smoothstep(0.02, 0.12, G.sun_true.y) * (1.0 - smoothstep(0.55, 0.67, G.sun_true.y)) * (1.0 - sp);
    if (bow_i > 0.0 && dir.y > 0.0) {
        let ang = degrees(acos(clamp(dot(dir, -G.sun_true.xyz), -1.0, 1.0)));
        let lum = dot(col, vec3f(0.2126, 0.7152, 0.0722));
        let hz_fade = smoothstep(0.0, 0.08, dir.y);
        let u = (ang - 40.3) / 2.2; // 0 violet edge .. 1 red edge
        if (u > -0.6 && u < 1.6) {
            col += bow_spec(u) * bow_i * (0.15 * lum + 0.004) * hz_fade;
        }
        let u2 = (53.6 - ang) / 3.3; // 0 violet outer edge .. 1 red inner edge
        if (u2 > -0.6 && u2 < 1.6) {
            col += bow_spec(u2) * bow_i * 0.42 * (0.22 * lum + 0.004) * hz_fade;
        }
        col *= 1.0 + 0.06 * bow_i * (1.0 - smoothstep(38.0, 40.5, ang)) - 0.05 * bow_i * smoothstep(42.4, 43.6, ang) * (1.0 - smoothstep(49.2, 50.4, ang));
    }
    // thick fog hides the sky too: the same height fog that veils the land, looked through to its top
    let fog_x = max(G.fog.x - 0.0004, 0.0) * G.space.y;
    if (fog_x > 0.0) {
        let a0 = max(G.space.x - G.world.y, 0.0);
        let tau = fog_x * exp(-a0 * G.fog.y) / max(G.fog.y, 1e-5) / max(dir.y, 0.04);
        var veil = sky_radiance(normalize(vec3f(dir.x, 0.02, dir.z)));
        let sun_amt = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 8.0);
        var beam = 0.25;
        // (in a real fog, just the light apply_fog gives it over the land, or a far hill would stand out of it as a shape)
        let thick = smoothstep(0.0012, 0.003, fog_x * exp(-a0 * G.fog.y));
        if (thick > 0.0) {
            let low = 1.0 - smoothstep(0.02, 0.35, G.sun_true.y);
            let white = fog_glow(dir);
            veil = mix(veil, white, thick);
            beam -= 0.17 * low * thick;
        }
        // (and it blurs what shines through: no edge of a cloud is seen from inside a fog)
        let hide = tau * (1.0 + 1.6 * thick);
        col = mix(col, veil + G.sun_color.rgb * (G.sun_dir.w * beam * sun_amt), 1.0 - exp(-hide));
        // a pale disc: what of the sun comes straight through, and the bright air close round it
        let ds = dot(dir, G.sun_true.xyz);
        let open = cl.a * smoothstep(-0.02, 0.02, G.sun_true.y) * (1.0 - G.style.y);
        let seen = open * exp(-0.55 * tau);
        col += G.sun_color.rgb * (seen * (9.0 * smoothstep(0.99985, 0.99993, ds) + 0.9 * exp((ds - 1.0) * 1500.0) + 0.35 * exp((ds - 1.0) * 60.0)));
    }
    if (G.inertial0.w > 0.0) { col += lightning_sky(dir, cl.a); }
    if (G.misc.w > 0.0) { col = water_fog(col, dir * 1.0e5); }
    return vec4f(col, 1.0);
}
