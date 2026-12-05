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
    var c = PI * 1.3 * G.sun_dir.w * (sum_r * BETA_R * phase_r + sum_m * BETA_M * phase_m);
    // Single scattering alone turns long, low paths olive: the blue is scattered out and nothing
    // puts it back. In a real sky light scattered many times fills the thick air near the horizon
    // with a pale, almost white haze. Stand-in: where the path is optically thick, pull the colour
    // towards a pale neutral of the same brightness. Faded out for a low sun, whose horizon really
    // is coloured.
    let thick = 1.0 - exp(-(BETA_R.g * od_r + BETA_M * od_m));
    let lum = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    let pale = lum * vec3f(0.93, 0.99, 1.10);
    c = mix(c, pale, thick * 0.85 * smoothstep(0.03, 0.30, sun.y));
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
    var c = scatter(normalize(vec3f(dir.x, max(dir.y, 0.003), dir.z)), G.sun_dir.xyz);
    c *= G.space.y; // airless bodies have a black sky
    // moon/night floor
    c += vec3f(0.0015, 0.002, 0.004) * max(G.space.y, 0.15);
    textureStore(lut_out, gid.xy, vec4f(c, 1.0));
}

// ---------------------------------------------------------------- sky dome

struct VOut { @builtin(position) clip: vec4f, @location(0) ndc: vec2f };

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> VOut {
    let uv = vec2f(f32((vid << 1u) & 2u), f32(vid & 2u));
    let p = uv * 2.0 - 1.0;
    var o: VOut;
    o.clip = vec4f(p, 0.0, 1.0);
    o.ndc = p;
    return o;
}

// Cloud density at a point `h` (0 base .. 1 top) of the way up the cloud slab:
// flat bases, and tops that thin out into rounded towers.
fn cloud_density(p: WPos, h: f32) -> f32 {
    let base = fbm3(p, 4, 14u, 5u, 101u) * 0.5 + 0.5;
    let detail = fbm3(p, 3, 11u, 4u, 102u) * 0.5 + 0.5;
    let rise = h * h * 0.24;
    let d = smoothstep(0.60 + rise, 0.78 + rise, base + (detail - 0.5) * (0.16 + 0.22 * h));
    return d * smoothstep(0.0, 0.10, h) * (1.0 - smoothstep(0.85, 1.0, h));
}

fn cloud_coarse(p: WPos, h: f32) -> f32 {
    let base = fbm3(p, 3, 14u, 5u, 101u) * 0.5 + 0.5;
    let rise = h * h * 0.24;
    return smoothstep(0.60 + rise, 0.78 + rise, base) * smoothstep(0.0, 0.10, h);
}

const CLOUD_BASE: f32 = 1900.0;
const CLOUD_TOP: f32 = 3100.0;
// Steps through the slab straight up; a slanting ray takes more (see clouds).
const CLOUD_STEPS: i32 = 6;

