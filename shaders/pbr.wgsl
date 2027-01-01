// ---------------------------------------------------------------------------
// Textured PBR materials (src/pbr.rs): put in place of the stub in entity.wgsl on GPUs with texture binding
// arrays. Every texture of every loaded model is one element of `pbr_tex`; a material names its textures by
// slot. Until a slot's texture has streamed in (`pbr_resident`) the vertex colour stands in for it.
// ---------------------------------------------------------------------------
struct PbrMat {
    base: vec4f,      // base colour factor
    emissive: vec4f,  // emissive factor, w alpha cut-off
    pbr: vec4f,       // metallic, roughness, normal scale, occlusion strength
    tex: vec4u,       // base colour, normal, roughness(+metal), occlusion
    tex2: vec4u,      // emissive, flags, metal (BeamNG), shading model (lighting.wgsl SHADE_*)
    ext: vec4f,       // the shading model's parameters (skin: scattering lengths, strength; hair: shifts, strength, angle)
    layer: vec4f,     // clear coat amount, clear coat roughness, sheen roughness, 0
    sheen: vec4f,     // sheen colour, 0
};
@group(3) @binding(0) var<storage, read> pbr_mats: array<PbrMat>;
@group(3) @binding(1) var<storage, read> pbr_resident: array<u32>;
@group(3) @binding(2) var pbr_tex: binding_array<texture_2d<f32>, 1024>;
@group(3) @binding(3) var pbr_samp: sampler;

const PBR_NO_TEX: u32 = 0xffffffffu;

fn pbr_has(t: u32) -> bool {
    return t != PBR_NO_TEX && pbr_resident[t] != 0u;
}

fn pbr_at(t: u32, uv: vec2f, dux: vec2f, duy: vec2f) -> vec4f {
    return textureSampleGrad(pbr_tex[t], pbr_samp, uv, dux, duy);
}

// The maps a generated skin has in place of roughness, occlusion, emission and metal (pbr.rs F_SKIN_MAPS): 0 and 1 its
// zones, 2 pores, 3 lines. x is -1 while a map is not there. (Behind this name, so that skin_close stays in entity.wgsl.)
fn pbr_extra(flags: u32, k: u32, uv: vec2f, dux: vec2f, duy: vec2f) -> vec4f {
    let m = pbr_mats[((flags >> 20u) & 255u) | (((flags >> 16u) & 15u) << 8u)];
    var t = m.tex.z;
    if (k == 1u) { t = m.tex.w; }
    if (k == 2u) { t = m.tex2.x; }
    if (k == 3u) { t = m.tex2.z; }
    if ((m.tex2.y & 16u) == 0u || !pbr_has(t)) { return vec4f(-1.0); }
    return pbr_at(t, uv, dux, duy);
}
// The base colour picture of a material anywhere on it (the iris seen through the cornea).
fn pbr_base(flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, or_else: vec3f) -> vec3f {
    let m = pbr_mats[((flags >> 20u) & 255u) | (((flags >> 16u) & 15u) << 8u)];
    if (!pbr_has(m.tex.x)) { return or_else; }
    return pbr_at(m.tex.x, uv, dux, duy).rgb * m.base.rgb;
}
// Whether a place of the strand atlas is the shade beneath the locks (its eighth column, upper half), not a strand.
fn strand_shade(uv: vec2f, m: PbrMat) -> bool {
    let f = fract(uv);
    return f.y < 0.5 && floor(f.x * 16.0) == 8.0 && m.layer.x > 0.0;
}

