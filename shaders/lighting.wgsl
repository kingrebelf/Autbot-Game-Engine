// ---------------------------------------------------------------------------
// Shared lighting model. Appended after common.wgsl for every scene shader.
//
// Materials fill a `Surface` and call `lit()`; nothing else should contain
// lighting equations. Conventions: `sun = G.sun_color.rgb * G.sun_dir.w` is the
// sun irradiance divided by PI, so a Lambert surface facing the sun returns
// `albedo * sun`.
// ---------------------------------------------------------------------------

struct Surface {
    albedo: vec3f,
    n: vec3f,          // shading normal (world)
    rough: f32,        // perceptual roughness 0..1
    f0: f32,           // dielectric specular reflectance at normal incidence
    ao: f32,           // baked / material occlusion 0..1
    sky_vis: f32,      // fraction of the sky dome visible (1 open ground, ~0.15 deep forest)
    trans: vec3f,      // translucency colour (zero for opaque materials)
    wrap: f32,         // diffuse wrap 0..1 (foliage, grass)
    leak: f32,         // fraction of sunlight that still arrives in shadow (light filtering through a crown)
    up: vec3f,         // local up at the surface, render frame (+Y near the camera; terrain far away sets its own)
    sun_occ: f32,      // sunlight left after the surface's own relief has shadowed it (1 = none hidden)
    lift: f32,         // metres the surface really lies above its drawn position (a far terrain triangle's sag)
};

fn surface_default() -> Surface {
    var s: Surface;
    s.albedo = vec3f(0.5);
    s.n = vec3f(0.0, 1.0, 0.0);
    s.rough = 0.8;
    s.f0 = 0.04;
    s.ao = 1.0;
    s.sky_vis = 1.0;
    s.trans = vec3f(0.0);
    s.wrap = 0.0;
    s.leak = 0.0;
    s.up = vec3f(0.0, 1.0, 0.0);
    s.sun_occ = 1.0;
    s.lift = 0.0;
    return s;
}

// Interleaved gradient noise, animated per frame so TAA integrates it.
fn ign(p: vec2f) -> f32 {
    let q = p + 5.588238 * (G.cam_delta.w % 64.0);
    return fract(52.9829189 * fract(0.06711056 * q.x + 0.00583715 * q.y));
}

const POISSON: array<vec2f, 8> = array<vec2f, 8>(
    vec2f(-0.326, -0.406), vec2f(-0.840, -0.074), vec2f(-0.696, 0.457), vec2f(-0.203, 0.621),
    vec2f(0.962, -0.195), vec2f(0.473, -0.480), vec2f(0.519, 0.767), vec2f(0.185, -0.893));

// Soft cascaded shadows: 8 rotated Poisson taps with a world-space penumbra
// that stays the same width in every cascade.
fn shadow_soft(rel_pos: vec3f, n: vec3f, view_dist: f32, frag: vec2f) -> f32 {
    if (view_dist > G.cascade_splits.w) { return 1.0; }
    let noise = ign(frag);
    // dither the cascade boundary so the transition is hidden
    let dd = view_dist * (1.0 + (noise - 0.5) * 0.12);
    var c = 0u;
    if (dd > G.cascade_splits.x) { c = 1u; }
    if (dd > G.cascade_splits.y) { c = 2u; }
    if (dd > G.cascade_splits.z) { c = 3u; }
    let m = G.cascade_vp[c];
    let uv_per_m = length(vec3f(m[0].x, m[1].x, m[2].x)) * 0.5;
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    let texel_m = texel / uv_per_m;
    let bias_n = n * (0.015 + texel_m * 1.6);
    let lp = m * vec4f(rel_pos + bias_n, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    let radius = max(0.055 * uv_per_m, texel * 1.1);
    let a = noise * 6.2831853;
    let rot = mat2x2f(cos(a), sin(a), -sin(a), cos(a));
    var s = 0.0;
    var pd = POISSON;
    for (var i = 0; i < 8; i++) {
        s += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + rot * pd[i] * radius, c, lp.z);
    }
    s *= 0.125;
    let fade = smoothstep(G.cascade_splits.w * 0.85, G.cascade_splits.w, view_dist);
    return mix(mix(1.0, s, G.misc.z), 1.0, fade);
}

