// HUD / console text and shapes: instanced quads.
//
// ch 32..127: a character from the distance-field font atlas (src/uikit.rs). The quad is the glyph's
//   whole atlas cell. pad0 bits 0-7 = the face (1 Inter, 2 monospaced), bits 8-15 = extra weight
//   (0 = as designed, 255 = bold). pad1 = colour of a soft halo behind the text (alpha 0 = none).
// ch = 0: a solid panel. pad0 = corner radius in pixels (f32 bits; half the size = a disc),
//   pad1 = outline width in pixels (f32 bits; 0 = filled). Edges are anti-aliased.
// ch = MINIMAP: the minimap image (binding 3), with the same corner radius as panels.
//   pad1 = cells across the image in the texture.
// ch = ARROW: a navigation arrow pointing up, rotated by pad0 (f32 radians, clockwise),
//   filled with the colour and outlined in white.
// ch = ICON: a button-prompt icon (src/prompts.rs) in the colour, anti-aliased. pad0 = which icon
//   (1 cross, 2 circle, 3 square, 4 triangle, 5 d-pad, 6 mouse, 7 menu lines, 8 view squares),
//   9 chevron left, 10 chevron right, 11 check mark),
//   pad1 = its variant (d-pad: the arm lit, 0 up 1 right 2 down 3 left; mouse: the button lit,
//   0 left 1 right 2 middle).
// ch = SHADOW: the soft shadow of a rounded rectangle. The quad is the rectangle grown by the blur
//   on every side; pad0 = corner radius, pad1 = blur in pixels (both f32 bits).
// ch = GRADIENT: a rounded rectangle whose colour runs from the colour (top) to pad1 (bottom,
//   a packed colour). pad0 = corner radius (f32 bits).
//
// Colours are sRGB; when the output is an sRGB surface they are decoded first, so a colour
// shows as written (the hardware encodes on write).

const MINIMAP: u32 = 0xFFFFFF01u;
const ARROW: u32 = 0xFFFFFF02u;
const ICON: u32 = 0xFFFFFF03u;
const SHADOW: u32 = 0xFFFFFF04u;
const GRADIENT: u32 = 0xFFFFFF05u;
// the font atlas: 16 x 12 cells of 64 px, the distance field reaching 6 px each way
const FONT_CELL: f32 = 64.0;
const FONT_SPREAD: f32 = 6.0;
const FONT_EM: f32 = 40.0;

struct Glyph { pos: vec2f, size: vec2f, ch: u32, color: u32, pad0: u32, pad1: u32 };
// mini: how the minimap on screen maps onto its image: shift (u, v) of the player from the
// image centre in image units, scale (screen minimap side / image side), rotation (radians)
struct Screen { px: vec4f, flags: vec4f, mini: vec4f };
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> glyphs: array<Glyph>;
@group(0) @binding(2) var<uniform> screen: Screen;
@group(0) @binding(3) var minimap: texture_2d<f32>;
@group(0) @binding(4) var lin: sampler;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) ch: u32,
    @location(2) color: vec4f,
    @location(3) @interpolate(flat) size: vec2f,
    @location(4) @interpolate(flat) p0: u32,
    @location(5) @interpolate(flat) p1: u32,
};

fn to_linear(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ii: u32) -> VOut {
    let g = glyphs[ii];
    let corner = array<vec2f, 6>(vec2f(0., 0.), vec2f(1., 0.), vec2f(1., 1.), vec2f(0., 0.), vec2f(1., 1.), vec2f(0., 1.))[vid];
    let px = g.pos + corner * g.size;
    var o: VOut;
    o.clip = vec4f(px.x * screen.px.z * 2.0 - 1.0, 1.0 - px.y * screen.px.w * 2.0, 0.0, 1.0);
    o.uv = corner;
    o.ch = g.ch;
    var c = unpack4x8unorm(g.color);
    if (screen.flags.x > 0.5) { c = vec4f(to_linear(c.rgb), c.a); }
    o.color = c;
    o.size = g.size;
    o.p0 = g.pad0;
    o.p1 = g.pad1;
    return o;
}

