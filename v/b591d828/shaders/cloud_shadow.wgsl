// The cloud shadow map (src/cloudshadow.rs; read by lighting.wgsl cloud_shadow_map_at). Compiled with common.wgsl,
// planet.wgsl and lighting.wgsl in front, so the clouds marched here are the ones the sky draws (cloud_shape).
// Each texel: the point in the middle of the cloud layer above it, and the sunlight that gets through the layer
// along the ray to the sun through that point. r = transmittance (0..1), g = the optical depth.

@group(1) @binding(0) var cs_out: texture_storage_2d<rgba16float, write>;

const CS_STEPS: i32 = 10;

@compute @workgroup_size(8, 8)
fn bake(@builtin(global_invocation_id) gid: vec3u) {
    let dims = textureDimensions(cs_out);
    if (gid.x >= dims.x || gid.y >= dims.y) { return; }
    let uv = (vec2f(gid.xy) + 0.5) / vec2f(dims);
    let ax = cshadow_axes();
    let half = G.cshadow.x;
    let hm = 0.5 * (CLOUD_BASE + CLOUD_TOP);
    // onto the middle of the layer (twice: the planet curves away under the map)
    var p = ax[0] * ((uv.x - 0.5) * 2.0 * half) + ax[1] * ((uv.y - 0.5) * 2.0 * half);
    p += local_up(p) * (hm - altitude(p));
    p += local_up(p) * (hm - altitude(p));
    let L = G.sun_dir.xyz;
    let cl = dot(local_up(p), L);
    if (cl <= 0.02 || G.space.y < 0.5) {
        textureStore(cs_out, gid.xy, vec4f(1.0, 0.0, 0.0, 1.0));
        return;
    }
    let thick = CLOUD_TOP - CLOUD_BASE;
    // the path through the layer, from its base to its top (a low sun's is long: no more than 12 km of it)
    let len = min(thick / cl, 12000.0);
    let pw = wpos_from_rel(0u, p);
    g_cloud_lo = cloud_region(pw);
    g_cover = place_cover(pw, 1.0);
    let ds = len / f32(CS_STEPS);
    var od = 0.0;
    for (var k = 0; k < CS_STEPS; k++) {
        let q = p + L * ((f32(k) + 0.5) * ds - 0.5 * len);
        let f = (altitude(q) - CLOUD_BASE) / thick;
        if (f <= 0.0 || f >= 1.0) { continue; }
        od += cloud_shape(wpos_from_rel(0u, q), f, true, 0.0) * ds;
    }
    // the sky's own extinction (cloud_march_near's sigma); light scattered forward through thin cloud keeps a
    // little of the sun in the deepest shadow
    let t = 0.08 + 0.92 * exp(-od * CLOUD_EXT * 0.35);
    textureStore(cs_out, gid.xy, vec4f(t, od, 0.0, 1.0));
}
