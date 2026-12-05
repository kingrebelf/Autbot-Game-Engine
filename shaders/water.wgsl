// Lakes, rivers and ocean: a camera-centred plane at water level.
// Depth comes from the procedural terrain, so no depth prepass is needed.

struct PassU { view_proj: mat4x4f, params: vec4u };
@group(1) @binding(0) var<uniform> P: PassU;

struct VOut { @builtin(position) clip: vec4f, @location(0) rel: vec3f };

const RINGS: u32 = 64u;

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> VOut {
    // polar grid: dense near the camera, reaching 60 km
    let quad = vid / 6u;
    let corner = array<vec2u, 6>(vec2u(0u, 0u), vec2u(1u, 0u), vec2u(1u, 1u), vec2u(0u, 0u), vec2u(1u, 1u), vec2u(0u, 1u))[vid % 6u];
    let ring = quad / 32u + corner.y;
    let seg = quad % 32u + corner.x;
    let r = select(0.0, 2.0 * pow(1.175, f32(ring)), ring > 0u);
    let a = f32(seg) / 32.0 * 6.2831853;
    let p = G.cam_pos.xz + vec2f(cos(a), sin(a)) * r;
    let rel = vec3f(p.x, G.world.y, p.y) - G.cam_pos.xyz;
    var o: VOut;
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    return o;
}

fn wave_normal(p: vec2f, dist: f32) -> vec3f {
    let t = G.cam_pos.w;
    var d = vec2f(0.0);
    let fade = 1.0 - smoothstep(200.0, 2500.0, dist);
    d += vnoise_d(p * 0.08 + vec2f(t * 0.05, t * 0.03), 61u).yz * 0.08;
    d += vnoise_d(p * 0.35 - vec2f(t * 0.11, -t * 0.07), 62u).yz * 0.05 * fade;
    d += vnoise_d(p * 1.4 + vec2f(t * 0.3, t * 0.21), 63u).yz * 0.025 * fade;
    return normalize(vec3f(-d.x, 1.0, -d.y));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let wp = i.rel + G.cam_pos.xyz;
    let h = terrain_height(wp.xz);
    let depth = G.world.y - h;
    if (depth < 0.0) { discard; }
    let dist = length(i.rel);
    let v = i.rel / max(dist, 1e-3);
    let n = wave_normal(wp.xz, dist);
    let r = reflect(v, n);
    let fres = 0.02 + 0.98 * pow(1.0 - max(dot(-v, n), 0.0), 5.0);
    let refl = sky_radiance(normalize(vec3f(r.x, max(r.y, 0.01), r.z)));
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let sh = shadow_factor(i.rel, vec3f(0.0, 1.0, 0.0), dist);
    let spec = pow(max(dot(r, G.sun_dir.xyz), 0.0), 600.0) * 30.0 * sh;
    // light scattered back out of the water body: greener in the shallows
    let scatter = mix(vec3f(0.045, 0.16, 0.13), vec3f(0.012, 0.055, 0.075), clamp(1.0 - exp(-depth * 0.12), 0.0, 1.0));
    let deep = scatter * (sky_ambient(vec3f(0.0, 1.0, 0.0)) + sun * max(G.sun_dir.y, 0.0) * 0.8);
    var col = mix(deep, refl, fres) + sun * spec;
    let alpha = clamp(1.0 - exp(-depth * 0.35), 0.0, 1.0);
    let a = max(alpha, fres);
    return vec4f(apply_fog(col, i.rel), a);
}