// A cumulus slab marched front to back, each sample lit with a short march
// towards the sun (Beer + powder), forward scattering for silver linings and
// sky light that is brighter towards the tops.
fn clouds(dir: vec3f, sky: vec3f, jitter: f32) -> vec4f {
    if (dir.y <= 0.01 || G.space.y < 0.5) { return vec4f(0.0); }
    let t0 = (CLOUD_BASE - G.cam_pos.y) / dir.y;
    if (t0 < 0.0) { return vec4f(0.0); } // inside or above the cloud layer
    let t1 = (CLOUD_TOP - G.cam_pos.y) / dir.y;
    // Every ray samples the slab at the same set of heights, so with a fixed count the cloud
    // edges towards the horizon showed as stacked horizontal sheets. A slanting ray crosses more
    // cloud and gets proportionally more samples.
    let n_steps = i32(clamp(f32(CLOUD_STEPS) / max(dir.y, 0.05) * 0.8, f32(CLOUD_STEPS), 20.0));
    let dt = (t1 - t0) / f32(n_steps);
    let drift = vec3f(G.cam_pos.w * 6.0, 0.0, G.cam_pos.w * 2.0);
    let L = G.sun_dir.xyz;
    let Lb = L * body_rot(0u);
    let lstep = 260.0;
    let lrise = L.y * lstep / (CLOUD_TOP - CLOUD_BASE);
    let mu = dot(dir, L);
    let g = 0.75;
    let hg = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * mu, 1.5) * 0.25;
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let zen = sky_radiance(vec3f(0.0, 1.0, 0.0));
    let sigma = 0.007;
    var trans = 1.0;
    var col = vec3f(0.0);
    var t_mean = 0.0;
    for (var k = 0; k < n_steps; k++) {
        let f = (f32(k) + 0.1 + 0.8 * jitter) / f32(n_steps); // a little jitter only: full-step jitter showed as a dot pattern
        let t = t0 + (t1 - t0) * f;
        // world-anchored (body space) so the clouds stay put as the camera moves
        let p = wpos_add(wpos_from_rel(0u, dir * t), drift);
        let d = cloud_density(p, f);
        if (d <= 0.002) { continue; }
        var od = d * 0.5;
        // one cheap tap towards the sun, plus the cloud's own depth above this sample
        let hq = f + lrise;
        if (hq < 1.0) { od += cloud_coarse(wpos_add(p, Lb * lstep), hq) * 2.2; }
        od += d * (1.0 - f) * 1.6;
        // multiple scattering keeps thick cloud from going black
        let beer = 0.20 + 0.80 * exp(-od * 0.9);
        let powder = 1.0 - exp(-d * 5.0);
        var lum = sun * (beer * (1.0 + 0.7 * powder) * (1.1 + hg));
        lum += zen * (0.5 + 1.0 * f);                       // sky light, stronger near the tops
        lum += sun * max(L.y, 0.0) * 0.07 * (1.0 - f);        // ground bounce on the base
        let a = 1.0 - exp(-d * dt * sigma);
        col += lum * a * trans;
        t_mean += t * a * trans;
        trans *= 1.0 - a;
        if (trans < 0.03) { break; }
    }
    let alpha = (1.0 - trans) * smoothstep(0.01, 0.12, dir.y);
    if (alpha <= 0.001) { return vec4f(0.0); }
    col /= max(1.0 - trans, 1e-4);
    // aerial perspective on distant clouds
    let far = 1.0 - exp(-(t_mean / max(1.0 - trans, 1e-4)) * 2.2e-5);
    col = mix(col, sky * 1.1, far);
    return vec4f(col, alpha * 0.98);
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
    let star_vis = max(select(0.0, smoothstep(-0.07, -0.2, G.sun_dir.y), dir.y > 0.0), sp);
    if (star_vis > 0.0) {
        let di = vec3f(dot(G.inertial0.xyz, dir), dot(G.inertial1.xyz, dir), dot(G.inertial2.xyz, dir));
        let ad = abs(di);
        var s2 = di.xz / ad.y;
        var fid = select(0u, 1u, di.y < 0.0);
        if (ad.x >= ad.y && ad.x >= ad.z) { s2 = di.yz / ad.x; fid = select(2u, 3u, di.x < 0.0); }
        else if (ad.z >= ad.y) { s2 = di.xy / ad.z; fid = select(4u, 5u, di.z < 0.0); }
        let s = s2 * 300.0;
        let h = hash2(i32(floor(s.x)), i32(floor(s.y)), 77u + fid);
        col += vec3f(select(0.0, 0.6, (h & 0xfffu) < 3u) * star_vis);
    }
    let cq = i.clip.xy + 5.588238 * (G.cam_delta.w % 64.0);
    let cl = clouds(dir, col, fract(52.9829189 * fract(0.06711056 * cq.x + 0.00583715 * cq.y)));
    col = mix(col, cl.rgb, cl.a);
    if (G.misc.w > 0.0) { col = water_fog(col, dir * 1.0e5); }
    return vec4f(col, 1.0);
}
