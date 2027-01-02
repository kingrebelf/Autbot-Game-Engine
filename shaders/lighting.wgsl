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
    foliage: f32,      // 1 for leaves and needles at any distance (meshes, impostors, the far canopy layer): snow by tree_snow
    // Shading models of characters and props (entity.wgsl, pbr.wgsl; see lit_skin, lit_hair, lit_layers):
    // bits 0-3 the model (0 standard, SHADE_SKIN, SHADE_HAIR), SHADE_COAT a clear coat on top, SHADE_SHEEN a cloth sheen
    shade: u32,
    // skin: how far light scatters under the surface per channel (rgb, cm) and w the strength 0..1;
    // hair: x the primary highlight's shift along the normal, y the secondary's, z how strong the highlights are
    sss: vec4f,
    tangent: vec3f,    // hair: the strand direction (unit, world); skin and eyes: the normal their shine sees
    coat: vec4f,       // x clear coat amount, y its roughness, z sheen roughness, w the surface's curvature (1/m, skin)
    sheen: vec3f,      // sheen colour (cloth)
};

const SHADE_SKIN: u32 = 1u;
const SHADE_HAIR: u32 = 2u;
const SHADE_EYE: u32 = 3u;
const SHADE_COAT: u32 = 16u;
const SHADE_SHEEN: u32 = 32u;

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
    s.foliage = 0.0;
    s.shade = 0u;
    s.sss = vec4f(0.0);
    s.tangent = vec3f(1.0, 0.0, 0.0);
    s.coat = vec4f(0.0);
    s.sheen = vec3f(0.0);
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

// Soft cascaded shadows: 8 rotated Poisson taps over a penumbra as wide as the sun's disc makes it at the
// distance of the caster (found by 8 more taps), the same in every cascade.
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
    let a = noise * 6.2831853;
    let rot = mat2x2f(cos(a), sin(a), -sin(a), cos(a));
    var pd = POISSON;
    // Contact-hardening (PCSS): a shadow is as soft as the sun's disc makes it at the distance from the thing
    // that casts it: sharp where a trunk meets the ground, wide under a high crown. The blockers are searched
    // over the widest penumbra a caster up to 40 m above could give (G.rt.z: tan of the sun's angular radius).
    let m_per_z = 1.0 / max(length(vec3f(m[0].z, m[1].z, m[2].z)), 1e-9);
    let dims = vec2f(textureDimensions(shadow_map));
    let search = max(40.0 * G.rt.z * uv_per_m, texel * 2.0);
    var blk = 0.0;
    var nblk = 0.0;
    // (every other one close in, and one in the middle: all of them on the wide ring missed a caster as small as a door
    // mirror in some pixels and not in others, which speckled its shadow)
    for (var i = 0; i < 9; i++) {
        let suv = uv + rot * select(pd[i & 7] * select(1.0, 0.3, (i & 1) == 1), vec2f(0.0), i == 8) * search;
        let z = textureLoad(shadow_map, vec2i(clamp(suv, vec2f(0.0), vec2f(0.9999)) * dims), c, 0);
        if (z < lp.z) {
            blk += z;
            nblk += 1.0;
        }
    }
    // (four more look further out, for the edge of a tower's shadow: a caster 120 m away blurs it over a metre)
    let wide = max(120.0 * G.rt.z * uv_per_m, search);
    for (var i = 0; i < 4; i++) {
        let suv = uv + rot * pd[i * 2 + 1] * wide;
        let z = textureLoad(shadow_map, vec2i(clamp(suv, vec2f(0.0), vec2f(0.9999)) * dims), c, 0);
        // (only what is far enough away to blur this wide counts, else a trunk near by would soften its own foot)
        if ((lp.z - z) * m_per_z > 40.0) {
            blk += z;
            nblk += 1.0;
        }
    }
    if (nblk == 0.0) { return 1.0; }
    let gap_m = max(lp.z - blk / nblk, 0.0) * m_per_z;
    // (at least the old fixed blur, which also hides the map's texels)
    let radius = clamp(gap_m * G.rt.z * uv_per_m, max(0.02 * uv_per_m, texel * 1.1), wide);
    var s = 0.0;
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
    // The map looks straight down, so it only means something for ground that faces up: on a rock
    // face every tree on the clifftop would smear a dark band all the way down the wall (and the
    // bands slid about as the map followed the camera).
    let facing = smoothstep(0.45, 0.8, n.y);
    if (G.sky_occ.y < 0.5 || facing <= 0.0) { return fallback; }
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
    let my = length(prel);
    let near = 0.04 * my + 0.08;
    var g: vec4f;
    if (abs(textureLoad(fb_depth, px, 0).x - my) > near) {
        // Beside an outline this place falls on what stands before it (the picture moves by parts of a pixel from frame to
        // frame): the shade a pixel or two further along holds here too. Without one, dark ground had a bright broken line
        // round everybody who stood on it.
        for (var k = 0; k < 8; k++) {
            let o = (vec2i(1, 0) * (1 - (k & 2)) * (1 - (k & 1)) + vec2i(0, 1) * (1 - (k & 2)) * (k & 1)) * (1 + (k >> 2u));
            let q = px + o;
            if (any(q < vec2i(0)) || any(q >= vec2i(dims))) { continue; }
            if (abs(textureLoad(fb_depth, q, 0).x - my) <= near) {
                g = textureLoad(fb_gi, q, 0);
                return vec4f(g.rgb * G.light.y, mix(1.0, g.a, G.light.x));
            }
        }
        return vec4f(0.0, 0.0, 0.0, 0.85);
    }
    if (G.light.w > 1.02) {
        // A still, or the first frames after a cut: the mean of two by two pixels, to one side and the other by turns. The
        // dots of `ign`, by which the shade was sampled, cancel out between neighbours; pixel by pixel they stood on shaded
        // car doors as a checkered weave. (Later there are frames enough to blend them, and this costs 0.3 ms.)
        g = textureSampleLevel(fb_gi, lin_sampler, (vec2f(px) + select(0.0, 1.0, fract(G.cam_delta.w * 0.5) > 0.25)) / dims, 0.0);
    } else {
        g = textureLoad(fb_gi, px, 0);
    }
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

// The colour of what a surface mirrors head on, over its brightness (`Surface.f0`): white for glass, paint and stone; a
// metal's own colour (gold, copper, brass, blued steel), or that of a thin film on it. A material sets it before lit().
var<private> g_metal: vec3f = vec3f(1.0);

// How much the clear coat of what is drawn mirrors head on (car paint a little more than plain varnish: it is waxed).
var<private> g_coat_f0: f32 = 0.04;

// `g_metal` of a metal of this colour: its hue, with the brightness left to f0.
fn metal_hue(c: vec3f) -> vec3f {
    return clamp(c / max(dot(c, vec3f(0.2126, 0.7152, 0.0722)), 0.02), vec3f(0.0), vec3f(5.0));
}

// The colours of a film so thin that the light from its two faces interferes (pearl paint, coated glass, oil on water):
// `nm` thick, seen at `nov`. They shift as the view turns; 1 on average.
fn thin_film(nov: f32, nm: f32) -> vec3f {
    // (refractive index 1.5, and half a wave lost at the outer face)
    let path = 3.0 * nm * sqrt(1.0 - (1.0 - nov * nov) / 2.25);
    let c = 0.5 - 0.5 * cos(6.2831853 * path / vec3f(630.0, 532.0, 465.0));
    return c / max(dot(c, vec3f(0.3, 0.5, 0.2)), 0.30);
}

// Schlick's Fresnel with that colour: at a grazing angle every surface mirrors white, a rough one hardly more than head on.
fn fresnel_tinted(f0: f32, rough: f32, voh: f32) -> vec3f {
    let base = min(f0 * g_metal, vec3f(1.0));
    return base + (vec3f(max(1.0 - rough, f0)) - base) * pow(1.0 - voh, 5.0);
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
    let up = sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL;
    let leaf = vec3f(0.53, 0.60, 0.46); // (what comes through leaves has lost some of its blue)
    return (1.0 - sky_vis) * leaf * (sun * 0.24 + up * 0.5);
}

// ---------------------------------------------------------------- local lights
// Lamps, torches, fires and other point and spot lights (engine: lights.rs). Those with shadows: see local_shadow.
struct LocalLight {
    pos_range: vec4f,   // camera-relative position, range in metres (light is gone there)
    color: vec4f,       // rgb times brightness (3 = noon sun at 1 m), w = cos of the spot's outer edge (-2 = point light)
    dir_inner: vec4f,   // xyz spot direction, w = cos of the spot's inner edge (2 and up: a headlamp)
    shadow: vec4f,      // x first layer of its shadow maps (-1 none), y radius of the glowing part (m), z 1 = casts
                        // shadows, w 0 = six cube faces, else one map with this tan of half its field of view
};
// The lights buffer (lights.rs): n.x light count, n.y 1 = clustered (light_clusters.wgsl filled `grid` and `idx`),
// vp the view-projection the clusters were cut with; the lights nearest first; per cluster (offset, count) into idx.
struct LocalLights {
    n: vec4u,
    vp: mat4x4f,
    l: array<LocalLight, 4096>,
    grid: array<vec2u, 3456>,
    idx: array<u32>,
};
@group(0) @binding(11) var<storage, read> LL: LocalLights;
// (lights.rs CLUSTER_X, CLUSTER_Y, CLUSTER_Z, SLICE_Z0, SLICE_R, FALLBACK_LIGHTS)
const LC_X: f32 = 16.0;
const LC_Y: f32 = 9.0;
const LC_Z: u32 = 24u;
const LC_Z0: f32 = 2.0;
const LC_LOG_R: f32 = 0.332419;
const LC_FALLBACK: u32 = 64u;

// The cluster a camera-relative point falls in, or -1 outside the view.
fn light_cluster(rel: vec3f) -> i32 {
    let c = LL.vp * vec4f(rel, 1.0);
    if (c.w <= 0.0) { return -1; }
    let ndc = c.xy / c.w;
    if (abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0) { return -1; }
    let tx = min(u32((ndc.x * 0.5 + 0.5) * LC_X), 15u);
    let ty = min(u32((0.5 - ndc.y * 0.5) * LC_Y), 8u);
    var k = 0u;
    if (c.w >= LC_Z0) {
        k = u32(clamp(1.0 + floor(log(c.w / LC_Z0) / LC_LOG_R), 1.0, f32(LC_Z - 1u)));
    }
    return i32((ty * 16u + tx) * LC_Z + k);
}