/// Single short hairs in columns (`lane`), as many as the cover `c` says, each beginning at a cover of its own.
fn cap_hairs(lane: f32, c: f32, seed: f32) -> f32 {
    let id = floor(lane) + seed * 17.0;
    let own = fract(sin(id * 12.9898) * 43758.547);
    let part = c * (2.2 + 1.6 * own) + own * 5.0;
    let here = fract(sin(id * 78.233 + floor(part) * 37.719) * 24634.635);
    let at = fract(part);
    // (none at all in the thinnest of the cover: one by itself on a forehead is a dash of ink)
    // (one side of the lane or the other: evenly apart they are a comb)
    let side = abs(fract(lane) - 0.32 - 0.36 * fract(own * 7.3));
    return smoothstep(0.34, 0.08, side) * smoothstep(0.0, 0.2, at) * smoothstep(1.0, 0.6, at) * smoothstep(here - 0.1, here + 0.1, c * 1.38 - 0.22);
}
// Hair ribbons (charstudio/human/groom.rs): what the strand atlas says of a strand, and the whole numbers in the uv of
// its ribbon (u: how light, 0..15, and which of four; v: how much has gone grey, 0..15), made into a colour. A lighter
// strand is one with less pigment to cross, so it is brighter and less red than its neighbour, not just brighter;
// a strand is grey altogether or not at all.
fn strand_colour(p: PbrOut, b: vec4f, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, m: PbrMat) -> PbrOut {
    var o = p;
    let iu = floor(uv.x);
    let own = b.r * 2.0 * (iu - 16.0 * floor(iu / 16.0)) / 7.5;
    // (without depth it is no strand but the hair beneath them all, seen as a mixture)
    let share = floor(uv.y) / 15.0;
    // (nor is it one strand any more where a pixel covers several: their numbers average to a half, and a threshold on
    // that would turn whole ribbons grey or dark)
    // (measured across the strands, whichever way they run on the screen: by the smaller of the two screen directions, one
    // stretch of a lock that lay level showed its strands, hard and dark, and the rest of it did not)
    let px = length(vec2f(dux.x, duy.x)) * 2048.0;
    let one = smoothstep(0.01, 0.08, b.b) * (1.0 - smoothstep(0.7, 2.5, px));
    let grey = mix(share, smoothstep(b.g - 0.17, b.g + 0.17, share * 1.34 - 0.17), one);
    var pig = pow(max(m.base.rgb, vec3f(1e-4)), vec3f(clamp(1.2 - 0.2 * own, 0.8, 1.3))) * (0.55 + 0.45 * own);
    // (the asked colour is what one sees of the hair, whose light has crossed many strands and is purer for it: strands of
    // that colour, lit, come out ginger where it says brown. Dyes and black stay as they are)
    let mean = dot(pig, vec3f(1.0 / 3.0));
    let warm = step(pig.g, pig.r) * step(pig.b, pig.g);
    pig = mix(vec3f(mean), pig, mix(1.0, mix(0.58, 0.85, smoothstep(0.08, 0.30, mean)), warm));
    // (hair is darkest where it has just grown, and its ends have had a year or more of sun: how far along its lock a
    // place is, from the atlas, whose columns are as long as a lock but for the few that hold several tiles. Black hair
    // hardly bleaches, and neither do dyes)
    let col = floor(fract(uv.x) * 16.0);
    let tiles = select(select(1.0, 2.0, col == 7.0), 4.0, col == 12.0);
    // (the shade under the locks is all roots; brows, stubble and coils have neither end)
    var along = fract(fract(uv.y) * tiles);
    if (col == 8.0 && fract(uv.y) < 0.5) { along = 0.12; } else if (col == 8.0 || col > 12.5) { along = 0.46; }
    // (cropped hair has no old ends: pale tips over dark roots were light blobs on a fair head)
    if (m.ext.z < 0.5) { along = mix(0.46, along, smoothstep(0.18, 0.5, m.ext.z) * 0.5); }
    let bleach = warm * smoothstep(0.02, 0.10, mean);
    pig *= mix(vec3f(1.0), mix(vec3f(0.74, 0.72, 0.70), vec3f(1.24, 1.20, 1.12), smoothstep(0.0, 0.9, along)), bleach);
    o.albedo = mix(pig, m.sheen.rgb * (0.45 + 0.55 * min(own, 1.3)), grey);
    o.sheen = vec3f(0.0);
    // the hair beneath the locks is a shade on the scalp's skin: a mixture of
    // the two in one colour. Cut out by a dither like the strands, half a cover is a grid of dots in every picture
    // (where it is solid it is hair, and lit as hair is: lit as skin it was near black away from the sun, and showed between
    // the patches of short hair on the back of a head as the rims of scales)
    // (the solid end of this tile lies beside one of stubble, and in smaller copies of the picture the two run together: held to
    // 0.97, a patch of a black crown was lit as skin, as grey as felt. Cropped hair is this shade and little else: lit as locks
    // from there on, a shorn head wore a black rubber cap with a hard edge)
    if (strand_shade(uv, m) && b.a < select(0.88, 0.97, m.ext.z < 0.5)) {
        // (at its edge it gives way to the skin itself, over a centimetre: one colour of skin beside the real one is a
        // line along the hairline)
        o.alpha = smoothstep(0.0, 0.32, b.a);
        // (where there is little blood skin is paler, as `skin_close` has it on the face beside it)
        let bare = mix(m.layer.rgb, vec3f(dot(m.layer.rgb, vec3f(0.3, 0.6, 0.1))) * vec3f(1.17, 0.95, 0.72), 0.45);
        // (where it thins out it is hairs with skin between them, not a paler shade: the tile runs along the hairline and its
        // cover across it, so a hair is a stretch of a column, and there are as many as the cover says. From where a pixel
        // holds several it is the shade again)
        var cover = b.a;
        // (only where the two run across one another: where they run alongside, columns are contour lines round the ear)
        let du = vec2f(dux.x, duy.x);
        let dv = vec2f(dux.y, duy.y);
        let across = abs(du.x * dv.y - du.y * dv.x) / max(length(du) * length(dv), 1e-12);
        // (nor where the tile is drawn out over the wide triangles of the crown: hairs four millimetres thick)
        let face = cross(dpx, dpy);
        let wide = length(dux.x * cross(dpy, face) + duy.x * cross(face, dpx)) * 16.0 / max(dot(face, face), 1e-20);
        let apart = smoothstep(4.0, 6.0, wide) * (1.0 - smoothstep(0.72, 0.98, b.a)) * (1.0 - smoothstep(0.35, 0.95, px)) * smoothstep(0.45, 0.8, across);
        if (apart > 0.0) {
            let u = fract(fract(uv.x) * 16.0);
            // (three lots of them, leaning by turns to one side and the other, and one of them well over: all alongside each
            // other they are hatching)
            let lean = sin(u * 31.0) + 0.6 * sin(u * 83.0 + 2.0);
            let thin = max(max(cap_hairs(u * 190.0 + 1.5 * lean * b.a, b.a, 3.0), cap_hairs(u * 127.0 + 60.0 - (2.4 + 0.8 * lean) * b.a, b.a, 8.0)), 0.85 * cap_hairs(u * 95.0 + 130.0 + (3.4 - 0.8 * lean) * b.a, b.a * 0.8, 13.0));
            cover = mix(cover, clamp(0.16 * b.a + 0.42 * b.a * b.a + 0.62 * thin, 0.0, 0.96), apart);
        }
        o.albedo = mix(bare, o.albedo, min((1.0 - pow(1.0 - cover, 1.9)) / max(o.alpha, 0.01), 1.0));
        // (halfway between light skin and brown hair lies orange: thin hair greys the skin it stands on)
        o.albedo = mix(o.albedo, vec3f(dot(o.albedo, vec3f(0.3, 0.6, 0.1))) * vec3f(1.17, 0.95, 0.76), 0.25 * smoothstep(0.0, 0.12, b.a));
        o.shade = (o.shade & 0xfffffff0u) | SHADE_SKIN;
        o.ext = vec4f(0.5, 0.18, 0.09, 1.0) * vec4f(vec3f(1.0 - b.a), 1.0);
    }
    // for the light on it (entity.wgsl): how light the strand is, and a number of the ribbon's own
    o.layer = vec4f(own, fract(iu * 0.618 + floor(uv.y) * 0.381), b.b, 1.0);
    return o;
}

