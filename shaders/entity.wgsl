// Scene entities (primitives and imported glTF meshes).

struct PassU { view_proj: mat4x4f, params: vec4u };
struct Ent { model: mat4x4f, color: vec4f, params: vec4f }; // params.x emissive
@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> ents: array<Ent>;

struct VIn {
    @location(0) pos: vec3f,
    @location(1) normal: vec4f,
    @location(2) color: vec4f,
    @location(3) uv: vec2f,
    @location(4) flags: u32,
};
struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(flat) ent: u32,
};

@vertex
fn vs(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    let e = ents[ii];
    // model matrix translation is camera-relative (set on the CPU)
    let wp = e.model * vec4f(v.pos, 1.0);
    var o: VOut;
    o.clip = P.view_proj * vec4f(wp.xyz, 1.0);
    o.rel = wp.xyz;
    o.normal = normalize((e.model * vec4f(v.normal.xyz, 0.0)).xyz);
    o.color = v.color.rgb * e.color.rgb;
    o.ent = ii;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let e = ents[i.ent];
    let n = normalize(i.normal);
    var s = surface_default();
    s.albedo = i.color;
    s.n = n;
    s.rough = 0.65;
    var col = lit(s, i.rel, i.clip.xy);
    col += i.color * e.params.x;
    return vec4f(apply_fog(col, i.rel), 1.0);
}

@fragment
fn fs_shadow(i: VOut) {}
