// Physically based single-scattering sky, baked into a small lat-long LUT
// every frame, then used for the sky dome, fog in-scatter and ambient light.

@group(1) @binding(0) var lut_out: texture_storage_2d<rgba16float, write>;

const R_GROUND: f32 = 6360000.0;
const R_ATMO: f32 = 6420000.0;
const BETA_R: vec3f = vec3f(5.8e-6, 13.5e-6, 33.1e-6);
const BETA_M: f32 = 21e-6;
const H_R: f32 = 8000.0;
const H_M: f32 = 1200.0;
// Ozone absorbs orange and green light high up; without it the sky overhead turns green when the sun is low.
const BETA_O: vec3f = vec3f(0.650e-6, 1.881e-6, 0.085e-6);
fn ozone(h: f32) -> f32 { return max(1.0 - abs(h - 25000.0) / 15000.0, 0.0); }

fn ray_sphere(o: vec3f, d: vec3f, r: f32) -> vec2f {
    let b = dot(o, d);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if (disc < 0.0) { return vec2f(-1.0, -1.0); }
    let s = sqrt(disc);
    return vec2f(-b - s, -b + s);
}

fn scatter(dir: vec3f, sun: vec3f) -> vec3f {
    // the LUT is baked for the lower atmosphere; the sky pass fades it out towards space
    let o = vec3f(0.0, R_GROUND + 300.0 + clamp(G.space.x, 0.0, 9000.0), 0.0);
    let ta = ray_sphere(o, dir, R_ATMO);
    var t_end = ta.y;
    let tg = ray_sphere(o, dir, R_GROUND);
    if (tg.x > 0.0) { t_end = tg.x; }
    let steps = 16u;
    let ds = t_end / f32(steps);
    var od_r = 0.0;
    var od_m = 0.0;
    var od_o = 0.0;
    var sum_r = vec3f(0.0);
    var sum_m = vec3f(0.0);
    for (var i = 0u; i < steps; i++) {
        let p = o + dir * (ds * (f32(i) + 0.5));
        let h = length(p) - R_GROUND;
        let hr = exp(-h / H_R) * ds;
        let hm = exp(-h / H_M) * ds;
        od_r += hr;
        od_m += hm;
        od_o += ozone(h) * ds;
        // light ray
        let tl = ray_sphere(p, sun, R_ATMO).y;
        let ls = tl / 4.0;
        var lr = 0.0;
        var lm = 0.0;
        var lo = 0.0;
        var lit = true;
        for (var j = 0u; j < 4u; j++) {
            let q = p + sun * (ls * (f32(j) + 0.5));
            let qh = length(q) - R_GROUND;
            if (qh < 0.0) { lit = false; break; }
            lr += exp(-qh / H_R) * ls;
            lm += exp(-qh / H_M) * ls;
            lo += ozone(qh) * ls;
        }
        if (lit) {
            let tau = BETA_R * (od_r + lr) + BETA_M * 1.1 * (od_m + lm) + BETA_O * (od_o + lo);
            let att = exp(-tau);
            sum_r += att * hr;
            sum_m += att * hm;
        }
    }
    let mu = dot(dir, sun);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = 3.0 / (8.0 * PI) * ((1.0 - g * g) * (1.0 + mu * mu)) / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    // Solar irradiance is PI * sun (see lighting.wgsl); 1.3 stands in for multiple scattering.
    // With the sun under the horizon nearly all the light left has been scattered more than once,
    // which this single-scattering march leaves out: lift it by the missing share.
    let twi = 1.0 + 5.0 * smoothstep(0.0, -0.16, sun.y);
    var c = PI * 1.3 * twi * G.sun_true.w * (sum_r * BETA_R * phase_r + sum_m * BETA_M * phase_m);
    // Single scattering alone turns long, low paths olive: the blue is scattered out and nothing
    // puts it back. In a real sky light scattered many times fills the thick air near the horizon
    // with a pale, almost white haze. Stand-in: where the path is optically thick, pull the colour
    // towards a pale neutral of the same brightness. Faded out for a low sun, whose horizon really
    // is coloured.
    let thick = 1.0 - exp(-(BETA_R.g * od_r + BETA_M * od_m));
    let lum = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    let pale = lum * vec3f(0.93, 0.99, 1.10);
    c = mix(c, pale, thick * 0.85 * smoothstep(0.03, 0.30, sun.y));
    // Afterglow: for a while after sunset the horizon over the sun stays orange and pink, lit by
    // light that has crossed the air many times. The single-scattering march loses it, so it is
    // put back as a band low over the sun's side, in proportion to the sky's own brightness.
    let after = smoothstep(0.02, -0.03, sun.y) * smoothstep(-0.34, -0.10, sun.y);
    if (after > 0.0) {
        let az = max(dot(normalize(dir.xz + vec2f(1e-5)), normalize(sun.xz + vec2f(1e-5))), 0.0);
        let low = exp(-max(dir.y, 0.0) * 6.0);
        let lum2 = dot(c, vec3f(0.2126, 0.7152, 0.0722));
        let warm = mix(vec3f(0.75, 0.30, 0.50), vec3f(1.0, 0.45, 0.12), exp(-max(dir.y, 0.0) * 14.0));
        c += after * low * (0.15 + 0.85 * az * az) * lum2 * 6.0 * warm;
    }
    return c;
}

