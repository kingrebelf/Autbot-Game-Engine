// Hierarchical depth (Hi-Z) pyramid for occlusion culling.
// Depth is reverse-Z (1 = near, 0 = far), so the conservative value of a
// region is its MINIMUM (the farthest surface): something is hidden only if
// it lies behind the farthest thing in the area it covers.
// DEPTH_TEX and SAMPLES are replaced by the renderer (single- or multisampled depth).

@group(0) @binding(0) var depth_tex: DEPTH_TEX;
@group(0) @binding(1) var src: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((vid << 1u) & 2u), f32(vid & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

// Scene depth (any size) -> pyramid base (power of two, at most the scene size).
@fragment
fn fs_first(@builtin(position) p: vec4f) -> @location(0) f32 {
    let dims = vec2f(textureDimensions(depth_tex));
    let out = vec2f(textureDimensions(src)) * 2.0; // `src` is bound to level 1 here: base is twice its size
    let scale = dims / out;
    let lo = vec2i(floor((p.xy - 0.5) * scale));
    let hi = min(vec2i(ceil((p.xy + 0.5) * scale)), vec2i(dims)) - 1;
    var d = 1.0;
    for (var y = lo.y; y <= hi.y; y++) {
        for (var x = lo.x; x <= hi.x; x++) {
            for (var s = 0; s < SAMPLES; s++) {
                d = min(d, textureLoad(depth_tex, vec2i(x, y), s));
            }
        }
    }
    return d;
}

// Level n-1 -> level n (exact 2x2 minimum).
@fragment
fn fs_down(@builtin(position) p: vec4f) -> @location(0) f32 {
    let c = vec2i(p.xy) * 2;
    let a = textureLoad(src, c, 0).x;
    let b = textureLoad(src, c + vec2i(1, 0), 0).x;
    let e = textureLoad(src, c + vec2i(0, 1), 0).x;
    let f = textureLoad(src, c + vec2i(1, 1), 0).x;
    return min(min(a, b), min(e, f));
}