/// signed distance to a rounded rectangle of half-size b and corner radius r, centred on 0
fn sd_round_rect(p: vec2f, b: vec2f, r: f32) -> f32 {
    let q = abs(p) - b + vec2f(r);
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

/// coverage of a rounded rect in pixels (1 inside, 0 outside, 1 px anti-aliased edge)
fn shape_cov(i: VOut) -> f32 {
    let half = i.size * 0.5;
    let p = (i.uv - 0.5) * i.size;
    let r = min(bitcast<f32>(i.p0), min(half.x, half.y));
    let d = sd_round_rect(p, half, max(r, 0.0));
    var cov = clamp(0.5 - d, 0.0, 1.0);
    let ring = bitcast<f32>(i.p1);
    if (ring > 0.0) {
        cov = cov * clamp(d + ring + 0.5, 0.0, 1.0);
    }
    return cov;
}

fn sd_seg(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

/// equilateral triangle pointing up the screen, half-side r, centred on its centroid (y down)
fn sd_tri(q: vec2f, r: f32) -> f32 {
    let k = sqrt(3.0);
    var p = vec2f(abs(q.x) - r, -q.y + r / k);
    if (p.x + k * p.y > 0.0) {
        p = vec2f(p.x - k * p.y, -k * p.x - p.y) / 2.0;
    }
    p.x = p.x - clamp(p.x, -2.0 * r, 0.0);
    return -length(p) * sign(p.y);
}

/// signed distance to a prompt icon; p is -1..1 across the glyph's shorter side, y down
fn icon_sd(id: u32, v: u32, p: vec2f) -> f32 {
    switch id {
        case 1u: {
            return min(sd_seg(p, vec2f(-0.55, -0.55), vec2f(0.55, 0.55)), sd_seg(p, vec2f(-0.55, 0.55), vec2f(0.55, -0.55))) - 0.12;
        }
        case 2u: {
            return abs(length(p) - 0.56) - 0.12;
        }
        case 3u: {
            return abs(sd_round_rect(p, vec2f(0.52), 0.06)) - 0.11;
        }
        case 4u: {
            return abs(sd_tri(p - vec2f(0.0, 0.1), 0.66)) - 0.11;
        }
        case 5u: {
            let plus = min(sd_round_rect(p, vec2f(0.3, 0.92), 0.08), sd_round_rect(p, vec2f(0.92, 0.3), 0.08));
            var d = abs(plus) - 0.06;
            if (v < 4u) {
                let dirs = array<vec2f, 4>(vec2f(0.0, -0.6), vec2f(0.6, 0.0), vec2f(0.0, 0.6), vec2f(-0.6, 0.0));
                let arm = sd_round_rect(p - dirs[v], vec2f(0.33), 0.0);
                d = min(d, max(plus, arm));
            }
            return d;
        }
        case 6u: {
            let body = sd_round_rect(p, vec2f(0.6, 0.92), 0.55);
            var d = abs(body) - 0.07;
            d = min(d, max(sd_seg(p, vec2f(-0.6, -0.15), vec2f(0.6, -0.15)) - 0.05, body));
            d = min(d, sd_seg(p, vec2f(0.0, -0.92), vec2f(0.0, -0.15)) - 0.05);
            if (v == 0u) { d = min(d, max(body, max(p.x, p.y + 0.15))); }
            if (v == 1u) { d = min(d, max(body, max(-p.x, p.y + 0.15))); }
            if (v == 2u) { d = min(d, sd_round_rect(p - vec2f(0.0, -0.52), vec2f(0.11, 0.22), 0.11)); }
            return d;
        }
        case 7u: {
            var d = 1e9;
            for (var k = -1; k <= 1; k = k + 1) {
                let y = f32(k) * 0.45;
                d = min(d, sd_seg(p, vec2f(-0.62, y), vec2f(0.62, y)) - 0.1);
            }
            return d;
        }
        case 8u: {
            let front = sd_round_rect(p - vec2f(0.2, 0.2), vec2f(0.45), 0.1);
            let back = sd_round_rect(p + vec2f(0.2, 0.2), vec2f(0.45), 0.1);
            return min(abs(front) - 0.09, max(abs(back) - 0.09, -(front + 0.09)));
        }
        case 9u: {
            return min(sd_seg(p, vec2f(0.28, -0.62), vec2f(-0.3, 0.0)), sd_seg(p, vec2f(-0.3, 0.0), vec2f(0.28, 0.62))) - 0.13;
        }
        case 10u: {
            return min(sd_seg(p, vec2f(-0.28, -0.62), vec2f(0.3, 0.0)), sd_seg(p, vec2f(0.3, 0.0), vec2f(-0.28, 0.62))) - 0.13;
        }
        case 11u: {
            return min(sd_seg(p, vec2f(-0.62, 0.02), vec2f(-0.2, 0.46)), sd_seg(p, vec2f(-0.2, 0.46), vec2f(0.64, -0.46))) - 0.14;
        }
        default: {
            return 1e9;
        }
    }
}

fn unpack_colour(c: u32) -> vec4f {
    var v = unpack4x8unorm(c);
    if (screen.flags.x > 0.5) { v = vec4f(to_linear(v.rgb), v.a); }
    return v;
}

// An HDR window (screen.flags.y: 1 scRGB, 2 HDR10): the HUD at paper white (screen.flags.z nits), hdr.wgsl.
@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let v = fs_sdr(i);
    if (screen.flags.y > 0.5) { return vec4f(hdr_ui(v.rgb, screen.flags.y, screen.flags.z), v.a); }
    return v;
}

fn fs_sdr(i: VOut) -> vec4f {
    if (i.ch == 0u) {
        let cov = select(1.0, shape_cov(i), i.p0 != 0u || i.p1 != 0u);
        if (cov <= 0.0) { discard; }
        return vec4f(i.color.rgb, i.color.a * cov);
    }
    if (i.ch == SHADOW) {
        let blur = bitcast<f32>(i.p1);
        let half = i.size * 0.5 - vec2f(blur);
        let r = min(bitcast<f32>(i.p0), min(half.x, half.y));
        let d = sd_round_rect((i.uv - 0.5) * i.size, half, max(r, 0.0));
        let a = 1.0 - smoothstep(-blur, blur, d);
        if (a <= 0.0) { discard; }
        return vec4f(i.color.rgb, i.color.a * a * a);
    }
    if (i.ch == GRADIENT) {
        let half = i.size * 0.5;
        let r = min(bitcast<f32>(i.p0), min(half.x, half.y));
        let cov = clamp(0.5 - sd_round_rect((i.uv - 0.5) * i.size, half, max(r, 0.0)), 0.0, 1.0);
        if (cov <= 0.0) { discard; }
        let c = mix(i.color, unpack_colour(i.p1), smoothstep(0.0, 1.0, i.uv.y));
        return vec4f(c.rgb, c.a * cov);
    }
    if (i.ch == MINIMAP) {
        let cov = shape_cov(i);
        if (cov <= 0.0) { discard; }
        let n = f32(i.p1);
        let dim = vec2f(textureDimensions(minimap));
        // the image is drawn around where the player was a moment ago and a little larger than
        // the minimap; shift and turn it so the map glides under a fixed player arrow
        let q = i.uv - 0.5;
        let ca = cos(screen.mini.w);
        let sa = sin(screen.mini.w);
        let r = vec2f(q.x * ca + q.y * sa, -q.x * sa + q.y * ca);
        let src = 0.5 + r * screen.mini.z + screen.mini.xy;
        let t = clamp(src * n, vec2f(0.5), vec2f(n - 0.5)) / dim;
        var c = textureSampleLevel(minimap, lin, t, 0.0).rgb;
        if (screen.flags.x > 0.5) { c = to_linear(c); }
        return vec4f(c, i.color.a * cov);
    }
    if (i.ch == ARROW) {
        let a = bitcast<f32>(i.p0);
        // into the arrow's own frame: y down the screen, the tip at -y
        let p0 = (i.uv - 0.5) * i.size;
        let ca = cos(a);
        let sa = sin(a);
        let p = vec2f(p0.x * ca + p0.y * sa, -p0.x * sa + p0.y * ca) / (min(i.size.x, i.size.y) * 0.5);
        // a chevron: tip (0,-0.9), wings (+-0.65, 0.75), notch (0, 0.35)
        let x = abs(p.x);
        let d_side = dot(vec2f(x, p.y + 0.9), normalize(vec2f(1.65, -0.65)));
        let d_notch = dot(vec2f(x, p.y - 0.35), normalize(vec2f(-0.4, 0.65)));
        let d = max(d_side, d_notch);
        let px = 2.0 / min(i.size.x, i.size.y); // one screen pixel in arrow units
        let inner = clamp(0.5 - (d + 2.2 * px) / px, 0.0, 1.0);
        let outer = clamp(0.5 - d / px, 0.0, 1.0);
        if (outer <= 0.0) { discard; }
        let edge = vec3f(1.0);
        return vec4f(mix(edge, i.color.rgb, inner), outer * i.color.a);
    }
    if (i.ch == ICON) {
        let s = min(i.size.x, i.size.y) * 0.5;
        let d = icon_sd(i.p0, i.p1, (i.uv - 0.5) * i.size / s);
        let cov = clamp(0.5 - d * s, 0.0, 1.0);
        if (cov <= 0.0) { discard; }
        return vec4f(i.color.rgb, i.color.a * cov);
    }
    // text: one cell of the distance-field atlas
    if (i.ch < 32u || i.ch > 127u) { discard; }
    let idx = i.ch - 32u;
    let face = max(i.p0 & 0xffu, 1u) - 1u;
    let cell = vec2f(f32(idx % 16u), f32(idx / 16u + min(face, 1u) * 6u));
    let dims = vec2f(textureDimensions(atlas));
    let inner = clamp(i.uv, vec2f(0.5 / FONT_CELL), vec2f(1.0 - 0.5 / FONT_CELL));
    let sd = textureSampleLevel(atlas, lin, (cell + inner) * FONT_CELL / dims, 0.0).r;
    // signed distance to the outline in screen pixels (positive inside)
    let scale = i.size.y / FONT_CELL;
    let em = FONT_EM * scale;
    let weight = f32((i.p0 >> 8u) & 0xffu) / 255.0;
    // small text gets a little extra weight, which keeps thin strokes from fading
    let d = (sd - 0.5) * 2.0 * FONT_SPREAD * scale + weight * 0.045 * em + clamp((18.0 - em) * 0.012, 0.0, 0.1);
    let a = clamp(d + 0.5, 0.0, 1.0);
    let halo = unpack_colour(i.p1);
    if (halo.a > 0.0) {
        let reach = max(FONT_SPREAD * scale, 1.0);
        let ha = halo.a * smoothstep(0.0, 1.0, clamp(1.0 + (d - 0.5) / reach, 0.0, 1.0));
        let ta = a * i.color.a;
        let alpha = ta + (1.0 - ta) * ha;
        if (alpha <= 0.0) { discard; }
        return vec4f((i.color.rgb * ta + halo.rgb * ha * (1.0 - ta)) / max(alpha, 1e-4), alpha);
    }
    if (a <= 0.0) { discard; }
    return vec4f(i.color.rgb, i.color.a * a);
}
