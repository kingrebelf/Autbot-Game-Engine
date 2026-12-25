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

// Lamps from afar. A street lamp some hundred metres off is smaller than a pixel, but bright enough to be the
// brightest thing there: without this its lens is lost between the pixels, and a city at night shows lit pavements
// under no lamps. One small disc per light, as bright as the lamp's lens is over the pixels it is spread on; the
// bloom does the rest. Close by the lamp's own model shows.
struct GOut {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) col: vec3f,
};

@vertex
fn vs_glare(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> GOut {
    var corners = array<vec2f, 6>(vec2f(-1.0, -1.0), vec2f(1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, -1.0), vec2f(1.0, 1.0), vec2f(-1.0, 1.0));
    let c = corners[vi];
    var o: GOut;
    o.clip = vec4f(0.0, 0.0, -1.0, 1.0);
    o.uv = c;
    let li = LL.l[ii];
    let dist = length(li.pos_range.xyz);
    let near = smoothstep(35.0, 90.0, dist);
    if (ii >= LL.n.x || near <= 0.0 || G.misc.w > 0.0) { return o; }
    // (a lamp that points down shows its lens to the side only under the rim of its housing)
    var face = 1.0;
    if (li.color.w > -1.5) {
        let k = dot(-li.pos_range.xyz / dist, li.dir_inner.xyz);
        face = 0.10 + 0.90 * smoothstep(li.color.w - 0.45, li.dir_inner.w, k);
    }
    // the lens: 0.2 m across, drawn at least a pixel and a half wide and dimmed by as much as that spreads it
    let px = dist * G.screen.w;
    let r = max(0.12, 0.85 * px);
    let lum = min(face * near / (3.14159 * r * r), 6.0);
    // (nudged towards the eye, out of the lamp's own housing)
    let clip = P.view_proj * vec4f(li.pos_range.xyz * (1.0 - min(0.8 / dist, 0.02)), 1.0);
    // the disc is drawn twice as wide as the lens, for its soft edge
    let half = 2.0 * r / px * G.screen.zw * clip.w;
    o.clip = vec4f(clip.xy + c * half * 2.0, clip.zw);
    o.col = apply_fog(li.color.rgb * lum, li.pos_range.xyz) - apply_fog(vec3f(0.0), li.pos_range.xyz);
    return o;
}

@fragment
fn fs_glare(i: GOut) -> @location(0) vec4f {
    let d2 = dot(i.uv, i.uv);
    if (d2 >= 1.0) { discard; }
    return vec4f(i.col * (exp(-d2 * 4.0) - 0.0183), 0.0);
}
