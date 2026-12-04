// HUD / console text: instanced glyph quads from an 8x8 bitmap font atlas.

struct Glyph { pos: vec2f, size: vec2f, ch: u32, color: u32, pad0: u32, pad1: u32 };
@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> glyphs: array<Glyph>;
@group(0) @binding(2) var<uniform> screen: vec4f;

struct VOut { @builtin(position) clip: vec4f, @location(0) uv: vec2f, @location(1) @interpolate(flat) ch: u32, @location(2) color: vec4f };

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ii: u32) -> VOut {
    let g = glyphs[ii];
    let corner = array<vec2f, 6>(vec2f(0., 0.), vec2f(1., 0.), vec2f(1., 1.), vec2f(0., 0.), vec2f(1., 1.), vec2f(0., 1.))[vid];
    let px = g.pos + corner * g.size;
    var o: VOut;
    o.clip = vec4f(px.x * screen.z * 2.0 - 1.0, 1.0 - px.y * screen.w * 2.0, 0.0, 1.0);
    o.uv = corner;
    o.ch = g.ch;
    o.color = unpack4x8unorm(g.color);
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    if (i.ch == 0u) { return i.color; } // solid panel
    let texel = vec2i(i32(i.ch) * 8 + min(i32(i.uv.x * 8.0), 7), min(i32(i.uv.y * 8.0), 7));
    let a = textureLoad(atlas, texel, 0).r;
    if (a < 0.5) { discard; }
    return i.color;
}