// Fraction of the sky a point can see, from a top-down depth map of the
// vegetation around the camera: wide, soft "ambient shadows" under every tree
// and brighter clearings. `fallback` is the material's own estimate, used
// outside the map.
fn sky_visibility(rel_pos: vec3f, n: vec3f, frag: vec2f, fallback: f32) -> f32 {
    if (G.sky_occ.y < 0.5) { return fallback; }
    let p = rel_pos + n * 0.4 + vec3f(0.0, 0.6, 0.0);
    let lp = G.sky_vp * vec4f(p, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    let edge = min(min(uv.x, uv.y), min(1.0 - uv.x, 1.0 - uv.y));
    if (edge <= 0.0) { return fallback; }
    let a = ign(frag + vec2f(17.0, 43.0)) * 6.2831853;
    let rot = mat2x2f(cos(a), sin(a), -sin(a), cos(a));
    let uv_per_m = 0.5 / G.sky_occ.x;
    var open = 0.0;
    var pd = POISSON;
    for (var i = 0; i < 8; i++) {
        // two rings: close cover and the wider surroundings
        let r = select(11.0, 3.5, i < 4) * uv_per_m;
        open += textureSampleCompareLevel(sky_map, shadow_sampler, uv + rot * pd[i] * r, lp.z);
    }
    open *= 0.125;
    // even a closed canopy leaks some sky
    let vis = mix(0.28, 1.0, open * open);
    // The map looks straight down, so it only means something for ground that faces up: on a rock
    // face every tree on the clifftop would smear a dark band all the way down the wall (and the
    // bands slid about as the map followed the camera).
    let facing = smoothstep(0.45, 0.8, n.y);
    return mix(fallback, vis, smoothstep(0.0, 0.08, edge) * G.sky_occ.w * facing);
}

// Screen-space ambient occlusion (a) and one-bounce indirect light (rgb),
// computed after the previous frame and reprojected here.
fn screen_gi(rel: vec3f) -> vec4f {
    let none = vec4f(0.0, 0.0, 0.0, 1.0);
    if (G.light.w < 0.5) { return none; }
    let prel = rel + G.cam_delta.xyz;
    let pc = G.prev_view_proj * vec4f(prel, 1.0);
    if (pc.w <= 0.01) { return none; }
    let uv = pc.xy / pc.w * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv >= vec2f(1.0))) { return none; }
    let dims = vec2f(textureDimensions(fb_gi));
    let px = vec2i(uv * dims);
    let d = textureLoad(fb_depth, px, 0).x;
    let my = length(prel);
    if (abs(d - my) > 0.04 * my + 0.08) { return vec4f(0.0, 0.0, 0.0, 0.85); }
    let g = textureLoad(fb_gi, px, 0);
    return vec4f(g.rgb * G.light.y, mix(1.0, g.a, G.light.x));
}

fn d_ggx(noh: f32, a: f32) -> f32 {
    let a2 = a * a;
    let d = noh * noh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d + 1e-7);
}

fn v_smith(nov: f32, nol: f32, a: f32) -> f32 {
    let a2 = a * a;
    let gv = nol * sqrt(nov * nov * (1.0 - a2) + a2);
    let gl = nov * sqrt(nol * nol * (1.0 - a2) + a2);
    return 0.5 / (gv + gl + 1e-5);
}

fn fresnel(f0: f32, voh: f32) -> f32 {
    let f = pow(1.0 - voh, 5.0);
    return f0 + (1.0 - f0) * f;
}