// The beam of a vehicle's headlamp as a share of its peak (`axis`.w: 2 low beam, 3 high beam, 4 fog lamp). A low beam
// is brightest just under a sharp edge a little below level (the edge rises towards the kerb) and faint on the road
// close by, or that would outshine everything further on, so the lit road looks even; that is what the law asks of one.
fn headlamp(d: vec3f, axis: vec4f) -> f32 {
    let z = dot(d, axis.xyz);
    if (z < 0.2) { return 0.0; }
    // (what strays off lens and glass, gone well before the lamp's own plane: cut off there it drew a line on the road)
    let stray = 0.003 * smoothstep(0.2, 0.8, z);
    let side = normalize(cross(axis.xyz, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    let x = dot(d, side) / z;
    let y = dot(d, cross(side, axis.xyz)) / z;
    if (axis.w > 2.5 && axis.w < 3.5) {
        return exp(-(x * x) / 0.05 - (y * y) / 0.012) + 0.12 * exp(-(x * x) / 0.3 - (y * y) / 0.05);
    }
    // (the lamp's axis points 3.4 degrees down, the edge lies 0.9 degrees under level)
    let edge = 0.045 + select(clamp(x * 0.2, 0.0, 0.03), 0.0, axis.w > 3.5);
    let below = max(edge - y, 0.0);
    let on = smoothstep(-0.018, 0.012, edge - y);
    if (axis.w > 3.5) { return on * exp(-(x * x) / 0.8 - below / 0.12 - (below * below) / 0.09) + stray; }
    // (some spills on the road from the bumper on: a twelfth of the peak ten degrees down. With less the road between
    // two cars in a queue was black under a bumper in full light)
    let near = 0.2 * exp(-(x * x) / 0.55 - below / 0.2);
    return on * near + on * exp(-(below * below) / 0.012) * (0.75 * exp(-(x * x) / 0.023 - below / 0.045) + 0.3 * exp(-(x * x) / 0.25 - below / 0.09)) + stray;
}

// How much of a lamp's peak goes the way `d` (unit, from the lamp): 1 for a bulb, its cone, or a headlamp's beam.
// For light in the air, on smoke and on drops of rain (shade_local has the same for surfaces).
fn lamp_cone(li: LocalLight, d: vec3f) -> f32 {
    if (li.color.w <= -1.5) { return 1.0; }
    if (li.dir_inner.w > 1.5) { return headlamp(d, li.dir_inner); }
    return smoothstep(li.color.w, li.dir_inner.w, dot(d, li.dir_inner.xyz));
}

// What a car in a headlamp's beam leaves of its light at `to` (from the lamp), 0..1. The car is a box: it begins shadow.w
// metres off (0: there is none) and covers the beam between two slopes, packed in shadow.y (lights.rs `cars_in_beams`).
fn past_car(li: LocalLight, to: vec3f) -> f32 {
    if (li.shadow.w <= 0.0 || li.shadow.z > 0.5) { return 1.0; }
    let ahead = li.dir_inner.xyz;
    let z = dot(to, ahead);
    // (its back is lit as before)
    let behind = smoothstep(li.shadow.w + 0.4, li.shadow.w + 1.4, z);
    if (behind <= 0.0) { return 1.0; }
    let q = -1.0 - li.shadow.y;
    let lo = floor(q / 4096.0);
    let ends = vec2f(lo, q - lo * 4096.0) * 0.001 - 2.0;
    let x = dot(to, normalize(cross(ahead, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0))) / z;
    let across = smoothstep(ends.x - 0.012, ends.x + 0.012, x) * (1.0 - smoothstep(ends.y - 0.012, ends.y + 0.012, x));
    // (over its roof, which is some 0.8 m above the lamp, the light goes on)
    let under = 1.0 - smoothstep(0.6, 0.9, to.y / z * li.shadow.w);
    return 1.0 - behind * across * under;
}

// The clear coat over the surface being lit, for the local lights: x its amount, y the narrowest lobe it can show here
// (its own roughness squared, and what a pixel spans of a bent panel).
var<private> g_coat: vec2f = vec2f(0.0);

fn shade_local(li: LocalLight, albedo: vec3f, n: vec3f, v: vec3f, rel: vec3f, rough: f32, f0: f32, wrap: f32) -> vec3f {
    let d = li.pos_range.xyz - rel;
    let dist2 = dot(d, d);
    let range = li.pos_range.w;
    if (dist2 > range * range) { return vec3f(0.0); }
    let dist = sqrt(dist2);
    let L = d / max(dist, 1e-4);
    // inverse square, eased to zero at the range so lights have an edge you cannot see
    let x = dist / range;
    let window = clamp(1.0 - x * x * x * x, 0.0, 1.0);
    // (a hearth is a wide thing: close to it the light grows no further)
    var att = window * window / (dist2 + select(0.25, 1.1, li.shadow.y > 0.3));
    if (li.dir_inner.w > 1.5) {
        att *= headlamp(-L, li.dir_inner) * past_car(li, -d);
        // (held back softly close by: the bumper of the next car in a queue stands in ten times a street lamp's light, and
        // a camera set for the street drew it as one white bar. What gets less than 0.3 (the noon sun is 1)
        // stays as it was.)
        let much = att * max(li.color.r, max(li.color.g, li.color.b));
        let over = max(much - 0.3, 0.0);
        att *= (min(much, 0.3) + over / (1.0 + over / 0.4)) / max(much, 1e-6);
    } else if (li.color.w > -1.5) {
        let c = dot(-L, li.dir_inner.xyz);
        att *= smoothstep(li.color.w, li.dir_inner.w, c);
        // a street lamp (a wide cone, reaching far) has a lens that throws its light sideways, so that the road is as
        // bright halfway to the next one as right under it, and little of it falls on its own post
        let street = smoothstep(0.5, 0.36, li.color.w) * smoothstep(18.0, 30.0, range);
        if (street > 0.0) {
            let k = 1.0 / max(c, 0.40);
            let side = length(d - li.dir_inner.xyz * dot(d, li.dir_inner.xyz));
            let own_post = mix(0.045, 1.0, max(smoothstep(1.8, 4.5, side), abs(dot(n, li.dir_inner.xyz))));
            att *= mix(1.0, (0.32 + 0.30 * k * k) * own_post * (dist2 / (dist2 + 6.0)), street);
        }
    }
    if (att <= 0.0) { return vec3f(0.0); }
    let ndl_raw = dot(n, L);
    let ndl = clamp((ndl_raw + wrap) / (1.0 + wrap), 0.0, 1.0);
    var c = albedo * ndl;
    if (ndl_raw > 0.0) {
        let h = normalize(v + L);
        // (standing water shows a lamp as sharp as the lamp is, not as a bar that runs on over the puddle's edge)
        // (but for the rain: rings break the lamp up into a streak like the wet road's, or the puddle is a black hole in it)
        // (and a pane as sharp as varnish, or a street lamp was a cloud on a car's window)
        let lamp = clamp(clamp(li.shadow.y, 0.08, 0.4) * 0.5 / max(dist, 0.5), 0.004, 0.02);
        let a = max(rough * rough, mix(select(0.02, lamp, rough < 0.05), mix(0.006, 0.10, clamp(G.wet.z * 1.5, 0.0, 1.0)), g_puddle));
        let nov = max(dot(n, v), 1e-3);
        let fr = fresnel_tinted(f0, rough, max(dot(v, h), 0.0));
        // (held back softly: cut off at a value, a headlamp on a wet road was a flat pale cone with hard edges)
        let hl = d_ggx(max(dot(n, h), 0.0), a) * v_smith(nov, ndl_raw, a) * fr;
        c += PI * hl / (1.0 + hl * (1.0 / 24.0)) * ndl_raw;
        if (g_coat.x > 0.0) {
            // The lamp itself in the varnish: an image as large as the lamp looks from here, which a bonnet's bend draws
            // out into a streak. (Car paint had the flakes' blur alone, and by night a car looked made of clay.)
            let ac = clamp(g_coat.y + clamp(li.shadow.y, 0.08, 0.4) * 0.5 / max(dist, 0.5), 0.004, 0.2);
            let hc = d_ggx(max(dot(n, h), 0.0), ac) * v_smith(nov, ndl_raw, ac) * fresnel(0.04, max(dot(v, h), 0.0));
            c = c * (1.0 - 0.04 * g_coat.x) + vec3f(PI * hc / (1.0 + hc * (1.0 / 40.0)) * ndl_raw * g_coat.x);
        }
    }
    return c * li.color.rgb * att;
}

// The shadow-casting lights that light this point most (at most G.lshadow.y, src/local_shadows.rs), kept apart
// while the lights are summed and shadowed at the end: their light here and their index.
const LS_MAX: u32 = 8u;
var<private> ls_col: array<vec3f, 8>;
var<private> ls_idx: array<u32, 8>;
var<private> ls_n: u32;

fn ls_luma(c: vec3f) -> f32 { return dot(c, vec3f(0.2126, 0.7152, 0.0722)); }

// Light `c` of light `i` at this point: added at once, or kept for a shadow when the light casts one and is among
// the `want` brightest here so far (the dimmest kept one then goes unshadowed instead).
fn ls_add(i: u32, c: vec3f, want: u32) -> vec3f {
    if (want == 0u || LL.l[i].shadow.z < 0.5 || all(c <= vec3f(0.0))) { return c; }
    if (ls_n < want) {
        ls_col[ls_n] = c;
        ls_idx[ls_n] = i;
        ls_n++;
        return vec3f(0.0);
    }
    var lo = 0u;
    for (var k = 1u; k < ls_n; k++) {
        if (ls_luma(ls_col[k]) < ls_luma(ls_col[lo])) { lo = k; }
    }
    if (ls_luma(c) <= ls_luma(ls_col[lo])) { return c; }
    let out = ls_col[lo];
    ls_col[lo] = c;
    ls_idx[lo] = i;
    return out;
}

// ---------------------------------------------------------- light inside rooms (src/roomlight.rs)
// A furnished room is a box that knows its lamps, windows, furniture and colours. The headers of the nearest rooms are
// the first LL.n.w lights (they shine nothing themselves; the clusters sort them like any other); what a header
// points at lies after the last light, slot by slot: two of numbers, then the lamps, the windows and the boxes, four to
// a slot.
// The room a point stands in and, near a doorway, the one next to it, with their shares of its light. (Two of each and
// no arrays: what is indexed at run time leaves the registers, which cost milliseconds.)
var<private> rm_n: u32 = 0u;
var<private> rm_a: u32 = 0u;
var<private> rm_b: u32 = 0u;
var<private> rm_wa: f32 = 0.0;
var<private> rm_wb: f32 = 0.0;

fn room_base(i: u32) -> u32 { return LL.n.x + u32(-3.0 - LL.l[i].color.w); }
fn room_half(i: u32) -> vec3f { return vec3f(LL.l[i].dir_inner.w, LL.l[i].shadow.y, LL.l[i].shadow.w); }
// A direction in the room's own frame (x and z along its walls, y up), and back.
fn room_dir(i: u32, d: vec3f, up: vec3f) -> vec3f {
    let x = LL.l[i].dir_inner.xyz;
    return vec3f(dot(d, x), dot(d, up), dot(d, cross(x, up)));
}
fn room_out(i: u32, d: vec3f, up: vec3f) -> vec3f {
    let x = LL.l[i].dir_inner.xyz;
    return x * d.x + up * d.y + cross(x, up) * d.z;
}
fn room_pack(v: f32) -> vec2f { return vec2f(floor(v), fract(v) * 4096.0) / 64.0; }

// (true: the point is wholly in this one, no need to look further)
fn room_try(i: u32, p: vec3f, up: vec3f) -> bool {
    if (rm_n >= 2u) { return true; }
    let q = p - LL.l[i].pos_range.xyz;
    let r = LL.l[i].pos_range.w;
    if (dot(q, q) > r * r) { return false; }
    let o = abs(room_dir(i, q, up)) - room_half(i);
    let out = max(o.x, max(o.y, o.z));
    if (out > 0.5) { return false; }
    // (open to its neighbours: its light fades into theirs over a metre)
    let open = LL.l[room_base(i)].shadow.w > 0.5;
    let w = clamp((select(0.13, 0.5, open) - out) / select(0.07, 1.0, open), 0.0, 1.0);
    if (w <= 0.0) { return false; }
    if (rm_n == 0u) { rm_a = i; rm_wa = w; } else { rm_b = i; rm_wb = w; }
    rm_n++;
    return !open && w >= 1.0;
}

// The rooms a camera-relative point stands in (rm_a and rm_b, with their shares); returns how much of its light is theirs.
fn room_find(p: vec3f, up: vec3f) -> f32 {
    rm_n = 0u;
    rm_wa = 0.0;
    rm_wb = 0.0;
    let rooms = LL.n.w;
    if (rooms == 0u || dot(p, p) > 14400.0) { return 0.0; }
    let cl = select(-1, light_cluster(p), LL.n.y == 1u);
    if (cl >= 0) {
        let g = LL.grid[cl];
        for (var j = 0u; j < min(g.y, 64u); j++) {
            let i = LL.idx[g.x + j];
            if (i >= rooms) { break; }
            if (room_try(i, p, up)) { break; }
        }
    } else {
        for (var i = 0u; i < min(rooms, 64u); i++) { if (room_try(i, p, up)) { break; } }
    }
    let sum = rm_wa + rm_wb;
    rm_wa /= max(sum, 1e-4);
    rm_wb /= max(sum, 1e-4);
    return min(sum, 1.0);
}

// Whether a lamp of its own (a fire, a candle) stands in one of the rooms found: the others are behind walls.
fn room_holds(p: vec3f, up: vec3f) -> bool {
    return rm_n > 0u && room_in(rm_a, p, up) || rm_n > 1u && room_in(rm_b, p, up);
}
fn room_in(i: u32, p: vec3f, up: vec3f) -> bool {
    let o = abs(room_dir(i, p - LL.l[i].pos_range.xyz, up)) - room_half(i);
    return max(o.x, max(o.y, o.z)) < 0.4;
}

fn room_side(side: f32) -> vec3f {
    if (side < 0.5) { return vec3f(0.0, 0.0, -1.0); }
    if (side < 1.5) { return vec3f(1.0, 0.0, 0.0); }
    if (side < 2.5) { return vec3f(0.0, 0.0, 1.0); }
    return vec3f(-1.0, 0.0, 0.0);
}

// What shines in through the windows of a room: the sky, with houses and trees before its lower part, and the lit
// ground (rm_sky and rm_ground, worked out once a pixel for the way most windows look).
var<private> rm_sky: vec3f;
var<private> rm_ground: vec3f;
fn room_outside(o: vec3f, up: vec3f, sun: vec3f) {
    let sky = sky_ambient(align_to_y(normalize(o + up * 0.35), up)) / SKY_FILL * sky_day(up);
    let night = mix(NIGHT_SKY, NIGHT_TOWN, G.swell2.z) * (0.5 * G.style.y * night_seen());
    rm_ground = (sun * max(dot(up, G.sun_dir.xyz), 0.0) * 0.6 + sky) * vec3f(0.20, 0.19, 0.17) + night;
    rm_sky = sky * 1.2 + night;
}

// By day few lamps burn at home where there are windows.
fn room_burn(n_win: u32, round: f32) -> f32 {
    return select(1.0, mix(0.55, 1.0, G.style.y), n_win > 0u && round > 0.1);
}

// Spots on a rail (a room with `round` below 0), each turned to one of its sides: the arcs of light they draw on the
// walls. `d`: from the point to the rail's middle, `s` its half sizes. The heads are those of fittings.rs `track_spots`.
// `seed`: any number of the rail's own, from which each head gets its tilt, its beam and its strength.
fn room_spots(d: vec3f, s: vec2f, ln: vec3f, seed: f32) -> f32 {
    let along_x = s.x > s.y;
    // (along the rail, down, and out to the side it looks to: the point from the rail)
    let q = select(vec3f(d.z, d.y, -d.x), vec3f(-d.x, d.y, -d.z), along_x);
    let side = select(-1.0, 1.0, q.z > 0.0);
    let w = max(s.x, s.y);
    var sum = 0.0;
    for (var k = 0u; k < 2u; k++) {
        let head = select(vec2f(-0.28, 0.8), vec2f(-0.8, 0.28), side > 0.0)[k] * w;
        let e = vec3f(q.x - head, q.y, q.z * side);
        let r2 = max(dot(e, e), 0.02);
        let ir = inverseSqrt(r2);
        // (52 degrees out from straight down, a beam some 15 degrees wide to each side with a soft edge)
        // (nobody aims them alike: up to 8 degrees up or down and to the side, some lamps newer than others)
        let own = fract(sin((seed + f32(k) * 1.7 + side * 0.6) * vec4f(12.99, 78.23, 37.72, 53.11)) * 4375.5) - 0.5;
        let aim = normalize(vec3f(own.x * 0.34, 0.616 + own.y * 0.26, 0.788 - own.y * 0.20));
        let c = dot(e, aim) * ir;
        sum += (1.0 + own.z * 0.7) * exp((c - 1.0) * (34.0 + 26.0 * own.w)) / (r2 + 0.10);
    }
    return sum * max(dot(ln, d) * inverseSqrt(max(dot(d, d), 1e-4)), 0.0);
}

// One lamp's share of the light: `a` its x, z and half sizes, and in one number its height and share. `top`: the
// ceiling's height. x: the light of ordinary lamps, y: that of shaded ones, which is warmer.
fn room_lamp(a: vec4f, l: vec3f, ln: vec3f, around: f32, top: f32) -> vec2f {
    let round = max(around, 0.0);
    let s = room_pack(a.z);
    // (from the part of a large lamp that is nearer the point than its middle)
    let e = a.xy + clamp(l.xz - a.xy, -s, s) * 0.5 - l.xz;
    let y = floor(a.w) / 64.0;
    let d = vec3f(e.x, y - l.y, e.y);
    let r2 = max(dot(d, d), 1e-4);
    let ir = inverseSqrt(r2);
    let down = max(d.y * ir, 0.0);
    let facing = fract(a.w) * max(dot(ln, d) * ir, 0.0);
    if (s.x > 0.0 && s.x < 0.04) {
        // a bulb in a shade that stands on a table or the floor: little comes through the cloth, most out of the wide
        // opening below and the narrow one above, which draw an arc each on a wall close by
        // (soft at the edge: the bulb is as wide as a hand and the cloth glows)
        let out = 0.24 + 1.15 * smoothstep(0.22, 0.78, down) + 0.95 * smoothstep(0.36, 0.95, -d.y * ir);
        return vec2f(0.0, facing * out / (PI * r2 + 0.16));
    }
    if (around < 0.0 && min(s.x, s.y) < 0.25 && max(s.x, s.y) > 0.5) {
        let spots = room_spots(vec3f(a.x - l.x, d.y, a.y - l.z), s, ln, a.x + a.y * 1.3);
        return vec2f(facing * 0.35 * down / (PI * r2 + 0.2) + fract(a.w) * 1.25 * spots, 0.0);
    }
    // a small lamp let into the ceiling throws a cone: pools on the floor, arcs of light on a wall close by
    let cone = select(down, down * (0.25 + 1.45 * smoothstep(0.52, 0.86, down)), s.x < 0.15 && y > top - 0.1);
    if (around > 0.1 && around < 0.2) {
        // a wide disc under the ceiling (interior.rs `disc`): most of it straight down, a pool that fades towards the walls
        return vec2f(facing * down * (0.05 + 4.2 * down * down * down * down) / (PI * r2 + 4.0 * s.x * s.y), 0.0);
    }
    return vec2f(facing * mix(cone, 0.25 + 0.25 * down, round) / (PI * r2 + max(4.0 * s.x * s.y, 0.12 + 0.35 * round)), 0.0);
}

// One window: x the share of the hemisphere it fills, y how high it shows (sky or ground), z the light it lets in for
// the walls to spread, w the sun's part of that. `Ls`: to the sun, in the room's frame.
fn room_window(a: vec4f, h: vec3f, l: vec3f, ln: vec3f, Ls: vec3f, spread: f32) -> vec4f {
    let s = room_pack(a.w);
    let area = 4.0 * s.x * s.y;
    if (area <= 0.0) { return vec4f(0.0); }
    let o = room_side(a.z);
    let along = abs(o.zyx);
    let mid = o * h + along * a.x + vec3f(0.0, a.y, 0.0);
    let q = l - mid;
    let d = (along * clamp(dot(q, along), -s.x, s.x) + vec3f(0.0, clamp(q.y, -s.y, s.y), 0.0)) * 0.5 - q;
    let r2 = max(dot(d, d), 1e-4);
    let ir = inverseSqrt(r2);
    let f = area * max(dot(ln, d) * ir, 0.0) * max(dot(o, d) * ir, 0.0) / (PI * r2 + area);
    // (the wall the window is in gets least of it back, the one it looks at most)
    let near = area * 3.0 / (1.0 + spread * r2) * (0.75 + 0.55 * dot(ln, d) * ir);
    return vec4f(f, smoothstep(-0.12, 0.18, d.y * ir), near, near * max(dot(o, Ls), 0.0) * 0.45);
}

// How far a point `l` past the wall stands in the opening of a window, 0 at the wall's face to 1 near the glass.
fn room_niche(a: vec4f, h: vec3f, l: vec3f) -> f32 {
    let s = room_pack(a.w);
    let o = room_side(a.z);
    let deep = dot(o, l) - dot(abs(o), h);
    let e = abs(vec2f(dot(l, abs(o.zyx)) - a.x, l.y - a.y)) - s;
    return select(0.0, smoothstep(-0.04, 0.16, deep), s.x > 0.0 && deep > 0.0 && max(e.x, e.y) < 0.04);
}

// What room_window's z is in the middle of the room, whichever way a surface there faces.
fn room_middle(a: vec4f, h: vec3f, spread: f32) -> f32 {
    let s = room_pack(a.w);
    let far = dot(abs(room_side(a.z)), h);
    return s.x * s.y * 9.0 / (1.0 + spread * (far * far + 0.25 * a.x * a.x));
}

// The share of the hemisphere over a floor point `l` that a box on the floor leaves open.
fn room_box(b: vec4f, l: vec3f) -> f32 {
    let s = room_pack(b.w);
    let e = abs(l.xz - b.xy) - s;
    if (b.z <= 0.0 || max(e.x, e.y) > b.z * 1.6) { return 1.0; }
    let sd = length(max(e, vec2f(0.0))) + min(max(e.x, e.y), 0.0);
    // (under it, a bed or a desk, more than beside it)
    let wide = max(s.x, s.y);
    let beside = 0.5 * (1.0 - max(sd, 0.0) / sqrt(sd * sd + b.z * b.z)) * wide / (wide + 0.8 * max(sd, 0.0)) * (1.0 - smoothstep(b.z * 0.9, b.z * 1.6, sd));
    return 1.0 - select(beside, 0.5 + 0.38 * smoothstep(0.0, 0.5, -sd), sd < 0.0);
}

// The light a room gives a point in it (the same units as the sky's: a white surface shows it as it is).
// `n`: the surface's normal, `sun`: the sun outside these windows (room_outside has been called).
fn room_light_one(i: u32, p: vec3f, n: vec3f, up: vec3f, sun: vec3f) -> vec3f {
    let h = room_half(i);
    let base = room_base(i);
    let within = room_dir(i, p - LL.l[i].pos_range.xyz, up);
    let l = clamp(within, -h, h);
    let ln = room_dir(i, n, up);
    let r0 = LL.l[base];
    let r1 = LL.l[base + 1u];
    let n_lamp = min(u32(r0.pos_range.w), 12u);
    let n_win = min(u32(r0.color.w), 8u);
    let round = r1.pos_range.w;
    let burn = room_burn(n_win, round);
    var at = base + 2u;
    var lamps = vec2f(0.0);
    for (var k = 0u; k < n_lamp; k += 4u) {
        let s = LL.l[at + k / 4u];
        lamps += room_lamp(s.pos_range, l, ln, round, h.y) + room_lamp(s.color, l, ln, round, h.y) + room_lamp(s.dir_inner, l, ln, round, h.y) + room_lamp(s.shadow, l, ln, round, h.y);
    }
    at += (n_lamp + 3u) / 4u;
    var direct = vec3f(0.0);
    var near = vec2f(0.0);
    var middle = 0.0;
    if (n_win > 0u) {
        let Ls = room_dir(i, G.sun_dir.xyz, up);
        let spread = 2.6 / (max(h.x, h.z) + 0.5);
        for (var k = 0u; k < n_win; k += 4u) {
            let s = LL.l[at + k / 4u];
            let a = room_window(s.pos_range, h, l, ln, Ls, spread);
            let b = room_window(s.color, h, l, ln, Ls, spread);
            let c = room_window(s.dir_inner, h, l, ln, Ls, spread);
            let d = room_window(s.shadow, h, l, ln, Ls, spread);
            let f = vec4f(a.x, b.x, c.x, d.x);
            let y = vec4f(a.y, b.y, c.y, d.y);
            direct += rm_sky * dot(f, y) + rm_ground * dot(f, 1.0 - y);
            near += a.zw + b.zw + c.zw + d.zw;
            middle += room_middle(s.pos_range, h, spread) + room_middle(s.color, h, spread) + room_middle(s.dir_inner, h, spread) + room_middle(s.shadow, h, spread);
        }
        // the sides, head and sill of a window stand in the open before the glass: the lightest places of a room by day
        let past = max(abs(within.x) - h.x, abs(within.z) - h.z);
        if (past > 0.004) {
            var niche = 0.0;
            for (var k = 0u; k < n_win; k++) {
                let s = LL.l[at + k / 4u];
                var a = s.pos_range;
                switch k & 3u { case 1u: { a = s.color; } case 2u: { a = s.dir_inner; } case 3u: { a = s.shadow; } default: {} }
                niche = max(niche, room_niche(a, h, within));
            }
            direct += (rm_sky * (0.34 + 0.16 * ln.y) + rm_ground * (0.16 - 0.16 * ln.y)) * niche;
        }
        at += (n_win + 3u) / 4u;
    }
    // the light that comes in lights the room again from its walls, most near the window; and the sun's patch does
    let bounced = (rm_sky * 0.6 + rm_ground * 0.2) * near.x + sun * near.y;
    // By day the lamps' own even share is spread the same way: a room is lighter towards its windows, its far end and its
    // ceiling there darker, or every wall would show one flat colour.
    let day = select(0.0, smoothstep(0.03, 0.30, rm_sky.g), n_win > 0u);
    // (against what the middle of the room gets, so that many windows do not even it out. The floor less than the walls)
    let lean = mix(1.0, clamp(0.85 * pow(near.x / max(middle, 1e-3), 0.9), 0.4, 1.6), day * (1.0 - 0.6 * max(ln.y, 0.0)));
    // corners see less of the room, and what stands on the floor shades it
    let g = h - abs(l);
    // (a narrow shade right in the angle and a wide one round it; by the light of a hearth, which comes from one side and
    // low down, corners are darker yet)
    let deep = select(0.17, 0.34, r1.shadow.w > 0.0);
    let c3 = 1.0 - (0.30 * exp(-g / 0.22) + deep * exp(-g / 0.75)) * (1.0 - abs(ln));
    var open = c3.x * c3.y * c3.z;
    if (ln.y > 0.6 && l.y < 0.07 - h.y) {
        let n_box = min(u32(r0.dir_inner.w), 32u);
        for (var k = 0u; k < n_box; k += 4u) {
            let s = LL.l[at + k / 4u];
            open *= room_box(s.pos_range, l) * room_box(s.color, l) * room_box(s.dir_inner, l) * room_box(s.shadow, l);
        }
    }
    // most lamps shine down: the ceiling, and a little the walls, get their light first from the floor
    let below = 0.5 - 0.5 * ln.y;
    let boards = mix(r0.dir_inner.rgb, vec3f(dot(r0.dir_inner.rgb, vec3f(0.27, 0.62, 0.11))), 0.6);
    // (what the walls throw back of a fire is most beside it: the far corner of the room stays dark. roomlight.rs `fire_at`)
    var hearth = 1.0;
    if (r1.shadow.w > 0.0) {
        let q = room_pack(r1.shadow.w) - h.xz - l.xz;
        hearth = 0.10 + 1.7 / (1.0 + dot(q, q) * 0.22);
    }
    let back = boards * (dot(r1.color.rgb, vec3f(0.33)) * burn * 1.6 * below * below / (4.0 * h.x * h.z));
    return (r1.color.rgb * burn * (lamps.x + lamps.y * vec3f(1.24, 0.96, 0.62)) + direct) * sqrt(open) * open + (r0.pos_range.rgb * burn * lean + r1.shadow.rgb * hearth + back + bounced * r0.color.rgb) * open;
}

fn room_light(p: vec3f, n: vec3f, up: vec3f, sun: vec3f) -> vec3f {
    room_outside(LL.l[room_base(rm_a) + 1u].dir_inner.xyz, up, sun);
    // (two calls, not a loop with one: the loop made every pixel of the entities dearer, indoors or not, 0.4 to 0.8 ms in a
    // street on a V100, and compiled no quicker)
    var e = room_light_one(rm_a, p, n, up, sun) * rm_wa;
    if (rm_n > 1u) { e += room_light_one(rm_b, p, n, up, sun) * rm_wb; }
    return e;
}

// One lamp seen from `l` along `d`, blurred by `lobe`: how much of its light per square metre shows. A small lamp makes a
// soft streak drawn out towards the eye (the lobe laid over the ceiling, with the long tail of a real varnish), a wide
// one keeps its shape. `t`: how far off the room's nearest side is that way.
fn room_glint(a: vec4f, l: vec3f, d: vec3f, t: f32, lobe: f32) -> f32 {
    let s = room_pack(a.z);
    let tl = (floor(a.w) / 64.0 - l.y) / select(d.y, 1e-5, abs(d.y) < 1e-5);
    if (tl <= 0.0 || tl > t * 1.7 + 0.6) { return 0.0; }
    let b = lobe * tl + 0.01;
    let q = l.xz + d.xz * tl - a.xy;
    if (max(s.x, s.y) > 0.45) {
        let e = abs(q) - s;
        return fract(a.w) * smoothstep(b, -min(b, s.x), e.x) * smoothstep(b, -min(b, s.y), e.y) / (4.0 * (s.x + b) * (s.y + b));
    }
    let along = d.xz / max(length(d.xz), 1e-4);
    let u = dot(q, along);
    let v = q.x * along.y - q.y * along.x;
    let r2 = s.x * s.y * 1.2;
    let bu = b / max(d.y, 0.16);
    let su = bu * bu + r2;
    let sv = b * b * 0.7 + r2;
    let k = 1.0 + u * u / su + v * v / sv;
    // (right beside a candle the grain and the wax break its image up)
    let close = mix(0.12, 1.0, smoothstep(0.1, 1.1, tl));
    return close * fract(a.w) * smoothstep(t * 1.7 + 0.6, t, tl) / (PI * sqrt(su * sv) * k * k);
}

// One window seen from `l` along `d`: how much of it shows.
fn room_pane(a: vec4f, h: vec3f, l: vec3f, d: vec3f, lobe: f32) -> f32 {
    let s = room_pack(a.w);
    let o = room_side(a.z);
    let c = dot(o, d);
    if (c <= 0.0 || s.x <= 0.0) { return 0.0; }
    let tw = (dot(abs(o), h) - dot(o, l)) / c;
    let b = lobe * tw / max(c, 0.2) + 0.015;
    let w = l + d * tw;
    let e = abs(vec2f(dot(w, abs(o.zyx)) - a.x, w.y - a.y)) - s;
    return smoothstep(b, -min(b, s.x), e.x) * smoothstep(b, -min(b, s.y), e.y) * s.x * s.y / ((s.x + b * 0.5) * (s.y + b * 0.5));
}

// What a smooth surface in the room mirrors in the direction `r`: walls, ceiling, floor, and the windows and lamps on
// them, blurred by the roughness (after room_light, which looked out of the windows).
fn room_mirror(p: vec3f, r: vec3f, rough: f32, up: vec3f) -> vec3f {
    let i = rm_a;
    let h = room_half(i);
    let base = room_base(i);
    let r0 = LL.l[base];
    let r1 = LL.l[base + 1u];
    let l = clamp(room_dir(i, p - LL.l[i].pos_range.xyz, up), -h * 0.999, h * 0.999);
    let d = room_dir(i, r, up);
    let n_lamp = min(u32(r0.pos_range.w), 12u);
    let n_win = min(u32(r0.color.w), 8u);
    let burn = room_burn(n_win, r1.pos_range.w);
    let even = r0.pos_range.rgb * burn + r1.shadow.rgb;
    let flux = r1.color.rgb * burn;
    let t3 = (sign(d) * h - l) / select(d, vec3f(1e-5), abs(d) < vec3f(1e-5));
    let t = min(abs(t3.x), min(abs(t3.y), abs(t3.z)));
    let floor_e = even + flux * 0.5 / (4.0 * h.x * h.z);
    var paint = r0.shadow.rgb * mix(even, floor_e, 0.5);
    // (where wall meets floor or ceiling is as blurred as the surface is rough)
    let flat_paint = select(r0.dir_inner.rgb * floor_e, r1.pos_range.rgb * even, d.y > 0.0);
    let soft = clamp(1.6 * rough, 0.01, 0.6);
    paint = mix(paint, flat_paint, smoothstep(1.0 - soft, 1.0 + soft, min(abs(t3.x), abs(t3.z)) / max(abs(t3.y), 1e-4)));
    // The arcs that spots on a rail throw on the wall it sees: glass and polish show them, a satin wall does not.
    if (r1.pos_range.w < 0.0 && rough < 0.12 && abs(t3.y) > t) {
        let q = l + d * t;
        let ln = select(vec3f(0.0, 0.0, -sign(d.z)), vec3f(-sign(d.x), 0.0, 0.0), abs(t3.x) < abs(t3.z));
        var arcs = 0.0;
        for (var k = 0u; k < n_lamp; k++) {
            let s = LL.l[base + 2u + k / 4u];
            var a = s.pos_range;
            switch k & 3u { case 1u: { a = s.color; } case 2u: { a = s.dir_inner; } case 3u: { a = s.shadow; } default: {} }
            let b = room_pack(a.z);
            if (min(b.x, b.y) < 0.25 && max(b.x, b.y) > 0.5) {
                arcs += fract(a.w) * room_spots(vec3f(a.x - q.x, floor(a.w) / 64.0 - q.y, a.y - q.z), b, ln, a.x + a.y * 1.3);
            }
        }
        paint += r0.shadow.rgb * flux * (1.25 * arcs);
    }
    // (a matt surface or an eggshell wall shows neither lamps nor windows: the light it gets from them is in room_light)
    let shows = smoothstep(0.6, 0.42, rough);
    if (shows <= 0.0) { return paint; }
    let lobe = 1.5 * rough * rough + 0.004;
    var at = base + 2u;
    if (d.y > 0.0) {
        var glint = 0.0;
        for (var k = 0u; k < n_lamp; k += 4u) {
            let s = LL.l[at + k / 4u];
            glint += room_glint(s.pos_range, l, d, t, lobe) + room_glint(s.color, l, d, t, lobe) + room_glint(s.dir_inner, l, d, t, lobe) + room_glint(s.shadow, l, d, t, lobe);
        }
        paint += flux * (glint * shows);
    }
    at += (n_lamp + 3u) / 4u;
    var pane = 0.0;
    for (var k = 0u; k < n_win; k += 4u) {
        let s = LL.l[at + k / 4u];
        pane += room_pane(s.pos_range, h, l, d, lobe) + room_pane(s.color, h, l, d, lobe) + room_pane(s.dir_inner, h, l, d, lobe) + room_pane(s.shadow, h, l, d, lobe);
    }
    return mix(paint, mix(rm_ground, rm_sky, smoothstep(-0.12, 0.18, d.y)) * 0.8, min(pane, 1.0) * shows);
}

// `room`: how much of the point's light is that of the rooms it stands in (room_find)
fn local_lights(albedo: vec3f, n: vec3f, v: vec3f, rel: vec3f, rough: f32, f0: f32, wrap: f32, frag: vec2f, up: vec3f, room: f32) -> vec3f {
    var col = vec3f(0.0);
    let total = min(LL.n.x, 4096u);
    if (total == 0u) { return col; }
    ls_n = 0u;
    let want = select(0u, min(u32(G.lshadow.y), LS_MAX), G.lshadow.x > 0.5);
    let cl = select(-1, light_cluster(rel), LL.n.y == 1u);
    if (cl >= 0) {
        // only the lights whose reach touches this pixel's cluster
        let g = LL.grid[cl];
        for (var j = 0u; j < g.y; j++) {
            let i = LL.idx[g.x + j];
            if (i < LL.n.w || room > 0.5 && !room_holds(LL.l[i].pos_range.xyz, up)) { continue; }
            col += ls_add(i, shade_local(LL.l[i], albedo, n, v, rel, rough, f0, wrap), want);
        }
    } else {
        // no cluster (off screen, or clustering off): the nearest lights
        let cnt = min(total, LC_FALLBACK);
        for (var i = min(LL.n.w, total); i < min(LL.n.w + cnt, total); i++) {
            if (room > 0.5 && !room_holds(LL.l[i].pos_range.xyz, up)) { continue; }
            col += ls_add(i, shade_local(LL.l[i], albedo, n, v, rel, rough, f0, wrap), want);
        }
    }
    for (var k = 0u; k < ls_n; k++) {
        // (what a fire lights throws some of it back into the shadows, warm as the fire itself: behind a stool in the same
        // room it is never black. Lights of other rooms do not come this far.)
        let fill = select(0.0, 0.32, room > 0.5 && LL.l[ls_idx[k]].shadow.y > 0.3);
        col += ls_col[k] * mix(fill, 1.0, local_shadow(LL.l[ls_idx[k]], ls_idx[k], rel, n, frag));
    }
    return col;
}

// ---------------------------------------------------------------- local light shadows
// (src/local_shadows.rs, docs/RENDERING.md "Shadows of local lights") How much of light `li` (number `i`) reaches the
// camera-relative point `rel` with normal `n`, 0..1: by a ray where the GPU traces (rt_local_visibility in rt.wgsl),
// else from the light's shadow maps (none yet: unshadowed).
@group(0) @binding(23) var local_shadow_tex: texture_depth_2d_array;
// (local_shadows.rs RES, NEAR)
const LS_RES: f32 = 512.0;
const LS_NEAR: f32 = 0.15;

fn local_shadow(li: LocalLight, i: u32, rel: vec3f, n: vec3f, frag: vec2f) -> f32 {
    if (G.lshadow.x < 1.5) {
        // (a street lamp's head is long and hangs on an arm: with less room than this it stood in its own light and the
        // street under it was black)
        let housing = select(0.15, 1.2, li.color.w > -1.5 && li.color.w < 0.5 && li.pos_range.w > 18.0);
        let v = rt_local_visibility(rel, n, li.pos_range.xyz, li.shadow.y, housing, frag + vec2f(f32(i % 61u) * 7.0, f32(i % 37u) * 13.0));
        return select(1.0, v, v >= 0.0);
    }
    if (li.shadow.x < 0.0) { return 1.0; }
    return local_shadow_map(li, rel, n, frag);
}

// The face of a light's shadow maps a direction falls in, and the face's axes: forward, right, up
// (local_shadows.rs `face_axes`; faces +X, -X, +Y, -Y, +Z, -Z).
fn ls_face(d: vec3f) -> u32 {
    let a = abs(d);
    if (a.x >= a.y && a.x >= a.z) { return select(1u, 0u, d.x >= 0.0); }
    if (a.y >= a.z) { return select(3u, 2u, d.y >= 0.0); }
    return select(5u, 4u, d.z >= 0.0);
}
fn ls_axes(f: u32) -> mat3x3f {
    switch f {
        case 0u: { return mat3x3f(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, -1.0), vec3f(0.0, 1.0, 0.0)); }
        case 1u: { return mat3x3f(vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), vec3f(0.0, 1.0, 0.0)); }
        case 2u: { return mat3x3f(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, -1.0)); }
        case 3u: { return mat3x3f(vec3f(0.0, -1.0, 0.0), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0)); }
        case 4u: { return mat3x3f(vec3f(0.0, 0.0, 1.0), vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)); }
        default: { return mat3x3f(vec3f(0.0, 0.0, -1.0), vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0)); }
    }
}
// A spot's one map: forward its direction, right and up made from it (local_shadows.rs `spot_axes`).
fn ls_spot_axes(fwd: vec3f) -> mat3x3f {
    let up0 = select(vec3f(0.0, 1.0, 0.0), vec3f(1.0, 0.0, 0.0), abs(fwd.y) > 0.9);
    let r = normalize(cross(fwd, up0));
    return mat3x3f(fwd, r, cross(r, fwd));
}

