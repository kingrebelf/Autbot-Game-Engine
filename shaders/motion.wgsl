// Where things that move by themselves (people, cars, doors) were on screen in the last frame, for the temporal
// smoothing (postfx.wgsl fs_taa) and DLSS. Everything else follows from the depth and the two cameras. Drawn over the
// finished depth: a point farther than what is seen there is left out. See src/movers.rs.
// Compiled with common.wgsl + lighting.wgsl in front.

struct Mover { now: mat4x4f, was: mat4x4f }; // both relative to this frame's camera
@group(1) @binding(0) var<storage, read> movers: array<Mover>;
@group(1) @binding(1) var t_seen: texture_depth_2d;

struct MOut { @builtin(position) clip: vec4f, @location(0) now: vec4f, @location(1) was: vec4f };

@vertex
fn vs(@location(0) pos: vec3f, @builtin(instance_index) ii: u32) -> MOut {
    let m = movers[ii];
    var o: MOut;
    o.now = G.view_proj * (m.now * vec4f(pos, 1.0));
    o.was = G.prev_view_proj * vec4f((m.was * vec4f(pos, 1.0)).xyz + G.cam_delta.xyz, 1.0);
    o.clip = o.now + vec4f(G.jitter.xy * o.now.w, 0.0, 0.0);
    return o;
}

@fragment
fn fs(i: MOut) -> @location(0) vec4f {
    let seen = textureLoad(t_seen, vec2i(i.clip.xy), 0);
    if (abs(i.clip.z - seen) > 0.004 * seen || i.was.w <= 0.0) { discard; }
    return vec4f((i.now.xy / i.now.w - i.was.xy / i.was.w) * vec2f(0.5, -0.5), 0.0, 0.0);
}
