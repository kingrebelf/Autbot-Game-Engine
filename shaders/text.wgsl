// HUD / console text and shapes: instanced quads.
//
// ch > 0 and < 128: a character from the 8x8 bitmap font atlas. pad0 = 1 draws it smoothed
//   (bilinear + threshold) so it scales to any size, otherwise as hard pixels.
// ch = 0: a solid panel. pad0 = corner radius in pixels (f32 bits; half the size = a disc),
//   pad1 = outline width in pixels (f32 bits; 0 = filled). Edges are anti-aliased.
// ch = MINIMAP: the minimap image (binding 3), with the same corner radius as panels.
//   pad1 = cells across the image in the texture.
// ch = ARROW: a navigation arrow pointing up, rotated by pad0 (f32 radians, clockwise),
//   filled with the colour and outlined in white.
// ch = ICON: a button-prompt icon (src/prompts.rs) in the colour, anti-aliased. pad0 = which icon
//   (1 cross, 2 circle, 3 square, 4 triangle, 5 d-pad, 6 mouse, 7 menu lines, 8 view squares),
//   pad1 = its variant (d-pad: the arm lit, 0 up 1 right 2 down 3 left; mouse: the button lit,
//   0 left 1 right 2 middle).
//
// Colours are sRGB; when the output is an sRGB surface they are decoded first, so a colour
// shows as written (the hardware encodes on write).

const MINIMAP: u32 = 0xFFFFFF01u;
const ARROW: u32 = 0xFFFFFF02u;
const ICON: u32 = 0xFFFFFF03u;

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
        default: {
            return 1e9;
        }
    }
}

fn font(t: vec2i) -> f32 {
    if (t.y < 0 || t.y > 7) { return 0.0; }
    return textureLoad(atlas, t, 0).r;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    if (i.ch == 0u) {
        let cov = select(1.0, shape_cov(i), i.p0 != 0u || i.p1 != 0u);
        if (cov <= 0.0) { discard; }
        return vec4f(i.color.rgb, i.color.a * cov);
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
    // font
    let fx = i32(i.ch) * 8;
    if (i.p0 == 1u) {
        // smoothed: bilinear over the 8x8 cell, threshold with a pixel-wide ramp
        let s = i.uv * 8.0 - 0.5;
        let b = floor(s);
        let f = s - b;
        let x0 = clamp(i32(b.x), -1, 8);
        let y0 = i32(b.y);
        var v = 0.0;
        let c00 = select(0.0, font(vec2i(fx + x0, y0)), x0 >= 0 && x0 <= 7);
        let c10 = select(0.0, font(vec2i(fx + x0 + 1, y0)), x0 + 1 >= 0 && x0 + 1 <= 7);
        let c01 = select(0.0, font(vec2i(fx + x0, y0 + 1)), x0 >= 0 && x0 <= 7);
        let c11 = select(0.0, font(vec2i(fx + x0 + 1, y0 + 1)), x0 + 1 >= 0 && x0 + 1 <= 7);
        v = mix(mix(c00, c10, f.x), mix(c01, c11, f.x), f.y);
        let w = clamp(8.0 / i.size.y, 0.15, 0.5);
        let a = smoothstep(0.5 - w, 0.5 + w, v);
        if (a <= 0.0) { discard; }
        return vec4f(i.color.rgb, i.color.a * a);
    }
    let texel = vec2i(fx + min(i32(i.uv.x * 8.0), 7), min(i32(i.uv.y * 8.0), 7));
    let a = textureLoad(atlas, texel, 0).r;
    if (a < 0.5) { discard; }
    return i.color;
}
