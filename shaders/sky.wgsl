// Physically based single-scattering sky, baked into a small lat-long LUT
// every frame, then used for the sky dome, fog in-scatter and ambient light.

@group(1) @binding(0) var lut_out: texture_storage_2d<rgba16float, write>;

const R_GROUND: f32 = 6360000.0;
const R_ATMO: f32 = 6420000.0;
const BETA_R: vec3f = vec3f(5.8e-6, 13.5e-6, 33.1e-6);
const BETA_M: f32 = 21e-6;
const H_R: f32 = 8000.0;
const H_M: f32 = 1200.0;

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
    var sum_r = vec3f(0.0);
    var sum_m = vec3f(0.0);
    for (var i = 0u; i < steps; i++) {
        let p = o + dir * (ds * (f32(i) + 0.5));
        let h = length(p) - R_GROUND;
        let hr = exp(-h / H_R) * ds;
        let hm = exp(-h / H_M) * ds;
        od_r += hr;
        od_m += hm;
        // light ray
        let tl = ray_sphere(p, sun, R_ATMO).y;
        let ls = tl / 4.0;
        var lr = 0.0;
        var lm = 0.0;
        var lit = true;
        for (var j = 0u; j < 4u; j++) {
            let q = p + sun * (ls * (f32(j) + 0.5));
            let qh = length(q) - R_GROUND;
            if (qh < 0.0) { lit = false; break; }
            lr += exp(-qh / H_R) * ls;
            lm += exp(-qh / H_M) * ls;
        }
        if (lit) {
            let tau = BETA_R * (od_r + lr) + BETA_M * 1.1 * (od_m + lm);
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
    return PI * 1.3 * G.sun_dir.w * (sum_r * BETA_R * phase_r + sum_m * BETA_M * phase_m);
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

fn cloud_density(p: WPos) -> f32 {
    let base = fbm3(p, 5, 14u, 5u, 101u) * 0.5 + 0.5;
    let detail = fbm3(p, 3, 11u, 4u, 102u) * 0.5 + 0.5;
    return smoothstep(0.50, 0.78, base + (detail - 0.5) * 0.22);
}

// One cumulus layer, lit with a short march towards the sun (Beer + powder),
// forward scattering for silver linings and sky light from above and below.
fn clouds(dir: vec3f, sky: vec3f) -> vec4f {
    if (dir.y <= 0.01 || G.space.y < 0.5) { return vec4f(0.0); }
    let t = (2200.0 - G.cam_pos.y) / dir.y;
    if (t < 0.0) { return vec4f(0.0); } // above the cloud layer
    // world-anchored (body space) so the clouds stay put as the camera moves
    let p = wpos_add(wpos_from_rel(0u, dir * t), vec3f(G.cam_pos.w * 6.0, 0.0, G.cam_pos.w * 2.0));
    let d = cloud_density(p);
    if (d <= 0.001) { return vec4f(0.0); }
    let L = G.sun_dir.xyz;
    // optical depth towards the sun through a slab ~500 m thick
    let step = (L * body_rot(0u)) / max(L.y, 0.12) * 120.0;
    var od = 0.0;
    for (var k = 1; k <= 4; k++) {
        od += cloud_density(wpos_add(p, step * f32(k))) * 0.55;
    }
    od += d * 0.5;
    // multiple scattering keeps thick cloud from going black
    let beer = 0.42 + 0.58 * exp(-od * 0.7);
    let powder = 1.0 - exp(-d * 5.0);
    let mu = dot(dir, L);
    let g = 0.75;
    let hg = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * mu, 1.5) * 0.25;
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let zen = sky_radiance(vec3f(0.0, 1.0, 0.0));
    var col = sun * (beer * (1.0 + 0.7 * powder) * (1.1 + hg));
    col += zen * (1.1 + 0.5 * (1.0 - d));          // sky light from above and the sides
    col += sun * max(L.y, 0.0) * 0.06 * d;          // ground bounce on the base
    let alpha = smoothstep(0.0, 0.5, d) * smoothstep(0.01, 0.12, dir.y);
    // aerial perspective on distant clouds
    let far = 1.0 - exp(-t * 2.2e-5);
    col = mix(col, sky * 1.1, far);
    return vec4f(col, alpha * 0.97);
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
    let star_vis = max(select(0.0, smoothstep(0.05, -0.1, G.sun_dir.y), dir.y > 0.0), sp);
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
    let cl = clouds(dir, col);
    col = mix(col, cl.rgb, cl.a);
    return vec4f(col, 1.0);
}
