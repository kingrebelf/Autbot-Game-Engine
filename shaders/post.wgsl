// HDR resolve -> exposure -> ACES filmic -> output (sRGB target does gamma).

@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> post: vec4f; // x exposure, y saturation, z vignette, w output is srgb (1) or linear (0)

struct VOut { @builtin(position) clip: vec4f, @location(0) uv: vec2f };

@vertex
fn vs(@builtin(vertex_index) vid: u32) -> VOut {
    let uv = vec2f(f32((vid << 1u) & 2u), f32(vid & 2u));
    var o: VOut;
    o.clip = vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(uv.x, 1.0 - uv.y);
    return o;
}

fn aces(x: vec3f) -> vec3f {
    let a = 2.51; let b = 0.03; let c = 2.43; let d = 0.59; let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    var c = textureSampleLevel(hdr, samp, i.uv, 0.0).rgb * post.x;
    // simple 5-tap glow on very bright pixels
    let px = 1.0 / vec2f(textureDimensions(hdr));
    var glow = vec3f(0.0);
    for (var k = 1; k <= 4; k++) {
        let o = px * f32(k * k) * 2.0;
        glow += max(textureSampleLevel(hdr, samp, i.uv + vec2f(o.x, 0.0), 0.0).rgb * post.x - 1.0, vec3f(0.0));
        glow += max(textureSampleLevel(hdr, samp, i.uv - vec2f(o.x, 0.0), 0.0).rgb * post.x - 1.0, vec3f(0.0));
        glow += max(textureSampleLevel(hdr, samp, i.uv + vec2f(0.0, o.y), 0.0).rgb * post.x - 1.0, vec3f(0.0));
        glow += max(textureSampleLevel(hdr, samp, i.uv - vec2f(0.0, o.y), 0.0).rgb * post.x - 1.0, vec3f(0.0));
    }
    c += glow * 0.006;
    c = aces(c);
    let l = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    c = mix(vec3f(l), c, post.y);
    let d = length(i.uv - 0.5);
    c *= 1.0 - post.z * d * d;
    if (post.w < 0.5) { c = pow(c, vec3f(1.0 / 2.2)); }
    // dither against banding
    let n = fract(sin(dot(i.clip.xy, vec2f(12.9898, 78.233))) * 43758.5453) - 0.5;
    c += n / 255.0;
    return vec4f(c, 1.0);
}