fn local_shadow_map(li: LocalLight, rel: vec3f, n_in: vec3f, frag: vec2f) -> f32 {
    let lp = li.pos_range.xyz;
    let to = rel - lp;
    let dist = length(to);
    let range = li.pos_range.w;
    let spot = li.shadow.w > 0.0;
    var tanh = select(1.0, li.shadow.w, spot);
    // off the surface towards the light: by about two texels at this distance for a fire, whose taps lie far apart. Others
    // go against the depth the surface itself has at each tap and need less, the less the steeper the light falls. (Two
    // texels are 8 cm under a street lamp: its shadow of a car began that high, and the tyres stood in light, as if the
    // car hung over the road.)
    let n = select(n_in, -n_in, dot(n_in, to) > 0.0);
    let texel = 2.0 * tanh * dist / LS_RES;
    let steep = dot(n, to) / max(dist, 1e-3);
    let off = select(texel * (0.35 + 0.8 * sqrt(max(1.0 - steep * steep, 0.0))) + 0.006, texel * 2.0 + 0.01, li.shadow.y > 0.3);
    let p = to + n * off;
    var layer = u32(li.shadow.x);
    var ax: mat3x3f;
    if (spot) {
        ax = ls_spot_axes(li.dir_inner.xyz);
    } else {
        let f = ls_face(p);
        ax = ls_axes(f);
        layer += f;
    }
    let zv = dot(p, ax[0]);
    if (zv <= LS_NEAR) { return 1.0; }
    let uv0 = vec2f(dot(p, ax[1]), dot(p, ax[2])) / (zv * tanh);
    if (any(abs(uv0) > vec2f(1.0))) { return 1.0; }
    let a = range / (range - LS_NEAR);
    // four taps on a small rotated square (wider for a larger light), clamped into the face; TAA blends the rotation
    let ang = ign(frag) * 6.2831853;
    let rad = (1.2 + li.shadow.y * 8.0) / LS_RES;
    if (li.shadow.y > 0.3) {
        // a fire is wide: what stands close to the lit surface shades it with an edge, what stands by the fire hardly at
        // all. First the mean depth of what is in the way, then taps over as much of the map as the fire covers past it.
        // Each tap goes against the depth the lit surface itself has there, or a floor would shade itself.
        let flat_ = dot(p, n);
        var wide = 0.11;
        var hit = 0.0;
        var near = 0.0;
        var soft = 0.0;
        for (var k = 0; k < 16; k++) {
            if (k == 8) {
                if (hit < 0.5) { return 1.0; }
                wide = clamp(li.shadow.y * (hit / near - 1.0 / zv) / tanh, 0.004, 0.2);
            }
            let a2 = ang + f32(k) * 2.3999632;
            let r2 = sqrt((f32(k % 8) + 0.5 + 0.5 * fract(ang * 7.31)) / 8.5) * wide;
            let q = clamp(uv0 + vec2f(cos(a2), sin(a2)) * r2, vec2f(-0.999), vec2f(0.999));
            let ray = dot(ax[0] + (ax[1] * q.x + ax[2] * q.y) * tanh, n);
            var z = zv;
            if (abs(ray) > 1e-3) { z = clamp(flat_ / ray, zv * 0.4, zv * 1.6); }
            z = max(z * 0.985 - 0.02, LS_NEAR);
            let uv = vec2f(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
            if (k < 8) {
                let there = a * LS_NEAR / max(a - textureLoad(local_shadow_tex, vec2i(uv * LS_RES), i32(layer), 0), 1e-4);
                if (there < z) {
                    hit += 1.0;
                    near += there;
                }
            } else {
                soft += textureSampleCompareLevel(local_shadow_tex, shadow_sampler, uv, i32(layer), a * (z - LS_NEAR) / z);
            }
        }
        return soft * 0.125;
    }
    let flat_ = dot(p, n);
    var vis = 0.0;
    for (var k = 0; k < 4; k++) {
        let a2 = ang + f32(k) * 1.5707963;
        let q = clamp(uv0 + vec2f(cos(a2), sin(a2)) * rad, vec2f(-0.999), vec2f(0.999));
        let ray = dot(ax[0] + (ax[1] * q.x + ax[2] * q.y) * tanh, n);
        var z = zv;
        if (abs(ray) > 1e-3) { z = clamp(flat_ / ray, zv * 0.9, zv * 1.1); }
        z = max(z * 0.998 - 0.005, LS_NEAR);
        let uv = vec2f(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
        vis += textureSampleCompareLevel(local_shadow_tex, shadow_sampler, uv, i32(layer), a * (z - LS_NEAR) / z);
    }
    return vis * 0.25;
}

// Snow on foliage, 0..1, from the snow lying at the place (0..1) and the shading normal's rise. Unlike the ground's
// rule (a threshold on the facing, below) it is linear in the normal wherever it does not clip, so a far tree whose
// normals are averaged (a coarse LOD, an impostor's mip, the canopy layer's domes) keeps the mean snow of the boughs
// it stands for: near meshes, impostors and the far canopy agree at every distance. Upper boughs and crown tops
// carry the most; some needles always show through.
fn tree_snow(lying: f32, n_up: f32, sky: f32) -> f32 {
    return clamp(0.35 + 0.75 * n_up, 0.0, 1.0) * smoothstep(0.15, 0.6, sky) * min(lying * 1.6, 1.0) * 0.85;
}

// Full shading for an opaque or foliage surface. `rel` is camera-relative
// position, `frag` the fragment's pixel position. Fog is not applied.
// Winter snow lying at the place being lit, 0..1; below 0: the camera's (G.season_c.y). The terrain sets it.
var<private> g_place_snow: f32 = -1.0;
// Fallen snow (weather.rs Snowpack) on the surface being lit. How much of it stays on this kind of thing: 1 as on open
// ground, 0 none (something that moves, or whose material draws the snow itself).
var<private> g_snow_hold: f32 = 1.0;
// How white it is, both kinds of snow in one, where the material knows better than `lit` (streets): 0..1, below 0: not set.
var<private> g_snow_set: f32 = -1.0;
// Its colour next to that of clean snow: grey where wheels and shoes have been.
var<private> g_snow_tint: vec3f = vec3f(1.0);
// What `lit` made of it: how much of the surface the snow hides, 0..1 (the glass pass).
var<private> g_snowy: f32 = 0.0;

// Under the roof the camera stands under (src/shelter.rs)?
fn under_roof(rel: vec3f) -> bool {
    let q = vec4f(rel, 1.0);
    return all(abs(vec3f(dot(G.dry[0], q), dot(G.dry[1], q), dot(G.dry[2], q))) < vec3f(1.0));
}

// Thin snow lies in patches: `amount` (0..1, how much of the surface it hides) made white or bare spot by spot close by.
// xyz of the result: the slope of the snow's own soft relief (render frame), w: how white.
fn snow_patches(amount: f32, rel: vec3f, dist: f32) -> vec4f {
    let near = 1.0 - smoothstep(40.0, 140.0, dist);
    if (near <= 0.0) { return vec4f(0.0, 0.0, 0.0, amount); }
    let wp = wpos_from_rel(0u, rel);
    let a = vnoise3(wp, 1, 1u, 0x9a1u);
    let b = vnoise3(wp, 3, 0u, 0x9a2u);
    var q = 0.6 * a.x + 0.4 * b.x;
    if (dist < 25.0) { q += 0.3 * vnoise3(wp, 24, 0u, 0x9a3u).x * (1.0 - smoothstep(10.0, 25.0, dist)); }
    let spots = smoothstep(0.36, 0.64, amount + 0.42 * q) * smoothstep(0.0, 0.08, amount);
    return vec4f(body_rot(0u) * (a.yzw * 0.10 + b.yzw * 0.12) * near, mix(amount, spots, near));
}

/// Irradiance from the night sky (moonlit air and stars), at full night with a clear sky.
const NIGHT_SKY: vec3f = vec3f(0.056, 0.080, 0.150);
const NIGHT_TOWN: vec3f = vec3f(0.480, 0.375, 0.280);

// What a pane mirrors in place of the sky, and how much of it (0: the sky).
var<private> g_facing: vec4f = vec4f(0.0);
// Set for the outer glass of a building, which is never in a room: the rooms behind it reach right up to it.
var<private> g_outer: bool = false;
// The outside of a building (entity.wgsl): the box of a furnished room behind it reaches to the building's outline, past
// shop fronts and windows that stand back, and must not light them.
var<private> g_shell: bool = false;

/// How much sun gets down through a meadow to `deep` metres below the tops of its grass: a low sun comes a long way through
/// the blades, and their feet stand in the shade whether or not the shadow map says so (it knows no blades). Nothing under a high sun.
fn sward_sun(deep: f32) -> f32 { return exp(-0.60 * sward_path(deep, 1e3)); }
/// The metres of grass that sun comes through, where the stand ends `edge` metres away towards the sun: beside a road the light
/// comes in from the side.
fn sward_path(deep: f32, edge: f32) -> f32 {
    let y = clamp(G.sun_dir.y, 0.03, 1.0);
    return min(max(deep, 0.0) * max(sqrt(1.0 - y * y) / y - 1.0, 0.0), edge);
}

fn lit(s_in: Surface, rel: vec3f, frag: vec2f) -> vec3f {
    var s = s_in;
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
        var caust = 0.0;
        // (not where they have faded out: far off, or too deep)
        if (dist < 60.0 && wdepth < 40.0) {
            let wp = wpos_from_rel(0u, rel);
            let t = G.cam_pos.w;
            // a slow swell bends the pattern and makes it brighter in some places than others
            let sw = vnoise3(wpos_add(wp, vec3f(t * 0.12, 0.0, -t * 0.09)), 1, 1u, 73u).x;
            let c1 = vnoise3(wpos_add(wp, vec3f(t * 0.35 + sw * 0.5, t * 0.1, t * 0.22 - sw * 0.4)), 2, 0u, 71u).x;
            let c2 = vnoise3(wpos_add(wp, vec3f(-t * 0.21 - sw * 0.4, t * 0.1, t * 0.31 + sw * 0.5)), 3, 0u, 72u).x;
            let ridge = pow(1.0 - min(min(abs(c1), abs(c2)) * 2.0, 1.0), 3.0) * (0.35 + smoothstep(-0.35, 0.45, sw));
            caust = (ridge * 1.5 - 0.2) * smoothstep(0.0, 0.4, wdepth) * exp(-wdepth * 0.18) * (1.0 - smoothstep(25.0, 60.0, dist));
        }
        sun *= exp(-wdepth * WATER_EXT / max(L.y, 0.25)) * (1.0 + caust);
    }
    // planet-scale terminator: no sun where it is below the surface's own horizon
    // (ray traced where the GPU can, see rt.wgsl: -1 = the cascades alone, -2..-1 = the cascades for the
    // plants and that much terrain visibility)
    var shv = rt_sun_visibility(rel, n, dist, frag);
    // (thin leaves and blades are pushed off towards the sun, as the traced ray is: along its own normal a leaf lit from
    // behind went into its own shadow and stood black against the sky)
    let n_lit = select(n, -n, s.foliage > 0.5 && dot(n, L) < 0.0);
    if (shv >= 0.0) {
        shv = mix(1.0, shv, G.misc.z);
    } else if (shv < -1.5) {
        shv = min(shadow_soft(rel, n_lit, dist, frag), mix(1.0, shv + 2.0, G.misc.z));
    } else {
        shv = shadow_soft(rel, n_lit, dist, frag);
    }
    // (sun_open: the sun above the surface's horizon and not behind a cloud, whatever casts shadows near by)
    let sun_open = smoothstep(-0.08, 0.05, dot(s.up, L)) * s.sun_occ * cloud_shadow(rel, s.up);
    var sh = mix(s.leak, 1.0, shv) * sun_open;
    // the sky functions expect +Y up: express directions in the surface's own frame
    var nu = align_to_y(n, s.up);
    let sky_vis = sky_visibility(rel, n, frag, s.sky_vis);
    var ndl_raw = dot(n, L);
    var ndl = clamp((ndl_raw + s.wrap) / (1.0 + s.wrap), 0.0, 1.0);
    // Wet weather (G.wet.x, weather.rs Wetness: rises while it rains, dries slowly after). What is open to the sky
    // soaks up the rain: porous things (rough stone, brick, soil, bark, dry leaves) darken most, as water fills
    // their pores and light is trapped in them; glass, metal and gloss paint hardly darken. Once the pores are
    // full a film of water lies on top and smooths the highlights; it runs off steep faces. (A puddle's own
    // surface, g_puddle, is set by its material.)
    let face_up = max(dot(n, s.up), 0.0);
    let wet = min(G.wet.x * smoothstep(0.25, 0.9, s.sky_vis) * (0.35 + 0.65 * face_up) * g_soak, 1.0) * (1.0 - g_puddle) * (1.0 - g_indoors);
    // (a leaf's wax sheds the rain: it darkens a little, while soil and brick drink)
    let porous = smoothstep(0.3, 0.85, s.rough) * (1.0 - smoothstep(0.15, 0.4, s.f0)) * (1.0 - 0.8 * s.foliage);
    albedo *= mix(1.0, mix(0.86, 0.42, porous), wet);
    // (far off, a pixel covers bumps the normal does not have: the film smooths what it can see and no more, or
    // distant wet slopes glint white like snow)
    let film = smoothstep(0.3 * porous, 0.3 * porous + 0.45, wet) * (0.35 + 0.65 * face_up) * (1.0 - 0.85 * smoothstep(80.0, 600.0, dist))
        // (turf, crops and hedges hold drops, not a film: a wet lawn is dark, not milky)
        * mix(0.2, 1.0, smoothstep(0.1, 0.3, g_film));
    // snow lies on what faces the sky and is open to it: ground, rock tops, boughs. Thin cover leaves
    // steeper and sheltered spots bare first.
    // (and the winter's snow of the place: per pixel on the terrain, g_place_snow; the camera's elsewhere)
    let lying = select(G.season_c.y, g_place_snow, g_place_snow >= 0.0);
    // (ground and foliage share the sky and amount factors; tree_snow is the foliage rule written out)
    let n_up = dot(n, s.up);
    // (sky_vis, the map of the canopy, not the material's own guess: a clearing in a dense wood is white, the ferns under
    // the trees round it are not)
    var snowy = (1.0 - g_indoors) * smoothstep(0.15, 0.6, sky_vis) * min(lying * 1.6, 1.0) * mix(smoothstep(0.80 - 0.45 * lying, 0.98 - 0.30 * lying, n_up), clamp(0.35 + 0.75 * n_up, 0.0, 1.0) * 0.85, s.foliage);
    // Fallen snow (weather.rs Snowpack), by the same rules, but in patches while it is thin, and thick enough to have a
    // surface of its own.
    var snow_dn = vec3f(0.0);
    let fell = snow_lying() * g_snow_hold;
    if (g_snow_set >= 0.0) {
        snowy = g_snow_set * (1.0 - g_indoors) * smoothstep(0.15, 0.6, sky_vis);
        if (snowy > 0.0 && under_roof(rel)) { snowy = 0.0; }
    } else if (fell > 0.0 && g_indoors < 1.0) {
        var white = (1.0 - g_indoors) * smoothstep(0.15, 0.6, sky_vis) * min(fell * 1.6, 1.0) * mix(smoothstep(0.80 - 0.45 * fell, 0.98 - 0.30 * fell, n_up), clamp(0.35 + 0.75 * n_up, 0.0, 1.0) * 0.85, s.foliage);
        if (white > snowy && s.foliage < 0.5) {
            if (under_roof(rel)) {
                white = 0.0;
            } else {
                let p = snow_patches(white, rel, dist);
                white = p.w;
                snow_dn = p.xyz;
            }
        }
        snowy = max(snowy, white);
    }
    albedo = mix(albedo, vec3f(0.86, 0.88, 0.92) * g_snow_tint, snowy);
    g_snowy = snowy;
    if (snowy > 0.0 && s.foliage < 0.5) {
        // it hides what it lies on: the joints, the gloss and the lacquer
        let deep = snowy * smoothstep(0.004, 0.06, max(G.snowpack.x, 0.05 * G.season_c.y));
        // (level ground under a few centimetres is a new, smooth ground)
        let level = smoothstep(0.80, 0.97, n_up);
        n = normalize(mix(n, mix(normalize(n + s.up * 0.8), s.up, level), mix(0.7, 0.93, level) * deep) - (snow_dn - n * dot(snow_dn, n)) * deep);
        nu = align_to_y(n, s.up);
        ndl_raw = dot(n, L);
        ndl = clamp((ndl_raw + s.wrap) / (1.0 + s.wrap), 0.0, 1.0);
        s.ao = mix(s.ao, max(s.ao, 0.9), deep);
        s.coat.x *= 1.0 - snowy;
        s.sheen *= 1.0 - snowy;
    }
    // (snow on a metal roof is snow: no mirror under it)
    let f0 = mix(s.f0, 0.03, snowy);
    g_metal = mix(g_metal, vec3f(1.0), snowy);
    var rough = mix(mix(s.rough, min(s.rough, mix(0.07, 0.3, porous)), film * 0.85), mix(0.8, 0.5, G.snowpack.z * step(0.001, G.snowpack.x)), snowy);
    // Further off than its stones can be seen, a wet road still has its dips and humps: they cut the light of a lamp
    // into short bars across the streak. So part of the film's roughness is given back as a normal that tilts from
    // spot to spot, in spots of about a pixel or more.
    let bumps = film * porous * g_film * smoothstep(0.9, 0.98, face_up) * smoothstep(5.0, 14.0, dist) * (1.0 - smoothstep(90.0, 180.0, dist)) * (1.0 - snowy)
        // (by day it is the whole sky that lies on the road, and the dips stood in it like waves on a lake)
        * mix(0.15, 1.0, G.style.y);
    // (so little of it by day that nobody sees it)
    if (bumps > mix(0.151, 0.02, smoothstep(0.0, 0.15, G.style.y))) {
        n = wet_bumps(n, rel, dist, max(dot(n, v), 0.04), bumps);
        rough = mix(rough, min(rough, 0.22), bumps);
    }
    let nov = max(dot(n, v), 1e-3);
    let ss = screen_gi(rel);
    // inside a furnished room its own lamps and windows light everything, not the sky's estimate (roomlight.rs)
    var in_room = 0.0;
    if (!g_outer && !g_shell) { in_room = room_find(rel + s.n * 0.06, s.up); }
    let room_sun = sun * s.sun_occ;

    // Shading models of characters and props (Settings skin_sss, hair_shading, material_layers: G.shade)
    let model = s.shade & 15u;
    let skin = model == SHADE_SKIN && G.shade.x > 0.5;
    let hair = model == SHADE_HAIR && G.shade.y > 0.5;
    let eye = model == SHADE_EYE;
    // the normal the shine sees: skin's pores and an eye's cornea, where n is the softer one of the light beneath
    let ns = select(n, s.tangent, skin || eye);
    let nov_s = select(nov, max(dot(ns, v), 1e-3), skin || eye);
    // (a nostril or the corner of a mouth sees neither the sky nor much of the sun to mirror: Lagarde's rule)
    let shine = select(1.0, clamp(pow(nov_s + s.ao, exp2(-16.0 * rough - 1.0)) - 1.0 + s.ao, 0.0, 1.0), skin || eye);
    // the occlusion of hair (cards carry it per vertex): light hair scatters light on into the strands beneath
    // (Marschner's multiple scattering), so the deeper strands of blond or grey hair stay lit, while dark hair
    // absorbs it and only its outer strands show. The surface's own occlusion, eased by the hair's brightness.
    let s_ao = select(s.ao, mix(s.ao, 1.0, min(sqrt(max(dot(albedo, vec3f(0.2126, 0.7152, 0.0722)), 0.0)) * 0.75, 1.0)), hair);
    let coat = select(0.0, clamp(s.coat.x, 0.0, 1.0), (s.shade & SHADE_COAT) != 0u && G.shade.z > 0.5);
    // (wet cloth loses its sheen: the water fills the pile)
    let sheen = select(vec3f(0.0), s.sheen, (s.shade & SHADE_SHEEN) != 0u && G.shade.z > 0.5) * (1.0 - 0.85 * wet);
    // what reaches the layers under a clear coat (Fresnel at the view angle) and under a sheen
    let base_keep = (1.0 - coat * fresnel(g_coat_f0, nov)) * (1.0 - 0.2 * max(sheen.r, max(sheen.g, sheen.b)));

    // direct diffuse
    var col = albedo * sun * ndl * sh;
    if (skin) {
        col = albedo * sun * skin_diffuse(ndl_raw, sh, s.sss, s.coat.w);
        // peach fuzz: fine hairs stand out at the silhouette and catch the sun from behind
        let fz = pow(1.0 - nov, 4.0) * smoothstep(-0.55, 0.3, ndl_raw) * s.sss.w * s.ao;
        col += (albedo * 0.5 + 0.10) * sun * sh * fz * 0.55;
    } else if (hair) {
        // strands lit from the side still glow: Kajiya-Kay's diffuse, wrapped a quarter round, and least where the light
        // comes along the strand
        // (the strands above shade those below: half the cards' occlusion, the shadow map has the rest)
        let tl = dot(s.tangent, L);
        col = albedo * sun * clamp(ndl_raw * 0.75 + 0.25, 0.0, 1.0) * (0.5 + 0.5 * sqrt(max(1.0 - tl * tl, 0.0))) * sh * mix(1.0, s_ao, 0.5);
    }

    // direct specular (GGX)
    let ndl_s = max(dot(ns, L), 0.0) * select(1.0, smoothstep(-0.05, 0.1, ndl_raw), skin || eye);
    if (ndl_s > 0.0 && !hair) {
        let h = normalize(v + L);
        // (the sun's disc is half a degree wide: a wet eye still shows it as a spot, not a point)
        let a = max(rough * rough, select(0.02, 0.006, eye));
        // rough surfaces never reach a mirror-like grazing reflection: cap the Fresnel rise by smoothness
        let fr = fresnel_tinted(f0, rough, max(dot(v, h), 0.0));
        let noh = max(dot(ns, h), 0.0);
        var spec = d_ggx(noh, a) * v_smith(nov_s, ndl_s, a) * fr;
        if (skin) {
            // skin's two lobes: the oily film's sharp sheen over the broad one of the skin's own relief
            let a2 = max(a * 0.4, 0.02);
            spec = mix(spec, d_ggx(noh, a2) * v_smith(nov_s, ndl_s, a2) * fr, 0.14);
        }
        col += sun * PI * min(spec, vec3f(select(8.0, 60.0, eye))) * ndl_s * sh * s.ao * shine;
    }
    if (hair) {
        col += sun * PI * hair_spec(s.tangent, n, v, L, rough, s.sss, albedo, s.coat.x) * clamp(ndl_raw + 0.3, 0.0, 1.0) * sh * s_ao;
    }
    // light through thin skin (ears, nostrils, fingers against the sun) and through hair: how much of the body
    // lies between the point and the sun is read from the shadow map (the depth of the first surface the sun
    // meets there), and the light that crosses it is reddened by the skin's scattering lengths
    if ((skin || hair) && ndl_raw < 0.3) {
        let gap = shadow_gap(rel, n, dist);
        if (gap >= 0.0) {
            // (skin: a quarter of the scattering lengths, so an ear's 6 mm lets through a little red and a cheek's
            // chord of centimetres nothing; hair: a centimetre of strands)
            let mfp = select(vec3f(1.0), max(s.sss.rgb * 0.25, vec3f(0.01)), skin);
            // (a point in the shade lies at least 5 mm into skin: the map's texels, a few centimetres, cannot tell an
            // ear's thickness from nothing at its edges)
            let through = exp(-max(gap, select(0.0, 0.005, skin)) * 100.0 / mfp);
            // (skin: only thin parts, which are the curved ones: an ear's faces curve at 30/m and more, a head at 10,
            // a neck or a chin at about 20; a chord past the terminator of anything broader is the body's own shadow.
            // And only faces turned from the sun: a face towards it that is in shadow is shaded by something else
            // (the chin, a collar, hair cards a few millimetres off the neck), and the gap the map gives is air, not
            // skin: that lit the neck under the hair and the throat under the chin red-orange. skin_transmission in
            // src/pbr.rs is the same weight, tested.)
            let k = select(pow(max(dot(-v, L), 0.0), 4.0) * 0.3 * s.sss.z, clamp(-ndl_raw * 2.0, 0.0, 1.0) * s.sss.w * smoothstep(24.0, 40.0, s.coat.w), skin);
            // (only where the point is in shadow: a lit face is the first surface itself)
            col += albedo * through * sun * sun_open * k * (1.0 - clamp(shv, 0.0, 1.0));
        }
    }

    // light transmitted through thin leaves, strongest looking towards the sun
    let tr = max(s.trans.r, max(s.trans.g, s.trans.b));
    if (tr > 0.0) {
        let back = clamp(-ndl_raw * 0.7 + 0.3, 0.0, 1.0);
        let fwd = pow(max(dot(-v, L), 0.0), 3.0);
        col += s.trans * sun * sh * (back * 0.8 + fwd * 1.5);
    }

    // sky light, canopy-filtered light, and screen-space bounce
    // (leaves let light through and past them: what hides the sky from a crown hides less of it than a wall would. And the
    // light of a room knows its corners and furniture already: what the screen adds there is the shade of small things)
    // (hair is a heap of cards a millimetre apart, and carries its own shade: the screen's drew a dark rim round every lock,
    // so that short hair looked like scales wherever the sun was not on it)
    // (cloth on people has the shade of its folds in its own occlusion, and pale cloth lights its own folds (Jimenez 2016,
    // multiple bounces). The screen's shade, made deep for cars on a street, lay on a white sleeve beside its wearer as soot)
    let cloth = !skin && !hair && !eye && (s.shade & SHADE_SHEEN) != 0u;
    var shut = ss.a;
    if (cloth) {
        let k = clamp(dot(albedo, vec3f(0.2126, 0.7152, 0.0722)), 0.0, 0.9);
        let a = pow(clamp(ss.a, 0.0, 1.0), 0.6);
        shut = clamp(max(a, ((a * (2.0404 * k - 0.3324) - 4.7951 * k + 0.6417) * a + 2.7552 * k + 0.6903) * a), 0.0, 1.0);
    }
    // (nor does it know an eye from a hole between two lids: what those leave of the sky the eye carries itself)
    let seen = mix(1.0, shut, select(select(select(1.0, 0.35, skin), 0.55, hair), 0.15, eye));
    var occ = s_ao * mix(mix(seen, sqrt(seen), s.foliage), 0.3 + 0.7 * sqrt(seen), in_room);
    // (what looks down on a face, under the brow, the nose and the chin, does not see the open ground but the cheeks, the
    // chest and the ground in the body's own shadow: lit like the rest, a face at noon was flat)
    if (skin) { occ *= 1.0 - 0.42 * smoothstep(0.05, 0.85, -nu.y); }
    // (the white of an eye is wet, pale and lets light through: what comes in beside the iris and off the lids goes round in it.
    // Under lids drawn together against the sun both eyes were black slots)
    if (eye) { occ = mix(occ, sqrt(occ), 0.5); }
    // sky light that reaches a shaded surface has been filtered by leaves on the way
    let sky_tint = mix(vec3f(0.97, 1.0, 0.72), vec3f(1.0), sky_vis);
    // A surface that does not face straight up sees ground instead of sky over part of
    // its hemisphere: less blue sky light, and warm light bounced off the lit ground.
    let down = 0.5 - 0.5 * nu.y;
    // (in a room the light comes back from plaster and floors, not from soil and leaves: no green ceilings)
    // (nor are pavements soil: on pale clothes in a street every fold that looked down was orange, like a stain)
    let worn = skin || eye || hair || (s.shade & SHADE_SHEEN) != 0u;
    let ground_alb = mix(vec3f(0.17, 0.15, 0.085), vec3f(0.15, 0.145, 0.135), max(g_indoors, select(0.0, G.world.w, worn)));
    // (a room replaces all of this estimate: deep inside one it is not worked out)
    let outside = in_room < 1.0 || G.rt_off.w > 0.5;
    var amb = vec3f(0.0);
    var gi = vec4f(0.0);
    // (what the ground outside sends back; smooth surfaces, skin and eyes mirror it below)
    var ground_irr = vec3f(0.0);
    var road_sun = 1.0;
    var road_rot = mat2x2f(1.0, 0.0, 0.0, 1.0);
    var night_all = vec3f(0.0);
    let sd = sky_day(s.up);
    if (outside) {
    let leaves = canopy_light(sky_vis);
    let around = mix(leaves, vec3f(dot(leaves, vec3f(0.3, 0.6, 0.1))), g_indoors);
    ground_irr = sun * max(dot(s.up, L), 0.0) * mix(0.22, 1.0, sky_vis)
        + sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL * sky_vis;
    // a moonlit and starlit sky: at night the dome itself still glows faintly blue, so what the moon
    // does not reach is dim but readable instead of black (and the exposure no longer has to blow the
    // moonlit patches out to find something to show)
    // (in a town it is the lamps' light come back from the haze and the walls, warm and grey, that fills the shade)
    // (it stays in the streets: high walls get little of it, and hills kilometres off next to none)
    let town = G.swell2.z * g_town * mix(1.0, 0.25, smoothstep(1000.0, 5000.0, dist));
    let night = mix(NIGHT_SKY, NIGHT_TOWN, town) * ((0.75 + 0.25 * G.sky_fx.w) * G.style.y * G.space.y * night_seen());
    ground_irr += night * sky_vis;
    night_all = night;
    var down_irr = ground_irr;
    if (g_street > 0.0) {
        // (the road beside a car lies in the car's own shadow on one side, in that of the houses in many a street)
        let nf = n - s.up * dot(n, s.up);
        let foot = rel - s.up * (g_high - 0.05);
        // (light from the road is a blur of metres: no edge of a shadow shows in it)
        let turn = 6.2831853 * ign(frag);
        road_rot = mat2x2f(cos(turn), sin(turn), -sin(turn), cos(turn));
        road_sun = 0.5 * (road_lit(foot + nf * 1.3, s.up, 0.8, 2, road_rot) + road_lit(foot + nf * 3.6, s.up, 1.2, 2, road_rot));
        road_sun = min(road_sun, 1.0 - 0.6 * own_shade(n, L, s.up, 1.0));
        down_irr -= sun * max(dot(s.up, L), 0.0) * mix(0.22, 1.0, sky_vis) * (1.0 - road_sun);
    } else if (worn && dist < 60.0) {
        // (whoever stands in the shade of a house has shaded ground round them too: no sun comes up from it)
        let nf = n - s.up * dot(n, s.up);
        let turn = 6.2831853 * ign(frag);
        let lit = road_lit(rel + nf * 1.2, s.up, 1.6, 1, mat2x2f(cos(turn), sin(turn), -sin(turn), cos(turn)));
        down_irr -= sun * max(dot(s.up, L), 0.0) * mix(0.22, 1.0, sky_vis) * (1.0 - lit) * (1.0 - smoothstep(40.0, 60.0, dist));
    }
    amb = (sky_ambient(nu) * sky_vis * sky_tint * (1.0 - 0.45 * down)
        + around + ground_alb * down_irr * down) * sd;
    // traced global illumination where the light probes reach (rt.wgsl gi_ambient): sky, shade under the
    // trees and light bounced off the ground and the leaves, all from rays instead of the estimate above
    gi = gi_ambient(rel, n);
    // (AUTBOT_GI_DEBUG=1: the probes' light alone, red where none reach; 2: the estimate it replaces)
    if (G.rt_off.w > 0.5 && G.rt_off.w < 2.5) { return select(amb, gi.rgb + vec3f(0.3 * (1.0 - gi.w), 0.0, 0.0), G.rt_off.w < 1.5); }
    if (gi.w > 0.0) {
        amb = mix(amb, gi.rgb, gi.w);
    }
    // The eye and a camera both take the shade of a clear day for a cool grey, not for the blue of the sky that lights
    // it: most of that blue goes, more where the light is a small share of the sky (between tall walls).
    let amb_l = dot(amb, vec3f(0.2126, 0.7152, 0.0722));
    let blue = clamp((amb.b - amb.r) / max(amb.b, 1e-4), 0.0, 1.0);
    amb = mix(amb, amb_l * vec3f(0.97, 1.0, 1.055), 0.78 * smoothstep(0.05, 0.45, blue) * (1.0 - G.style.y));
    // (and no green ceilings from the light of the lawn outside)
    amb = mix(amb, dot(amb, vec3f(0.27, 0.62, 0.11)) * vec3f(1.02, 1.0, 0.95), 0.7 * g_indoors);
    if ((s.shade & SHADE_SHEEN) != 0u) {
        // Light that has come through leaves or off a lawn is greener than daylight. A camera's white balance and the
        // eye take most of that out of cloth; left in, a grey cardigan under a tree is a green cardigan.
        let green = max(amb.g - (amb.r + amb.b) * 0.5, 0.0) * 0.8;
        amb += vec3f(0.62, -0.38, 0.62) * green;
    }
    // the night's own light (above). A town's comes from the walls and the road as much as from the haze, so it reaches
    // sides and undersides; and what leaves hide from the sky still gets the part that comes through and past them
    // (canopy_light by day): without it street trees were black cut-outs. (Light goes on from leaf to leaf: the gaps
    // between them darken a crown less than `occ`, made for walls and furniture, says.)
    // (close by only: from some way off a crown is one soft shape whose shade is part of its colour, and a far shore of
    // trees lit through and through stood there yellow-green as if by day)
    let close = 1.0 - smoothstep(40.0, 160.0, dist);
    let through = mix(1.0, 1.0 / sqrt(max(occ, 0.1)), s.foliage * close);
    night_all *= 0.6 * close;
    amb += night * through * (sky_vis * sky_tint * mix(0.55 + 0.45 * nu.y, 0.75 + 0.25 * nu.y, town * mix(1.0, close, s.foliage)) + (1.0 - sky_vis) * 0.32 * (1.0 - g_indoors) * mix(1.0, close, s.foliage));
    // lightning: for a moment the whole cloud base is a cold white lamp
    amb += vec3f(0.72, 0.84, 1.0) * (G.inertial0.w * 5.0 * sky_vis * (0.45 + 0.55 * max(nu.y, 0.0)));
    }
    var room_e = vec3f(0.0);
    if (in_room > 0.0) {
        room_e = room_light(rel, n, s.up, room_sun);
        amb = mix(amb, room_e, in_room);
    }
    col += albedo * (amb * occ + ss.rgb * s.ao * (1.0 - gi.w) * (1.0 - 0.7 * in_room));
    if (tr > 0.0) {
        // (a leaf hands on the sky behind it as it does the sun: under a grey sky that is half of what lights a crown)
        col += s.trans * (sky_ambient(-nu) * sd + night_all) * sky_vis * occ * mix(0.5, 1.6, s.foliage);
    }

    // lamps, torches and fires (skin and hair wrap their light a little further round)
    let lwrap = select(select(s.wrap, 0.33, hair), max(s.wrap, 0.3 * s.sss.w), skin);
    if (coat > 0.0) { g_coat = vec2f(coat, s.coat.y * s.coat.y + 0.5 * s.coat.w * dist * G.screen.w); }
    col += local_lights(albedo, n, v, rel, rough, f0, lwrap, frag, s.up, in_room) * s.ao;

    // sky reflection
    let r = align_to_y(reflect(-v, ns), s.up);
    // (in a room it is the ceiling and walls that shine back, not the clouds: what is left of the sky is what its windows let in)
    var env = vec3f(0.0);
    var env_coat = vec3f(0.0);
    var env_sky = vec3f(0.0);
    if (in_room < 1.0) {
        env_sky = sky_env_rough(normalize(vec3f(r.x, max(r.y, 0.02), r.z)), rough) * G.sun_color.w * (1.0 - 0.88 * g_indoors);
        // (below the horizon a smooth surface mirrors the ground, not the sky: the dark line along a car's flank, the
        // street in a shop window's lower half. What stands along the horizon, houses and trees, is dark as well.
        // Rough ones keep the estimate they always had.)
        var road_irr = ground_irr;
        var coat_irr = ground_irr;
        if (g_street > 0.0) {
            let w = reflect(-v, n);
            let fall = max(-dot(w, s.up), 0.02);
            let far = g_high / fall * sqrt(max(1.0 - fall * fall, 0.0));
            let level = sun * max(dot(s.up, L), 0.0) * mix(0.22, 1.0, sky_vis);
            // (the clear coat shows where the shadow ends, softly, for steel is not a flat mirror; the flakes under it a blur)
            let spot = rel + w * min(g_high / fall, 25.0);
            let there = min(road_lit(spot, s.up, 0.1 + 0.14 * min(far, 8.0), 4, road_rot), 1.0 - own_shade(n, L, s.up, far));
            coat_irr -= level * (1.0 - mix(there, road_sun, 0.4));
            road_irr -= level * (1.0 - 0.5 * (there + road_sun));
            // (and the fronts over there stand in the same shade, but for their upper floors)
            ground_irr -= level * 0.6 * (1.0 - road_sun);
            // (by night the lamps light the road and the fronts it mirrors more than the shade between them, `night` above)
            let lamps = mix(NIGHT_SKY, NIGHT_TOWN, G.swell2.z * g_town) * (0.7 * G.style.y * G.space.y);
            road_irr += lamps;
            coat_irr += lamps;
            ground_irr += lamps;
        }
        var env_low = ground_mirror(r, road_irr) * (1.0 - g_indoors);
        var coat_low = ground_mirror(r, coat_irr) * (1.0 - g_indoors);
        if (g_street > 0.0 && g_lane > 0.0 && r.y < 0.1) {
            env_low *= road_marks(rel, reflect(-v, n), n, s.up, rough);
            coat_low *= road_marks(rel, reflect(-v, n), n, s.up, select(rough, s.coat.y, s.coat.x > 0.0));
        }
        var env_base = env_sky;
        if (g_street > 0.0) {
            // (a car in a street mirrors its trees and houses against the sky)
            let w = reflect(-v, n);
            let st = street_mirror(rel, w, r.y, min(rough, 0.5), ground_irr, dot(L, w));
            env_base = mix(env_sky, st.rgb, st.a * (1.0 - smoothstep(0.45, 0.8, rough)));
            env_sky = mix(env_sky, st.rgb, st.a);
            if (coat > 0.0) {
                // (the varnish over the flakes is a mirror: it shows houses, lamps and clouds with their edges, and with the
                // flakes' blur alone a car had no shine but the sun's)
                // (rain on the varnish breaks the picture up: no hard outline of a house between the drops)
                let sharp = street_mirror(rel, w, r.y, clamp(s.coat.y + 0.17 * G.wet.x, 0.03, 0.5), ground_irr, dot(L, w));
                let over = sky_env_rough(normalize(vec3f(r.x, max(r.y, 0.02), r.z)), s.coat.y) * G.sun_color.w * (1.0 - 0.88 * g_indoors);
                env_sky = mix(over, sharp.rgb, sharp.a);
            }
        }
        // (the flakes under a car's clear coat mirror the street too, as a blur)
        let keep = 1.0 - select(smoothstep(0.2, 0.5, rough), smoothstep(0.45, 0.8, rough), g_street > 0.0);
        env = mix(env_base, env_low, below_horizon(r.y, rough) * keep);
        env_coat = mix(env_sky, coat_low, below_horizon(r.y, s.coat.y)) * sky_vis * sd;
    }
    var refl = env * occ * sky_vis * sd;
    // (office glass sees the houses across the street, entity.wgsl `facing_houses`, where no ray finds the real ones)
    refl = mix(refl, g_facing.rgb * occ, g_facing.a);
    if (skin || eye) {
        // (what looks down mirrors the ground, not the horizon: the underside of a nose, the lower half of an eye)
        refl = mix(ground_alb * ground_irr * sd * occ, env_sky * occ * sky_vis * sd, smoothstep(-0.25, 0.2, r.y)) * shine;
    }
    if (in_room > 0.0) {
        let rr = reflect(-v, n);
        // (what is matt mirrors the room as one blur, much like the light it gets: no need to look the room up again)
        var seen = room_e * 0.5;
        if (rough < 0.6) { seen = room_mirror(rel, rr, rough, s.up); }
        refl = mix(refl, seen * occ, in_room);
        if (coat > 0.0) { env_coat = mix(env_coat, room_mirror(rel, rr, s.coat.y, s.up), in_room); }
    }
    // Ray-traced reflections (rt.wgsl rt_reflection, GPUs that ray trace with rt_reflections on): every glossy surface
    // near the camera (the clear coat counts by its own roughness) mirrors the scene along one ray spread over its
    // lobe; where the ray escapes, what the screen-space march finds (things outside the acceleration structure: far
    // hills, plants beyond its reach), else the sky. Leaves and blades (thin, foliage) keep the sky.
    // What is glossy is judged by the surface's own roughness, before the rain smoothed it: rain does not turn brick,
    // turf or a painted frame into a mirror. A wet surface instead carries a film of water (rt_refl_film), on the level
    // parts of what holds one (g_film: roads, paving, roofs; little on turf): the share of its reflection the film
    // makes shows the scene instead of the sky. Either way the traced light only replaces the sky the reflection
    // would have shown, and keeps that reflection's Fresnel weight (env_brdf below), so a wet road mirrors the
    // buildings strongly at a grazing angle and hardly at all looking straight down.
    let thin = s.foliage > 0.5 || s.wrap > 0.0 || !RT_REFLECT;
    let rough_dry = mix(s.rough, 0.8, snowy);
    let film_w = rt_refl_film(film, g_film, face_up, snowy);
    let w_dry = rt_refl_weight(rough_dry, dist);
    let w_film = film_w * rt_refl_weight(RT_FILM_ROUGH, dist);
    let w_base = select(max(w_dry, w_film), 0.0, thin);
    let w_coat = select(0.0, rt_refl_weight(s.coat.y, dist), coat > 0.0 && !thin);
    // a puddle near the camera mirrors the scene too (houses, cars, trees, lamps), where the screen or the
    // ray tracer can tell what the reflected ray meets; the sky elsewhere
    let mirror = g_puddle * (1.0 - smoothstep(0.25, 0.65, rough)) * (1.0 - smoothstep(50.0, 80.0, dist));
    if (max(w_base, w_coat) > 0.0) {
        // (the film's lobe is the water's, sharper than the wet surface's own: a street mirrors the lamps as streaks)
        let rr = select(select(rough, min(rough, RT_FILM_ROUGH), w_film > w_dry), min(rough, s.coat.y), w_coat > w_base);
        let d = rt_refl_dir(n, v, rr, frag);
        var sc = rt_reflection(rel + s.n * (0.03 + dist * 0.001), d, G.rt.w, 0.4 + dist * 0.005);
        if (sc.a < 1.0) {
            let m = reflect_scene(rel, d, frag);
            sc = vec4f(m.rgb, m.a);
        }
        refl = mix(refl, sc.rgb, sc.a * w_base);
        env_coat = mix(env_coat, sc.rgb, sc.a * w_coat);
        if (G.rt_off.w > 2.5) { return vec3f(w_base, select(0.0, 1.0, g_rtr_src == 1u), select(0.0, 1.0, g_rtr_src == 2u)); }
    } else {
        // The wet road round the puddles mirrors the houses beside it as a blur, and a puddle does where the search for the
        // very thing it shows finds nothing. (One way for both: a road that looked its street up differently left a pale
        // ring round each puddle; left with the open sky, road and puddles were as pale as the fog.)
        let film_k = select(film_w * smoothstep(0.05, 0.2, film_w), 0.0, s.foliage > 0.5 || s.wrap > 0.0 || g_outer);
        let cover = min(film_k + mirror, 1.0);
        if (cover > 0.03) {
            var sc = film_mirror(rel, s.up, frag, dist, mix(1.0, mix(0.15, 0.55, g_stir), min(mirror * 1.5, 1.0)));
            // (at the faint rim of a puddle nobody sees what it mirrors)
            if (mirror > 0.03) {
                var own = scene_reflection(rel, reflect(-v, n), s.n, frag, dist);
                // Rain breaks a mirror up: more of the soft image shows, and no single look is much brighter than it. (A tail
                // lamp lay in a puddle as a red blot with a jagged edge; its streak is drawn by local_lights.)
                let rainy = clamp(G.wet.z * 1.5, 0.0, 1.0);
                if (rainy > 0.0 && sc.a > 0.3) {
                    let most = 1.8 * max(sc.r, max(sc.g, sc.b)) / max(max(own.r, max(own.g, own.b)), 1e-6);
                    own = vec4f(own.rgb * mix(1.0, min(most, 1.0), rainy), own.a);
                }
                let k = own.a * (mirror - 0.03) / 0.97 / cover * (1.0 - mix(0.5 * rainy, 0.85, g_stir));
                sc = vec4f(mix(sc.rgb, own.rgb, k / max(k + sc.a * (1.0 - k), 1e-3)), k + sc.a * (1.0 - k));
            }
            refl = mix(refl, sc.rgb, sc.a * cover);
            refl *= mix(1.0, g_sheen, film_k * (1.0 - mirror));
        }
    }
    if (G.rt_off.w > 2.5) { return vec3f(0.03, 0.03, 0.03 + mirror * 0.5); }
    // (a leaf seen edge-on is veined, cupped and downy, no mirror: rosettes lying in the grass showed the blue sky)
    var refl_w = env_brdf(f0, rough, mix(nov_s, max(nov_s, 0.45), s.foliage)) * (1.0 - rough * 0.6);
    if (hair) {
        // hair: the sky in the strands is the R lobe's (white, the same strength as the sun's highlight), seen
        // through the strands above (the occlusion once more: a strand deep in the hair sees little sky, and that
        // matters most for dark hair, whose own colour is nearly black). Card normals point out of the head, so
        // the crown and the silhouette are seen at grazing angles: Fresnel is not allowed to climb to a mirror
        // there, or every layer of cards reflects the whole sky and black hair turns grey.
        refl_w = env_brdf(f0, rough, max(nov, 0.4)) * (1.0 - rough * 0.6) * s.sss.z * 0.42 * s_ao;
    }
    if (dot(sheen, sheen) > 0.0 && coat <= 0.0) {
        // (matt cloth is threads that shade one another: it mirrors no sky as a wall of the same roughness would. On navy that
        // mirror was brighter than the cloth itself, and where a jacket turned from the sky to the street it went black in clouds)
        refl_w *= mix(1.0, 0.4, smoothstep(0.55, 0.8, rough));
    }
    // (the part that grows towards a grazing angle stays white, whatever colour the metal has)
    let edge_w = min(env_brdf(0.0, rough, mix(nov_s, max(nov_s, 0.45), s.foliage)) * (1.0 - rough * 0.6), refl_w);
    col += refl * mix(vec3f(edge_w), vec3f(refl_w), g_metal);
    if (eye) {
        // the catchlight: whatever is bright in front of a face (the open sky past the brow, a window, a pale wall)
        // stands in the cornea as a small sharp spot, up and to the light's side. Neither the brows' solid cards nor
        // one ray of reflection a pixel would leave it steady, so it has a place of its own.
        let lit_side = normalize(L - s.up * dot(L, s.up) + v * 0.01);
        let toward = normalize(v * 0.8 + s.up * 0.62 + lit_side * 0.42);
        let hc = normalize(v + toward);
        // (a few metres off the spot is smaller than a pixel, and eyes went out like holes: it grows so as to stay seen)
        let far = clamp((dist - 1.2) * 0.2, 0.0, 1.0);
        let spot = smoothstep(mix(0.9940, 0.9600, far), mix(0.9985, 0.9900, far), dot(ns, hc)) * smoothstep(0.1, 0.05, s.rough);
        col += (amb * 0.9 + sun * sh * 0.35) * spot * mix(s.ao, 1.0, 0.5 * far);
    }
    // (the sky in the peach fuzz at the silhouette)
    if (skin) { col += (albedo * 0.5 + 0.08) * amb * occ * (pow(1.0 - nov, 3.5) * 0.35 * s.sss.w); }
    if (coat > 0.0 || dot(sheen, sheen) > 0.0) {
        col = col * base_keep + lit_layers(coat, s.coat.y, sheen, s.coat.z, n, v, L, sun * sh * s.ao, env_coat, amb * occ, nov, occ);
    }
    return col;
}

// How much of what a surface of this roughness mirrors in a direction `y` (its height over the horizon, -1..1) lies
// below the skyline: far houses, trees and hills stand some 3 degrees over the horizon.
fn below_horizon(y: f32, rough: f32) -> f32 {
    let w = 0.02 + rough * 0.5;
    return 1.0 - smoothstep(0.045 - w, 0.045 + w, y);
}

// What lies below the skyline, seen in a mirror: the lit ground (grey as a street is, a little brown), darker and
// greener towards the horizon, where walls and trees turn their shaded sides to the eye. `irr`: the light on level
// ground.
fn ground_mirror(r: vec3f, irr: vec3f) -> vec3f {
    let far = smoothstep(-0.22, 0.0, r.y);
    let alb = mix(vec3f(0.165, 0.158, 0.145), vec3f(0.062, 0.066, 0.056), far);
    // (`ground_irr` holds the light as `amb` counts it: irradiance over pi, so times the colour is what one sees)
    return alb * irr;
}

// The normal of a wet road that keeps its dips and humps at a distance (lit): `cosv` how squarely it is seen. Two sizes
// of the same noise are blended, so nothing jumps as the camera comes nearer.
fn wet_bumps(n: vec3f, rel: vec3f, dist: f32, cosv: f32, k: f32) -> vec3f {
    // (Spots as long as a pixel is along the road are many pixels wide: they drew bars across every streak, the waves of
    // a lake in a breeze. So their size lies between a pixel's width and its length: a grain, as the stones give.)
    let lv = clamp(log2(max(2.0 * dist * G.screen.w / sqrt(cosv), 0.125)) + 2.0, 0.0, 6.0);
    let lo = floor(lv);
    let wp = wpos_from_rel(0u, rel);
    let g = mix(vnoise3(wp, 8, u32(lo), 0x5e1u).yzw, vnoise3(wp, 8, u32(lo) + 1u, 0x5e1u).yzw, lv - lo);
    let t = body_rot(0u) * g;
    // (the tilt stays far under the width of the film's highlight, 0.05: at half of it the light broke up into waves)
    return normalize(n - (t - n * dot(t, n)) * (0.008 * k));
}

// How much of a street's trees and houses the surface being lit mirrors where no ray is traced for it, 0..1: the
// materials of vehicles set it (entity.wgsl), from how built up the land round the camera is (G.world.w).
var<private> g_street: f32 = 0.0;
// How curved that surface is, 1/m: what a bent mirror shows is packed closer.
var<private> g_bend: f32 = 0.0;
// How high over the road that surface is, metres.
var<private> g_high: f32 = 0.9;
// How tall the whole thing is, metres: its own shadow on the road reaches as far as that and the sun say.
var<private> g_stature: f32 = 1.5;
// 1 = a thing that stands along a street and mirrors its lines and kerbs (road_marks), 0 = one that may lie anywhere.
var<private> g_lane: f32 = 1.0;
// How much of the sun reaches the road round a point near a car, 0..1: `taps` looks at the shadow map over a disc of
// `soft` metres, turned from pixel to pixel by `rot`. (One look gave the shadow the map's own steps, and a door that is
// nearly flat shows them as large as they are.)
fn road_lit(p: vec3f, up: vec3f, soft: f32, taps: i32, rot: mat2x2f) -> f32 {
    let d = length(p);
    if (d > G.cascade_splits.w * 0.85) { return 1.0; }
    var c = 0u;
    if (d > G.cascade_splits.x) { c = 1u; }
    if (d > G.cascade_splits.y) { c = 2u; }
    if (d > G.cascade_splits.z) { c = 3u; }
    let m = G.cascade_vp[c];
    let lp = m * vec4f(p + up * (0.12 + 0.06 * f32(c * c + c)), 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    let radius = max(soft * length(vec3f(m[0].x, m[1].x, m[2].x)) * 0.5, 1.5 / f32(textureDimensions(shadow_map).x));
    var pd = POISSON;
    var lit = 0.0;
    // (opposite pairs, so few of them lie evenly round the middle)
    for (var i = 0; i < taps; i++) {
        let o = rot * pd[(i * 3) & 7] * radius;
        lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + o, c, lp.z) + textureSampleCompareLevel(shadow_map, shadow_sampler, uv - o, c, lp.z);
    }
    return mix(1.0, lit / f32(2 * taps), G.misc.z);
}
// How much of the road `far` metres out from a car's side `n` lies in the car's own shadow. The shadow of a body `g_stature`
// high reaches as far as the sun is low, on the side that looks away from it.
fn own_shade(n: vec3f, L: vec3f, up: vec3f, far: f32) -> f32 {
    let high = dot(L, up);
    let nf = n - up * dot(n, up);
    let away = -dot(nf, L - up * high) / max(length(nf), 0.05);
    let reach = g_stature * away / max(high, 0.05);
    return smoothstep(0.0, 0.15, reach) * (1.0 - smoothstep(reach * 0.6, reach * 1.3 + 0.15, far));
}
// What a car's side sees of the street it stands in, as a factor on ground_mirror: patched asphalt, the line beside
// the lane, the kerb and the paler pavement behind it, in bands along the car. `w` the mirror direction.
fn road_marks(rel: vec3f, w: vec3f, n: vec3f, up: vec3f, rough: f32) -> f32 {
    let fall = max(-dot(w, up), 0.03);
    let hit = w * (g_high / fall);
    let flat_hit = hit - up * dot(hit, up);
    let far = length(flat_hit);
    let nf = n - up * dot(n, up);
    let out = abs(dot(flat_hit, nf)) / max(length(nf), 0.05);
    // (how wide the mirror's blur and a pixel are where they meet the road; pressed steel is never quite even, which draws
    // lines out further: sharp, line and kerb ran round a door's curves as pale loops, as if it were dented)
    let soft = (0.02 + rough * 0.8 + length(rel) * 0.0008 * (1.0 + g_bend)) * far * max(far / g_high, 1.0) * 0.5 + 0.03 + 0.12 * far;
    let at = wpos_from_rel(0u, rel + hit);
    let p = vec3f(at.i % vec3i(8192)) + at.f;
    // (faint, and only in a sharp mirror: blurred they looked like smudges on the paint)
    let patches = vnoise_d(p.xz * 0.45 + p.y * 0.31, 746u).x * (1.0 - smoothstep(0.2, 0.7, soft))
        + 0.7 * vnoise_d(p.xz * 2.1 + p.y * 1.7, 747u).x * (1.0 - smoothstep(0.1, 0.5, soft));
    let line = clamp(0.12 / soft, 0.0, 1.0) * exp(-pow((out - 1.15) / (0.07 + soft), 2.0));
    let kerb = smoothstep(4.2 - soft, 4.2 + soft, out);
    let lip = clamp(0.15 / soft, 0.0, 1.0) * exp(-pow((out - 4.1) / (0.1 + soft), 2.0));
    let k = mix(0.92, 1.4, kerb) * (1.0 + 0.16 * patches) * (1.0 - 0.3 * lip) + 1.2 * line;
    return mix(1.0, k, min(g_street, 1.0) * (1.0 - smoothstep(0.4, 1.0, abs(dot(n, up)))));
}
// How much of the light of a town's streets gets here by night: less up on a tower (facade in entity.wgsl).
var<private> g_town: f32 = 1.0;

// The trees and houses along a street, as a mirror at `rel` shows them in the render-frame direction `d` (`y`: its
// height over the horizon): a ragged dark line against the sky, on a ring `STREET_RING` metres round the mirror. It
// is laid out in the world, so it slides over a car that drives by and differs from one parked car to the next.
// rgb the light, a how much of the sky it hides. `irr` as for ground_mirror, `to_sun` the cosine to the sun.
const STREET_RING: f32 = 20.0;
fn street_mirror(rel: vec3f, d: vec3f, y: f32, rough: f32, irr: vec3f, to_sun: f32) -> vec4f {
    let flat_len = sqrt(max(1.0 - y * y, 1e-4));
    let high = max(y, 0.0) / flat_len * STREET_RING + 1.0;
    // (metres on the ring: a lobe is as wide as the square of its roughness, so varnish shows edges)
    let foot = length(rel) * 0.0008 * (1.0 + 2.0 * g_bend * STREET_RING);
    let blur = 0.12 + rough * rough * 42.0 + foot;
    // (G.world.w: up to 1 how built up the place is, above that by how much its houses are taller than a suburb's)
    let there = min(g_street, 1.0);
    let tall = max(g_street - 1.0, 0.0);
    if (high > 16.0 + tall * 50.0 + blur) { return vec4f(0.0); }
    let up = local_up(rel);
    let at = wpos_from_rel(0u, rel + (d - up * dot(d, up)) / flat_len * STREET_RING);
    let p = vec3f(at.i % vec3i(8192)) + at.f;
    // (the two axes of the body that lie flattest here)
    let u = abs(up * body_rot(0u));
    var q = p.xz;
    if (u.x > u.y && u.x > u.z) { q = p.yz; } else if (u.z > u.y) { q = p.xy; }
    let dq = (d - up * dot(d, up)) * body_rot(0u);
    var d_flat = dq.xz;
    if (u.x > u.y && u.x > u.z) { d_flat = dq.yz; } else if (u.z > u.y) { d_flat = dq.xy; }
    let lot = vnoise_d(q * 0.085, 741u).x;
    let crown = vnoise_d(q * 0.36, 742u).x;
    let leaf = vnoise_d(q * 1.7 + vec2f(high * 1.3, -high), 743u).x;
    let tree = smoothstep(-0.12, 0.12, lot + crown * 0.25 - tall * 0.35);
    // (houses keep to their plots: one height from side to side)
    let along = select(q.y, q.x, abs(d_flat.y) > abs(d_flat.x)) / 17.0;
    let plot = hash2(i32(floor(along)), i32(floor(select(q.x, q.y, abs(d_flat.y) > abs(d_flat.x)) / 60.0)), 744u);
    let storeys = f32(plot & 255u) / 255.0;
    let top = mix(4.6 + lot * 2.0 + tall * (8.0 + 42.0 * storeys * storeys), 7.5 + lot * 5.0 + crown * 3.0 + leaf * 0.9, tree) * there;
    // (a crown thins out towards its top and lets the sky through between its twigs: cut off like a roof, the line of
    // the trees ran over a dark car as if half of it were painted grey)
    let thin = tree * (1.0 - min(tall, 1.0) * 0.2);
    var hides = 1.0 - smoothstep(top - blur - 3.4 * thin, top + blur + 0.9 * thin, high + leaf * 1.5 * thin);
    // (seen towards the sun they turn their shade to the mirror)
    let lit_side = mix(0.85, 0.30, smoothstep(-0.6, 0.6, to_sun));
    let green = vec3f(0.050, 0.066, 0.027) * (1.0 + 0.55 * leaf);
    var wall = mix(vec3f(0.30, 0.27, 0.235), vec3f(0.17, 0.10, 0.075), smoothstep(-0.2, 0.2, crown)) * (0.8 + 0.2 * leaf);
    if (tall > 0.0) { wall = mix(wall, vec3f(0.12) + vec3f(0.36, 0.34, 0.31) * f32((plot >> 8u) & 255u) / 255.0, min(tall * 2.0, 1.0)); }
    // windows, storey by storey, while a pixel of the mirror can hold them; by night some are lit
    let px = blur * 0.6 + foot;
    let sharp = 1.0 - smoothstep(0.7, 2.0, px);
    let bay = vec2f(along * 17.0 / 3.1, (high - 0.9) / 3.3);
    let w = abs(fract(bay) - 0.5);
    let e = 0.02 + px * 0.3;
    let pane = (1.0 - smoothstep(0.26 - e, 0.26 + e, w.x)) * (1.0 - smoothstep(0.24 - e, 0.24 + e, w.y)) * (1.0 - tree);
    wall *= 1.0 - 0.45 * mix(0.3, pane, sharp);
    var seen = mix(wall, green, tree) * irr * lit_side;
    if (G.style.y > 0.0) {
        let on = step(0.68, hashf(i32(floor(bay.x)), i32(floor(bay.y)), 745u));
        seen += vec3f(1.0, 0.72, 0.42) * (0.35 * G.style.y * hides * (1.0 - tree) * mix(0.08, pane * on, sharp));
        // shop windows at the foot of a town's houses, lit all along but for the piers between them
        let shop = smoothstep(0.5 - e, 0.7 + e, high) * (1.0 - smoothstep(3.4 - blur * 0.5, 3.6 + blur * 0.5, high)) * (1.0 - tree) * min(tall * 8.0, 1.0);
        let open = step(0.3, hashf(i32(floor(along * 17.0 / 6.2)), 3, 748u));
        let pier = smoothstep(0.02, 0.05 + px * 0.1, 0.5 - abs(fract(along * 17.0 / 6.2) - 0.5));
        seen += vec3f(1.0, 0.86, 0.66) * (2.6 * G.style.y * shop * mix(0.6, open * pier, sharp));
        // the street lamps, some 28 m apart and 8 m up
        let post = vec2f((fract(along * 17.0 / 28.0) - 0.5) * 28.0, high - 8.0);
        let size = 0.12 + px * px;
        let lamp = min(exp(-dot(post, post) / (2.0 * size)) * 16.0 / (1.0 + 4.0 * size), 12.0) * G.style.y * there * g_town;
        seen = seen * hides + vec3f(1.0, 0.78, 0.50) * lamp;
        let cover = max(hides, min(lamp, 1.0));
        seen /= max(cover, 1e-3);
        hides = cover;
    }
    return vec4f(seen, hides);
}

// The clear coat (KHR_materials_clearcoat: car paint, varnish) and the sheen (KHR_materials_sheen: velvet, cloth)
// over a surface: the coat a second, smooth GGX lobe with its own reflection of the sky; the sheen Estevez and
// Kulla's "Charlie" lobe with Neubelt's visibility, which lights the rim of cloth. `sun_in` is the sun reaching
// the surface, `env` the sky in the mirror direction, `amb` the ambient light.
fn lit_layers(coat: f32, coat_rough: f32, sheen: vec3f, sheen_rough: f32, n: vec3f, v: vec3f, L: vec3f, sun_in: vec3f, env: vec3f, amb: vec3f, nov: f32, occ: f32) -> vec3f {
    var col = vec3f(0.0);
    let ndl = max(dot(n, L), 0.0);
    let h = normalize(v + L);
    let noh = max(dot(n, h), 0.0);
    if (coat > 0.0) {
        let rc = clamp(coat_rough, 0.03, 1.0);
        // (the sun is a disc half a degree wide: a coat smoother than that shows the disc, not a point too small for
        // any pixel)
        let a = max(rc * rc, 0.0055);
        if (ndl > 0.0) {
            let spec = d_ggx(noh, a) * v_smith(nov, ndl, a) * fresnel(g_coat_f0, max(dot(v, h), 0.0));
            col += sun_in * PI * min(spec, 60.0) * ndl * coat;
        }
        col += env * occ * env_brdf(g_coat_f0, rc, nov) * coat;
    }
    if (dot(sheen, sheen) > 0.0) {
        let a = max(sheen_rough * sheen_rough, 0.01);
        let sin2 = max(1.0 - noh * noh, 0.0);
        let d = (2.0 + 1.0 / a) * pow(sin2, 0.5 / a) / (2.0 * PI);
        let vis = 1.0 / (4.0 * (ndl + nov - ndl * nov) + 1e-4);
        col += sheen * sun_in * PI * min(d * vis, 8.0) * ndl;
        // (the sky's share: strongest at the silhouette, where the fibres stand across the view)
        col += sheen * amb * mix(0.1, 1.0, pow(1.0 - nov, 2.0));
    }
    return col;
}

// Pre-integrated skin (after Penner): light scattered under the skin over a sphere of the surface's curvature,
// fitted per channel as wrapped Lambert. Red scatters furthest, so the terminator glows red on small, curved
// parts (nose, ears, lips) and hardly at all on a broad cheek; the shadow's edge is reddened the same way.
// `sss` rgb: scattering lengths (cm, relative), w strength; `curv`: 1/m.
fn skin_diffuse(ndl: f32, sh: f32, sss: vec4f, curv: f32) -> vec3f {
    // (Penner's table for skin: on a cheek's 10 cm the red hardly passes the terminator, on a nose's 1 cm it goes 30
    // degrees round; more than that and the shaded half of every face glows)
    let w = clamp(sss.rgb * sss.w * (0.03 + curv * 0.0045), vec3f(0.0), vec3f(0.4));
    let d = pow(clamp((vec3f(ndl) + w) / (1.0 + w), vec3f(0.0), vec3f(1.0)), 1.0 + w);
    // the shadow's edge reddened (light scattered a few millimetres into the shade), within the penumbra only: the
    // power lifts a visibility of 0.05 to 0.3 in red, and the long faint tail of a soft shadow (a collar's, the
    // chin's, hair cards' over the neck) then lit whole shaded areas orange, triangle by triangle where the
    // shadow map's own noise lies
    let shl = clamp(sh, 0.0, 1.0);
    let shc = mix(vec3f(shl), pow(vec3f(shl), 1.0 / (1.0 + 0.5 * w)), smoothstep(0.1, 0.4, shl));
    return d * shc;
}

// Hair (Kajiya-Kay with Marschner's two shifted highlights): light reflects off a strand as a cone round its
// direction `t`. The primary highlight (R, white) is shifted towards the tip by the cuticle's tilt, the secondary
// (TRT, coloured by the hair, broader) towards the root. `sss` x and y: the shifts, z: the strength. `own`: how light
// this strand is beside its neighbours (strand atlas, about 1; 0 where the picture does not say): no two strands' scales
// lie quite alike, so each has its highlight a little higher or lower and brighter or duller, which breaks the
// band into strands.
fn hair_spec(t: vec3f, n: vec3f, v: vec3f, l: vec3f, rough: f32, sss: vec4f, albedo: vec3f, own: f32) -> vec3f {
    let h = normalize(v + l);
    let r2 = rough * rough;
    let known = own > 0.0;
    let jit = select(0.0, clamp(own - 1.0, -0.8, 0.8), known);
    let e1 = clamp(2.0 / max(r2 * r2, 1e-3), 8.0, 1500.0);
    let e2 = e1 * 0.3;
    let t1 = normalize(t + n * (sss.x + jit * 0.11));
    let t2 = normalize(t + n * (sss.y + jit * 0.16));
    let th1 = dot(t1, h);
    let th2 = dot(t2, h);
    let s1 = pow(sqrt(max(1.0 - th1 * th1, 0.0)), e1) * (e1 + 2.0) / (8.0 * PI) * smoothstep(-1.0, 0.0, th1);
    let s2 = pow(sqrt(max(1.0 - th2 * th2, 0.0)), e2) * (e2 + 2.0) / (8.0 * PI) * smoothstep(-1.0, 0.0, th2);
    // (Fresnel kept below grazing values: against the light the transmitted lobe takes over)
    let f = min(fresnel(0.046, max(dot(v, h), 0.0)), 0.25);
    // (Marschner's azimuth: a strand shows its R lobe over the half of it that light and eye share)
    let av = normalize(v - t * dot(v, t) + n * 1e-4);
    let al = normalize(l - t * dot(l, t) + n * 1e-4);
    let k = select(1.0, clamp(own, 0.35, 1.7) * 0.24 * sqrt(max(0.5 + 0.5 * dot(av, al), 0.0)), known);
    return min(vec3f(s1 * f * k) + albedo * (s2 * select(0.12, 0.30, known)), vec3f(8.0)) * (sss.z * 0.6);
}

// How far the sun's light has come through matter to reach a point (m): the depth past the first surface the
// sun meets along its ray, from the shadow map's nearest cascade that holds the point; -1 where none does.
fn shadow_gap(rel: vec3f, n: vec3f, view_dist: f32) -> f32 {
    if (view_dist > G.cascade_splits.w) { return -1.0; }
    var c = 0u;
    if (view_dist > G.cascade_splits.x) { c = 1u; }
    if (view_dist > G.cascade_splits.y) { c = 2u; }
    if (view_dist > G.cascade_splits.z) { c = 3u; }
    let m = G.cascade_vp[c];
    // (a millimetre or two inside, so a lit face reads no gap)
    let lp = m * vec4f(rel - n * 0.002, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return -1.0; }
    let dims = vec2f(textureDimensions(shadow_map));
    let m_per_z = 1.0 / max(length(vec3f(m[0].z, m[1].z, m[2].z)), 1e-9);
    // (the depths of the four texels round the point, blended bilinearly: the map's texels are coarser than an
    // ear, and nearest texels would show as blocks)
    let f = uv * dims - 0.5;
    let i0 = floor(f);
    let w = f - i0;
    var z: array<f32, 4>;
    for (var i = 0; i < 4; i++) {
        let o = vec2f(f32(i & 1), f32(i >> 1u));
        z[i] = textureLoad(shadow_map, vec2i(clamp(i0 + o, vec2f(0.0), dims - 1.0)), c, 0);
    }
    let zb = mix(mix(z[0], z[1], w.x), mix(z[2], z[3], w.x), w.y);
    // (never less than the gap to the nearest of the four: at the edge of a chin's or a collar's shadow the blend
    // mixes the occluder's depth with the depth of the skin beyond it and reads a few millimetres, as if the skin
    // there were as thin as an ear)
    let zmin = min(min(z[0], z[1]), min(z[2], z[3]));
    return max(lp.z - mix(zb, zmin, 0.75), 0.0) * m_per_z;
}

// Whether lit() may trace a reflection (rt_refl_weight) in this module: raytrace.rs rt_source makes it false in the
// modules that carry the RT_NO_REFLECTIONS marker comment (the plants' and the grass's), so their pipelines do not carry the code.
const RT_REFLECT: bool = true;

// Standing water at the place being lit, 0..1: a material sets it where a puddle or pool lies (puddle_surface,
// terrain.wgsl), and lit() then keeps the water's own surface and mirrors the scene in it as well as the sky.
var<private> g_puddle: f32 = 0.0;

// How well the surface being lit holds a smooth film of water when wet, 0..1: a material sets it (1 roads, paving,
// roofs, metal and glass; turf, crops and thatch hardly: the water beads on the blades and soaks into the straw). Only
// ray-traced reflections use it (rt_refl_film).
var<private> g_film: f32 = 1.0;
// How much of the sky and the street a wet road shows at a spot, against an even film: the water lies thicker in one place
// than in the next, and the stones stand out of it (entity.wgsl road_mix).
var<private> g_sheen: f32 = 1.0;
// How much of the rain's water this spot of a wall holds, 1 the even share (entity.wgsl wall_runs).
var<private> g_soak: f32 = 1.0;
// 1 = under a roof: rain does not wet it and snow does not lie on it (the rooms of buildings, entity.wgsl)
var<private> g_indoors: f32 = 0.0;

// The roughness of the reflection a film of water on a wet surface gives (rt_refl_film): the water fills the pores
// but follows the surface's bumps, so it mirrors bright things as streaks rather than sharply.
const RT_FILM_ROUGH: f32 = 0.12;

// How much of a wet surface's reflection the film of water on it makes, 0..1 (lit: that share traces the scene):
// `film` how far the rain has smoothed it (lit), `hold` how well it holds a film (g_film), `face_up` how level it is
// (a mirror film lies only on level faces: rain runs off walls and frames), `snowy` snow lying on it.
// (CPU mirror for tests: raytrace.rs refl_film)
fn rt_refl_film(film: f32, hold: f32, face_up: f32, snowy: f32) -> f32 {
    return clamp(film * hold, 0.0, 1.0) * smoothstep(0.55, 0.9, face_up) * (1.0 - snowy);
}
// What rt_reflection found (for AUTBOT_GI_DEBUG=3): 0 nothing, 1 last frame's picture, 2 shaded from its kind
var<private> g_rtr_src: u32 = 0u;

// How far the puddles cover a spot of lowness `low` (0 a crest .. 1 the deepest hollow of the material's
// relief) on ground whose flatness is `flat` (0 a slope .. 1 level): the water rises through the hollows as the
// puddles fill (G.wet.y), joining up into sheets in a downpour. 0 with puddles off.
fn puddle_cover(low: f32, flat: f32) -> f32 {
    let lv = G.wet.y;
    if (lv <= 0.01 || flat <= 0.0) { return 0.0; }
    let t = 1.0 - 0.5 * lv;
    return smoothstep(t - 0.03, t + 0.25, low) * flat * smoothstep(0.0, 0.2, lv);
}

// How far the rain blurs what a puddle mirrors, 0 near by (one sees the rings) .. 1 further off.
var<private> g_stir: f32 = 0.0;

// A puddle of cover `w` laid over a surface: the bed seen darker through clear water (and the dirt settled in
// it), smooth (roughness 0.02), water's reflectance (f0 0.02), level, and while it rains ringed by the drops.
// `wp`, `rot`: the body place and the body's rotation, for the rings.
fn puddle_surface(s: ptr<function, Surface>, w: f32, wp: WPos, rot: mat3x3f, rel: vec3f, dist: f32) {
    if (w <= 0.0) { return; }
    // From the wet road to the water slowly: where the water is a millimetre deep the stones still stand in it. The road's
    // own wet gloss goes a little before the mirror comes: at once, and a dark even band lay round the puddle like a
    // stain; together with it, and both shone in a pale ring.
    let edge = smoothstep(0.0, 0.62, w);
    let film = smoothstep(0.03, 0.80, w);
    // (Rain keeps the water moving. Near by one sees the rings; further off they are smaller than a pixel, and what is left
    // of them is a mirror that is no longer sharp. Without it a far puddle was a clean pale shape like spilt paint.)
    let hit = clamp(G.wet.z * 1.5, 0.0, 1.0) * smoothstep(4.0, 16.0, dist);
    (*s).albedo *= mix(1.0, 0.5, edge * G.wet.x) * mix(1.0, 0.7, w);
    // (stirred water draws a lamp out into a streak, as the wet road round it does: with a sharp mirror's highlight the
    // puddles stood as black holes in the light of a headlamp)
    (*s).rough = mix((*s).rough, mix(0.02, 0.18, hit), film);
    (*s).f0 = mix((*s).f0, mix(0.02, 0.03, hit), edge);
    (*s).ao = mix((*s).ao, 1.0, film);
    // (the water is level as soon as it covers the stones: with their relief under half a film the rim looked embossed, like
    // cling film on the road)
    var n = normalize(mix((*s).n, (*s).up, smoothstep(0.0, 0.35, w)));
    // How long a pixel is along the road, metres. A ring is some centimetres wide: where a pixel holds a whole one, its
    // tilt would be a random one and the mirror image falls into flakes. There the rings only blur it (`g_stir`).
    let along = dist * G.screen.w / max(-dot(rel, (*s).up) / max(dist, 0.01), 0.02);
    g_stir = clamp(G.wet.z * 1.5, 0.0, 1.0) * smoothstep(0.02, 0.09, along);
    // (where the water is a film and no more, no ring stands on it)
    if (G.wet.z > 0.005 && dist < 25.0 && w > 0.03) {
        n = normalize(n + rain_rings_fine(wp, rot, (*s).up, G.wet.z) * (w * w * mix(1.0, 0.45, smoothstep(2.0, 7.0, dist)) * (1.0 - smoothstep(8.0, 25.0, dist)) * (1.0 - smoothstep(0.015, 0.05, along))));
    }
    // (and the larger rings, which still show down the street)
    if (G.wet.z > 0.005 && dist > 6.0 && dist < 70.0 && w > 0.03) {
        n = normalize(n + rain_rings(wp, rot, (*s).up, G.wet.z) * (0.3 * w * w * smoothstep(6.0, 16.0, dist) * (1.0 - smoothstep(40.0, 70.0, dist)) * (1.0 - smoothstep(0.04, 0.12, along))));
    }
    // (Seen along the road the ripples show their near sides, tilted to the eye by about their own slope, and such a side
    // mirrors far less than level water does at that angle: a stirred puddle is a darker grey than a still one)
    n = normalize(n - rel * (0.025 * hit * edge / max(dist, 0.1)));
    (*s).n = n;
    g_puddle = max(g_puddle, edge);
}

// What the reflected ray hits, found in last frame's picture: shores, trees, hills and clouds
// mirrored in the lake. rgb colour, a = how much to trust it (0 where the ray leaves the screen
// or passes behind things).
// What stood at the top of the screen where the last ray left it, and how sure it is that it goes on above: a house does.
var<private> g_above: vec4f = vec4f(0.0);
fn reflect_scene(rel: vec3f, r: vec3f, px: vec2f) -> vec4f {
    g_above = vec4f(0.0);
    if (G.light.w < 0.5) { return vec4f(0.0); }
    let dims = vec2f(textureDimensions(fb_depth));
    // (another pattern every frame: one that stood still showed as a grid of dots in bright mirror images)
    let noise = ign(px);
    let dist = length(rel);
    var t = max(dist * 0.02, 0.3) * (0.6 + 0.8 * noise);
    var t_prev = 0.0;
    for (var k = 0; k < 20; k++) {
        let p = rel + r * t + G.cam_delta.xyz;
        let pc = G.prev_view_proj * vec4f(p, 1.0);
        if (pc.w <= 0.01) { return vec4f(0.0); }
        let ndc = pc.xy / pc.w;
        if (any(abs(ndc) > vec2f(1.0))) {
            if (g_puddle > 0.0 && ndc.y > 1.0 && abs(ndc.x) < 1.0) {
                let top = vec2f(ndc.x * 0.5 + 0.5, 0.012);
                let d = textureLoad(fb_depth, vec2i(top * dims), 0).x;
                if (d > length(p) * 0.8) { g_above = vec4f(textureSampleLevel(fb_color, lin_sampler, top, 0.0).rgb, 0.85 * smoothstep(0.0, 0.25, 1.0 - abs(ndc.x))); }
            }
            return vec4f(0.0);
        }
        let uv = ndc * vec2f(0.5, -0.5) + 0.5;
        let d = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
        let my = length(p);
        // behind what was on screen there: a hit if the surface is not far in front of the ray
        if (d > 0.5 && d < my) {
            if (my - d > (t - t_prev) * 2.5 + my * 0.05) { return vec4f(0.0); }
            // the steps are wide: halve the last one until the place where the ray goes behind is found
            var lo = t_prev;
            var hi = t;
            var at = uv;
            for (var j = 0; j < 5; j++) {
                let mid = 0.5 * (lo + hi);
                let q = rel + r * mid + G.cam_delta.xyz;
                let qc = G.prev_view_proj * vec4f(q, 1.0);
                let quv = qc.xy / max(qc.w, 0.01) * vec2f(0.5, -0.5) + 0.5;
                let qd = textureLoad(fb_depth, clamp(vec2i(quv * dims), vec2i(0), vec2i(dims) - 1), 0).x;
                if (qd > 0.5 && qd < length(q)) { hi = mid; at = quv; } else { lo = mid; }
            }
            let c = textureSampleLevel(fb_color, lin_sampler, at, 0.0).rgb;
            // The mirror image fades out where it ends, instead of stopping at a straight line: towards the sides of the
            // screen, and beside something near that hides what comes next (looked for to both sides of the hit).
            var open_side = 1.0;
            for (var j = 0; j < 4; j++) {
                let o = (f32(j) + 0.5 + 0.5 * noise) * 0.018;
                let a = textureLoad(fb_depth, clamp(vec2i((uv + vec2f(o, 0.0)) * dims), vec2i(0), vec2i(dims) - 1), 0).x;
                let b = textureLoad(fb_depth, clamp(vec2i((uv - vec2f(o, 0.0)) * dims), vec2i(0), vec2i(dims) - 1), 0).x;
                if (min(select(1e9, a, a > 0.5), select(1e9, b, b > 0.5)) < my * 0.6) { open_side = f32(j) * 0.25; break; }
            }
            return vec4f(c, smoothstep(0.0, 0.35, 1.0 - abs(ndc.x)) * smoothstep(0.0, 0.12, 1.0 - abs(ndc.y)) * smoothstep(0.0, 1.0, open_side));
        }
        t_prev = t;
        t *= 1.45;
    }
    return vec4f(0.0);
}

// What a wet road mirrors where no ray is traced, and a puddle where reflect_scene finds nothing: the street standing on its
// head in last frame's picture, blurred up and down as wet asphalt blurs it. No march, three looks: what stands beside a road
// is some tens of metres off, and the blur hides that the place is not quite right. A car, a post or a kerb close behind the
// spot is looked for first, each time at another distance.
// `blur`: 1 wet asphalt .. 0 still water; a = how much of it to use instead of the sky.
fn film_mirror(rel: vec3f, up: vec3f, px: vec2f, dist: f32, blur: f32) -> vec4f {
    if (G.light.w < 0.5) { return vec4f(0.0); }
    let dims = vec2f(textureDimensions(fb_depth));
    let noise = ign(px);
    let turn = ign(px + vec2f(23.0, 47.0));
    let r = reflect(rel / max(dist, 0.01), up);
    let side_dir = normalize(cross(r, up) + vec3f(1e-5));
    var sum = vec4f(0.0);
    var top = vec3f(0.0);
    for (var k = 0; k < 3; k++) {
        // (the lobe of a rough surface leans up from the mirror direction)
        let across = fract(turn + f32(k) * 0.382) + fract(turn * 7.0 + f32(k) * 0.618) - 1.0;
        let d = normalize(r + (up * (0.13 * (f32(k) + noise) / 3.0) + side_dir * (0.035 * across)) * blur);
        // (close by first: a bumper stands half a metre behind the spot, a house front ten)
        let first = 0.35 + 1.6 * across * across;
        var found = false;
        for (var j = 0; j < 2; j++) {
            let p = rel + d * select(first, first * 4.0, j == 1) + G.cam_delta.xyz;
            let qc = G.prev_view_proj * vec4f(p, 1.0);
            let q = qc.xy / max(qc.w, 0.01);
            if (qc.w <= 0.01 || any(abs(q) >= vec2f(1.0))) { break; }
            let at = q * vec2f(0.5, -0.5) + 0.5;
            let z = textureLoad(fb_depth, vec2i(at * dims), 0).x;
            if (z > 0.5 && z < length(p) && z > dist - 6.0) {
                // What hangs over the spot from this side of it is a car's floor or its sill: the spot sees the dark
                // underside, not the paint. (Left to the sky, the road under a car was as pale as in the open: it floated.)
                // Somebody who stands before the spot hides it from the eye and shades nothing: a floor hangs low, and goes
                // on to both sides. (Counted as one, people stood before black boxes as wide as they are.)
                // (Measured along the ground: a hip is nearer to the eye than the shoe under it. What stands within a foot of
                // the spot does shade it, or the shoes stood in a pale ring.)
                let q3 = p * (z / length(p));
                let before = length(rel - up * dot(rel, up)) - length(q3 - up * dot(q3, up));
                let over = before > 0.0;
                if (before > 0.15 + 0.35 * noise && !floor_over(rel, q3, side_dir, up, dist, dims)) { continue; }
                let c = textureSampleLevel(fb_color, lin_sampler, at, 0.0).rgb;
                let seen = c * select(1.0, 0.10, over);
                sum += vec4f(seen, 1.0);
                if (dot(seen, vec3f(1.0)) > dot(top, vec3f(1.0))) { top = seen; }
                found = true;
                break;
            }
        }
        if (found) { continue; }
        let pc = G.prev_view_proj * vec4f(rel + d * 25.0 + G.cam_delta.xyz, 1.0);
        if (pc.w <= 0.01) { continue; }
        let ndc = pc.xy / pc.w;
        if (ndc.y < -1.0) { continue; }
        // over the top of the picture and beside it a house goes on; whether the sky does, the sky knows better
        var uv = clamp(ndc * vec2f(0.5, -0.5) + 0.5, vec2f(0.012), vec2f(0.988));
        var z = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
        if (z < 0.5 && any(abs(ndc) > vec2f(1.0))) { continue; }
        // (somebody in the way: the street is looked up beside them, or a pale patch of sky lay behind everyone)
        for (var j = 0; j < 2 && z > 0.5 && z < dist; j++) {
            let aside = side_dir * (select(-0.7, 0.7, (j == 0) == (turn > 0.5)) / z * length(rel + d * 25.0));
            let sc = G.prev_view_proj * vec4f(rel + d * 25.0 + aside + G.cam_delta.xyz, 1.0);
            uv = clamp(sc.xy / max(sc.w, 0.01) * vec2f(0.5, -0.5) + 0.5, vec2f(0.012), vec2f(0.988));
            z = textureLoad(fb_depth, vec2i(uv * dims), 0).x;
        }
        // (what stands before the spot is not mirrored in it)
        if (z > 0.5 && z < dist) { continue; }
        let seen = textureSampleLevel(fb_color, lin_sampler, uv, 0.0).rgb;
        sum += vec4f(seen, 1.0);
        if (dot(seen, vec3f(1.0)) > dot(top, vec3f(1.0))) { top = seen; }
    }
    if (sum.a <= 0.001) { return vec4f(0.0); }
    // (One look in three that meets a far lamp made a bright dot, and a patch of them glittered like sand. The lamp's own
    // streak is drawn by local_lights: here no look counts for more than twice what the others saw.)
    if (sum.a > 1.5) {
        let rest = dot(sum.rgb - top, vec3f(1.0)) / (sum.a - 1.0);
        let much = dot(top, vec3f(1.0));
        sum -= vec4f(top * (1.0 - min(2.0 * rest / max(much, 1e-6), 1.0)), 0.0);
    }
    return vec4f(sum.rgb / sum.a, sum.a / 3.0);
}

// Whether what is seen at `q`, nearer than the road at `rel`, is the floor of something that hangs over that road: it is
// low, and a third of a metre to either side of it there is still something. Legs and posts are neither. (`q` counts from
// last frame's eye, as film_mirror's looks do.)
fn floor_over(rel: vec3f, q: vec3f, side: vec3f, up: vec3f, dist: f32, dims: vec2f) -> bool {
    if (dot(q - G.cam_delta.xyz - rel, up) > 0.9) { return false; }
    for (var j = 0; j < 2; j++) {
        let c = G.prev_view_proj * vec4f(q + side * select(-0.35, 0.35, j == 1), 1.0);
        let at = clamp(c.xy / max(c.w, 0.01) * vec2f(0.5, -0.5) + 0.5, vec2f(0.0), vec2f(0.9999));
        let z = textureLoad(fb_depth, vec2i(at * dims), 0).x;
        if (z < 0.5 || z > dist) { return false; }
    }
    return true;
}

// What a mirror (a puddle) at `rel` with normal `n` reflects along `r`: last frame's picture where it shows the
// spot (reflect_scene), and where it does not, the first thing the reflected ray meets in the ray tracer's scene
// (rt_reflect: GPUs that ray trace). a = how much of it to use instead of the sky.
fn scene_reflection(rel: vec3f, r: vec3f, n: vec3f, frag: vec2f, dist: f32) -> vec4f {
    var o = reflect_scene(rel, r, frag);
    let above = g_above;
    if (o.a < 0.99) {
        let t = rt_reflect(rel + n * (0.03 + dist * 0.001), r, 60.0);
        let a = o.a + t.a * (1.0 - o.a);
        if (a > 1e-4) { o = vec4f((o.rgb * o.a + t.rgb * t.a * (1.0 - o.a)) / a, a); }
        // neither knows: the house at the top of the picture goes on up there. (Without it a puddle was a pale patch of sky
        // in the middle of a street of towers)
        let b = above.a * (1.0 - o.a);
        if (b > 1e-4) { o = vec4f((o.rgb * o.a + above.rgb * b) / (o.a + b), o.a + b); }
    }
    return o;
}

// ---------------------------------------------------------------- clouds
// One volume of cumulus between two shells around the planet. It is marched along any view ray,
// from below, from inside and from above, and stops at whatever solid thing the ray hits, so the
// same cloud is seen from the ground, flown through and looked down on.
const CLOUD_BASE: f32 = 1900.0;
const CLOUD_TOP: f32 = 4300.0;
const CLOUD_FAR: f32 = 70000.0;
// How bright the clouds' undersides glow after sunset and before sunrise (see cloud_march_near).
const DUSK_GLOW: f32 = 0.12;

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

// Weather by place (twin of `weather::state` in weather.rs): the state of the sky (0 settled .. 1 storm) over the
// place `u` (unit, body frame), for climate moisture `moist` and coldness `cold`, the sun at `sun_b` (body frame).
// The clock: G.sky_fx.y days (wrapped), G.sky_fx.z the angle the fronts have drifted east. `cells` 0..1: the shower
// cells themselves (1, as weather.rs) or, from orbit (0), clusters of them: the cells there would read as a mosaic.
fn wx_state(u: vec3f, moist: f32, cold: f32, sun_b: vec3f, cells: f32) -> f32 {
    let dry = 0.22 + 0.78 * smoothstep(0.10, 0.70, moist);
    if (dry * 1.1 <= 0.28 && cold <= 0.0) { return dry * 0.40; }
    let radius = G.planet.w;
    let t = G.sky_fx.y;
    let sz = u32(clamp(round(log2(radius / 320000.0)), 0.0, 5.0));
    let feat = f32(1u << (19u + sz)) / 4.0;
    let lat = abs(u.y);
    var front = 0.0;
    var mid = 0.0;
    if (lat > 0.22) {
        let ang = G.sky_fx.z;
        let sa = sin(ang);
        let ca = cos(ang);
        let ur = vec3f(u.x * ca - u.z * sa, u.y, u.x * sa + u.z * ca);
        let pf = wpos_add(WPos(vec3i(0), vec3f(0.0)), ur * radius + vec3f(0.0, t * feat * 0.35, 0.0));
        let w = fbm3g(pf, 4, 20u + sz, 2u, 0x2a1u);
        let f = fbm3(wpos_add(pf, w.yzw * (feat * 2.0) * (feat * 0.5)), 4, 19u + sz, 3u, 0x2a0u);
        front = smoothstep(-0.20, 0.70, f);
        mid = smoothstep(0.40, 0.62, lat + 0.15 * f);
    }
    var east = vec3f(u.z, 0.0, -u.x);
    east = east / max(length(east), 1e-6);
    let aft = smoothstep(0.35, 1.05, dot(u, sun_b) - 0.6 * dot(east, sun_b));
    var s_trop = 0.0;
    if (mid < 1.0) {
        let pc = wpos_add(WPos(vec3i(0), vec3f(0.0)), u * radius + vec3f(0.0, t * feat * 0.9, 0.0));
        // (from afar the cells merge into clusters four times their size)
        var c = 0.0;
        if (cells > 0.0) { c = cells * fbm3(pc, 4, 15u + sz, 3u, 0x2a3u); }
        if (cells < 1.0) { c += (1.0 - cells) * fbm3(pc, 4, 17u + sz, 2u, 0x2a4u); }
        let conv = smoothstep(-0.25, 0.55, c + 0.30 * (aft - 0.5));
        s_trop = 0.40 + 0.30 * aft * conv + 0.40 * conv;
    }
    let s_mid = 0.16 + 0.80 * front;
    var s = (s_trop + (s_mid - s_trop) * mid) * dry;
    s += (max(s, 0.64) - s) * cold;
    return s;
}

// The cloud cover over the body place `p`: the setting when it rules the whole planet (G.weather.x 0), else the
// place's own weather. Close to the camera the place has the camera's climate (G.weather.yz, from the engine's
// climate model); further off the planet's rain belts and cold by latitude stand in for it.
fn place_cover(p: WPos, cells: f32) -> f32 {
    if (G.weather.x < 0.5) { return G.style.z; }
    let pb = vec3f(p.i) + p.f;
    let u = normalize(pb);
    let uc = normalize(vec3f(PL.bodies[0].cam_i.xyz) + PL.bodies[0].cam_f.xyz);
    // (within some km of the camera the sky is the camera's own, worked out by the engine: G.style.z. Most of the
    // sky overhead meets the cloud layer there, and needs no noise.)
    let dc = length(u - uc) * G.planet.w;
    if (dc < 8000.0) { return G.style.z; }
    let keep = g_lmin;
    g_lmin = 0.0;
    let phi = asin(min(abs(u.y), 1.0)) * 0.63661977;
    let m_far = 0.45 + 0.38 * cos(phi * 11.31);
    let c_far = 1.0 - smoothstep(0.25, 0.45, 1.0 - 1.1 * pow(phi, 1.35));
    let near = 1.0 - smoothstep(20000.0, 80000.0, dc);
    let s = wx_state(u, mix(m_far, G.weather.y, near), mix(c_far, G.weather.z, near), G.sun_true.xyz * body_rot(0u), cells);
    g_lmin = keep;
    return mix(G.style.z, 0.06 + 0.94 * smoothstep(0.28, 0.70, s), smoothstep(8000.0, 20000.0, dc));
}

// Rings spreading from raindrops on still water (lakes, the sea, puddles): a tilt to add to the normal (render
// frame) at the body place `p`, local up `up` (render frame), for rain `rain` 0..1. Three layers of cells
// 40 cm across; in each a drop lands now and then at a random spot and its ring runs out and fades in under a second.
fn rain_rings(p: WPos, rot: mat3x3f, up: vec3f, rain: f32) -> vec3f {
    return rain_rings_k(p, rot, up, rain, vec4f(2.5, 1.3, 0.45, 16.0), 0.45, 3);
}

// rings for puddles: small (cells of 17 cm), thin, quick and many, a shallow tilt so the puddle stays mostly flat
fn rain_rings_fine(p: WPos, rot: mat3x3f, up: vec3f, rain: f32) -> vec3f {
    return rain_rings_k(p, rot, up, rain, vec4f(6.0, 2.0, 0.40, 18.0), 0.30, 4);
}

// kr: x cells per metre, y rings per second, z widest ring (cells), w ring sharpness; amp the tilt; layers of drops
fn rain_rings_k(p: WPos, rot: mat3x3f, up: vec3f, rain: f32, kr: vec4f, amp0: f32, layers: i32) -> vec3f {
    let ub = up * rot;
    var e = cross(vec3f(0.0, 1.0, 0.0), ub);
    e = select(e / max(length(e), 1e-6), vec3f(1.0, 0.0, 0.0), dot(e, e) < 1e-10);
    let nn = cross(ub, e);
    // (world-anchored and exact near the camera: the place modulo 256 m, a seam no one sees in moving rings)
    let pm = vec3f(p.i & vec3i(255)) + p.f;
    let q = vec2f(dot(pm, e), dot(pm, nn)) * kr.x;
    let tm = G.cam_pos.w;
    var g = vec2f(0.0);
    for (var l = 0; l < layers; l++) {
        let qq = q + vec2f(0.37, 0.61) * f32(l);
        let c = vec2i(floor(qq));
        let ph = hashf3(vec3i(c, l), 0x5a1u);
        let tt = tm * kr.y + ph;
        let k = floor(tt);
        let life = tt - k;
        let hc = hash3(vec3i(c.x, c.y, l + 3 * i32(k)), 0x5a2u);
        // (more drops the harder it rains)
        if (f32(hc >> 24u) / 255.0 > rain * 0.9 + 0.1) { continue; }
        let ctr = vec2f(c) + 0.25 + 0.5 * vec2f(f32(hc & 255u), f32((hc >> 8u) & 255u)) / 255.0;
        let d = qq - ctr;
        let r = length(d);
        let x = (r - life * kr.z) * kr.w;
        let amp = (1.0 - life) * (1.0 - life) * amp0;
        g += d / max(r, 1e-4) * (x * exp(-x * x) * amp);
    }
    return rot * (e * g.x + nn * g.y);
}

// the cloud cover for the ray being marched (place_cover where it meets the layer)
var<private> g_cover: f32 = 0.35;

// A place on a noise tile 2^n metres on a side (exact however far from the body's centre).
fn tile_uvw(p: WPos, n: u32) -> vec3f {
    let m = (1i << n) - 1i;
    return (vec3f(p.i & vec3i(m)) + p.f) * (1.0 / f32(1u << n));
}

// Light taken out of a ray per metre of the densest cloud.
const CLOUD_EXT: f32 = 0.030;

// How dense the cloud is at `p`, `h` (0..1) of the way up the layer, 0..1. The shapes are cut from the ranked
// billow noise (skyatmo.rs cloud_noise: a threshold of 1 - c leaves a share c of the sky clouded), so the cover asked
// for is the cover drawn: masses gathered in groups, flat at the base, rising where they are thickest into rounded
// tops. `fine`: their edges frayed by the detail noise; `near` 0..1: the small puffs seen from close by.
// `blur` (mip levels): the shapes softened, for the light's long strides through them.
var<private> g_cl_blur: f32 = 0.0;
var<private> g_cl_crease: f32 = 0.0; // how deep between two billows the last fine sample lay, 0..1
var<private> g_cl_pix: f32 = 0.0; // the pixel's size at the sample (m)
fn cloud_shape(p: WPos, h: f32, fine: bool, near: f32) -> f32 {
    let tm = G.cam_pos.w;
    let foot = smoothstep(0.0, 0.05, h) * (1.0 - smoothstep(0.92, 1.0, h));
    if (foot <= 0.0) { return 0.0; }
    // the wind carries the shapes along while they slowly turn into others; the tops lean ahead of the base
    let pb = wpos_add(p, vec3f(tm * 9.0 + 420.0 * h, tm * 1.2, tm * 3.5 + 160.0 * h));
    // groups of clouds with open sky between them
    let group = textureSampleLevel(cloud_noise, noise_sampler, tile_uvw(pb, 16u), 0.0);
    let clear = smoothstep(0.03, 0.22, g_cover);
    let solid = smoothstep(0.60, 0.95, g_cover);
    var c = g_cover * mix(0.80, 0.95, solid) - g_cloud_lo * 0.6 + (group.r - 0.5) * 0.55 * (1.0 - solid);
    c = clamp(mix(c, 1.28, solid), 0.0, 1.28) * clear;
    if (c <= 0.01) { return 0.0; }
    let b = textureSampleLevel(cloud_noise, noise_sampler, tile_uvw(pb, 13u), g_cl_blur);
    // thin cover makes low heaps, thick cover towers; a closed sky is a sheet with a lumpy underside
    let tall = mix(smoothstep(0.15, 0.75, c), 0.45, solid);
    let rise = pow(h, 1.4) * mix(1.15, 0.42, tall);
    var v = b.r + (b.g - 0.45) * 0.16 + (b.b - 0.45) * 0.08 - (1.0 - c) - rise * mix(1.0, 0.55, solid);
    // (no crumbs: a puff smaller than this has long dried up)
    v -= 0.015 * (1.0 - solid);
    if (v <= 0.0) { return 0.0; }
    var lowest = 1.0;
    var lumps = 0.0;
    if (fine) {
        let pd = wpos_add(p, vec3f(tm * 11.0, tm * 2.6, tm * 4.5));
        let e = textureSampleLevel(cloud_detail, noise_sampler, tile_uvw(pd, 10u), log2(max(g_cl_pix / 16.0, 1.0)));
        // wisps at the ragged base, billows above it
        var fr = mix(e.a, 1.0 - e.r, smoothstep(0.05, 0.35, h));
        fr = (fr - 0.5) * 1.9 + 0.55;
        // and tatters a few hundred metres long where the cloud ends low down: a gap in a deck has a torn edge
        let m = textureSampleLevel(cloud_detail, noise_sampler, tile_uvw(pb, 12u), max(log2(max(g_cl_pix / 64.0, 1.0)), g_cl_blur * 0.5));
        lumps = m.r - 0.5;
        let ragged = 1.0 - smoothstep(0.15, 0.55, h);
        v -= m.a * 0.20 * ragged * (1.0 - smoothstep(0.10, 0.45, v)) * (1.0 - 0.85 * solid);
        lowest = smoothstep(0.0, 0.10, h - 0.07 * m.a * (1.0 - solid));
        if (near > 0.0) {
            let e2 = textureSampleLevel(cloud_detail, noise_sampler, tile_uvw(wpos_add(p, vec3f(tm * 12.0, tm * 4.0, tm * 5.0)), 9u), log2(max(g_cl_pix / 8.0, 1.0)));
            // (billows upon billows, 130 down to 30 m across: the strides follow nothing finer)
            fr += (0.62 - e2.r) * 1.15 * near * smoothstep(0.03, 0.26, h);
        }
        // (a closed sheet has no torn holes)
        fr *= 1.0 - 0.75 * solid;
        g_cl_crease = clamp(fr, 0.0, 1.2) * (1.0 - smoothstep(0.10, 0.45, v));
        v -= max(fr, 0.0) * 0.26 * (1.0 - smoothstep(0.14, 0.60, v));
        if (v <= 0.0) { return 0.0; }
    } else {
        v -= 0.10 * (1.0 - smoothstep(0.10, 0.45, v));
    }
    // (denser towards the top, as the droplets grow on the way up: the base is thin mist, and so are the edges down
    // there, which ended in a hard bright rim before)
    let water = mix(0.22 + 0.78 * smoothstep(0.0, 0.40, h), 0.55 + 0.45 * h, solid);
    var dn = clamp(v * mix(4.0, 15.0, smoothstep(0.07, 0.38, h) * (1.0 - 0.6 * solid)) / (1.0 + 0.5 * g_cl_blur), 0.0, 1.0) * foot * lowest * water;
    // a closed sheet is not of one thickness: it lets more light through here than there
    if (solid > 0.0) { dn *= mix(1.0, 0.40 + 0.85 * smoothstep(0.10, 0.90, 0.45 * group.g + 0.75 * (b.r - 0.2)) + 0.55 * lumps, solid); }
    return dn;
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
    g_cover = place_cover(p, 1.0 - wide);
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
        let cover = smoothstep(0.20, 0.68, sys + 0.22 * tx + (g_cover - 0.35) * 1.0);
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
// Below that, and blended into it on the way up, the cloud shadow map: the marched clouds' own shadows round the
// camera (cloud_shadow_map_at).
fn cloud_shadow(rel: vec3f, up: vec3f) -> f32 {
    let on = smoothstep(CLOUD_TOP + 4000.0, CLOUD_TOP + 12000.0, G.space.x);
    if (G.space.y < 0.5) { return 1.0; }
    let near = select(1.0, cloud_shadow_map_at(rel), on < 1.0);
    if (on <= 0.0) { return near; }
    return mix(near, cloud_shadow_deck(rel, up), on);
}

fn cloud_shadow_deck(rel: vec3f, up: vec3f) -> f32 {
    let on = smoothstep(CLOUD_TOP + 4000.0, CLOUD_TOP + 12000.0, G.space.x);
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

// ---------------------------------------------------------------- cloud shadow map
// (src/cloudshadow.rs, shaders/cloud_shadow.wgsl) A square of 2 * G.cshadow.x metres round the camera, laid out on
// the plane through the camera across the local up: each texel holds the sunlight that gets through the cloud layer
// along the ray to the sun that crosses the middle of the layer above that texel. A point anywhere below the layer
// finds its texel by following its own ray to the sun up to that height, so one map serves the ground, a tree top
// and a hill alike. Baked every frame (the clouds drift); r = transmittance 0..1.

// The map's axes in the render frame: east-ish, north-ish and up at the camera.
fn cshadow_axes() -> mat3x3f {
    let up = local_up(vec3f(0.0));
    var e1 = cross(up, vec3f(0.0, 0.0, 1.0));
    if (dot(e1, e1) < 1e-6) { e1 = cross(up, vec3f(1.0, 0.0, 0.0)); }
    e1 = normalize(e1);
    return mat3x3f(e1, cross(e1, up), up);
}

// Where on the map (0..1) the ray to the sun from `rel` crosses the middle of the cloud layer; z < 0 when it does
// not (the point is above the middle, or the sun is down).
fn cshadow_uv(rel: vec3f) -> vec3f {
    let L = G.sun_dir.xyz;
    let hm = 0.5 * (CLOUD_BASE + CLOUD_TOP);
    let a = altitude(rel);
    let cl = dot(local_up(rel), L);
    if (cl <= 0.02 || a >= hm) { return vec3f(0.0, 0.0, -1.0); }
    let pr = rel + L * ((hm - a) / cl);
    let ax = cshadow_axes();
    return vec3f(vec2f(dot(pr, ax[0]), dot(pr, ax[1])) / (2.0 * G.cshadow.x) + 0.5, 1.0);
}

// Sunlight left at `rel` by the clouds overhead (1 = none in the way, or cloud shadows off). Fades out towards the
// edge of the map.
fn cloud_shadow_map_at(rel: vec3f) -> f32 {
    let k = G.cshadow.y;
    if (k <= 0.0) { return 1.0; }
    let m = cshadow_uv(rel);
    if (m.z < 0.0) { return 1.0; }
    let edge = max(abs(m.x - 0.5), abs(m.y - 0.5));
    let fade = 1.0 - smoothstep(0.40, 0.49, edge);
    if (fade <= 0.0) { return 1.0; }
    let t = textureSampleLevel(cloud_shadow_tex, lin_sampler, clamp(m.xy, vec2f(0.0), vec2f(1.0)), 0.0).r;
    return 1.0 - k * fade * (1.0 - t);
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

// High ice cloud: thin combed streaks at 9 km, over the heaps, lit through and through. Seen from below only.
const CIRRUS_ALT: f32 = 9000.0;
// The noise look-up `q` with the step from texel to texel along x eased: drawn out many times along the wind, the
// texture's straight blends showed as cross-hatching over the streaks.
fn eased_x(q: vec3f) -> vec3f {
    let x = q.x * f32(textureDimensions(cloud_noise).x) - 0.5;
    let f = fract(x);
    return vec3f((floor(x) + f * f * (3.0 - 2.0 * f) + 0.5) / f32(textureDimensions(cloud_noise).x), q.y, q.z);
}
fn cirrus(dir: vec3f) -> vec4f {
    let none = vec4f(0.0, 0.0, 0.0, 1.0);
    let alt = G.space.x;
    if (G.space.y < 0.5 || alt > CIRRUS_ALT - 200.0) { return none; }
    let up = local_up(vec3f(0.0));
    let c = dot(dir, up);
    let b = (G.planet.w + alt) * c;
    let q = (CIRRUS_ALT - alt) * (2.0 * G.planet.w + CIRRUS_ALT + alt);
    let t = cloud_far_root(b, q, b * b + q);
    let see = smoothstep(0.02, 0.16, c);
    if (see <= 0.0) { return none; }
    let tm = G.cam_pos.w;
    let p = wpos_add(wpos_from_rel(0u, dir * t), vec3f(tm * 24.0, 0.0, tm * 9.0));
    // Drawn out along the wind. The noise's axes are whole waves of the 262 km the position wraps at, so there is
    // no seam where it wraps: x runs along the streaks (long), z across them (short).
    let pw = (vec3f(p.i & vec3i(262143)) + p.f) * (1.0 / 262144.0);
    let bend = textureSampleLevel(cloud_noise, noise_sampler, pw * 4.0, 0.0);
    let al = 2.0 * pw.x + pw.z;
    let ac = 2.0 * pw.z - pw.x;
    let q0 = vec3f(al, 5.0 * pw.y, 5.0 * ac) + (bend.gbr - 0.5) * vec3f(0.30, 0.0, 0.16);
    let a0 = textureSampleLevel(cloud_noise, noise_sampler, q0, 0.0);
    let a1 = textureSampleLevel(cloud_noise, noise_sampler, eased_x(q0 * vec3f(3.0, 5.0, 5.0) + vec3f(0.0, 0.0, (a0.b - 0.5) * 0.08)), 0.0);
    // the fibres the streaks are combed into
    let a2 = textureSampleLevel(cloud_noise, noise_sampler, eased_x(q0 * vec3f(3.0, 16.0, 16.0) + vec3f(0.0, 0.0, (a1.g - 0.5) * 0.12 + (a0.g - 0.5) * 0.25)), 0.0);
    let cover = 0.30 + 0.35 * smoothstep(0.05, 0.5, G.style.z);
    var d = smoothstep(1.0 - cover, 1.35 - cover * 0.5, bend.r * 0.45 + a0.r * 0.55);
    d *= 0.30 + 0.70 * smoothstep(0.25, 0.85, a1.r * 0.6 + a0.g * 0.6);
    d *= 0.84 + 0.24 * a2.r;
    let op = (1.0 - exp(-d * 0.62)) * see;
    if (op < 0.002) { return none; }
    let mu = dot(dir, G.sun_dir.xyz);
    let g = 0.72;
    let ph = 0.55 + 0.45 * (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * mu, 1.5);
    let lum = G.cirrus_sun.rgb * 0.30 * min(ph, 5.0) + sky_radiance(vec3f(0.0, 1.0, 0.0)) * 0.8;
    return vec4f(lum * op, 1.0 - op);
}

fn cloud_march(dir: vec3f, t_max: f32, jitter: f32) -> vec4f {
    return cloud_layers(cloud_march_near(dir, t_max, jitter), dir, t_max);
}

// The high ice clouds and, from above, the far deck behind the marched clouds `marched` (cloud_march_near).
fn cloud_layers(marched: vec4f, dir: vec3f, t_max: f32) -> vec4f {
    var near = marched;
    if (t_max > 1.0e8 && near.a > 0.01) {
        let hi = cirrus(dir);
        near = vec4f(near.rgb + near.a * hi.rgb, near.a * hi.a);
    }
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
    let p_mid = wpos_from_rel(0u, dir * (t0 + min(len * 0.5, 6000.0)));
    g_cloud_lo = cloud_region(p_mid);
    g_cover = place_cover(p_mid, 1.0);
    let L = G.sun_dir.xyz;
    let Lb = L * body_rot(0u);
    let thick = CLOUD_TOP - CLOUD_BASE;
    let lup = dot(L, up);
    let mu = dot(dir, L);
    // (under a closed sky sun and blue sky have mixed to white by the time they are through)
    let sun = mix(G.cloud_sun.rgb, vec3f(0.94, 0.99, 1.06) * dot(G.cloud_sun.rgb, vec3f(0.2126, 0.7152, 0.0722)), 0.8 * smoothstep(0.60, 0.95, g_cover));
    let zen = sky_radiance(vec3f(0.0, 1.0, 0.0));
    let sky_l = 0.5 * (zen + sky_radiance(normalize(vec3f(dir.x, 0.35, dir.z))));
    // Light scattered more than once in the cloud: each order is weaker, reaches deeper and has forgotten more of
    // the sun's direction (Wrenninge's octaves). Forward peak for the silver lining, a little back.
    var ph: array<f32, 3>;
    var gk = 1.0;
    for (var o = 0; o < 3; o++) {
        let g1 = 0.80 * gk;
        let g2 = -0.25 * gk;
        ph[o] = mix((1.0 - g1 * g1) / pow(1.0 + g1 * g1 - 2.0 * g1 * mu, 1.5), (1.0 - g2 * g2) / pow(1.0 + g2 * g2 - 2.0 * g2 * mu, 1.5), 0.45) * 0.25;
        gk *= 0.5;
    }
    let st = G.sun_true.xyz;
    let s_el = dot(st, up);
    // Dusk and dawn: the sun already (or still) under the ground's horizon but not yet under the clouds', which
    // stand higher and see further round the planet. Their undersides catch its last light, reddened by the long
    // path through the air: orange just after sunset, then pink and red, the tops holding it longest.
    let dip_b = sqrt(2.0 * max(CLOUD_BASE - max(alt, 0.0), 0.0) / G.planet.w);
    let dip_t = sqrt(2.0 * max(CLOUD_TOP - max(alt, 0.0), 0.0) / G.planet.w);
    // (it takes over as the afterglow of the sky, which colours them while the sun is just down, fades)
    let glow_on = smoothstep(-1.2 * dip_t, -0.7 * dip_b, s_el) * (1.0 - smoothstep(-0.095, -0.06, s_el)) * G.space.y;
    let glow_col = mix(vec3f(1.0, 0.36, 0.16), vec3f(1.0, 0.20, 0.34), smoothstep(-0.6 * dip_b, -1.0 * dip_t, s_el)) * DUSK_GLOW
        * (0.55 + 1.2 * pow(0.5 + 0.5 * dot(dir, st), 3.0));
    var trans = 1.0;
    var col = vec3f(0.0);
    var t_mean = 0.0;
    // Long strides through clear air, looking only at the large shapes; at the first cloud step back and go through
    // it in short ones until it has been clear for a while. Strides grow with distance, as the pixels do.
    var t = t0;
    var clear_n = 9;
    let budget = i32(clamp(28.0 + len / 260.0, 40.0, 88.0));
    let grow = clamp(len / 24000.0, 0.25, 1.0);
    let fine0 = max(40.0, t0 * 0.006) * (0.7 + 0.6 * grow);
    var first = true;
    for (var k = 0; k < budget; k++) {
        if (t >= t1) { break; }
        let fs = max(fine0, t * 0.0065);
        let in_cloud = clear_n < 4;
        let ds = select(max(fs * 3.0, len / 42.0), fs, in_cloud);
        let ts = t + ds * jitter;
        let f = (alt + ts * c + ts * ts * (1.0 - c * c) / (2.0 * rc) - CLOUD_BASE) / thick;
        if (f <= 0.0 || f >= 1.0 || ts > t1) { t += ds; continue; }
        let p = wpos_from_rel(0u, dir * ts);
        if (!in_cloud) {
            if (cloud_shape(p, f, false, 0.0) > 0.0) {
                clear_n = 0;
                if (!first) { t = max(t - ds * 0.5, t0); }
            } else { t += ds; }
            first = false;
            continue;
        }
        t += ds;
        // (no detail finer than the stride can follow: it would show as grain)
        g_cl_pix = max(ts * 0.0012, fs * 0.2);
        g_cl_blur = clamp(log2(fs / 70.0), 0.0, 2.5);
        let d = cloud_shape(p, f, true, 1.0 - smoothstep(4000.0, 8000.0, ts));
        if (d <= 0.002) { clear_n++; continue; }
        clear_n = 0;
        let open_l = 1.0 - 0.45 * clamp(g_cl_crease, 0.0, 1.0);
        // the cloud between here and the sun: taps ever further apart, the first with the frayed edges
        var od = 0.0;
        var ls = 0.0;
        var ld = 34.0 + 22.0 * fract(jitter * 7.13 + f32(k) * 0.618);
        // (what lies deep in the ray is mostly hidden: fewer, longer taps do for it)
        if (trans < 0.35) { ld *= 1.9; }
        let taps = select(5, 4, trans < 0.35);
        for (var j = 0; j < taps; j++) {
            g_cl_blur = f32(max(j - 1, 0)) * 0.8;
            let lt = ls + ld * 0.5;
            let hq = f + lup * lt / thick;
            if (hq >= 1.0 || hq <= 0.0) { break; }
            od += cloud_shape(wpos_add(p, Lb * lt), hq, j == 0, 0.0) * ld;
            ls += ld;
            ld *= 2.1;
        }
        g_cl_blur = 0.0;
        od *= CLOUD_EXT;
        var lum = vec3f(0.0);
        var a_k = 1.0;
        var b_k = 1.0;
        for (var o = 0; o < 3; o++) {
            lum += sun * (PI * a_k * ph[o] * exp(-od * b_k));
            a_k *= 0.62;
            b_k *= 0.28;
        }
        // what has bounced about so often that it only seeps down (diffusion: thick cloud still lets a share through)
        lum += sun * (max(lup, 0.04) * 0.40 / (1.0 + 0.18 * od));
        // over a town at night the street lamps light the clouds from below, a dull orange, brighter than the sky behind
        lum += vec3f(0.080, 0.053, 0.034) * (G.swell2.z * G.style.y * (1.0 - 0.65 * f) * (0.55 + 0.45 * open_l) * (0.6 + 0.6 * exp(-max(c, 0.0) * 3.0)));
        // sky light: all of it at the tops, a part filtered down through the cloud at the base; and the lit ground
        lum += sky_l * (0.30 + 0.75 * f);
        // (between two billows less of everything comes in)
        lum *= open_l;
        lum += (sun * max(lup, 0.0) * 0.14 + zen * 0.12) * (1.0 - f);
        if (glow_on > 0.0) {
            // (lit while the sun is above this height's own horizon; the light comes in low, so mostly from below)
            let dip_f = mix(dip_b, dip_t, f);
            lum += glow_col * glow_on * smoothstep(-1.1 * dip_f, -0.6 * dip_f, s_el) * (0.35 + 0.65 * exp(-2.5 * f)) * (0.4 + 0.6 * (1.0 - exp(-d * 5.0)));
        }
        let a = 1.0 - exp(-d * ds * CLOUD_EXT);
        col += lum * a * trans;
        t_mean += ts * a * trans;
        trans *= 1.0 - a;
        if (trans < 0.03) { col *= 1.0 / (1.0 - trans); t_mean *= 1.0 / (1.0 - trans); trans = 0.0; break; }
    }
    let op = 1.0 - trans;
    if (op < 0.001) { return none; }
    let tm = t_mean / op;
    // aerial perspective on distant cloud, and a soft end at the marching limit
    let haze = sky_radiance(normalize(vec3f(dir.x, max(dir.y, 0.04), dir.z)));
    col = mix(col, haze * op, 1.0 - exp(-tm * vec3f(1.5e-5, 2.0e-5, 3.0e-5)));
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

// The curtains' light at `pb` (unit vector, body frame) `f` of the way up (0 lower edge .. 1 top). `blur` (degrees
// of latitude) widens the sheets, keeping their light, and `orb` (0..1, seen from orbit) evens out the rays and
// softens the lower edge: from far off the shells the curtains are sampled on, and the rays across them, would
// otherwise show as steps and blocks.
fn aurora_emit(pb: vec3f, f: f32, tm: f32, blur: f32, orb: f32) -> vec3f {
    let lat = degrees(asin(clamp(abs(pb.y), 0.0, 1.0)));
    if (lat < 58.0 || lat > 78.0) { return vec3f(0.0); }
    let lon = atan2(pb.z, pb.x);
    // the fold of each sheet: slow broad swings and quicker small ones, drifting along the oval
    let q = pb.xz * 14.0;
    let w1 = fbm(q + vec2f(tm * 0.004, -tm * 0.003), 2u, 131u);
    let w2 = vnoise_d(q * 3.1 + vec2f(-tm * 0.011, tm * 0.009), 132u).x;
    // (from orbit the small quick folds are lost in the glow: the sheets follow the broad swings only)
    let w2o = w2 * (1.0 - 0.75 * orb);
    let d0 = lat - (66.5 + 2.6 * w1 + 0.7 * w2o);
    let d1 = lat - (70.0 + 1.8 * w1 - 0.9 * w2o);
    let wd0 = 0.28 + 0.30 * f;
    let wd2 = wd0 * wd0 + blur * blur;
    let sheet = (exp(-d0 * d0 / wd2) + 0.55 * exp(-d1 * d1 / wd2)) * (wd0 * inverseSqrt(wd2)) + 0.05 * exp(-d0 * d0 / (4.0 + blur * blur));
    // rays: fine streaks along each sheet, drifting, and brighter stretches that come and go (from orbit, their mean)
    let ray = 0.5 + 0.5 * sin(lon * 260.0 + 4.0 * w2 + tm * 0.25);
    let rays = mix(mix(1.0, ray * ray, 0.65), 0.594, orb);
    let surge = smoothstep(-0.5, 0.6, vnoise_d(q * 0.8 + vec2f(tm * 0.006, 0.0), 133u).x);
    let green = vec3f(0.12, 1.0, 0.38) * smoothstep(0.0, 0.05 + 0.30 * orb, f) * exp(-3.2 * f);
    let red = vec3f(1.0, 0.10, 0.22) * 0.22 * smoothstep(0.35, 0.75, f) * (1.0 - smoothstep(0.85 - 0.35 * orb, 1.0, f));
    return (green + red) * sheet * rays * (0.25 + 0.75 * surge);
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
    let orb = G.space.w;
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
            let cs = abs(dot(dir, up));
            let slant = 1.0 / max(cs, 0.15);
            // from orbit: blur each sheet over the ground the ray crosses between two shells (long near the limb)
            // and over the pixel, so neither the shells nor the pixels show
            let blur = orb * 57.3 * ((hi - lo) / f32(n) * 1.8 / max(cs, 0.04) + t * G.screen.w * 2.0) / rs;
            col += aurora_emit(up * rot, f, tm, blur, orb) * slant * dk;
        }
    }
    return col / f32(n);
}

// ---------------------------------------------------------------- ray tracing
// Sun visibility by ray tracing, or -1 for the shadow map alone. On GPUs with ray queries the renderer puts
// shaders/rt.wgsl in place of this stub (raytrace.rs `with_rt`).
// RT_STUB_BEGIN
fn rt_sun_visibility(rel: vec3f, n: vec3f, dist: f32, frag: vec2f) -> f32 { return -1.0; }
fn gi_ambient(rel: vec3f, n: vec3f) -> vec4f { return vec4f(0.0); }
fn rt_reflect(o_rel: vec3f, d: vec3f, tmax: f32) -> vec4f { return vec4f(0.0); }
fn rt_local_visibility(rel: vec3f, n: vec3f, lp: vec3f, radius: f32, housing: f32, frag: vec2f) -> f32 { return -1.0; }
fn rt_refl_weight(rough: f32, dist: f32) -> f32 { return 0.0; }
fn rt_refl_dir(n: vec3f, v: vec3f, rough: f32, frag: vec2f) -> vec3f { return reflect(-v, n); }
fn rt_reflection(o_rel: vec3f, d: vec3f, tmax: f32, ground_gap: f32) -> vec4f { return vec4f(0.0); }
// RT_STUB_END