fn pbr_surface(flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, n_in: vec3f, vcol: vec3f, tint: vec3f) -> PbrOut {
    var o: PbrOut;
    let mi = ((flags >> 20u) & 255u) | (((flags >> 16u) & 15u) << 8u);
    let m = pbr_mats[mi];
    let fl = m.tex2.y;
    o.valid = true;
    o.n = n_in;
    o.alpha = m.base.a;
    o.cut = m.emissive.w;
    o.shade = m.tex2.w;
    o.ext = m.ext;
    o.layer = m.layer;
    o.sheen = m.sheen.rgb;
    o.tint = m.base.rgb * tint;
    // base colour (the vertex colour already holds the texture sampled at the vertex: it stands in while the
    // texture streams in, and is the colour of painted car bodies)
    o.albedo = vcol;
    if ((fl & 1u) == 0u && pbr_has(m.tex.x)) {
        let b = pbr_at(m.tex.x, uv, dux, duy);
        o.albedo = b.rgb * m.base.rgb * tint;
        o.alpha = b.a * m.base.a;
        if ((m.tex2.w & 15u) == SHADE_HAIR && m.layer.w > 0.5) {
            o = strand_colour(o, b, uv, dux, duy, dpx, dpy, m);
        }
    }
    // roughness and metal
    var rough = m.pbr.y;
    var metal = m.pbr.x;
    let maps = (fl & 16u) == 0u; // (F_SKIN_MAPS: those slots hold something else)
    if (maps && pbr_has(m.tex.z)) {
        let r = pbr_at(m.tex.z, uv, dux, duy);
        if ((fl & 4u) != 0u) {
            rough = r.r;
        } else {
            rough *= r.g;
            metal *= r.b;
        }
    }
    if (maps && pbr_has(m.tex2.z)) {
        metal = pbr_at(m.tex2.z, uv, dux, duy).r;
    }
    if ((m.tex2.w & 15u) == SHADE_HAIR && m.layer.w > 0.5 && strand_shade(uv, m)) { rough = 0.8; }
    o.rough = clamp(rough, 0.03, 1.0);
    // a metal has no diffuse colour: its tint goes into what it mirrors (lighting.wgsl g_metal)
    o.f0 = mix(0.04, clamp(lum(o.albedo), 0.12, 0.95), metal);
    g_metal = mix(vec3f(1.0), metal_hue(o.albedo), metal);
    // (what hair covers of the scalp has no oily film and no fuzz of its own to shine: black hair was grey felt)
    if ((m.tex2.w & 15u) == SHADE_HAIR && m.layer.w > 0.5 && strand_shade(uv, m)) {
        let hid = clamp(1.0 - o.ext.x * 2.0, 0.0, 1.0);
        o.f0 *= 1.0 - 0.85 * hid;
        // (stubble stands on skin that still shines between it)
        g_hid = hid * select(1.0, 0.25, m.ext.z < 0.5);
        o.ext.w *= 1.0 - 0.8 * hid;
    }
    o.albedo = o.albedo * (1.0 - 0.94 * metal);
    o.ao = 1.0;
    if (maps && pbr_has(m.tex.w)) {
        o.ao = mix(1.0, pbr_at(m.tex.w, uv, dux, duy).r, m.pbr.w);
    }
    o.emit = m.emissive.rgb;
    if (maps && pbr_has(m.tex2.x)) {
        o.emit *= pbr_at(m.tex2.x, uv, dux, duy).rgb;
    }
    // normal map, in the frame the screen derivatives of position and uv give (no stored tangents)
    if (pbr_has(m.tex.y)) {
        // (x and y only: z is rebuilt, so two-channel BC5 maps work the same as RGB ones)
        let txy = pbr_at(m.tex.y, uv, dux, duy).xy * 2.0 - 1.0;
        let t = vec3f(txy, sqrt(max(1.0 - dot(txy, txy), 0.0)));
        let dp2perp = cross(dpy, n_in);
        let dp1perp = cross(n_in, dpx);
        let T = dp2perp * dux.x + dp1perp * duy.x;
        let B = dp2perp * dux.y + dp1perp * duy.y;
        let mx = max(dot(T, T), dot(B, B));
        if (mx > 1e-20) {
            // (the screen's y runs down, so for a face towards the camera these two point against u and v: without the
            // sign every bump was a dent)
            let k = inverseSqrt(mx) * select(1.0, -1.0, dot(dpx, dp2perp) < 0.0);
            // glTF's green points up the image, which is against v; DirectX maps (BeamNG) point down
            let sy = select(-1.0, 1.0, (fl & 2u) != 0u);
            let nt = vec3f(t.xy * m.pbr.z, max(t.z, 0.05));
            o.n = normalize(T * (k * nt.x) + B * (k * nt.y * sy) + n_in * nt.z);
        }
    }
    return o;
}

// A see-through material (glTF alphaMode BLEND, pbr.rs F_BLEND): the glass pass draws it (entity.wgsl fs_glass).
fn pbr_blend(flags: u32) -> bool {
    let mi = ((flags >> 20u) & 255u) | (((flags >> 16u) & 15u) << 8u);
    return (pbr_mats[mi].tex2.y & 8u) != 0u;
}
