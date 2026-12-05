// CDLOD terrain on a cube-sphere: one shared grid mesh, instanced per quadtree
// node of a planet face. Heights are evaluated procedurally per vertex (no
// heightmap) from the body's terrain recipe, and far forests are rendered as
// a raised, crown-textured canopy layer.

struct PassU { view_proj: mat4x4f, params: vec4u };

@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> nodes: array<Node>;

const GRID: u32 = 32u;

struct VOut {
    @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) up: vec3f,                      // local up, render frame
    @location(3) canopy: f32,
    @location(4) density: f32,
    @location(5) height: f32,                    // metres above the datum radius
    @location(6) @interpolate(flat) body: u32,
};

fn canopy_fade(dist: f32) -> f32 {
    return smoothstep(G.lod.w * 0.8, G.lod.w * 0.97, dist);
}

@vertex
fn vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) ni: u32) -> VOut {
    let node = nodes[ni];
    let b = (node.info >> 4u) & 15u;
    let rot = body_rot(b);
    var g = vec2f(f32(vid % (GRID + 1u)), f32(vid / (GRID + 1u)));
    var gp = node_grid(node, g);
    // Fade noise detail finer than the grid can show at this distance (a
    // function of position only, so neighbouring nodes agree on shared edges).
    g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
    var h = terrain_height(b, gp.wp, gp.dir);
    // CDLOD morph towards the next coarser grid with distance.
    let dist0 = length(node.center_rel + rot * (gp.off + gp.dir * h));
    let k = clamp((dist0 - node.morph_start) / (node.morph_end - node.morph_start), 0.0, 1.0);
    if (k > 0.0) {
        g = g - fract(g * 0.5) * 2.0 * k;
        gp = node_grid(node, g);
        g_lmin = length(node.center_rel + rot * gp.off) * (1.0 / 128.0);
        h = terrain_height(b, gp.wp, gp.dir);
    }
    var o: VOut;
    let is_shadow = P.params.y == 1u;
    var n = gp.dir;
    if (!is_shadow) {
        let eps = max(node.cell * (1.0 + k), 0.5);
        let t1 = tangent_x(gp.dir);
        let t2 = cross(gp.dir, t1);
        let hx1 = terrain_height(b, wpos_add(gp.wp, t1 * eps), gp.dir);
        let hz1 = terrain_height(b, wpos_add(gp.wp, t2 * eps), gp.dir);
        n = normalize(gp.dir * eps + t1 * (h - hx1) + t2 * (h - hz1));
    }
    let slope = 1.0 - dot(n, gp.dir);
    var rel = node.center_rel + rot * (gp.off + gp.dir * h);
    let dist = length(rel);
    var canopy = 0.0;
    var dens = 0.0;
    let cf = canopy_fade(dist);
    if (cf > 0.0 || !is_shadow) {
        dens = forest_density(b, gp.wp, gp.dir, h, slope);
    }
    if (cf > 0.0 && dens > 0.0) {
        let conif = conifer_factor(b, gp.wp, gp.dir, h);
        canopy = dens * cf;
        rel += rot * (gp.dir * (canopy * mix(15.0, 20.0, conif) * G.misc.x));
    }
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = rot * n;
    o.up = rot * gp.dir;
    o.canopy = canopy;
    o.density = dens;
    o.height = h;
    o.body = b;
    return o;
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    let dist = length(i.rel);
    let b = i.body;
    let rot = body_rot(b);
    let up = normalize(i.up);
    // World-anchored noise position (body space, exact at any distance from the origin).
    let wp = wpos_from_rel(b, i.rel);
    var n = normalize(i.normal);
    // Close-range detail normal from small-scale noise.
    let detail_fade = 1.0 - smoothstep(60.0, 250.0, dist);
    if (detail_fade > 0.0) {
        let dg = rot * (vnoise3(wp, 7, 4u, 17u).yzw * 0.25 + vnoise3(wp, 2, 0u, 18u).yzw * 0.08);
        n = normalize(n - (dg - up * dot(dg, up)) * detail_fade);
    }
    let slope = 1.0 - dot(n, up);
    let h = i.height;
    let hc = climate_height(b, h, up * rot);
    let flags = body_flags(b);
    let wl = body_sea(b);
    let var1 = fbm3(wp, 5, 8u, 3u, 21u) * 0.5 + 0.5;
    let var2 = fbm3(wp, 5, 5u, 2u, 22u) * 0.5 + 0.5;
    var grass = mix(vec3f(0.06, 0.10, 0.025), vec3f(0.13, 0.15, 0.05), var1);
    grass = mix(grass, vec3f(0.17, 0.15, 0.08), smoothstep(0.65, 0.9, var2) * 0.5);
    let floor_col = mix(vec3f(0.09, 0.07, 0.045), vec3f(0.13, 0.10, 0.06), var2);
    let dirt = vec3f(0.22, 0.17, 0.11);
    let rock = mix(vec3f(0.30, 0.29, 0.27), vec3f(0.42, 0.40, 0.37), var2);
    let sand = vec3f(0.30, 0.27, 0.20);
    let snow = vec3f(0.85, 0.87, 0.92);
    var albedo = mix(grass, floor_col, smoothstep(0.2, 0.7, i.density));
    albedo = mix(albedo, dirt, smoothstep(0.25, 0.4, slope) * 0.7);
    albedo = mix(albedo, rock, smoothstep(0.38, 0.55, slope + (var1 - 0.5) * 0.15));
    if ((flags & 2u) == 0u) {
        // bodies without vegetation: two-tone regolith, darker rock on slopes
        let ta = PL.bodies[b].tint_a.rgb;
        let tb = PL.bodies[b].tint_b.rgb;
        albedo = mix(ta, tb, var1) * (0.85 + 0.3 * var2);
        albedo = mix(albedo, tb * 0.7, smoothstep(0.3, 0.6, slope));
    }
    if ((flags & 1u) != 0u) {
        albedo = mix(albedo, sand, 1.0 - smoothstep(wl + 0.3, wl + 1.5, h));
    }
    let sl = PL.bodies[b].biome1.zw;
    let snow_amt = smoothstep(sl.x, sl.y, hc + var1 * 120.0) * (1.0 - smoothstep(0.35, 0.6, slope));
    albedo = mix(albedo, snow, snow_amt);

    // Distant canopy: individual crowns from cellular noise.
    var ao = 1.0;
    var is_canopy = 0.0;
    if (i.canopy > 0.001) {
        let conif = conifer_factor(b, wp, up * rot, h);
        let crown = cellular3(wp, 1, 2u, 31u);
        let footprint = dist * G.screen.w * 2.0 / 5.5;
        let sharp = 1.0 - smoothstep(0.3, 1.0, footprint);
        let cov = mix(0.82, 1.0 - smoothstep(0.55, 0.85, crown.x), sharp);
        let leaf_b = vec3f(0.06, 0.125, 0.035) * (0.75 + 0.5 * crown.y);
        let leaf_c = vec3f(0.045, 0.09, 0.042) * (0.75 + 0.5 * crown.y);
        let leaf = mix(leaf_b, leaf_c, conif);
        is_canopy = clamp(i.canopy * cov * 1.4, 0.0, 1.0);
        albedo = mix(albedo, leaf, is_canopy);
        // crown dome normal
        let dome = (1.0 - crown.x) * sharp;
        n = normalize(mix(n, normalize(up + (vec3f(var2, 0.5, var1) - 0.5) * 0.8), is_canopy * 0.7));
        ao = mix(1.0, 0.3 + 0.35 * dome, is_canopy);
    }

    let L = G.sun_dir.xyz;
    let sh = shadow_factor(i.rel, n, dist);
    // Under-forest shade where real tree shadows are not rendered.
    let far_shade = smoothstep(G.cascade_splits.w * 0.7, G.cascade_splits.w, dist) * (1.0 - is_canopy);
    let floor_shade = 1.0 - 0.6 * i.density * far_shade;
    let sun = G.sun_color.rgb * G.sun_dir.w;
    var diffuse = max(dot(n, L), 0.0);
    if (is_canopy > 0.0) { diffuse = mix(diffuse, clamp(dot(n, L) * 0.6 + 0.4, 0.0, 1.0), is_canopy); }
    // Planet-scale terminator: the sun is below this point's own horizon.
    diffuse *= smoothstep(-0.08, 0.05, dot(up, L));
    // sky_ambient expects +Y up: express the normal in this point's own frame.
    let amb = sky_ambient(align_to_y(n, up)) * ao * mix(1.0, 0.65, i.density * (1.0 - is_canopy));
    var col = albedo * (amb + sun * diffuse * sh * floor_shade * mix(1.0, ao, is_canopy));
    // wet sheen near water
    if ((flags & 1u) != 0u) { col *= 1.0 - 0.25 * (1.0 - smoothstep(wl, wl + 1.5, h)); }
    return vec4f(apply_fog(col, i.rel), 1.0);
}

@fragment
fn fs_shadow(i: VOut) {}
