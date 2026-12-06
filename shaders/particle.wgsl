// Particles: camera-facing soft discs (smoke, dust, fire, sparks, steam, splashes...).
// Colours are premultiplied: a particle with alpha 0 adds light (fire, sparks), alpha 1 covers (smoke).

struct PassU { view_proj: mat4x4f, params: vec4u };
// pos: camera-relative centre; size: diameter in metres
// color: rgb albedo (lit like a soft surface) and opacity
// params: x glow (emitted light, times rgb), y rotation (radians), z additive 0..1, w stretch along velocity (unused: 0)
struct Part { pos: vec3f, size: f32, color: vec4f, params: vec4f };
@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> parts: array<Part>;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) id: u32,
};

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let p = parts[ii];
    var corners = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    let c = corners[vi];
    let dir = normalize(p.pos + vec3f(0.0, 1e-4, 0.0));
    var right = cross(dir, vec3f(0.0, 1.0, 0.0));
    if (length(right) < 1e-3) {
        right = vec3f(1.0, 0.0, 0.0);
    }
    right = normalize(right);
    let up = cross(right, dir);
    let s = sin(p.params.y);
    let co = cos(p.params.y);
    let r = vec2f(c.x * co - c.y * s, c.x * s + c.y * co);
    let wp = p.pos + (right * r.x + up * r.y) * (p.size * 0.5);
    var o: VOut;
    o.clip = P.view_proj * vec4f(wp, 1.0);
    o.rel = wp;
    o.uv = c;
    o.id = ii;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let p = parts[i.id];
    let d = length(i.uv);
    if (d >= 1.0) {
        discard;
    }
    // soft round edge
    let shape = 1.0 - smoothstep(0.35, 1.0, d);
    let a = clamp(p.color.a, 0.0, 1.0) * shape;
    var s = surface_default();
    s.albedo = p.color.rgb;
    s.n = -normalize(i.rel);
    s.rough = 1.0;
    s.wrap = 0.6;
    var col = lit(s, i.rel, i.clip.xy) * (1.0 - p.params.z);
    col += p.color.rgb * p.params.x;
    col = apply_fog(col, i.rel);
    // premultiplied: additive particles keep their colour but cover nothing
    return vec4f(col * a, a * (1.0 - p.params.z));
}
