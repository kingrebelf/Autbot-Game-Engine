struct Vertex {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
};

@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Vertex(vec4f(uv * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0), uv);
}

@group(0) @binding(0) var art: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;

@fragment fn fs(i: Vertex) -> @location(0) vec4f {
    return textureSample(art, linear_sampler, i.uv);
}