@compute @workgroup_size(8, 8)
fn bake(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(lut_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let uv = (vec2f(gid.xy) + 0.5) / vec2f(dims);
    let phi = (uv.x - 0.5) * 2.0 * PI;
    var theta: f32;
    if (uv.y < 0.98) {
        let t = 1.0 - uv.y / 0.98;
        theta = t * t * PI * 0.5;
    } else {
        theta = -(uv.y - 0.98) / 0.02 * 0.2;
    }
    let dir = vec3f(cos(theta) * cos(phi), sin(theta), cos(theta) * sin(phi));
    // the real sun, also when it is under the horizon: that is what makes twilight
    // From space the look-up lights the whole visible half of the planet, not the camera's spot:
    // there it holds a plain daytime sky, and each surface dims it by its own sun height (sky_day).
    let st = G.sun_true.xyz;
    let sb = normalize(mix(st, normalize(vec3f(st.x, 0.75, st.z)), G.space.w));
    var c = scatter(normalize(vec3f(dir.x, max(dir.y, 0.003), dir.z)), sb);
    // overcast: the light that reaches the ground has come through cloud and is grey
    let oc = max(smoothstep(0.55, 0.95, G.style.z), 0.8 * smoothstep(0.0015, 0.008, G.fog.x)) * (1.0 - G.space.w);
    c = mix(c, vec3f(dot(c, vec3f(0.2126, 0.7152, 0.0722))) * vec3f(0.60, 0.62, 0.66), oc);
    c *= G.space.y; // airless bodies have a black sky
    // moon/night floor
    c += vec3f(0.0015, 0.002, 0.004) * max(G.space.y, 0.15);
    textureStore(lut_out, gid.xy, vec4f(c, 1.0));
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

// One bird at `pb` (metres from the eye) flying along `hd`, wings `span` metres across at flap angle `flap`.
// A jagged line: straight runs between random points, the way a lightning channel kinks.
fn jag(x: f32, seed: f32) -> f32 {
    let i = floor(x);
    let a = fract(sin(i * 127.1 + seed) * 43758.5453);
    let b = fract(sin((i + 1.0) * 127.1 + seed) * 43758.5453);
    return mix(a, b, x - i) - 0.5;
}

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
    let star_vis = max(select(0.0, G.style.y * G.style.y, dir.y > -0.02), sp);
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
            let mag = (0.004 + 0.25 * pow(m, 10.0)) * (1.0 + 2.0 * sp);
            let r = 0.10 + 0.07 * pow(m, 10.0);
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
    let cl = cloud_march(dir, 1.0e9, jit);
    col = col * cl.a + cl.rgb;
    // Rainbow: rain in the air, falling or just fallen (the air stays wet some minutes: G.sky_fx.x), with the sun
    // out behind you and under about 42 degrees. The primary bow is a 42 degree circle around the point opposite
    // the sun, red outside, violet inside, with the sky a little brighter within it; the secondary, fainter, at
    // 51 degrees with its colours the other way round; between the two the sky is a little darker (Alexander's
    // band). Heavy rain hides the sun, and the bow fades as the wet air clears.
    let wet = max(G.style.w, G.sky_fx.x);
    let shower = smoothstep(0.0, 0.12, wet) * (1.0 - smoothstep(0.30, 0.55, G.style.w));
    let bow_i = shower * smoothstep(0.02, 0.12, G.sun_true.y) * (1.0 - smoothstep(0.55, 0.67, G.sun_true.y)) * (1.0 - sp);
    if (bow_i > 0.0 && dir.y > 0.0) {
        let ang = degrees(acos(clamp(dot(dir, -G.sun_true.xyz), -1.0, 1.0)));
        let lum = dot(col, vec3f(0.2126, 0.7152, 0.0722));
        let hz_fade = smoothstep(0.0, 0.08, dir.y);
        let u = (ang - 40.3) / 2.2; // 0 violet edge .. 1 red edge
        if (u > -0.6 && u < 1.6) {
            col += bow_spec(u) * bow_i * (0.22 * lum + 0.004) * hz_fade;
        }
        let u2 = (53.6 - ang) / 3.3; // 0 violet outer edge .. 1 red inner edge
        if (u2 > -0.6 && u2 < 1.6) {
            col += bow_spec(u2) * bow_i * 0.42 * (0.22 * lum + 0.004) * hz_fade;
        }
        col *= 1.0 + 0.06 * bow_i * (1.0 - smoothstep(38.0, 40.5, ang)) - 0.05 * bow_i * smoothstep(42.4, 43.6, ang) * (1.0 - smoothstep(49.2, 50.4, ang));
    }
    // Lightning: the cloud glows around the strike, and the channel itself shows below the cloud base
    // as a thin jagged line from the cloud to the ground.
    // thick fog hides the sky too: the same height fog that veils the land, looked through to its top
    let fog_x = max(G.fog.x - 0.0004, 0.0) * G.space.y;
    if (fog_x > 0.0) {
        let a0 = max(G.space.x - G.world.y, 0.0);
        let tau = fog_x * exp(-a0 * G.fog.y) / max(G.fog.y, 1e-5) / max(dir.y, 0.04);
        let veil = sky_radiance(normalize(vec3f(dir.x, 0.02, dir.z)));
        let sun_amt = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 8.0);
        col = mix(col, veil + G.sun_color.rgb * G.sun_dir.w * 0.25 * sun_amt, 1.0 - exp(-tau));
    }
    let fl = G.inertial0.w;
    if (fl > 0.0) {
        let az = G.inertial1.w;
        let sdir = vec2f(sin(az), -cos(az));
        let hd = normalize(dir.xz + vec2f(1e-5, 0.0));
        let ca = dot(hd, sdir);
        let near = smoothstep(-0.2, 1.0, ca);
        let glow = (0.25 + 1.6 * near * near * near) * (0.35 + 0.65 * smoothstep(0.5, 0.0, abs(dir.y - 0.12)));
        col += vec3f(0.72, 0.84, 1.0) * fl * glow * 3.0 * (1.0 - 0.5 * cl.a);
        if (ca > 0.9 && dir.y > -0.02 && dir.y < 0.5) {
            // sideways offset from the strike line, in radians, and the channel's wander with height
            let dx = hd.x * sdir.y - hd.y * sdir.x;
            let h = dir.y;
            let sd = az * 37.0;
            let path = 0.060 * jag(h * 16.0, sd) + 0.026 * jag(h * 47.0, sd + 3.1) + 0.010 * jag(h * 140.0, sd + 7.7);
            let wdt = 0.0009 + G.screen.w;
            let core = 1.0 - smoothstep(wdt * 0.5, wdt * 1.6, abs(dx - path));
            let halo = exp(-abs(dx - path) * 260.0) * 0.25;
            col += vec3f(0.85, 0.9, 1.0) * fl * (core * 60.0 + halo * 6.0) * smoothstep(0.5, 0.36, dir.y);
        }
    }
    if (G.misc.w > 0.0) { col = water_fog(col, dir * 1.0e5); }
    return vec4f(col, 1.0);
}