// Environment BRDF fit (Karis, mobile).
fn env_brdf(f0: f32, rough: f32, nov: f32) -> f32 {
    let c0 = vec4f(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4f(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a004 = min(r.x * r.x, exp2(-9.28 * nov)) * r.x + r.y;
    let ab = vec2f(-1.04, 1.04) * a004 + r.zw;
    return f0 * ab.x + ab.y;
}

// Light that reaches the understorey after passing through and bouncing
// between leaves. Stands in for canopy-scale global illumination.
fn canopy_light(sky_vis: f32) -> vec3f {
    let sun = G.sun_color.rgb * G.sun_dir.w * max(G.sun_dir.y, 0.0);
    let up = sky_radiance(vec3f(0.0, 1.0, 0.0)) * G.sun_color.w;
    let leaf = vec3f(0.56, 0.62, 0.40);
    return (1.0 - sky_vis) * leaf * (sun * 0.24 + up * 0.5);
}

// ---------------------------------------------------------------- local lights
// Lamps, torches, fires and other point and spot lights (engine: lights.rs). Unshadowed.
struct LocalLight {
    pos_range: vec4f,   // camera-relative position, range in metres (light is gone there)
    color: vec4f,       // rgb times brightness (3 = noon sun at 1 m), w = cos of the spot's outer edge (-2 = point light)
    dir_inner: vec4f,   // xyz spot direction, w = cos of the spot's inner edge
};
struct LocalLights { n: vec4u, l: array<LocalLight, 64> };
@group(0) @binding(11) var<uniform> LL: LocalLights;

fn local_lights(albedo: vec3f, n: vec3f, v: vec3f, rel: vec3f, rough: f32, f0: f32, wrap: f32) -> vec3f {
    var col = vec3f(0.0);
    let cnt = min(LL.n.x, 64u);
    for (var i = 0u; i < cnt; i++) {
        let li = LL.l[i];
        let d = li.pos_range.xyz - rel;
        let dist2 = dot(d, d);
        let range = li.pos_range.w;
        if (dist2 > range * range) { continue; }
        let dist = sqrt(dist2);
        let L = d / max(dist, 1e-4);
        // inverse square, eased to zero at the range so lights have an edge you cannot see
        let x = dist / range;
        let window = clamp(1.0 - x * x * x * x, 0.0, 1.0);
        var att = window * window / (dist2 + 0.25);
        if (li.color.w > -1.5) {
            let c = dot(-L, li.dir_inner.xyz);
            att *= smoothstep(li.color.w, li.dir_inner.w, c);
        }
        if (att <= 0.0) { continue; }
        let ndl_raw = dot(n, L);
        let ndl = clamp((ndl_raw + wrap) / (1.0 + wrap), 0.0, 1.0);
        var c = albedo * ndl;
        if (ndl_raw > 0.0) {
            let h = normalize(v + L);
            let a = max(rough * rough, 0.02);
            let nov = max(dot(n, v), 1e-3);
            let fr = f0 + (max(1.0 - rough, f0) - f0) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
            c += vec3f(PI * min(d_ggx(max(dot(n, h), 0.0), a) * v_smith(nov, ndl_raw, a) * fr, 8.0) * ndl_raw);
        }
        col += c * li.color.rgb * att;
    }
    return col;
}

// Full shading for an opaque or foliage surface. `rel` is camera-relative
// position, `frag` the fragment's pixel position. Fog is not applied.
// Winter snow lying at the place being lit, 0..1; below 0: the camera's (G.season_c.y). The terrain sets it.
var<private> g_place_snow: f32 = -1.0;

fn lit(s: Surface, rel: vec3f, frag: vec2f) -> vec3f {
    let dist = length(rel);
    let v = -rel / max(dist, 1e-4);
    var n = s.n;
    var albedo = s.albedo;
    if (G.style.x > 1.5 && G.style.x < 2.5) {
        // Low-poly look: every surface is shaded as a few flat facets (the true face normal,
        // snapped to a coarse set of directions) with plain, even colours.
        var gn = normalize(cross(dpdx(rel), dpdy(rel)));
        if (dot(gn, rel) > 0.0) { gn = -gn; }
        if (dot(gn, s.n) < 0.0 && s.wrap > 0.0) { gn = -gn; }
        n = normalize(floor(gn * 5.0 + 0.5) + gn * 0.5);
        if (dot(n, gn) < 0.6) { n = gn; }
        // far away the facets are too small (or, on the ground, too coarse) for the snap to read as
        // anything but noise: the plain face normal there, eased towards the smooth one
        n = normalize(mix(n, mix(gn, s.n, 0.5 * smoothstep(200.0, 700.0, dist)), smoothstep(60.0, 220.0, dist)));
        // thin things (blades, leaves) have no usable face normal: keep their own
        if (s.wrap > 0.0 || dot(gn, s.n) < 0.3) { n = s.n; }
        let lum = dot(albedo, vec3f(0.3, 0.5, 0.2));
        let ql = max(floor(sqrt(lum) * 8.0 + 0.5) / 8.0, 0.125);
        albedo = albedo / max(lum, 1e-3) * ql * ql;
    }
    let L = G.sun_dir.xyz;
    var sun = G.sun_color.rgb * G.sun_dir.w;
    // Under a lake or sea: sunlight loses its red on the way down, and the ripples focus it into
    // moving caustic lines in the shallows.
    let wdepth = G.world.y - altitude(rel) - s.lift;
    if (wdepth > 0.0 && (body_flags(0u) & 1u) != 0u) {
        let wp = wpos_from_rel(0u, rel);
        let t = G.cam_pos.w;
        // a slow swell bends the pattern and makes it brighter in some places than others
        let sw = vnoise3(wpos_add(wp, vec3f(t * 0.12, 0.0, -t * 0.09)), 1, 1u, 73u).x;
        let c1 = vnoise3(wpos_add(wp, vec3f(t * 0.35 + sw * 0.5, t * 0.1, t * 0.22 - sw * 0.4)), 2, 0u, 71u).x;
        let c2 = vnoise3(wpos_add(wp, vec3f(-t * 0.21 - sw * 0.4, t * 0.1, t * 0.31 + sw * 0.5)), 3, 0u, 72u).x;
        let ridge = pow(1.0 - min(min(abs(c1), abs(c2)) * 2.0, 1.0), 3.0) * (0.35 + smoothstep(-0.35, 0.45, sw));
        let caust = (ridge * 1.5 - 0.2) * smoothstep(0.0, 0.4, wdepth) * exp(-wdepth * 0.18) * (1.0 - smoothstep(25.0, 60.0, dist));
        sun *= exp(-wdepth * WATER_EXT / max(L.y, 0.25)) * (1.0 + caust);
    }
    // planet-scale terminator: no sun where it is below the surface's own horizon
    var sh = mix(s.leak, 1.0, shadow_soft(rel, n, dist, frag)) * smoothstep(-0.08, 0.05, dot(s.up, L)) * s.sun_occ;
    // and the shadows of the clouds, seen from above them
    sh *= cloud_shadow(rel, s.up);
    // the sky functions expect +Y up: express directions in the surface's own frame
    let nu = align_to_y(n, s.up);
    let sky_vis = sky_visibility(rel, n, frag, s.sky_vis);
    let ndl_raw = dot(n, L);
    let ndl = clamp((ndl_raw + s.wrap) / (1.0 + s.wrap), 0.0, 1.0);
    // rain: ground and leaves open to the sky are wet, which darkens them and makes them shine
    let wet = G.style.w * smoothstep(0.25, 0.9, s.sky_vis) * (0.35 + 0.65 * max(dot(n, s.up), 0.0));
    albedo *= mix(1.0, 0.62, wet);
    // snow lies on what faces the sky and is open to it: ground, rock tops, boughs. Thin cover leaves
    // steeper and sheltered spots bare first.
    // (and the winter's snow of the place: per pixel on the terrain, g_place_snow; the camera's elsewhere)
    let lying = max(snow_lying(), select(G.season_c.y, g_place_snow, g_place_snow >= 0.0));
    let snowy = smoothstep(0.80 - 0.45 * lying, 0.98 - 0.30 * lying, dot(n, s.up)) * smoothstep(0.15, 0.6, s.sky_vis) * min(lying * 1.6, 1.0);
    albedo = mix(albedo, vec3f(0.86, 0.88, 0.92), snowy);
    let rough = mix(mix(s.rough, min(s.rough, 0.38), wet * 0.6), 0.8, snowy);
    let nov = max(dot(n, v), 1e-3);
    let ss = screen_gi(rel);

    // direct diffuse
    var col = albedo * sun * ndl * sh;

    // direct specular (GGX)
    let ndl_s = max(ndl_raw, 0.0);
    if (ndl_s > 0.0) {
        let h = normalize(v + L);
        let a = max(rough * rough, 0.02);
        // rough surfaces never reach a mirror-like grazing reflection: cap the Fresnel rise by smoothness
        let fr = s.f0 + (max(1.0 - rough, s.f0) - s.f0) * pow(1.0 - max(dot(v, h), 0.0), 5.0);
        let spec = d_ggx(max(dot(n, h), 0.0), a) * v_smith(nov, ndl_s, a) * fr;
        col += sun * PI * min(spec, 8.0) * ndl_s * sh * s.ao;
    }

    // light transmitted through thin leaves, strongest looking towards the sun
    let tr = max(s.trans.r, max(s.trans.g, s.trans.b));
    if (tr > 0.0) {
        let back = clamp(-ndl_raw * 0.7 + 0.3, 0.0, 1.0);
        let fwd = pow(max(dot(-v, L), 0.0), 3.0);
        col += s.trans * sun * sh * (back * 0.8 + fwd * 1.5);
    }

    // sky light, canopy-filtered light, and screen-space bounce
    let occ = s.ao * ss.a;
    // sky light that reaches a shaded surface has been filtered by leaves on the way
    let sky_tint = mix(vec3f(0.90, 1.0, 0.78), vec3f(1.0), sky_vis);
    // A surface that does not face straight up sees ground instead of sky over part of
    // its hemisphere: less blue sky light, and warm light bounced off the lit ground.
    let down = 0.5 - 0.5 * nu.y;
    let ground_alb = vec3f(0.17, 0.15, 0.085);
    let ground_irr = sun * max(dot(s.up, L), 0.0) * mix(0.22, 1.0, sky_vis)
        + sky_radiance(vec3f(0.0, 1.0, 0.0)) * G.sun_color.w * sky_vis;
    let sd = sky_day(s.up);
    var amb = (sky_ambient(nu) * sky_vis * sky_tint * (1.0 - 0.45 * down)
        + canopy_light(sky_vis) + ground_alb * ground_irr * down) * sd;
    // lightning: for a moment the whole cloud base is a cold white lamp
    amb += vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 5.0 * sky_vis * (0.45 + 0.55 * max(nu.y, 0.0)));
    col += albedo * (amb * occ + ss.rgb * s.ao);
    if (tr > 0.0) {
        col += s.trans * sky_ambient(-nu) * sky_vis * occ * 0.5 * sd;
    }

    // lamps, torches and fires
    col += local_lights(albedo, n, v, rel, rough, s.f0, s.wrap) * s.ao;

    // sky reflection
    let r = align_to_y(reflect(-v, n), s.up);
    let env = sky_radiance(normalize(vec3f(r.x, max(r.y, 0.02), r.z))) * G.sun_color.w;
    col += env * env_brdf(s.f0, rough, nov) * occ * sky_vis * (1.0 - rough * 0.6) * sd;
    return col;
}

// ---------------------------------------------------------------- clouds
// One volume of cumulus between two shells around the planet. It is marched along any view ray,
// from below, from inside and from above, and stops at whatever solid thing the ray hits, so the
// same cloud is seen from the ground, flown through and looked down on.
const CLOUD_BASE: f32 = 1900.0;
const CLOUD_TOP: f32 = 3500.0;
const CLOUD_FAR: f32 = 70000.0;
// How bright the clouds' undersides glow after sunset and before sunrise (see cloud_march_near).
const DUSK_GLOW: f32 = 0.3;

// Density at `h` (0 base .. 1 top) of the way up the layer: flat bases, tops that thin into
// rounded towers. The wind carries the big shapes along while they slowly turn into other shapes
// (the noise is also crossed vertically over time), and the small billows churn faster.
// Fair-weather cumulus come in fields with clear sky between them (high pressure, dry air): seen from orbit they are
// patches of speckle, not an even sprinkle over every land. A shift of the cumulus threshold, set once per ray where
// it meets the layer (cloud_region); the fields are some 130 km across and drift with the wind.
var<private> g_cloud_lo: f32 = 0.0;
fn cloud_region(p: WPos) -> f32 {
    let tm = G.cam_pos.w;
    let r = fbm3(wpos_add(p, vec3f(tm * 9.0, tm * 1.2, tm * 3.5)), 4, 19u, 2u, 116u);
    return 0.42 * smoothstep(-0.15, 0.30, r) - 0.08;
}

fn cloud_shape(p: WPos, h: f32, fine: bool, near: f32) -> f32 {
    let tm = G.cam_pos.w;
    let rise = h * 0.06 + h * h * 0.34;
    // the cloud cover setting moves the threshold: 0.35 is the fair-weather sky this was shaped for
    let cv = G.style.z - 0.35;
    let lo = 0.60 + rise - cv * select(0.62, 0.9, cv < 0.0) + g_cloud_lo;
    let amp = 0.16 + 0.22 * h;
    // The two largest octaves first: most of the sky is clear, and there they already rule cloud out.
    let pb = wpos_add(p, vec3f(tm * 9.0, tm * 1.2, tm * 3.5));
    let oct = select(3u, 5u, fine);
    let norm = 1.0 / (1.0 - pow(0.5, f32(oct)));
    var acc = 0.5 * noise_octave(pb, 4, 14u, 0u, 101u).x + 0.25 * noise_octave(pb, 4, 14u, 1u, 101u).x;
    if ((acc + 0.2) * norm + 0.5 + 0.5 * amp < lo) { return 0.0; }
    var wgt = 0.125;
    for (var o = 2u; o < oct; o++) {
        acc += wgt * noise_octave(pb, 4, 14u, o, 101u).x;
        wgt *= 0.5;
    }
    var v = acc * norm + 0.5;
    if (v + 0.5 * amp < lo) { return 0.0; }
    if (fine) { v += fbm3(wpos_add(p, vec3f(tm * 13.0, tm * 4.0, tm * 5.0)), 3, 11u, 4u, 102u) * 0.5 * amp; }
    // close to the eye the edges break up into small puffs
    if (near > 0.0) { v += fbm3(wpos_add(p, vec3f(tm * 15.0, tm * 6.0, tm * 6.0)), 3, 8u, 2u, 103u) * 0.2 * amp * near; }
    return smoothstep(lo, lo + 0.18, v) * smoothstep(0.0, 0.10, h) * (1.0 - smoothstep(0.9, 1.0, h));
}

fn cloud_far_root(b: f32, q: f32, d: f32) -> f32 {
    let s = sqrt(max(d, 0.0));
    if (b > 0.0) { return q / (b + s); }
    return s - b;
}

// rgb = light scattered towards the eye by cloud within `t_max` along `dir`, a = how much of what
// lies behind still gets through. `jitter` 0..1 moves the samples (it changes per pixel and frame).
// The cloud layer seen from high above, where marching it is neither possible nor needed: one
// look-up where the ray meets the middle of the layer. Close in it shows the same cumulus as the
// march; from orbit, where a pixel covers many clouds, it shows weather systems the size of
// countries instead, swirled and broken up, with clear air between them.
// The cloud deck at `p` (a place in the middle of the layer) for a footprint of `foot` metres: (density, texture).
// `relief`: the texture also takes a tap towards the sun (the deck's own shading; shadows need only the density).
fn deck_density(p: WPos, foot: f32, relief: bool) -> vec2f {
    let wide = smoothstep(120.0, 1200.0, foot);
    let tm = G.cam_pos.w;
    let pw = wpos_add(p, vec3f(tm * 9.0, tm * 1.2, tm * 3.5));
    var dens = 0.0;
    var tex = 0.0;
    if (wide < 1.0) {
        g_cloud_lo = cloud_region(p);
        // two heights, so edges are soft like the towers they stand for, and a tap towards the sun for relief
        let lo_d = cloud_shape(p, 0.30, true, 0.0);
        if (lo_d > 0.0) {
            let hi_d = cloud_shape(p, 0.65, true, 0.0);
            dens = (0.35 * lo_d + 0.75 * hi_d) * (1.0 - wide);
            if (relief) { tex = (hi_d * 1.2 - 0.3 - 1.4 * cloud_shape(wpos_add(p, G.sun_dir.xyz * body_rot(0u) * 350.0), 0.65, false, 0.0)) * (1.0 - wide); }
        }
    }
    if (wide > 0.0) {
        // (weather systems grow with the planet: on Terra (320 km) they are about 130 km across, on an Earth-sized
        // body (6371 km) 16 times that, like the real ones, instead of a speckle of country-sized ones)
        let sz = u32(clamp(round(log2(G.planet.w / 320000.0)), 0.0, 5.0));
        let warp = vec3f(fbm3(pw, 4, 18u + sz, 2u, 111u), fbm3(pw, 4, 18u + sz, 2u, 112u), fbm3(pw, 4, 18u + sz, 2u, 113u)) * (32000.0 * f32(1u << sz));
        let pq = wpos_add(pw, warp);
        let sys = fbm3(pq, 4, 19u + sz, 4u + sz, 110u);
        let tx = fbm3(wpos_add(pw, warp * 0.3), 4, 15u + sz, 4u + sz, 114u);
        tex += wide * tx;
        let cover = smoothstep(0.20, 0.68, sys + 0.22 * tx + (G.style.z - 0.35) * 0.9);
        // broken cumulus fields between the systems read as a faint speckle
        let speck = 0.07 * smoothstep(-0.1, 0.7, fbm3(pw, 4, 14u, 3u, 115u)) * (1.0 - smoothstep(350.0, 1100.0, foot)) * (1.0 - smoothstep(-0.08, 0.34, cloud_region(p)));
        dens += wide * (speck + cover * (0.40 + 0.60 * smoothstep(-0.6, 0.6, tx)));
    }
    return vec2f(dens, tex);
}

// Shadows of the cloud deck on the ground, for an eye above the clouds: the sunlight left at `rel` after the
// deck that lies between it and the sun (the same clouds the deck draws, where the ray to the sun crosses the
// middle of the layer). Fades in from 4 to 12 km above the cloud tops; 1 below that, where the marched clouds
// are seen from under them.
fn cloud_shadow(rel: vec3f, up: vec3f) -> f32 {
    let on = smoothstep(CLOUD_TOP + 4000.0, CLOUD_TOP + 12000.0, G.space.x);
    if (on <= 0.0 || G.space.y < 0.5) { return 1.0; }
    let L = G.sun_dir.xyz;
    let cl = dot(up, L);
    let hm = 0.5 * (CLOUD_BASE + CLOUD_TOP);
    let a = altitude(rel);
    if (cl <= 0.0 || a >= hm) { return 1.0; }
    // (a low sun throws the shadow far: no further than 20 km, past which a pixel at this distance is clouded anyway)
    let pr = rel + L * min((hm - a) / cl, 20000.0);
    let dens = deck_density(wpos_from_rel(0u, pr), length(pr) * 0.0012, false).x;
    return 1.0 - 0.8 * on * (1.0 - exp(-dens * 2.2));
}

fn cloud_deck(dir: vec3f, t_max: f32) -> vec4f {
    let none = vec4f(0.0, 0.0, 0.0, 1.0);
    if (G.space.y < 0.5) { return none; }
    let alt = G.space.x;
    let rc = G.planet.w + alt;
    let c = dot(dir, local_up(vec3f(0.0)));
    let b = rc * c;
    let hm = 0.5 * (CLOUD_BASE + CLOUD_TOP);
    let q = (hm - alt) * (2.0 * G.planet.w + hm + alt);
    let disc = b * b + q;
    if (c >= 0.0 || disc < 0.0) { return none; }
    let t = -q / (sqrt(disc) - b);
    if (t > t_max) { return none; }
    let w = smoothstep(0.45 * CLOUD_FAR, 0.8 * CLOUD_FAR, t);
    if (w <= 0.0) { return none; }
    let rel = dir * t;
    let upn = local_up(rel);
    let cosv = max(-dot(dir, upn), 0.06);
    let foot = t * 0.0012 / cosv;
    let p = wpos_from_rel(0u, rel);
    let L = G.sun_dir.xyz;
    let dt = deck_density(p, foot, true);
    let dens = dt.x;
    let tex = dt.y;
    let op = (1.0 - exp(-dens * 2.2)) * w;
    if (op < 0.002) { return none; }
    let cl = dot(upn, L);
    let day = smoothstep(-0.10, 0.22, cl);
    let warm = mix(vec3f(1.0, 0.55, 0.30), vec3f(1.0), smoothstep(0.0, 0.35, cl));
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let col = sun * day * warm * (0.62 + 0.22 * tex + 0.25 * dens);
    return vec4f(col * op, 1.0 - op);
}

fn cloud_march(dir: vec3f, t_max: f32, jitter: f32) -> vec4f {
    let near = cloud_march_near(dir, t_max, jitter);
    if (G.space.x < CLOUD_TOP + 6000.0) { return near; }
    let deck = cloud_deck(dir, t_max);
    return vec4f(near.rgb + near.a * deck.rgb, near.a * deck.a);
}

fn cloud_march_near(dir: vec3f, t_max: f32, jitter: f32) -> vec4f {
    let none = vec4f(0.0, 0.0, 0.0, 1.0);
    if (G.space.y < 0.5) { return none; }
    let up = local_up(vec3f(0.0));
    let alt = G.space.x;
    let rc = G.planet.w + alt;
    let c = dot(dir, up);
    let b = rc * c;
    let q_b = (CLOUD_BASE - alt) * (2.0 * G.planet.w + CLOUD_BASE + alt);
    let q_t = (CLOUD_TOP - alt) * (2.0 * G.planet.w + CLOUD_TOP + alt);
    let d_b = b * b + q_b;
    let d_t = b * b + q_t;
    var t0 = 0.0;
    var t1 = 0.0;
    if (alt < CLOUD_BASE) {
        t0 = cloud_far_root(b, q_b, d_b);
        t1 = cloud_far_root(b, q_t, d_t);
    } else if (alt <= CLOUD_TOP) {
        if (c < 0.0 && d_b >= 0.0) { t1 = -q_b / (sqrt(d_b) - b); } else { t1 = cloud_far_root(b, q_t, d_t); }
    } else {
        if (c >= 0.0 || d_t < 0.0) { return none; }
        t0 = -q_t / (sqrt(d_t) - b);
        if (d_b >= 0.0) { t1 = -q_b / (sqrt(d_b) - b); } else { t1 = sqrt(d_t) - b; }
    }
    t1 = min(t1, min(t_max, CLOUD_FAR));
    if (t1 <= t0 + 1.0) { return none; }
    let len = t1 - t0;
    // (the cumulus field this ray looks into: where it meets the layer, or a few km out for a ray along it)
    g_cloud_lo = cloud_region(wpos_from_rel(0u, dir * (t0 + min(len * 0.5, 6000.0))));
    // Short paths are sampled evenly; long slanting ones put their samples close to the eye first.
    let n = i32(clamp(len / 260.0, 6.0, 16.0));
    let g = clamp(log2(len / 1500.0), 0.02, 4.0);
    let eg = exp(g) - 1.0;
    let L = G.sun_dir.xyz;
    let Lb = L * body_rot(0u);
    let lstep = 260.0;
    let lrise = dot(L, up) * lstep / (CLOUD_TOP - CLOUD_BASE);
    let mu = dot(dir, L);
    let hgc = 0.75;
    let hg = (1.0 - hgc * hgc) / pow(1.0 + hgc * hgc - 2.0 * hgc * mu, 1.5) * 0.25;
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let zen = sky_radiance(vec3f(0.0, 1.0, 0.0));
    let sigma = 0.007;
    // Dusk and dawn: the sun already (or still) under the ground's horizon but not yet under the clouds', which
    // stand higher and see further round the planet. Their undersides catch its last light, reddened by the long
    // path through the air: orange just after sunset, then pink and red, the tops holding it longest.
    let st = G.sun_true.xyz;
    let s_el = dot(st, up);
    let dip_b = sqrt(2.0 * max(CLOUD_BASE - max(alt, 0.0), 0.0) / G.planet.w);
    let dip_t = sqrt(2.0 * max(CLOUD_TOP - max(alt, 0.0), 0.0) / G.planet.w);
    // (it takes over as the afterglow of the sky, which colours them while the sun is just down, fades)
    let glow_on = smoothstep(-1.2 * dip_t, -0.7 * dip_b, s_el) * (1.0 - smoothstep(-0.095, -0.06, s_el)) * G.space.y;
    let glow_col = mix(vec3f(1.0, 0.36, 0.16), vec3f(1.0, 0.20, 0.34), smoothstep(-0.6 * dip_b, -1.0 * dip_t, s_el)) * DUSK_GLOW
        * (0.55 + 1.2 * pow(0.5 + 0.5 * dot(dir, st), 3.0));
    var trans = 1.0;
    var col = vec3f(0.0);
    var t_mean = 0.0;
    var tp = t0;
    for (var k = 0; k < n; k++) {
        let tb = t0 + len * (exp(g * f32(k + 1) / f32(n)) - 1.0) / eg;
        let ds = tb - tp;
        let t = tp + ds * jitter;
        tp = tb;
        let f = (alt + t * c + t * t * (1.0 - c * c) / (2.0 * rc) - CLOUD_BASE) / (CLOUD_TOP - CLOUD_BASE);
        if (f <= 0.0 || f >= 1.0) { continue; }
        let p = wpos_from_rel(0u, dir * t);
        let d = cloud_shape(p, f, true, 1.0 - smoothstep(700.0, 2200.0, t));
        if (d <= 0.002) { continue; }
        var od = d * 0.5;
        // one cheap tap towards the sun, plus the cloud's own depth above this sample
        let hq = f + lrise;
        if (hq < 1.0) { od += cloud_shape(wpos_add(p, Lb * lstep), hq, false, 0.0) * 2.2; }
        od += d * (1.0 - f) * 1.6;
        // multiple scattering keeps thick cloud from going black
        let beer = 0.20 + 0.80 * exp(-od * 0.9);
        let powder = 1.0 - exp(-d * 5.0);
        var lum = sun * (beer * (1.0 + 0.7 * powder) * (1.1 + hg));
        lum += zen * (0.5 + 1.0 * f);                              // sky light, stronger near the tops
        lum += sun * max(dot(L, up), 0.0) * 0.07 * (1.0 - f);      // ground bounce on the base
        if (glow_on > 0.0) {
            // (lit while the sun is above this height's own horizon; the light comes in low, so mostly from below)
            let dip_f = mix(dip_b, dip_t, f);
            lum += glow_col * glow_on * smoothstep(-1.1 * dip_f, -0.6 * dip_f, s_el) * (0.35 + 0.65 * exp(-2.5 * f)) * (0.4 + 0.6 * powder);
        }
        let a = 1.0 - exp(-d * min(ds, 300.0) * sigma); // far steps are long: one thin wisp must not count as kilometres of cloud
        col += lum * a * trans;
        t_mean += t * a * trans;
        trans *= 1.0 - a;
        if (trans < 0.02) { trans = 0.0; break; }
    }
    let op = 1.0 - trans;
    if (op < 0.001) { return none; }
    let tm = t_mean / op;
    // aerial perspective on distant cloud, and a soft end at the marching limit
    let haze = sky_radiance(normalize(vec3f(dir.x, max(dir.y, 0.04), dir.z))) * 1.1;
    col = mix(col, haze * op, 1.0 - exp(-tm * 2.2e-5));
    let fade = 1.0 - smoothstep(0.6 * CLOUD_FAR, CLOUD_FAR, tm);
    return vec4f(col * fade, 1.0 - op * fade);
}

// ---------------------------------------------------------------- aurora
// Curtains of light round each pole (the magnetic pole is taken to be the spin pole), in an oval some 66 to 70
// degrees from the equator, between AUR_LO and AUR_HI of the planet's radius above the ground (100 to 250 km on an
// Earth-sized body): green with a sharp lower edge, a faint red top, folded, streaked with rays along the field
// lines and slowly rippling. Seen on clear nights from poleward of about 55 degrees, low over the pole at first and
// overhead further north, and faintly from orbit over the night side.
const AUR_LO: f32 = 0.018;
const AUR_HI: f32 = 0.045;
// How bright the aurora is (aurora_emit gives the curtains' light in units of their brightest green).
const AUR_SKY: f32 = 0.05;
// and seen from orbit, against the night side (the eye is adapted to the day side there)
const AUR_ORBIT: f32 = 3.0;

// The curtains' light at `pb` (unit vector, body frame) `f` of the way up (0 lower edge .. 1 top).
fn aurora_emit(pb: vec3f, f: f32, tm: f32) -> vec3f {
    let lat = degrees(asin(clamp(abs(pb.y), 0.0, 1.0)));
    if (lat < 58.0 || lat > 78.0) { return vec3f(0.0); }
    let lon = atan2(pb.z, pb.x);
    // the fold of each sheet: slow broad swings and quicker small ones, drifting along the oval
    let q = pb.xz * 14.0;
    let w1 = fbm(q + vec2f(tm * 0.004, -tm * 0.003), 2u, 131u);
    let w2 = vnoise_d(q * 3.1 + vec2f(-tm * 0.011, tm * 0.009), 132u).x;
    let d0 = lat - (66.5 + 2.6 * w1 + 0.7 * w2);
    let d1 = lat - (70.0 + 1.8 * w1 - 0.9 * w2);
    let wd = 0.28 + 0.30 * f;
    let sheet = exp(-d0 * d0 / (wd * wd)) + 0.55 * exp(-d1 * d1 / (wd * wd)) + 0.05 * exp(-d0 * d0 / 4.0);
    // rays: fine streaks along each sheet, drifting, and brighter stretches that come and go
    let ray = 0.5 + 0.5 * sin(lon * 260.0 + 4.0 * w2 + tm * 0.25);
    let surge = smoothstep(-0.5, 0.6, vnoise_d(q * 0.8 + vec2f(tm * 0.006, 0.0), 133u).x);
    let green = vec3f(0.12, 1.0, 0.38) * smoothstep(0.0, 0.05, f) * exp(-3.2 * f);
    let red = vec3f(1.0, 0.10, 0.22) * 0.22 * smoothstep(0.35, 0.75, f) * (1.0 - smoothstep(0.85, 1.0, f));
    return (green + red) * sheet * mix(1.0, ray * ray, 0.65) * (0.25 + 0.75 * surge);
}

// The aurora's light along the view ray `dir` up to `t_max` (render frame, from the camera). `jitter` 0..1 moves
// the shells it is sampled on (per pixel and frame, so they blend into one glow).
fn aurora(dir: vec3f, t_max: f32, jitter: f32) -> vec3f {
    let r0 = G.planet.w;
    let lo = min(AUR_LO * r0, 100000.0);
    let hi = min(AUR_HI * r0, 250000.0);
    let tm = G.cam_pos.w;
    let rot = body_rot(0u);
    let c = -G.planet.xyz;
    let b = dot(c, dir);
    let cc = dot(c, c);
    var col = vec3f(0.0);
    let n = 10;
    for (var k = 0; k < n; k++) {
        let f = (f32(k) + jitter) / f32(n);
        let rs = r0 + lo + (hi - lo) * f;
        let disc = b * b - (cc - rs * rs);
        if (disc < 0.0) { continue; }
        let sq = sqrt(disc);
        for (var e = 0; e < 2; e++) {
            let t = -b + select(-sq, sq, e == 1);
            if (t <= 0.0 || t > t_max) { continue; }
            let up = (c + dir * t) / rs;
            // (only where the night is dark: curtains in sunlit air are lost in the day sky)
            let dk = 1.0 - smoothstep(-0.25, 0.05, dot(up, G.sun_true.xyz));
            if (dk <= 0.0) { continue; }
            // (a sheet seen slantwise is a longer path through it)
            let slant = 1.0 / max(abs(dot(dir, up)), 0.15);
            col += aurora_emit(up * rot, f, tm) * slant * dk;
        }
    }
    return col / f32(n);
}
