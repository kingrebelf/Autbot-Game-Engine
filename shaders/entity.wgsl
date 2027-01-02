// Scene entities (primitives and imported glTF meshes), and the building kit's procedural materials
// (src/architect/kit.rs): brick, stone, plaster, timber, tiles, slate, thatch, glass with rooms behind it,
// asphalt with markings, cobbles, paving... Texture coordinates of kit meshes are metres.

struct PassU { view_proj: mat4x4f, params: vec4u };
// model[0].w: how far into its dissolve band the instance is (src/ent_draw.rs: 0 solid, towards 1 gone; an affine
// transform never uses the matrix's w row)
struct Ent { model: mat4x4f, color: vec4f, params: vec4f, shade: vec4f }; // params.x emissive; w of a building: the ground beside it (over_ground); y, z, w: sea rock's splash height, sea-bird lime and place temperature (sea_rock); for sea rock color.a - 1 is how far the origin stands over the water; y below 0: cave rock, z its wetness (cave_rock)
// shade (engine.rs entity_shade, from the entity's data): x the shading model of its plain materials (0 standard,
// 1 skin, 2 hair, 3 cloth, 4 clear coat), y its dirt 0..1, z the model's strength (1 = as it comes),
// w four 6-bit skin controls from charstudio::pack_detail
// params.y of a textured PBR model (material 63): 1 sits in a car; params.z: the person's own dyes (scene.rs Entity::dye, `redye`)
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
    @location(4) uv: vec2f,
    @location(5) @interpolate(flat) flags: u32,
    @location(6) tint: f32,
    @location(7) ao: f32,
    @location(8) @interpolate(flat) dissolve: f32,
};

const M_PLASTER: u32 = 32u;
const M_BRICK: u32 = 33u;
const M_STONE: u32 = 34u;
const M_SIDING: u32 = 35u;
const M_WOOD: u32 = 36u;
const M_TILE: u32 = 37u;
const M_SLATE: u32 = 38u;
const M_THATCH: u32 = 39u;
const M_METAL: u32 = 40u;
const M_GLASS: u32 = 41u;
const M_CONCRETE: u32 = 42u;
const M_ASPHALT: u32 = 43u;
const M_COBBLE: u32 = 44u;
const M_DIRT: u32 = 45u;
const M_PAVING: u32 = 46u;
const M_PAINT: u32 = 47u;
const M_MUD: u32 = 48u;
const M_ROOFING: u32 = 49u;
const M_GREEN: u32 = 50u;
const M_SOLAR: u32 = 51u;
const M_DOOR: u32 = 52u;
const M_RUBBLE: u32 = 53u;
const M_TIMBER: u32 = 54u;
const M_CURB: u32 = 55u;
const M_GRASS: u32 = 56u;
const M_CROP: u32 = 57u;
const M_HEDGE: u32 = 58u;
const M_MARK: u32 = 64u; // road paint (src/roadnet/draw.rs)
const CAR_POOL: u32 = 11u; // and what ran out of it
const CAR_SHADE: u32 = 10u; // a layer of car glass (60): no glass, but the dark on the ground under a car
const M_FACADE: u32 = 67u; // a tower's wall, windows and all (src/architect/kit_towers.rs)
const M_FLAME: u32 = 69u; // an open flame (src/architect/greenery.rs)
const M_HIGHWAY: u32 = 66u; // paved highway (src/architect/highways/draw.rs)

fn is_decal(m: u32) -> bool {
    return m == M_ASPHALT || m == M_COBBLE || m == M_DIRT || m == M_PAVING || m == M_CURB || m == M_GRASS || m == M_CROP || m == M_MARK || m == M_HIGHWAY;
}

// Clear glass (src/vehicle/materials.rs car glass, and kit glass with no room behind it: bus shelters, lantern glass,
// a fountain's water): see-through, drawn in the glass pass (fs_glass) when it is on (G.wet.w). Building windows
// keep their rooms (glass_room) and are drawn here.
// (the shade cards of furniture, greenery.rs `floor_shade` and `wall_shade`, count as glass too, but are laid over the
// floor with the dark under cars, vs_on_road: there they add up where they overlap)
fn shade_card(m: u32, layer: u32) -> bool { return m == M_FLAME && (layer | 1u) == 3u; }
fn clear_glass(m: u32, layer: u32) -> bool {
    return m == 60u || m == M_FLAME || (m == M_GLASS && layer == 255u);
}

// (a triangle whose corners all go here is outside the view and draws nothing)
const CLIP_NOWHERE: vec4f = vec4f(2.0, 2.0, 2.0, 1.0);

@vertex
fn vs(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    return vs_scene(v, ii);
}

// The cluster path (src/meshlets.rs): the index is a visible cluster's slot << 6 | the vertex within the cluster; the
// vertex is read from the entity vertex buffer (treegen.rs Vertex, 8 words) and drawn exactly as `vs` draws it. The
// vertex buffer is bound as up to four windows of CL_CHUNK_VERTS vertices each (a storage binding may be smaller
// than the buffer: 128 MiB on some GPUs).
override CL_CHUNK_VERTS: u32 = 4194304u;
@group(2) @binding(1) var<storage, read> cl_v0: array<u32>;
@group(2) @binding(2) var<storage, read> cl_data: array<u32>;
// per visible cluster: x entity, y its descriptor's word (meshlets.rs DESC_WORDS), z, w the culling's
@group(2) @binding(3) var<storage, read> cl_vis: array<vec4u>;
@group(2) @binding(4) var<storage, read> cl_v1: array<u32>;
@group(2) @binding(5) var<storage, read> cl_v2: array<u32>;
@group(2) @binding(6) var<storage, read> cl_v3: array<u32>;

@vertex
fn vs_cluster(@builtin(vertex_index) vi: u32) -> VOut {
    let rec = cl_vis[vi >> 6u];
    let g = cl_data[cl_data[rec.y + 8u] + (vi & 63u)];
    let c = g / CL_CHUNK_VERTS;
    let b = (g - c * CL_CHUNK_VERTS) * 8u;
    var w: array<u32, 8>;
    for (var k = 0u; k < 8u; k++) {
        switch c {
            case 0u: { w[k] = cl_v0[b + k]; }
            case 1u: { w[k] = cl_v1[b + k]; }
            case 2u: { w[k] = cl_v2[b + k]; }
            default: { w[k] = cl_v3[b + k]; }
        }
    }
    var v: VIn;
    v.pos = vec3f(bitcast<f32>(w[0]), bitcast<f32>(w[1]), bitcast<f32>(w[2]));
    v.normal = unpack4x8snorm(w[3]);
    v.color = unpack4x8unorm(w[4]);
    v.uv = vec2f(bitcast<f32>(w[5]), bitcast<f32>(w[6]));
    v.flags = w[7];
    return vs_scene(v, rec.x);
}

fn vs_scene(v: VIn, ii: u32) -> VOut {
    var o = vs_ent(v, ii);
    // clear glass casts no shadow (the light goes through it; the ray tracer leaves it out too), and while the
    // glass pass is on it is drawn there and not here
    if (clear_glass(v.flags & 255u, (v.flags >> 20u) & 255u) && (P.params.y != 0u || G.wet.w > 0.5)) {
        o.clip = CLIP_NOWHERE;
    }
    // (a local light's shadow map, P.params.w = 1, src/local_shadows.rs: roads and paving lie on the ground they would
    // shadow)
    if (P.params.w == 1u && is_decal(v.flags & 255u)) {
        o.clip = CLIP_NOWHERE;
    }
    return o;
}

// The glass pass: only clear glass and textured materials (some of which are see-through: pbr_blend) are drawn.
@vertex
fn vs_glass(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    var o = vs_ent(v, ii);
    let m = v.flags & 255u;
    let layer = (v.flags >> 20u) & 255u;
    if ((!clear_glass(m, layer) && m != 63u) || shade_card(m, layer) || (m == 60u && (layer | 1u) == (CAR_SHADE | 1u))) {
        o.clip = CLIP_NOWHERE;
    }
    return o;
}

// The dark on the ground under a car, what ran out of one, and the shade cards of furniture: blended over the road before the glass, and without
// depth of their own, or what is worked out from the depths later (the wet road's reflections, the dark in corners)
// would find a slab standing on the road.
@vertex
fn vs_on_road(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    var o = vs_ent(v, ii);
    let m = v.flags & 255u;
    let layer = (v.flags >> 20u) & 255u;
    if (!shade_card(m, layer) && !(m == 60u && (layer | 1u) == (CAR_SHADE | 1u))) { o.clip = CLIP_NOWHERE; }
    return o;
}

@fragment
fn fs_on_road(i: VOut) -> @location(0) vec4f {
    let e = ents[i.ent];
    let uv = i.uv;
    let sz = length(e.model[0].xyz);
    if ((i.flags & 255u) == M_FLAME) { return flame_light(i); }
    if (((i.flags >> 20u) & 255u) == CAR_SHADE) {
        // under a car hardly any of the sky is seen: the darkest thing on the road. uv -1..1 over a card half a metre
        // larger than the car all round, whose half sizes are the instance's colour (src/vehicle/procedural/models.rs)
        let q = abs(uv) * (e.color.xy + 0.5) - (e.color.xy - 0.28);
        let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0);
        return vec4f(0.0, 0.0, 0.0, e.color.z * (1.0 - smoothstep(-0.25, 0.62, d)));
    }
    // coolant and oil on the road: darker and shiny, thin at its ragged edge (uv -1..1)
    let a = vn(uv * 2.3 * sz + 3.0, 741u) * 0.22 + vn(uv * 7.0 * sz, 742u) * 0.08;
    let k = 1.0 - smoothstep(0.62, 0.72, length(uv) + a);
    var s = surface_default();
    s.albedo = vec3f(0.0);
    s.n = normalize(i.normal);
    s.rough = 0.07;
    s.f0 = 0.03;
    return vec4f(lit(s, i.rel, i.clip.xy) / 0.63, 0.63 * k);
}

fn vs_ent(v: VIn, ii: u32) -> VOut {
    let e = ents[ii];
    // model matrix translation is camera-relative (set on the CPU)
    var wp = (e.model * vec4f(v.pos, 1.0)).xyz;
    let m = v.flags & 255u;
    if (m == M_FLAME && ((v.flags >> 20u) & 255u) < 2u) {
        // a card that turns about its upright to face the eye
        let across = cross(wp, normalize(e.model[1].xyz));
        wp += across * (v.uv.x * 0.5 * v.color.x * v.color.x / max(length(across), 1e-5));
    }
    // Keep clip.w and the interpolated position intact in the camera pass. Moving the vertices
    // along their view rays changes perspective interpolation and makes road grain swim.
    var depth_scale = 1.0;
    // (bit 7 of a glowing part's layer: a light set in the ground, which must stay above the paving round it)
    let ground_light = m == 65u && ((v.flags >> 20u) & 128u) != 0u;
    // (the dark under a car lies on the road, fs_glass)
    let car_shade = m == 60u && (((v.flags >> 20u) & 255u) | 1u) == (CAR_SHADE | 1u);
    // (the grass bank beside a pavement, layer 4 | 2 in kit.rs `road`, is no sheet on the ground but a slope with its foot
    // below it: brought forward it would cover the paving that rises over it to a shop's door, yards.rs `lip`)
    let bank = m == M_DIRT && ((v.flags >> 20u) & 6u) == 6u;
    let garden = m == M_CROP && ((v.flags >> 20u) & 255u) == 8u;
    let trodden = m == M_DIRT && ((v.flags >> 20u) & (64u | 128u)) != 0u;
    if ((is_decal(m) && !bank) || ground_light || car_shade) {
        if (P.params.y == 0u) {
            // Reverse-Z bias equivalent to 0.3 m + 0.6% of distance. Cap the near-road
            // bias at a common fraction: a crossing spans several narrower road triangles,
            // and otherwise its distant corners can leave its middle under the asphalt.
            let street = car_shade || m == M_ASPHALT || m == M_PAVING || m == M_CURB || m == M_MARK || m == M_HIGHWAY;
            let d = max(length(wp), select(1.0, 6.0, street));
            var bias = (0.3 / d + 0.006) * select(1.0, 1.35, ground_light || car_shade);
            // A road's verge runs down under the ground beside it. Close by, where the ground's mesh is exact, it must not
            // show through: the buried part lies in shadow and drew a black line along the road.
            if (m == M_DIRT && ((v.flags >> 20u) & 2u) != 0u) { bias *= mix(0.06, 1.0, smoothstep(30.0, 110.0, d)); }
            // (nor a railway's ballast over the sleepers that show a hand of their height out of it, track.rs)
            if (m == M_DIRT && ((v.flags >> 20u) & 32u) != 0u) { bias *= mix(0.06, 1.0, smoothstep(160.0, 420.0, d)); }
            // (nor may a field's soil come forward over the plants that stand in it, grass.wgsl)
            // (a garden's plants are a hand high: its earth hides them if it comes forward at all)
            if (m == M_CROP) { bias *= mix(0.06, select(1.0, 0.10, garden), smoothstep(60.0, 180.0, d)); }
            // A street lies a hand above the ground cut for it: close by, where the ground's mesh is exact, it needs hardly
            // any help, and brought forward by the whole 0.3 m it hid the feet of tyres and people standing on it.
            // (Earth as well: a lane came forward over the stones of the street it runs into. Its yards lie closer to the ground.)
            let earth = m == M_DIRT && ((v.flags >> 20u) & (2u | 32u | 64u)) == 0u;
            if (trodden) { bias *= mix(0.03, 1.0, smoothstep(30.0, 110.0, d)); } // (further forward, the contact shade drew a step along it)
            else if (street || m == M_COBBLE || earth || ground_light) { bias *= mix(0.15, 1.0, smoothstep(25.0, 90.0, d)); }
            depth_scale = 1.0 - bias;
        } else {
            wp -= normalize(G.sun_dir.xyz) * 0.15;
            // (nor does bare earth throw a shadow on the grass that grows into it)
            if (trodden || garden) { wp -= local_up(wp) * 0.3; }
        }
    }
    var o: VOut;
    o.clip = P.view_proj * vec4f(wp, 1.0);
    o.clip.z /= depth_scale;
    o.rel = wp;
    // normals go through the cofactor matrix, so non-uniform scale (kit buildings are unit meshes scaled to
    // their size) keeps them right
    let m3 = mat3x3f(e.model[0].xyz, e.model[1].xyz, e.model[2].xyz);
    let cof = mat3x3f(cross(m3[1], m3[2]), cross(m3[2], m3[0]), cross(m3[0], m3[1]));
    o.normal = normalize(cof * v.normal.xyz);
    o.tint = v.color.a;
    o.color = select(v.color.rgb * e.color.rgb, mix(v.color.rgb, v.color.rgb * e.color.rgb, select(v.color.a, 0.0, m == M_FACADE)), m >= 32u);
    o.ent = ii;
    o.uv = v.uv;
    o.flags = v.flags;
    o.ao = f32((v.flags >> 8u) & 255u) / 255.0;
    o.dissolve = e.model[0].w;
    return o;
}

// ------------------------------------------------------------------ helpers

fn h1(c: vec2f, s: u32) -> f32 {
    return hashf(i32(floor(c.x)), i32(floor(c.y)), s);
}

fn vn(p: vec2f, s: u32) -> f32 {
    return vnoise_d(p, s).x;
}

// fbm that stops adding octaves once they are smaller than a pixel (fw = metres per pixel)
fn fbm_aa(p_in: vec2f, octaves: u32, s: u32, scale: f32, fw: f32) -> f32 {
    var p = p_in;
    var a = 0.0;
    var b = 0.5;
    var f = scale;
    for (var o = 0u; o < octaves; o++) {
        let fade = 1.0 - smoothstep(0.25, 0.5, fw * f);
        if (fade <= 0.0) { break; } // (the next ones are finer still)
        a += b * vnoise_d(p, s + o).x * fade;
        b *= 0.5;
        f *= 2.0;
        p = rot2(p);
    }
    return a * 1.6;
}

// 1 inside a cell, falling to 0 over `j` at the cell's edges; `fw` widens the edge so thin joints fade
// out instead of shimmering far away
fn joint(d: f32, j: f32, fw: f32) -> f32 {
    let w = max(j, fw * 0.75);
    let a = smoothstep(0.0, w, d);
    // a joint narrower than a pixel only darkens the average a little
    return mix(a, 1.0 - j / max(fw * 2.0, j) * 0.6, smoothstep(j * 1.2, j * 3.0, fw));
}

fn lum(c: vec3f) -> f32 {
    return dot(c, vec3f(0.3, 0.59, 0.11));
}

fn sat(c: vec3f, k: f32) -> vec3f {
    return mix(vec3f(lum(c)), c, k);
}

// House paint has a grey core and little strength where it is deep: a pure rule colour is not one anybody can buy.
fn paint_colour(c: vec3f) -> vec3f {
    let hi = max(max(c.r, c.g), max(c.b, 1e-3));
    let pure_ = (hi - min(min(c.r, c.g), c.b)) / hi;
    // (the lightest of them give most, or a red sign in the sun glows pink; navy and bottle green are dark already)
    let light = smoothstep(0.10, 0.40, hi);
    return sat(c, 1.0 - mix(0.24, 0.14, light) * pure_) * (1.0 - mix(0.24, 0.60, light) * pure_ * pure_);
}

// what a material gives back
struct Mt {
    alb: vec3f,
    h: f32,       // height for bump (metres-ish)
    rough: f32,
    f0: f32,
    ao: f32,
    emit: vec3f,
    g: vec2f,     // slope of the surface along u and v (textured materials; the others give `h`)
    sun: f32,     // sunlight left after the relief has shaded it
};

fn mt(alb: vec3f, h: f32, rough: f32) -> Mt {
    var m: Mt;
    m.alb = alb;
    m.h = h;
    m.rough = rough;
    m.f0 = 0.04;
    m.ao = 1.0;
    m.emit = vec3f(0.0);
    m.g = vec2f(0.0);
    m.sun = 1.0;
    return m;
}

// ------------------------------------------------------------------ surfaces from textures (src/surftex.rs)

// The layers of `wall_tex_a` and `wall_tex_b`, and how many metres of wall one repeat of each covers (surftex.rs TILE_M).
const S_BRICK: i32 = 0;
const S_RENDER: i32 = 1;
const S_STONE: i32 = 2;
const S_SPLIT: i32 = 3;
const S_PLASTER: i32 = 4;
const S_CONCRETE: i32 = 5;
const S_WOOD: i32 = 6;
const S_SLATE: i32 = 7;
const S_PAINT: i32 = 8;
const S_GRIME: i32 = 9;
const S_METAL: i32 = 10;
const S_THATCH: i32 = 11;
const S_ASPHALT: i32 = 12;
const S_PAVE: i32 = 13;
const S_SOIL: i32 = 14;
const S_FIELD: i32 = 15;
const S_TURF: i32 = 16;
const S_BRICKS: i32 = 17;
const S_RUBBLE: i32 = 18;
const S_SLABS: i32 = 19;
const S_LEDGES: i32 = 20;
const SURF_TILE = array<f32, 21>(0.9, 1.1, 1.7, 1.9, 2.0, 2.4, 0.7, 1.1, 1.3, 7.0, 2.3, 2.0, 1.3, 1.6, 1.5, 1.9, 1.4, 0.9, 2.0, 2.5, 1.5);

// Set by shade() before the material switch: the screen derivatives of the uv; the directions to the eye and to the
// sun in the wall's own frame (x along u, y along v, z out of the wall); how worn the building is, 0..1.
var<private> g_dux: vec2f;
var<private> g_duy: vec2f;
var<private> g_vt: vec3f;
var<private> g_st: vec3f;
var<private> g_age: f32;
var<private> g_hid: f32 = 0.0; // how much of the skin at this place hair covers (pbr.wgsl strand_colour)
var<private> g_dye: f32 = 0.0; // how blue a cloth is by itself: fs_final takes the blue of the sky out of what is grey (postfx.wgsl)
// three numbers of the building, 0..1: from its size and the way it faces, so near and far and from every side the same
var<private> g_house: vec3f;

// One texel of a surface: `c` multiplies the material's colour (1 on average), `g` the slope along u and v.
struct Srf { c: vec3f, h: f32, g: vec2f, rough: f32, ao: f32 };

// `at`: metres on the wall, moved freely from piece to piece; `turn`: the grain runs along u instead of v.
fn surf_at(l: i32, tile: f32, at: vec2f, turn: bool) -> Srf {
    let k = 1.0 / tile;
    let p = select(at, vec2f(at.y, -at.x), turn) * k;
    let dx = select(g_dux, vec2f(g_dux.y, -g_dux.x), turn) * k;
    let dy = select(g_duy, vec2f(g_duy.y, -g_duy.x), turn) * k;
    let a = textureSampleGrad(wall_tex_a, wall_smp, p, l, dx, dy);
    let b = textureSampleGrad(wall_tex_b, wall_smp, p, l, dx, dy);
    let n = b.xy * 2.0 - 1.0;
    let s = -n / sqrt(max(1.0 - dot(n, n), 0.1));
    var o: Srf;
    o.c = a.rgb * 2.0;
    o.h = a.a;
    o.g = select(s, vec2f(-s.y, s.x), turn);
    o.rough = b.z;
    o.ao = b.w;
    return o;
}

// One of the photographed bricks (S_BRICKS): number `k` of 64, at `q` 0..1 in it, 0.225 by 0.069 m with its joint.
// `h` is 1 on the brick and 0 on the mortar. `turn`: the brick stands on its end (q as if it lay).
fn brick_face(k: f32, q: vec2f, turn: bool) -> Srf {
    let cell = vec2f(k - 4.0 * floor(k * 0.25), floor(k * 0.25));
    let to = vec2f(1.0 / (4.0 * 0.225), 1.0 / (16.0 * 0.069));
    let dx = select(g_dux, vec2f(g_dux.y, -g_dux.x), turn) * to;
    let dy = select(g_duy, vec2f(g_duy.y, -g_duy.x), turn) * to;
    let p = (cell + q) * vec2f(0.25, 0.0625);
    let a = textureSampleGrad(wall_tex_a, wall_smp, p, S_BRICKS, dx, dy);
    let b = textureSampleGrad(wall_tex_b, wall_smp, p, S_BRICKS, dx, dy);
    let n = b.xy * 2.0 - 1.0;
    let s = -n / sqrt(max(1.0 - dot(n, n), 0.1));
    var o: Srf;
    o.c = a.rgb * 2.0;
    o.h = a.a;
    o.g = select(s, vec2f(-s.y, s.x), turn);
    o.rough = b.z;
    o.ao = b.w;
    return o;
}

// How high this grain of the ground stands (0 on average, metres): the first water lies between the stones (town_lowness).
var<private> g_grain: f32;

// The grain of the ground at `at` (metres): the texture twice, the second turned and moved, one or the other by a noise,
// as open ground shows a tile that repeats every metre and a half.
fn ground_grain(l: i32, at: vec2f) -> Srf {
    var t = SURF_TILE;
    let w = smoothstep(-0.12, 0.12, vn(at * 1.1, 190u) + 0.5 * vn(at * 6.3, 190u));
    if (w <= 0.0) { return surf_at(l, t[l], at, false); }
    let b = surf_at(l, t[l], at + vec2f(0.61, 0.37) * t[l], true);
    if (w >= 1.0) { return b; }
    let a = surf_at(l, t[l], at, false);
    var o: Srf;
    o.c = mix(a.c, b.c, w);
    o.h = mix(a.h, b.h, w);
    o.g = mix(a.g, b.g, w);
    o.rough = mix(a.rough, b.rough, w);
    o.ao = mix(a.ao, b.ao, w);
    return o;
}

fn surf(l: i32, at: vec2f) -> Srf {
    var t = SURF_TILE;
    return surf_at(l, t[l], at, false);
}

// the stains (S_GRIME): r runs, g soot, b lichen, a speckle
fn stains(at: vec2f) -> vec4f {
    let k = 1.0 / 7.0;
    return textureSampleGrad(wall_tex_a, wall_smp, at * k, S_GRIME, g_dux * k, g_duy * k);
}

// x cracks, y patches
fn faults(at: vec2f) -> vec2f {
    let k = 1.0 / 7.0;
    return textureSampleGrad(wall_tex_b, wall_smp, at * k, S_GRIME, g_dux * k, g_duy * k).zw;
}

// The nearest edge of a piece `s` metres in size at `f` inside it: distance, and which way the edge lies.
fn edge_of(f: vec2f, s: vec2f) -> vec3f {
    let e = min(f, s - f);
    if (e.x < e.y) {
        return vec3f(e.x, select(1.0, -1.0, f.x < s.x * 0.5), 0.0);
    }
    return vec3f(e.y, 0.0, select(1.0, -1.0, f.y < s.y * 0.5));
}

// Where the ray to the sun leaves the face of the wall, seen at `deep` metres under it (the floor of a joint):
// the shift in metres from the point the eye sees.
fn sun_shift(deep: f32) -> vec2f {
    return (g_st.xy / max(g_st.z, 0.12) - g_vt.xy / max(g_vt.z, 0.25)) * deep;
}

// Share of a pixel that a piece covers: `d` metres from its edge, `j` half the joint.
fn covers(d: f32, j: f32, fw: f32) -> f32 {
    let a = max(fw * 0.6, 0.0012);
    return smoothstep(j - a, j + a, d);
}

// ------------------------------------------------------------------ walls

// What weather and years do to a wall: soot and dust in clouds, runs of dirt down it, damp and moss at its foot.
// `sill`: 0 on open wall, else how near the sill over it (1 right under it .. 0 where its dirt has thinned out).
fn weather(m_in: Mt, uv: vec2f, mid: u32, sill: f32) -> Mt {
    var m = m_in;
    let a = stains(uv);
    let b = stains(uv * 0.31 + vec2f(3.1, 1.7));
    let age = g_age;
    let porous = select(1.0, 0.75, mid == M_SIDING);
    // runs start under the eaves, the sills and the string courses: strongest where the clouds of dirt are
    let runs = a.r * smoothstep(0.25, 0.8, b.g + 0.25 * (b.r - 0.5));
    let soot = a.g * 0.5 + b.g * 0.5;
    var k = 1.0 - (0.10 + 0.34 * age) * smoothstep(0.35, 0.95, soot) * porous;
    k *= 1.0 - (0.07 + 0.25 * age) * runs;
    m.alb *= mix(vec3f(1.0), vec3f(0.95, 0.97, 1.0), age * soot) * k;
    if (sill > 0.0) {
        // tongues of dirt of all lengths, darkest where the water leaves the sill
        let c = textureSampleGrad(wall_tex_a, wall_smp, vec2f(uv.x * 0.9, uv.y * 0.12 + 0.37 * floor(uv.y / 2.4)), S_GRIME, g_dux * 0.9, g_duy * 0.9);
        // (a second, broader set of runs breaks the spacing of the first; both fray out sideways)
        let c2 = textureSampleGrad(wall_tex_a, wall_smp, vec2f(uv.x * 0.31 + 0.02 * a.a + 0.43, uv.y * 0.09), S_GRIME, g_dux * 0.31, g_duy * 0.31);
        let run = 0.75 * smoothstep(1.0 - sill, 1.55 - sill, c.r * 0.40 + c2.r * 0.45 + 0.30 * b.g);
        m.alb *= 1.0 - (0.12 + 0.34 * age) * run * smoothstep(0.0, 0.35, sill);
        m.alb = mix(m.alb, vec3f(0.10, 0.11, 0.065), 0.25 * smoothstep(0.5, 1.0, age) * run * sill);
    }
    // the sun bleaches what the rain washes
    m.alb *= 1.0 + 0.10 * (1.0 - smoothstep(0.15, 0.55, soot));
    // rising damp and splashes from the ground, with green in it on old walls
    let y = uv.y;
    let edge = 0.12 + 0.55 * b.a * b.g + 0.35 * a.g * age;
    let damp = (1.0 - smoothstep(edge * 0.5, edge * 1.6, y)) * step(-3.0, y);
    m.alb = mix(m.alb, sat(m.alb, 0.75) * vec3f(0.60, 0.58, 0.53), damp * (0.35 + 0.35 * age));
    let moss = damp * a.b * smoothstep(0.45, 0.9, age) * porous;
    m.alb = mix(m.alb, vec3f(0.075, 0.085, 0.035), moss * 0.7);
    return m;
}

// How far a point of a building stands over the ground beside it. The ground is a plane under the whole house: its height
// over the foot of the entity's box at the left and right end of the front and in the middle of the back (Entity::foot,
// 5 cm steps). 99 where the entity does not say.
fn over_ground(rel: vec3f, ent: u32) -> f32 {
    let w = u32(max(ents[ent].params.w, 0.0));
    if (w == 0u) { return 99.0; }
    let g = vec3f(f32(w & 255u), f32((w >> 8u) & 255u), f32((w >> 16u) & 255u)) * 0.05;
    let q = rel - ents[ent].model[3].xyz;
    let ax = ents[ent].model[0].xyz;
    let ay = ents[ent].model[1].xyz;
    let az = ents[ent].model[2].xyz;
    let l = vec3f(dot(q, ax) / dot(ax, ax), dot(q, ay) / dot(ay, ay), dot(q, az) / dot(az, az)) + 0.5;
    return l.y * length(ay) - mix(g.x, g.y, l.x) - (g.z - 0.5 * (g.x + g.y)) * l.z;
}

// What the street throws at the foot of a wall: drops of dirty water knee high, a line of dust where it meets the
// pavement. `y` = metres over the ground.
fn splashed(m_in: Mt, uv: vec2f, y: f32) -> Mt {
    var m = m_in;
    if (y > 1.1) { return m; }
    let a = stains(uv);
    let b = stains(uv * 0.31 + vec2f(3.1, 1.7));
    let reach = 0.30 + 0.45 * b.g + 0.20 * (a.g - 0.5);
    let wet = (1.0 - smoothstep(reach * 0.35, reach * 1.35, y)) * (0.55 + 0.45 * a.a);
    m.alb = mix(m.alb, sat(m.alb, 0.6) * vec3f(0.50, 0.47, 0.42), wet * 0.85);
    let dust = 1.0 - smoothstep(0.02, 0.10 + 0.16 * a.g, y);
    m.alb = mix(m.alb, vec3f(0.17, 0.15, 0.125), dust * 0.55);
    m.alb *= 1.0 - 0.35 * (1.0 - smoothstep(0.0, 0.05, y));
    m.rough = mix(m.rough, 0.92, max(wet * 0.5, dust));
    return m;
}

// Sea rock (sea stacks and the piers of sea arches: entity params.y > 0): the region's rock (the entity colour) in
// beds about a metre thick with dark partings between them, blocks cut by vertical joints that stagger from bed to
// bed and a few long joints through many, rough grain and fine laminae, dark streaks run down the faces; wet and dark
// up to the splash line with a band of weed at the foot and black lichen over it, orange and grey lichen higher up,
// sea-bird lime on the ledges and streaked down from them, and turf on the flats where the place is mild.
// `lp`: metres in the entity's own frame (y up from the water line); `no`: the normal in that frame; `fw`: metres a
// pixel; `splash`: how high the spray wets it (metres); `guano`: how much the birds whiten it.
fn sea_rock(lp: vec3f, no: vec3f, base: vec3f, fw: f32, splash: f32, guano: f32, temp_in: f32) -> Mt {
    let y = lp.y;
    // across a face: the horizontal coordinate of the side it faces
    let s = select(lp.z, lp.x, abs(no.z) > abs(no.x));
    let flat_up = smoothstep(0.55, 0.85, no.y);
    let g = fbm_aa(vec2f(s, y) * 1.3, 4u, 410u, 1.3, fw);
    // beds and the partings between them
    let yb = y + 0.35 * vn(vec2f(s * 0.06, 0.3), 401u);
    let bt = 1.1;
    let bi = floor(yb / bt);
    let bf = yb / bt - bi;
    let tone = 0.84 + 0.26 * hashf(i32(bi), 7, 402u);
    let parting = 1.0 - joint(min(bf, 1.0 - bf) * bt, 0.05, fw);
    // joints: short ones bed by bed, staggered, and long ones through many beds
    // (about half the short joints are there at all, so the blocks do not read as masonry)
    let u = s / 2.4 + hashf(i32(bi), 3, 403u) * 0.7 + 0.3 * vn(vec2f(s * 0.3, yb * 0.5), 404u);
    let crack = (1.0 - joint(min(fract(u), 1.0 - fract(u)) * 2.4, 0.03, fw)) * step(0.5, hashf(i32(floor(u + 0.5)), i32(bi), 407u));
    // (the long ones wander and break off: they run a few beds, then stop or jump aside)
    let u2 = s / (6.0 + 4.0 * hashf(i32(floor(yb / 6.0)), 5, 408u)) + 0.35 * vn(vec2f(s * 0.1, yb * 0.25), 405u) + hashf(i32(floor(yb / 6.0)), 9, 409u);
    let rift = (1.0 - joint(min(fract(u2), 1.0 - fract(u2)) * 7.0, 0.07, fw)) * smoothstep(-0.1, 0.3, vn(vec2f(floor(u2) * 3.7, yb * 0.3), 411u));
    let lam = (vn(vec2f(s * 0.7, yb * 9.0), 406u)) * (1.0 - smoothstep(0.03, 0.1, fw));
    var c = base * tone * (0.88 + 0.14 * g);
    c *= 1.0 - 0.15 * parting - 0.35 * crack - 0.35 * rift - 0.06 * lam;
    // streaks run down the faces from the ledges
    let st = (vn(vec2f(s * 2.2, yb * 0.15), 420u) * 0.5 + 0.5) * (vn(vec2f(s * 0.5, yb * 0.08), 421u) * 0.5 + 0.5);
    c *= 1.0 - 0.3 * smoothstep(0.3, 0.6, st) * (1.0 - flat_up);
    // grey and orange lichen above the spray, black lichen just over it, then the wet rock and the weed
    // (none of the lichen, lime or turf where no light reaches: a cave's passage is dark in its vertex colour)
    let lit = smoothstep(0.03, 0.15, max(base.x, max(base.y, base.z)));
    let dry = smoothstep(splash + 1.5, splash + 4.0, y) * lit;
    let grey = smoothstep(0.1, 0.5, vn(vec2f(s * 0.4, yb * 0.4), 431u)) * smoothstep(splash + 4.0, splash + 10.0, y);
    c = mix(c, vec3f(0.40, 0.41, 0.38), 0.3 * grey);
    let orange = smoothstep(0.45, 0.75, vn(vec2f(s * 1.3, yb * 1.3), 430u) + 0.3 * g) * dry * (1.0 - smoothstep(splash + 10.0, splash + 24.0, y));
    c = mix(c, vec3f(0.42, 0.25, 0.07), 0.35 * orange);
    let black = smoothstep(0.6 * splash, splash, y) * (1.0 - smoothstep(splash + 0.8, splash + 2.6 + 1.2 * g, y));
    c = mix(c, c * 0.18 + vec3f(0.015), 0.7 * black);
    let wet = (1.0 - smoothstep(0.5 * splash, splash, y));
    c *= 1.0 - 0.55 * wet;
    let weed = 1.0 - smoothstep(0.9, 1.9 + 0.4 * g, y);
    c = mix(c, vec3f(0.05, 0.045, 0.025), 0.8 * weed);
    // sea-bird lime on the ledges and the top, and in streaks down from a bed's top
    let col = smoothstep(0.62, 0.85, vn(vec2f(s * 1.6, bi * 3.1), 441u) * 0.5 + 0.5);
    let drip = col * smoothstep(1.0 - (0.3 + 0.7 * hashf(i32(floor(s * 1.6)), i32(bi), 442u)), 1.0, bf) * (1.0 - flat_up);
    // (in patches where the birds sit, not along every ledge)
    let roost = smoothstep(0.1, 0.5, vn(vec2f(s * 0.12, yb * 0.2), 443u));
    let lime = lit * guano * roost * (0.8 * flat_up * smoothstep(0.0, 0.5, g + 0.3) + 0.6 * drip) * smoothstep(splash + 2.0, splash + 6.0, y);
    c = mix(c, vec3f(0.74, 0.73, 0.66), clamp(lime, 0.0, 0.9));
    // turf on the flats, where the place is mild (the rock's own place; below 0: the camera's)
    let temp = select(temp_in, G.season_c.w, temp_in < 0.0);
    let mild = smoothstep(0.18, 0.32, temp);
    let turf = smoothstep(0.78, 0.92, no.y) * mild * smoothstep(-0.2, 0.3, vn(vec2f(lp.x, lp.z) * 0.4, 450u) + 0.25) * dry;
    c = mix(c, mix(vec3f(0.15, 0.18, 0.07), vec3f(0.24, 0.22, 0.10), smoothstep(0.6, 0.9, temp)), turf);
    var m = mt(c, 0.03 * g - 0.01 * parting - 0.04 * crack - 0.07 * rift, mix(mix(0.82, 0.3, wet), 0.95, turf));
    m.ao = 1.0 - 0.35 * max(parting, max(crack, rift));
    return m;
}

// (ground agent) The rock of a cave mouth (params.y below 0): weathered grey limestone (or the canyon's sandstone, by
// the tint) with no joints or beds drawn, only lumps, solution pits and patches of fresher rock; dark water stains
// running down the faces from the brow and the top, a wet dark soffit under the overhang, moss and algae at the foot
// and on the ledges by `wet`. `lp` is in metres in the mouth's frame, y up from its sill. The passage's darkness is in
// the vertex colour (base): nothing grows or stains where no light reaches.
fn cave_rock(lp: vec3f, no: vec3f, base: vec3f, fw: f32, wet: f32) -> Mt {
    let y = lp.y;
    let s = select(lp.z, lp.x, abs(no.z) > abs(no.x));
    let flat_up = smoothstep(0.55, 0.85, no.y);
    let soffit = smoothstep(0.15, 0.6, -no.y);
    let g = fbm_aa(vec2f(s, y) * 0.9, 4u, 460u, 0.9, fw);
    let g2 = vn(vec2f(s * 0.35 + lp.z * 0.2, y * 0.3), 461u);
    var c = base * (0.82 + 0.22 * g) * mix(vec3f(0.96, 0.97, 1.0), vec3f(1.1, 1.08, 1.04), smoothstep(0.2, 0.7, g2));
    // solution pits and small hollows
    let pit = smoothstep(0.3, 0.8, fbm_aa(vec2f(s, y) * 2.3 + vec2f(lp.z * 1.7, 0.0), 3u, 462u, 2.3, fw));
    c *= 1.0 - 0.22 * pit;
    // water stains: long wandering streaks down the faces, heavier in bands, from the brow and the top
    // (wandering sideways as they run down, and starting and stopping, so no streak is a straight bar)
    let sx = s * 2.2 + 0.6 * vn(vec2f(s * 0.6, y * 0.25), 463u) + 0.35 * vn(vec2f(s * 1.3, y * 0.7), 467u);
    let st = smoothstep(-0.1, 0.5, vn(vec2f(sx, y * 0.08), 464u)) * smoothstep(-0.3, 0.3, vn(vec2f(sx * 0.27, 2.3), 465u))
        * smoothstep(-0.4, 0.2, vn(vec2f(sx * 0.5, y * 0.22), 468u));
    // (and the face as a whole greyer and darker downwards from the brow, where the water runs)
    let run = 0.25 * smoothstep(0.0, 3.0, y) * (1.0 - smoothstep(4.0, 12.0, y));
    let lit = smoothstep(0.02, 0.1, max(base.x, max(base.y, base.z)));
    c *= 1.0 - (0.6 * st * (1.0 - flat_up) + run + 0.5 * soffit) * lit;
    // moss and algae at the foot and on the ledges
    let foot = 1.0 - smoothstep(0.2 + 0.5 * g, 1.2 + 1.0 * g + 1.5 * wet, y);
    let moss = clamp(foot + 0.8 * flat_up, 0.0, 1.0) * smoothstep(-0.35, 0.15, vn(vec2f(lp.x, lp.z) * 0.8 + vec2f(y * 0.5), 466u) + 0.4 * wet - 0.2) * lit;
    let mc = mix(vec3f(0.035, 0.06, 0.02), vec3f(0.08, 0.10, 0.035), 0.5 + 0.5 * g);
    c = mix(c, mc, clamp(moss * (0.5 + 0.45 * wet), 0.0, 0.95));
    var m = mt(c, 0.04 * g - 0.02 * pit, mix(0.86, 0.95, moss));
    m.ao = 1.0 - 0.25 * pit - 0.2 * soffit;
    return m;
}

fn brick(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    var s = vec2f(0.225, 0.069);
    let old_bond = step(0.45, g_house.z) * step(0.35, g_age);
    if ((layer & 3u) == 3u) {
        // soldier course over an opening: bricks on end
        s = vec2f(0.075, 0.225);
    }
    let row = floor(uv.y / s.y);
    let odd = (i32(row) & 1) == 1;
    var off = select(0.0, s.x * 0.5, odd);
    if (old_bond > 0.5 && odd && (layer & 3u) != 3u) {
        // English bond, as thick old walls were laid: every other course shows the ends of its bricks
        s.x *= 0.5;
        off = s.x * 0.5;
    }
    let cu = (uv.x + off) / s.x;
    let cell = vec2f(floor(cu), row);
    let f = vec2f(fract(cu), fract(uv.y / s.y)) * s;
    let r = h1(cell, 11u);
    let r2 = h1(cell, 12u);
    let far = smoothstep(0.012, 0.05, fw); // the joints are lost in a pixel
    // every brick is a photo of a real one: wire-cut ones in new walls, reclaimed or hand-made ones in old walls
    let soldier = (layer & 3u) == 3u;
    let new_ = g_age < 0.35;
    let first = select(select(24.0, 44.0, old_bond > 0.5 || g_house.y > 0.6), 0.0, new_);
    let which = first + floor(h1(cell, 13u) * select(19.99, 23.99, new_));
    var q0 = f / vec2f(0.225, 0.069);
    if (soldier) {
        q0 = vec2f(f.y / 0.225, 1.0 - f.x / s.x);
    }
    let header = !soldier && s.x < 0.2;
    if (header) {
        q0.x += 0.5 * step(0.5, r2);
    }
    let t = brick_face(which, q0, soldier);
    let mt_ = surf(S_RENDER, uv);
    let e = edge_of(f, s);
    // (the end of a brick that the photo does not show: half of a long one stands for it)
    let end = select(1.0, covers(min(f.x, s.x - f.x), 0.005, fw), header);
    // (a sharp outline near by; further off the share of the pixel that is brick, or crumbs of mortar glitter)
    let on = mix(min(mix(smoothstep(0.25, 0.7, t.h), t.h, smoothstep(0.002, 0.007, fw)), end), t.h * 0.97, far);
    // srgb brick reds are far too pure for fired clay
    var clay = sat(base, 0.38 + 0.10 * g_house.x) * mix(0.98, 0.78, g_age * g_house.y);
    if ((layer & 1u) == 1u && (layer & 3u) != 3u) {
        clay = vec3f(lum(base)) * vec3f(0.95, 0.96, 1.0);
    }
    // each brick its own firing, a few burnt dark or pale, whole batches a shade apart
    let each = 1.0 - smoothstep(0.05, 0.2, fw);
    // (old photographed bricks differ enough by themselves)
    let vary = select(0.45, 1.0, new_) * each;
    let batch = vn(uv * vec2f(0.55, 0.8), 15u);
    var b = clay * mix(0.97, 0.84 + 0.28 * r, vary) * (1.0 + 0.10 * batch);
    b = mix(b, b * 0.7, step(0.95, r2) * vary);
    b = mix(b, b * vec3f(1.12, 1.03, 0.86), step(r2, 0.22) * 0.8 * vary);
    b = mix(b, b * vec3f(0.90, 0.94, 1.10), step(0.78, r2) * 0.7 * vary);
    b *= t.c;
    // lime and sand mortar, greyer and darker as it ages
    let lime = 0.65 + 0.45 * g_house.x;
    let mortar = mix(vec3f(0.46, 0.43, 0.365), vec3f(0.36, 0.335, 0.285), g_age) * lime * mt_.c;
    var o = mt(mix(mortar, b, on), 0.0, mix(0.95, t.rough, on));
    let near = 1.0 - far;
    o.g = (t.g + mt_.g * 0.5 * (1.0 - on)) * near;
    o.ao = mix(mix(0.62, 0.9, far), t.ao, on);
    // the bricks shade the joints between them
    let q = f + sun_shift(0.006);
    let w = floor(q / s);
    let lit_ = 1.0 - covers(edge_of(q - w * s, s).x, 0.005, fw + 0.002);
    o.sun = mix(mix(lit_, 0.55, far), 1.0, on);
    return o;
}

// rows of dressed stone blocks with varying length
fn ashlar(uv: vec2f, base: vec3f, fw: f32, smooth_: bool) -> Mt {
    let stone = sat(base, 0.62);
    if (smooth_) {
        let t = surf(S_STONE, uv);
        let g = stains(uv + vec2f(uv.y * 0.3, 0.0));
        var o = mt(stone * t.c * (1.0 - (0.08 + 0.25 * g_age) * g.g) * (1.0 - 0.18 * g.r * g_age), 0.0, t.rough);
        o.g = t.g * 0.7;
        o.ao = t.ao;
        return o;
    }
    let ch = 0.38;
    let row = floor(uv.y / ch);
    let len = mix(0.55, 1.15, h1(vec2f(row, 3.0), 22u));
    let off = h1(vec2f(row, 7.0), 23u) * len;
    let cu = (uv.x + off) / len;
    let cell = vec2f(floor(cu), row);
    let s = vec2f(len, ch);
    let f = vec2f(fract(cu), fract(uv.y / ch)) * s;
    let r = h1(cell, 24u);
    let r2 = h1(cell, 25u);
    let far = smoothstep(0.012, 0.05, fw);
    let t = surf(S_STONE, uv + vec2f(r * 9.0, r2 * 6.0));
    let e = edge_of(f, s);
    let d = e.x + (t.h - 0.6) * 0.007 * (1.0 - far);
    let on = mix(covers(d, 0.004, fw), 0.96, far);
    var b = stone * (0.74 + 0.38 * r) * t.c;
    b = mix(b, b * vec3f(1.06, 1.0, 0.88), r2 * 0.6);
    b = mix(b, b * vec3f(0.82, 0.86, 0.90), step(0.86, h1(cell, 26u)) * 0.8);
    let mortar = mix(vec3f(0.44, 0.41, 0.35), vec3f(0.22, 0.21, 0.19), g_age);
    var o = mt(mix(mortar, b, on), 0.0, mix(0.95, t.rough, on));
    // edges worn round
    o.g = t.g * on * (1.0 - far * 0.6) - e.yz * (1.0 - smoothstep(0.003, 0.022, d)) * 0.55 * (1.0 - far);
    o.ao = mix(0.55, t.ao * mix(1.0, smoothstep(-0.01, 0.03, d) * 0.2 + 0.8, 1.0 - far), on);
    let q = f + sun_shift(0.008);
    let w = floor(q / s);
    let lit_ = 1.0 - covers(edge_of(q - w * s, s).x, 0.004, fw + 0.003);
    o.sun = mix(mix(lit_, 0.6, far), 1.0, on);
    return o;
}

// Rubble: photographed walls of rough stone. Each house has its own of three quarries and masons. Two places of the
// photo take turns along the wall and meet in the joints between the stones, so its repeats do not show.
fn rubble(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let lay = g_house;
    var l = S_RUBBLE;
    if (lay.x > 0.70) {
        l = S_LEDGES;
    } else if (lay.x > 0.35) {
        l = S_SLABS;
    }
    var tiles = SURF_TILE;
    let tile = tiles[l] * mix(0.95, 1.2, lay.y);
    let far = smoothstep(0.03, 0.12, fw);
    let at = uv + lay.zx * 5.0;
    let there = vec2f(0.43, 0.29) * tile;
    let a = surf_at(l, tile, at, false);
    let c = surf_at(l, tile, at + there, false);
    let turns = vn(uv * vec2f(0.62, 0.85) + lay.xy * 9.0, 46u) * 3.0;
    let w = smoothstep(-0.12, 0.12, c.h - a.h + turns);
    var t: Srf;
    t.c = mix(a.c, c.c, w);
    t.h = mix(a.h, c.h, w);
    t.g = mix(a.g, c.g, w);
    t.ao = mix(a.ao, c.ao, w);
    t.rough = mix(a.rough, c.rough, w);
    var b = sat(base, mix(0.35, 0.60, lay.z)) * mix(0.76, 0.98, lay.y) * t.c;
    b *= 1.0 + 0.10 * vn(uv * vec2f(0.5, 0.9), 44u);
    var o = mt(b * mix(1.0, 0.88, g_age * lay.z), 0.0, max(t.rough, 0.84));
    o.g = t.g * (1.0 - far * 0.5);
    o.ao = mix(t.ao, 0.9, far);
    // the stones that stand proud throw their shade over the joints beside them
    let by = at + there * step(0.5, w) + sun_shift(0.022);
    let k = 1.0 / tile;
    let up = textureSampleGrad(wall_tex_a, wall_smp, by * k, l, g_dux * k, g_duy * k).a;
    o.sun = mix(1.0 - 0.75 * smoothstep(0.06, 0.28, up - t.h), 0.85, far);
    return o;
}

// `stony`: a wall on a base of field stones; the coat has crumbled away over them
fn plaster(uv: vec2f, base: vec3f, fw: f32, stony: bool) -> Mt {
    let t = surf(S_PLASTER, uv);
    let r = surf(S_RENDER, uv);
    let p = faults(uv + vec2f(1.3, 0.4));
    let g = stains(uv * 0.6 + vec2f(5.0, 2.0));
    // smooth stucco with the sand of the coat showing through
    let sand = 0.35;
    var b = sat(base, 0.88) * 0.93 * mix(t.c, r.c, sand);
    // limewash wears in clouds; mended patches never match
    b *= 1.0 + (g.g - 0.5) * 0.10;
    let mend = smoothstep(0.66, 0.675, p.y) * step(0.35, g_age);
    b = mix(b, b * vec3f(0.93, 0.92, 0.89), mend * 0.7);
    let crack = p.x * smoothstep(0.25, 0.8, g_age);
    b *= 1.0 - 0.30 * crack;
    var o = mt(b, 0.0, mix(t.rough, 0.95, sand));
    o.g = t.g * 0.75 + r.g * 0.30;
    o.ao = t.ao * mix(1.0, r.ao, 0.5) * (1.0 - 0.2 * crack);
    // where it has come away the wall under it shows
    let hold = 0.90 - 0.13 * smoothstep(0.7, 1.0, g_age);
    let bare = smoothstep(hold, hold + 0.015, p.y);
    if (bare > 0.0) {
        o.alb = mix(o.alb, vec3f(0.27, 0.235, 0.185) * r.c, bare);
        o.g = mix(o.g, r.g, bare);
        o.ao *= 1.0 - 0.25 * bare;
    }
    if (stony && uv.y < 0.9) {
        // (a coat that has been kept up is whole)
        let foot = -0.25 * (1.0 - smoothstep(0.3, 0.6, g_age)) + 0.16 + 0.26 * vn(vec2f(uv.x * 0.55, 3.0), 133u) + 0.09 * vn(uv * 2.6, 135u) + 0.018 * vn(uv * 11.0, 136u);
        let off = 1.0 - smoothstep(foot - 0.008 - fw, foot + 0.008 + fw, uv.y);
        // the broken edge of the coat: a pale lip that shades the stones under it
        let lip = smoothstep(foot - 0.05, foot, uv.y) * off;
        if (off > 0.0) {
            // (stones of the land that the colour of the coat came from as well)
            let q = rubble(uv, mix(vec3f(0.36, 0.33, 0.28), base * (0.40 / max(lum(base), 0.05)), 0.5), fw);
            o.alb = mix(o.alb, q.alb, off);
            o.rough = mix(o.rough, q.rough, off);
            o.g = mix(o.g, q.g, off);
            o.ao = mix(o.ao, q.ao * (1.0 - 0.45 * lip), off);
            o.sun = mix(o.sun, q.sun, off);
        }
    }
    return o;
}

// Overlapping boards seen from the front: `f` 0 at a board's lower edge .. 1 under the next one. Returns the share of
// sun that reaches it past the board above, `th` metres thick at its foot, `bh` the visible height of a board.
fn lap_sun(f: f32, bh: f32, th: f32, fw: f32) -> f32 {
    let len = clamp(g_st.y / max(g_st.z, 0.1), 0.0, 8.0) * th; // metres of shade under the edge
    let y = (1.0 - f) * bh;
    let near = smoothstep(len - max(0.002, fw * 0.6), len + max(0.002, fw * 0.6), y);
    return mix(near, 1.0 - clamp(len / bh, 0.0, 1.0), smoothstep(0.25, 0.8, fw / bh));
}

fn siding(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let bh = 0.155;
    let row = floor(uv.y / bh);
    let f = fract(uv.y / bh);
    let far = smoothstep(0.2, 0.7, fw / bh);
    // boards 3 to 5 m long, butted end to end
    let bl = 3.7;
    let cu = (uv.x + h1(vec2f(row, 5.0), 63u) * bl) / bl;
    let cell = vec2f(floor(cu), row);
    let r = h1(cell, 61u);
    let end = min(fract(cu), 1.0 - fract(cu)) * bl;
    let p = surf_at(S_PAINT, 1.3, uv + vec2f(r * 5.0, r * 9.0), true);
    let w = surf_at(S_WOOD, 0.7, uv + vec2f(r * 7.0, r * 3.0), true);
    let butt = 1.0 - covers(end, 0.0015, fw);
    // paint fails first at the foot of a board and at its ends
    let hold = p.h + 0.18 * smoothstep(0.0, 0.25, f) - 0.10 * (1.0 - smoothstep(0.0, 0.12, end)) - 0.12;
    let flake = (1.0 - smoothstep(0.02, 0.05, hold - 0.30 * smoothstep(0.55, 1.0, g_age))) * (1.0 - far * 0.6);
    var b = base * 0.92 * p.c * (0.96 + 0.07 * r);
    b = mix(b, vec3f(0.23, 0.205, 0.175) * w.c, flake);
    b *= 1.0 - 0.6 * butt * (1.0 - far);
    var o = mt(b, 0.0, mix(0.48 + 0.15 * g_age, 0.85, flake));
    // each board leans out towards its foot
    o.g = mix(p.g + w.g * 0.10, w.g, flake) * (1.0 - far) + vec2f(0.0, -0.075);
    o.ao = mix(1.0, 0.55, smoothstep(0.80, 1.0, f) * (1.0 - far)) * mix(1.0, 0.92, far);
    o.sun = lap_sun(f, bh, 0.014, fw);
    // the foot of the board itself, edge on: a dark line
    let foot = 1.0 - smoothstep(0.0, max(0.03, fw / bh), f);
    o.alb *= 1.0 - 0.45 * foot * (1.0 - far);
    return o;
}

fn timber_boards(uv: vec2f, base: vec3f, fw: f32, planed: bool) -> Mt {
    let bw = select(0.2, 0.15, planed);
    let cu = uv.x / bw;
    let cell = floor(cu);
    let f = fract(cu) * bw;
    let r = h1(vec2f(cell, 1.0), 71u);
    let r2 = h1(vec2f(cell, 1.0), 73u);
    let far = smoothstep(0.02, 0.08, fw);
    let at = vec2f(uv.x, uv.y) + vec2f(r * 7.0, r2 * 9.0);
    var t: Srf;
    if (planed) { t = planed_wood(at, false); } else { t = surf(S_WOOD, at); }
    let d = min(f, bw - f);
    let gap = 0.003 + 0.003 * r2;
    let on = mix(covers(d + (t.h - 0.5) * 0.002, gap, fw), 0.95, far);
    var b = sat(base, 0.8) * (0.74 + 0.5 * r) * t.c;
    // silvered by sun and rain, most on the boards that have been there longest
    let grey = clamp(0.25 + 0.55 * g_age + 0.3 * (r2 - 0.5), 0.0, 0.9);
    b = mix(b, (0.35 * lum(b) + 0.09) * vec3f(1.0, 0.97, 0.92) * t.c, grey);
    var o = mt(b * mix(0.12, 1.0, on), 0.0, 0.88);
    let side = select(1.0, -1.0, f < bw * 0.5);
    o.g = t.g * (1.0 - far * 0.7) + vec2f(-side * (1.0 - smoothstep(gap, gap + 0.006, d)) * 0.6 * (1.0 - far) + (r - 0.5) * 0.05, 0.0);
    o.ao = mix(0.35, t.ao, on);
    o.sun = mix(0.15, 1.0, on);
    return o;
}

// Wood that a carpenter sawed and planed, the grain along v (`turn`: along u): long fine lines, and no knots as large as
// a hand. The grain shows, but hardly to the hand.
fn planed_wood(at: vec2f, turn: bool) -> Srf {
    let dx = g_dux;
    let dy = g_duy;
    let fine = select(vec2f(1.9, 0.62), vec2f(0.62, 1.9), turn);
    g_dux *= fine;
    g_duy *= fine;
    let t = surf_at(S_WOOD, 0.7, at * fine, turn);
    g_dux = dx;
    g_duy = dy;
    var o = t;
    o.g *= 0.22;
    o.c = mix(vec3f(1.0), t.c, 0.55);
    o.ao = mix(1.0, t.ao, 0.4);
    return o;
}

// Bare timber: beams, posts and frames, the grain along u (as the kit lays it).
fn wood(uv: vec2f, base: vec3f, fw: f32, planed: bool) -> Mt {
    var t: Srf;
    if (planed) { t = planed_wood(uv, true); } else { t = surf_at(S_WOOD, 0.7, uv, true); }
    var b = sat(base, 0.52) * 1.15 * t.c;
    b = mix(b, (0.45 * lum(b) + 0.05) * vec3f(1.0, 0.96, 0.9) * t.c, 0.2 + 0.5 * g_age);
    var o = mt(b, 0.0, 0.86);
    o.g = t.g;
    o.ao = t.ao;
    return o;
}

/// 0 by day, 1 when street lamps and rooms are lit. (The moon stands in for the sun at night, so this asks how dark
/// the night is and not how strong the sun's light is.)
fn after_dark() -> f32 {
    return smoothstep(0.02, 0.35, G.style.y);
}

fn paint(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let p = surf(S_PAINT, uv);
    var o = mt(paint_colour(base) * 0.95 * p.c, 0.0, 0.36 + 0.25 * g_age + (p.rough - 0.42));
    o.g = p.g;
    if ((layer & 2u) == 2u) {
        // sprayed on in a workshop (kit.rs COAT): shop fronts and signs of our time, sheet metal without cracks or brush marks
        o.alb = paint_colour(base) * 0.95 * mix(vec3f(1.0), p.c, 0.18);
        // (gloss enamel close by; from afar satin, or a pixel that holds a whole sheet flashes white)
        o.rough = mix(0.24, 0.62, smoothstep(0.02, 0.20, fw)) + 0.08 * g_age;
        o.f0 = 0.05;
        o.g = p.g * 0.02 + vec2f(vn(uv * 0.9, 334u), vn(uv * 0.9 + 7.0, 335u)) * 0.004;
    }
    if ((layer & 8u) == 0u) {
        // years of dust, washed down in streaks
        let d = stains(uv * 1.1 + vec2f(1.7, 0.6));
        o.alb *= 1.0 - (0.10 + 0.22 * g_age) * smoothstep(0.30, 0.95, 0.6 * d.g + 0.5 * d.r);
    }
    if ((layer & 1u) == 1u) {
        // louvred shutter: slats that lean out towards their feet, each in the shade of the one above, in a frame
        let per = 0.055;
        let f = fract(uv.y / per);
        let far = smoothstep(0.2, 0.7, fw / per);
        o.g += vec2f(0.0, -0.55) * (1.0 - far);
        o.ao = mix(mix(1.0, 0.35, smoothstep(0.45, 1.0, f)), 0.72, far);
        o.sun = lap_sun(f, per, 0.022, fw);
        o.alb *= mix(1.0 - 0.7 * (1.0 - smoothstep(0.0, max(0.08, fw / per), f)), 0.85, far);
    }
    if ((layer & 8u) == 8u) {
        // the glass of a lamp: alight after dark
        o.emit = base * after_dark() * 9.0;
    }
    return o;
}

fn door(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let w = max(f32(layer) * 0.1, 0.6);
    let hgt = 2.1;
    // stiles, rails and sunk panels: two columns, three rows
    let cols = select(2.0, 4.0, w > 1.3);
    let pw = (w - 0.12 * (cols + 1.0)) / cols;
    let cx = (uv.x - 0.12) / (pw + 0.12);
    let fx = fract(cx) * (pw + 0.12);
    let y0 = select(0.17, 1.05, uv.y > 0.95);
    let y1 = select(0.85, hgt - 0.13, uv.y > 0.95);
    let f = vec2f(fx, uv.y - y0);
    let s = vec2f(pw, y1 - y0);
    let in_ = cx >= 0.0 && cx < cols && all(f > vec2f(0.0)) && all(f < s);
    let p = surf_at(S_PAINT, 1.3, uv, in_ == (fx > pw));
    let wd = surf(S_WOOD, uv);
    var b = paint_colour(base) * p.c;
    // hands, boots and rain wear the foot and the closing edge
    let worn = (1.0 - smoothstep(0.02, 0.06, p.h - 0.34 * smoothstep(0.5, 1.0, g_age) + 0.25 * smoothstep(0.0, 0.35, uv.y) - 0.16));
    b = mix(b, vec3f(0.19, 0.14, 0.095) * wd.c, worn);
    b *= 1.0 - 0.35 * (1.0 - smoothstep(0.02, 0.28, uv.y)) * (0.4 + g_age * 0.6);
    var o = mt(b, 0.0, mix(0.30 + 0.25 * g_age, 0.8, worn));
    o.g = p.g + wd.g * mix(0.12, 0.8, worn);
    if (in_) {
        // the moulding round a panel falls 14 mm in, then the raised field comes back up
        let e = edge_of(f, s);
        let far = smoothstep(0.01, 0.04, fw);
        let fall = 1.0 - smoothstep(0.016, 0.020, e.x);
        let rise = smoothstep(0.045, 0.050, e.x) * (1.0 - smoothstep(0.075, 0.080, e.x));
        o.g += e.yz * (fall * 0.75 - rise * 0.22) * (1.0 - far);
        o.ao = mix(mix(0.6, 1.0, smoothstep(0.0, 0.05, e.x)), 0.93, far);
        // the frame shades the panel
        let q = f + sun_shift(0.014);
        o.sun = mix(select(0.0, 1.0, all(q > vec2f(0.0)) && all(q < s)), 0.9, far);
    }
    return o;
}

fn concrete(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let grey = sat(base, 0.8);
    if ((layer & 1u) == 1u) {
        // block work 0.4 x 0.2
        let s = vec2f(0.4, 0.2);
        let row = floor(uv.y / s.y);
        let off = select(0.0, 0.2, (i32(row) & 1) == 1);
        let cu = (uv.x + off) / s.x;
        let cell = vec2f(floor(cu), row);
        let f = vec2f(fract(cu), fract(uv.y / s.y)) * s;
        let r = h1(cell, 113u);
        let t = surf(S_RENDER, uv + vec2f(r * 9.0, r * 5.0));
        let far = smoothstep(0.012, 0.05, fw);
        let e = edge_of(f, s);
        let on = mix(covers(e.x + (t.h - 0.5) * 0.003, 0.005, fw), 0.93, far);
        var o = mt(grey * t.c * mix(0.72, 0.9 + 0.2 * r, on), 0.0, 0.93);
        o.g = t.g * (1.0 - 0.6 * far) - e.yz * (1.0 - smoothstep(0.005, 0.010, e.x)) * 0.5 * (1.0 - far) * on;
        o.ao = mix(0.65, t.ao, on);
        let q = f + sun_shift(0.006);
        let w = floor(q / s);
        o.sun = mix(mix(1.0 - covers(edge_of(q - w * s, s).x, 0.005, fw + 0.002), 0.6, far), 1.0, on);
        return o;
    }
    // cast in panels 2.4 by 1.2 m: a fin at the seams, four tie holes to a panel, every pour its own grey
    let s = vec2f(2.4, 1.2);
    let c = floor(uv / s);
    let f = uv - c * s;
    let r = h1(c, 114u);
    var t = surf(S_CONCRETE, uv + vec2f(r * 6.0, h1(c, 115u) * 6.0));
    t.c = sat(t.c, 0.35);
    let e = edge_of(f, s);
    let seam = (1.0 - covers(e.x, 0.003, fw)) * min(0.006 / max(fw, 0.006), 1.0);
    let hp = abs(abs(f - s * 0.5) - vec2f(0.6, 0.3));
    let hd = length(hp);
    let hole = (1.0 - smoothstep(0.011 - fw * 0.5, 0.013 + fw * 0.5, hd)) * min(0.02 / max(fw, 0.02), 1.0);
    let k = stains(uv * 0.8);
    // rain leaves broad dark fields and thin runs, longest under a joint; no two pours have quite one tint
    let big = stains(uv * 0.12 + 3.0);
    let run = vn(vec2f(uv.x * 5.3, uv.y * 0.35), 297u);
    let below = exp((f.y - 1.2) * 2.2);
    var b = grey * t.c * (0.87 + 0.20 * r) * (1.0 - 0.12 * smoothstep(0.5, 0.9, k.g));
    b *= mix(vec3f(1.04, 1.0, 0.94), vec3f(0.96, 1.0, 1.04), h1(c, 298u));
    b *= (1.0 - (0.10 + 0.16 * g_age) * smoothstep(0.42, 0.75, big.g)) * (1.0 + 0.10 * vn(uv * vec2f(0.33, 0.21), 299u));
    b *= 1.0 - (0.15 + 0.22 * g_age) * smoothstep(0.0, 0.7, run) * (0.35 + 0.65 * below);
    b *= (1.0 - 0.35 * seam) * (1.0 - 0.7 * hole);
    var o = mt(b, 0.0, t.rough);
    o.g = t.g * 0.9;
    o.ao = t.ao * (1.0 - 0.4 * hole);
    return o;
}

// `clay`: no bricks inside, but clay with chopped straw, laid on in layers (East Asian garden walls)
fn mud(uv: vec2f, base: vec3f, fw: f32, clay: bool) -> Mt {
    let t = surf(S_RENDER, uv * 0.8);
    let s = surf(S_SPLIT, uv * 0.55 + 3.0);
    let u = surf_at(S_PLASTER, 5.3, uv + 1.7, false);
    let p = faults(uv * 1.7);
    let g = stains(uv * 0.6 + 2.0);
    let big = stains(uv * 0.13 + 7.0);
    // earth is duller and greyer than its rule colour, and no two batches of it match
    var b = sat(base, 0.52) * vec3f(0.98, 0.95, 0.88) * mix(vec3f(1.0), t.c, 0.55) * mix(vec3f(1.0), s.c, 0.25) * mix(vec3f(1.0), u.c, 0.5);
    b *= (0.82 + 0.30 * g_house.x) * (1.0 + 0.13 * vn(uv * vec2f(0.30, 0.55), 126u));
    b = mix(b, vec3f(lum(b)) * vec3f(1.12, 1.0, 0.84), 0.45 * g_house.y);
    // patches of fresh plaster, darker or paler, each with an edge where the hand stopped
    let pw = 0.5 + 0.5 * vn(uv * vec2f(0.55, 0.7) + 0.25 * vec2f(vn(uv * 2.3, 127u), vn(uv * 2.3 + 4.0, 128u)), 129u);
    let patch_ = smoothstep(0.64, 0.655 + fw, pw);
    b *= mix(1.0, 0.80 + 0.36 * step(0.5, big.g), patch_);
    b *= 1.0 - 0.18 * (smoothstep(0.62, 0.64, pw) - patch_);
    // rain has washed runs down from the parapet and thinned the coat: straw shows, then the bricks of mud under it
    b *= 1.0 - 0.22 * g.r * smoothstep(0.3, 0.8, big.r);
    let straw = smoothstep(0.80, 0.9, vn(uv * vec2f(60.0, 9.0), 123u)) * (1.0 - smoothstep(0.003, 0.01, fw));
    b = mix(b, vec3f(0.42, 0.34, 0.20), straw * 0.35);
    let bare = smoothstep(0.66, 0.70, 0.5 + 0.5 * vn(uv * 0.42 + 0.17 * vec2f(vn(uv * 1.9, 130u), vn(uv * 1.9 + 8.0, 131u)), 132u)) * (1.0 - patch_);
    let row = floor(uv.y / 0.12);
    let bx = uv.x / 0.36 + 0.5 * (row - 2.0 * floor(row * 0.5));
    let q = vec2f(fract(bx) * 0.36, fract(uv.y / 0.12) * 0.12);
    var joint = 1.0 - smoothstep(0.004, 0.016 + fw, min(min(q.x, 0.36 - q.x), min(q.y, 0.12 - q.y)));
    if (clay) {
        // the layers it was built up in show as faint lines, and the straw lies thick
        joint = 0.6 * smoothstep(0.35, 0.9, vn(vec2f(uv.x * 0.8, uv.y * 11.0), 133u));
        let fibre = smoothstep(0.55, 0.85, vn(uv * vec2f(38.0, 120.0) + 0.6 * vn(uv * 9.0, 135u), 134u)) * (1.0 - smoothstep(0.004, 0.02, fw));
        let deep = b * vec3f(0.80, 0.74, 0.66) * (0.90 + 0.18 * s.c);
        b = mix(b, mix(deep * (1.0 - 0.3 * joint), vec3f(0.40, 0.32, 0.18), 0.45 * fibre), 0.8 * bare);
    } else {
    b = mix(b, b * (0.70 + 0.25 * h1(vec2f(floor(bx), row), 134u)) * (1.0 - 0.35 * joint * (1.0 - smoothstep(0.02, 0.06, fw))), bare);
    }
    b *= 1.0 - 0.5 * p.x;
    var o = mt(b, 0.0, 0.95);
    o.g = t.g * 0.55 + s.g * 0.3 + u.g * 0.3;
    o.ao = t.ao * (1.0 - 0.25 * p.x) * (1.0 - 0.25 * bare * joint);
    return o;
}

// ------------------------------------------------------------------ roofs

// Years on a roof: grey lichen and black algae in patches, moss in the laps, dirt washed down.
fn roof_age(c_in: vec3f, uv: vec2f, lap: f32, much: f32) -> vec3f {
    let a = stains(uv * 1.3 + 2.0);
    let b = stains(uv * 0.35);
    var c = c_in * (1.0 - (0.12 + 0.35 * g_age) * smoothstep(0.35, 0.9, a.g * 0.5 + b.g * 0.5) * much);
    c *= 1.0 - (0.10 + 0.20 * g_age) * a.r * much;
    let lichen = smoothstep(0.25, 0.7, a.b) * smoothstep(0.2, 0.8, g_age + b.g - 0.5) * much;
    c = mix(c, vec3f(0.27, 0.275, 0.22), lichen * 0.55);
    let moss = smoothstep(0.55, 0.95, b.g + 0.3 * lap + 0.35 * (a.a - 0.5)) * smoothstep(0.45, 1.0, g_age) * much;
    return mix(c, vec3f(0.055, 0.07, 0.022), moss * 0.6);
}

fn tiles(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    // fired clay, duller than its srgb colour
    let clay = sat(base, 0.44) * vec3f(0.84, 0.86, 0.74);
    if ((layer & 8u) != 0u) {
        // ridge tiles: half round, along the ridge
        let f = fract(uv.x / 0.42) * 0.42;
        let t = surf(S_BRICK, uv + floor(uv.x / 0.42) * 1.7);
        var o = mt(roof_age(clay * t.c * (0.8 + 0.35 * h1(vec2f(floor(uv.x / 0.42), 2.0), 131u)), uv, 0.0, 1.0) * mix(0.55, 1.0, smoothstep(0.0, max(0.02, fw), f)), 0.0, 0.85);
        o.g = t.g * 0.6;
        return o;
    }
    let tw = 0.21;
    let course = 0.30;
    let row = floor(uv.y / course);
    let cu = uv.x / tw + (h1(vec2f(row, 4.0), 137u) - 0.5) * 0.06;
    let cell = vec2f(floor(cu), row);
    let r = h1(cell, 132u);
    let r2 = h1(cell, 133u);
    let fu = fract(cu);
    let fv = fract(uv.y / course + (r2 - 0.5) * 0.05); // (none laid quite in line)
    let t = surf(S_BRICK, uv + vec2f(r * 7.0, r2 * 5.0));
    let far = smoothstep(0.03, 0.11, fw);
    // pantiles: a roll and a trough across, each course lying on the one below
    let x = (fu - 0.5) * 2.0;
    let roll = cos(x * 3.14159);              // 1 on the roll, -1 in the trough
    let slope = -sin(x * 3.14159) * 0.024 * 3.14159 * 2.0 / tw;
    let each = 1.0 - smoothstep(0.12, 0.4, fw);
    var b = clay * mix(1.0, 0.76 + 0.44 * r, each) * t.c;
    b = mix(b, b * vec3f(0.62, 0.60, 0.62), step(0.88, r2) * each);
    b = mix(b, b * vec3f(1.12, 1.06, 0.88), step(r2, 0.25) * each);
    b = roof_age(b, uv, smoothstep(0.5, 1.0, fv), 1.0);
    let foot = 1.0 - smoothstep(0.0, max(0.05, fw / course), fv);
    b *= 1.0 - 0.4 * foot * (1.0 - far);
    var o = mt(b, 0.0, 0.84);
    o.g = vec2f(slope * 0.8, -0.05) * (1.0 - far) + t.g * 0.6 * (1.0 - far);
    o.ao = mix(mix(0.5, 1.0, smoothstep(-1.0, 0.4, roll)) * mix(1.0, 0.5, smoothstep(0.82, 1.0, fv)), 0.72, far);
    // the rolls shade the troughs beside them, each course the head of the one below
    let side = clamp(1.0 - max(g_st.x / max(g_st.z, 0.15) * sin(x * 3.14159) * -1.0, 0.0) * 0.6 * (1.0 - roll), 0.0, 1.0);
    let len = clamp(abs(g_st.x) / max(g_st.z, 0.1) * 0.35, 0.0, 0.8);
    o.sun = mix(side, 1.0 - len * 0.6, far) * lap_sun(fv, course, 0.022, fw);
    return o;
}

fn slate(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let shingle = (layer & 1u) == 1u;
    let stone = select(sat(base, 0.55), sat(base, 0.8), shingle);
    if ((layer & 8u) != 0u) {
        let t = surf(S_SLATE, uv);
        var o = mt(roof_age(stone * 0.9 * t.c, uv, 0.0, 0.7), 0.0, 0.6);
        o.g = t.g * 0.6;
        return o;
    }
    let sw = select(0.27, 0.33, shingle);
    let course = select(0.21, 0.143, shingle);
    let row = floor(uv.y / course);
    let off = select(0.0, sw * 0.5, (i32(row) & 1) == 1) + h1(vec2f(row, 0.0), 142u) * select(0.05, 0.0, shingle);
    let cu = (uv.x + off) / sw;
    let cell = vec2f(floor(cu), row);
    let r = h1(cell, 143u);
    let r2 = h1(cell, 144u);
    let fx = fract(cu) * sw;
    let fv = fract(uv.y / course + select((r2 - 0.5) * 0.05, 0.0, shingle));
    let far = smoothstep(0.02, 0.09, fw);
    let each = 1.0 - smoothstep(0.1, 0.35, fw);
    var t: Srf;
    if (shingle) {
        t = surf(S_RENDER, uv * 1.6 + vec2f(r * 3.0, r2 * 5.0));
    } else {
        t = surf(S_SLATE, uv + vec2f(r * 6.0, r2 * 7.0));
    }
    let dx = min(fx, sw - fx);
    let gap = (1.0 - covers(dx + (t.h - 0.5) * 0.004, select(0.0015, 0.003, shingle), fw)) * (1.0 - far);
    var b = stone * mix(1.0, 0.72 + 0.55 * r, each) * t.c;
    if (!shingle) {
        b = mix(b, b * vec3f(1.12, 0.98, 1.02), step(0.7, r2) * 0.7 * each);
        b = mix(b, b * vec3f(0.92, 1.06, 0.98), step(r2, 0.25) * 0.7 * each);
    }
    b = roof_age(b, uv, smoothstep(0.5, 1.0, fv), select(0.8, 0.55, shingle));
    let foot = 1.0 - smoothstep(0.0, max(0.03, fw / course), fv);
    b *= (1.0 - 0.75 * gap) * (1.0 - 0.45 * foot * (1.0 - far));
    var o = mt(b, 0.0, select(clamp(t.rough, 0.4, 0.8), 0.95, shingle));
    // no two lie quite flat
    o.g = t.g * (1.0 - far) + (vec2f(r - 0.5, r2 - 0.5) * select(0.055, 0.015, shingle) + vec2f(0.0, -0.03)) * each;
    o.ao = mix(mix(1.0, 0.55, smoothstep(0.85, 1.0, fv)) * (1.0 - 0.4 * gap), 0.88, far);
    o.sun = lap_sun(fv, course, select(0.008, 0.005, shingle), fw) * (1.0 - 0.7 * gap);
    return o;
}

fn thatch(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    // reed laid in thick coats down the slope: stems and their cut ends close up, combed ridges and hollows further off
    let t = surf(S_THATCH, uv);
    let u2 = surf_at(S_THATCH, 3.7, uv + vec2f(0.7, 0.0), false);
    let g = stains(uv * 0.9);
    let g2 = stains(uv * 0.3 + 4.0);
    let far = smoothstep(0.01, 0.06, fw);
    // straw goes from gold to grey in two winters
    // (straw and reed are never tile red, whatever roof colour the rules picked for the street)
    let fresh = vec3f(0.36, 0.285, 0.165) * clamp(0.75 + lum(base), 0.75, 1.25);
    let old = vec3f(0.175, 0.155, 0.125);
    var b = mix(fresh, old, clamp(0.35 + 0.65 * g_age + 0.4 * (g.g - 0.5), 0.0, 1.0));
    b *= mix(t.c, vec3f(1.0), 0.15) * mix(vec3f(1.0), u2.c, 0.45);
    b *= 1.0 - 0.25 * g.r;
    let moss = smoothstep(0.5, 0.85, g2.g + 0.3 * (g.a - 0.5)) * smoothstep(0.35, 0.9, g_age);
    b = mix(b, vec3f(0.06, 0.075, 0.025), moss * 0.55);
    // the edge of a coat every so often: a soft step
    let co = fract(uv.y / 1.15 + 0.16 * vn(uv * vec2f(0.8, 0.4), 154u) + 0.05 * vn(uv * vec2f(5.0, 1.0), 155u));
    var o = mt(b, 0.0, 0.97);
    o.g = t.g * (1.0 - 0.5 * far) + u2.g * 0.35 + vec2f(0.0, -0.06);
    o.ao = t.ao * mix(1.0, 0.88, smoothstep(0.80, 1.0, co));
    o.sun = mix(1.0, lap_sun(co, 1.15, 0.03, fw + 0.03), 0.35);
    return o;
}

// The galvanised steel of crash barriers: `uv` is metres along the rail and above the ground. A bolt holds the band at each
// post (every 2 m), and at every second one two lengths of it overlap with eight more. 4: the posts themselves, 8: the back of the band. The two low bits of `layer`: how far the rust has got.
fn barrier_steel(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let wear = f32(layer & 3u);
    let post_ = (layer & 4u) != 0u;
    let t = surf(S_METAL, uv);
    let k = stains(uv * vec2f(0.7, 1.6));
    var o = mt(base * mix(vec3f(1.0), t.c, 0.5) * (0.93 + 0.14 * h1(vec2f(floor(uv.x / 4.0 + 0.5), 1.0), 301u)), 0.0, 0.52 + 0.1 * k.g);
    o.f0 = 0.14;
    o.g = t.g * 0.3;
    let near = 1.0 - smoothstep(0.004, 0.02, fw);
    // zinc dulls in flecks; rain leaves pale and dark runs
    o.alb *= 1.0 + 0.10 * vn(uv * 55.0, 302u) * near + 0.12 * vn(uv * vec2f(9.0, 1.2), 303u);
    let post = (fract(uv.x / 2.0 + 0.5) - 0.5) * 2.0;
    let splice = (fract(uv.x / 4.0 + 0.5) - 0.5) * 4.0;
    let band = select(1.0, 0.0, post_);
    // one length ends over the next
    let edge = splice - 0.16;
    o.alb *= 1.0 - 0.55 * band * (1.0 - smoothstep(0.0, max(0.006, fw), abs(edge))) * min(0.012 / max(fw, 0.012), 1.0);
    // bolts: one in the valley at a post, eight round a splice
    let q = vec2f(abs(splice) - 0.07, abs(uv.y - 0.605) - 0.055);
    let r = vec2f(abs(splice) - 0.07, abs(uv.y - 0.605) - 0.115);
    let one = vec2f(post, uv.y - 0.605);
    var b = one;
    if (dot(q, q) < dot(b, b)) { b = q * vec2f(sign(splice), sign(uv.y - 0.605)); }
    if (dot(r, r) < dot(b, b)) { b = r * vec2f(sign(splice), sign(uv.y - 0.605)); }
    let d = length(b);
    let head = band * near * (1.0 - smoothstep(0.013, 0.016, d));
    o.g += b / 0.015 * 0.9 * head * smoothstep(0.004, 0.012, d);
    o.ao *= 1.0 - 0.5 * band * near * smoothstep(0.013, 0.015, d) * (1.0 - smoothstep(0.016, 0.020, d));
    // (the band is thinner than the shadow map can tell: its back would be dotted with light)
    if ((layer & 8u) != 0u) { o.sun = 0.3; }
    // rust: a halo and a run below each bolt, along the overlap and the lower edge, and in patches on old ones
    let run = (1.0 - smoothstep(0.004, 0.018, abs(b.x))) * step(b.y, 0.0) * (1.0 - smoothstep(0.0, 0.10, -b.y));
    let halo = max(1.0 - smoothstep(0.010, 0.030, d), run);
    let lower = 1.0 - smoothstep(0.0, 0.03, uv.y - 0.45);
    let patches = smoothstep(0.86 - 0.17 * wear, 1.02 - 0.12 * wear, 0.55 * k.r + 0.45 * k.a + 0.12 * vn(uv * 7.0, 304u));
    let rust = clamp(band * (halo * (0.25 + 0.35 * wear) + (1.0 - smoothstep(0.0, 0.05, abs(edge))) * 0.18 * wear + lower * 0.15 * wear) + patches * 0.45 * wear, 0.0, 0.92);
    o.alb = mix(o.alb, mix(vec3f(0.17, 0.068, 0.026), vec3f(0.085, 0.038, 0.02), k.a), rust);
    // spray and dirt from the road, thickest low down
    let dirt = (0.30 + 0.12 * wear) * (1.0 - smoothstep(0.1, 0.75, uv.y + 0.12 * vn(uv * vec2f(2.5, 6.0), 305u))) + 0.10 * k.g;
    o.alb = mix(o.alb, vec3f(0.115, 0.10, 0.08), clamp(dirt, 0.0, 0.7));
    o.rough = mix(o.rough, 0.93, clamp(rust + dirt, 0.0, 1.0));
    o.f0 = mix(o.f0, 0.04, clamp(rust + dirt, 0.0, 1.0));
    return o;
}

fn metal(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    if ((layer & 16u) != 0u) { return barrier_steel(uv, base, fw, layer); }
    let smooth_ = (layer & 2u) != 0u; // cladding panels and trim of tall buildings: no seams
    let t = surf(S_METAL, uv);
    let k = stains(uv);
    // (a pixel that holds many sheets sees them tilted every way: from afar rough, or a whole roof flashes white)
    let afar = smoothstep(0.02, 0.20, fw);
    var o = mt(base * t.c * mix(0.45, 1.0, afar), 0.0, mix(select(t.rough - 0.14, 0.26, smooth_), select(t.rough + 0.03, max(t.rough + 0.16, 0.62), smooth_), afar));
    o.f0 = mix(clamp(0.30 + 0.9 * lum(base), 0.30, 0.75), select(0.35, 0.16, smooth_), afar);
    g_metal = mix(metal_hue(base), vec3f(1.0), 0.25);
    o.g = t.g * 0.6;
    if ((layer & 1u) == 1u) {
        // corrugated: a wave every 76 mm, screws in rows, laps between sheets, rust from both
        let a = uv.x / 0.076 * 6.2832;
        let far = smoothstep(0.02, 0.05, fw);
        o.g.x += cos(a) * 0.009 * 6.2832 / 0.076 * (1.0 - far) * 0.75;
        o.ao = mix(0.75 + 0.25 * (sin(a) * 0.5 + 0.5), 0.88, far);
        let s = uv / vec2f(0.76, 2.4);
        let e = (0.5 - abs(fract(s) - 0.5)) * vec2f(0.76, 2.4);
        let lap = 1.0 - smoothstep(0.0, max(0.012, fw), min(e.x, e.y));
        let below = (1.0 - smoothstep(0.0, 0.9, (1.0 - fract(s.y)) * 2.4)) * 0.6;
        o.alb *= (1.0 - 0.4 * lap * min(0.02 / max(fw, 0.02), 1.0)) * (0.95 + 0.1 * h1(floor(s), 164u));
        let rust = smoothstep(0.62 - 0.35 * g_age, 1.0 - 0.25 * g_age, k.r * 0.55 + k.g * 0.35 + below * 0.35 + 0.2 * (k.a - 0.5)) * (0.25 + 0.75 * g_age);
        o.alb = mix(o.alb, mix(vec3f(0.17, 0.062, 0.022), vec3f(0.075, 0.032, 0.018), k.a) * t.c, rust * 0.9);
        o.rough = mix(o.rough, 0.92, rust);
        o.f0 = mix(o.f0, 0.04, rust);
        g_metal = mix(g_metal, vec3f(1.0), rust);
    } else if ((layer & 4u) == 4u) {
        // the great roof on a tower: trays 0.6 m wide with a batten between them, in lengths of 4 m, dulled by the weather
        // and streaked down the slope. From afar the trays blend into fields that differ, and hardly mirror the sun.
        let size = vec2f(0.6, 4.0);
        let c = floor(vec2f(uv.x / size.x, uv.y / size.y + 0.5 * floor(uv.x / size.x)));
        let batten = part_every(uv.x + 0.035, 0.0, 0.07, size.x, fw);
        let cross = part_every(uv.y + 2.0 * floor(uv.x / size.x), 0.0, 0.03, size.y, fw);
        let each = 1.0 - smoothstep(0.2, 0.9, fw);
        let field = h1(floor(uv / vec2f(3.0, 4.0)), 292u);
        let streak = vn(vec2f(uv.x * 1.3, uv.y * 0.12), 293u);
        o.alb /= mix(0.45, 1.0, afar);
        o.alb *= (0.74 + 0.28 * field + 0.16 * (h1(c, 294u) - 0.5) * each) * (1.0 + 0.16 * streak) * (1.0 - 0.45 * batten) * (1.0 - 0.3 * cross) * (1.0 - 0.18 * k.r);
        o.rough = mix(0.62, 0.45 + 0.12 * k.g, each) + 0.08 * field;
        o.f0 = mix(0.03 + 0.03 * field, 0.07, each);
        o.g += (vec2f(h1(c, 295u), h1(c, 296u)) - 0.5) * 0.012 * each;
    } else if (smooth_) {
        // sheets of 1.5 by 3 m, none quite like the next, with dark joints between them
        let c = uv / vec2f(1.5, 3.0);
        let cc = floor(c);
        let e = (0.5 - abs(fract(c) - 0.5)) * vec2f(1.5, 3.0);
        let wide = max(fw, 0.012);
        let gap = (1.0 - smoothstep(0.0, wide * 1.5, min(e.x, e.y))) * min(0.03 / wide, 1.0);
        let each = 1.0 - smoothstep(0.5, 2.0, fw);
        o.alb *= (1.0 - 0.6 * gap) * (1.0 + 0.10 * (h1(cc, 163u) - 0.5) * each) * (1.0 - 0.14 * k.r * (0.4 + g_age));
        o.g += (vec2f(h1(cc, 165u), h1(cc, 166u)) - 0.5) * 0.006 * each;
    } else {
        // standing seams every half metre
        let f = (fract(uv.x / 0.5) - 0.5) * 0.5;
        let d = 0.25 - abs(f);
        let far = smoothstep(0.02, 0.08, fw);
        let seam = 1.0 - smoothstep(0.006, 0.014, d);
        o.g.x += sign(f) * seam * smoothstep(0.0, 0.004, d) * 1.1 * (1.0 - far);
        let sh = clamp(abs(g_st.x) / max(g_st.z, 0.1) * 0.025, 0.0, 0.2);
        let lee = step(0.0, -f * g_st.x);
        o.sun = mix(1.0 - lee * (1.0 - smoothstep(sh, sh + 0.004 + fw, d - 0.008)), 1.0 - sh * 1.6, far);
        o.alb *= (1.0 - 0.16 * k.r * (0.4 + g_age)) * (1.0 - 0.10 * k.g);
        o.ao = 1.0 - 0.25 * (1.0 - smoothstep(0.01, 0.03, d)) * (1.0 - far);
        o.rough += 0.12 * k.g;
    }
    return o;
}

fn roofing(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    // mineral felt in metre-wide rolls: laps, blisters, silt where the water stood
    let t = surf(S_RENDER, uv * 1.4);
    let c = surf(S_CONCRETE, uv * 0.5);
    let k = stains(uv * 0.45);
    let e = abs(fract(uv.x) - 0.5);
    let lap = smoothstep(0.5 - max(0.012, fw), 0.5, e) * min(0.03 / max(fw, 0.03), 1.0);
    var b = base * 0.9 * t.c * mix(vec3f(1.0), c.c, 0.6) * (0.94 + 0.12 * h1(vec2f(floor(uv.x), floor(uv.y / 8.0)), 174u));
    b *= 1.0 - 0.45 * lap;
    let pond = smoothstep(0.52, 0.60, k.g) * (1.0 - smoothstep(0.60, 0.95, k.g) * 0.4);
    b = mix(b, vec3f(0.17, 0.155, 0.125), pond * 0.35);
    // what is seen from the air: rolls laid at different times, patches of newer felt, wide dried puddles with a dark rim
    b *= 0.90 + 0.16 * h1(vec2f(floor(uv.x / 3.0), floor(uv.y / 8.0)), 286u);
    let pc = floor(uv / vec2f(5.5, 4.2));
    let pf = abs(fract(uv / vec2f(5.5, 4.2)) - vec2f(0.35, 0.4) - 0.25 * vec2f(h1(pc, 287u), h1(pc, 288u))) * vec2f(5.5, 4.2);
    let patch_ = step(0.80, h1(pc, 289u)) * (1.0 - smoothstep(-fw, fw, max(pf.x - 0.9, pf.y - 0.6)));
    b *= mix(1.0, 0.62 + 0.55 * h1(pc, 290u), patch_);
    let wide = 0.5 + 0.5 * vn(uv * 0.17, 291u) + 0.07 * vn(uv * 0.9, 292u);
    let rim = smoothstep(0.60, 0.64, wide) * (1.0 - smoothstep(0.65, 0.72, wide));
    b *= 1.0 - 0.20 * smoothstep(0.61, 0.66, wide) - 0.16 * rim;
    b *= 1.0 - 0.14 * smoothstep(0.45, 0.8, stains(uv * 0.09 + 5.0).g);
    var o = mt(b, 0.0, 0.95);
    o.g = t.g * 0.7;
    o.ao = t.ao;
    return o;
}

fn green_roof(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 2.0, 5u, 181u, 2.0, fw);
    var b = mix(vec3f(0.2, 0.3, 0.1), vec3f(0.45, 0.42, 0.18), smoothstep(-0.4, 0.6, n));
    b = mix(b, vec3f(0.5, 0.25, 0.25), smoothstep(0.7, 0.9, vn(uv * 3.0, 182u)) * 0.5);
    return mt(b, n * 0.02, 0.95);
}

// layer 0: the panels alone. 1: a whole roof slope of them in tables with walkways between. 2: a slope of glass on beams.
fn solar(uv: vec2f, fw: f32, layer: u32) -> Mt {
    if (layer == 2u) {
        let pane = vec2f(1.5, 3.0);
        let c = floor(uv / pane);
        let each = 1.0 - smoothstep(0.4, 1.6, fw);
        let bars = max(part_every(uv.x + 0.03, 0.0, 0.06, pane.x, fw), part_every(uv.y + 0.03, 0.0, 0.06, pane.y, fw));
        let beams = max(part_every(uv.x + 0.2, 0.0, 0.4, 6.0, fw), part_every(uv.y + 0.15, 0.0, 0.3, 9.0, fw));
        let metal_ = max(bars, beams);
        // behind some panes a blind is drawn, and in every few fields: seen from afar too
        let blind = 0.6 * step(0.8, h1(c, 281u)) * each + 0.5 * step(0.72, h1(floor(uv / vec2f(6.0, 9.0)), 282u));
        var g = mt(mix(mix(vec3f(0.018, 0.03, 0.036), vec3f(0.17, 0.18, 0.175), min(blind, 1.0)), vec3f(0.42, 0.43, 0.44), metal_), 0.0, mix(mix(0.55, 0.07, each), 0.5, metal_));
        // (panes stand out of true and flash one by one near by; from afar, all together, they only shimmer, some fields
        // more than others)
        let field = h1(floor(uv / vec2f(6.0, 9.0)), 290u);
        g.f0 = mix(mix(0.008 + 0.035 * field * field, 0.09, each), 0.05, metal_);
        g.g = (vec2f(h1(c, 283u), h1(c, 284u)) - 0.5) * 0.03 * each * (1.0 - metal_);
        return g;
    }
    let cell = vec2f(fract(uv.x / 0.165), fract(uv.y / 0.165));
    let d = min(min(cell.x, 1.0 - cell.x), min(cell.y, 1.0 - cell.y)) * 0.165;
    let m = joint(d, 0.003, fw);
    let fr = vec2f(fract(uv.x / 1.0), fract(uv.y / 1.7));
    let fd = min(min(fr.x, 1.0 - fr.x) * 1.0, min(fr.y, 1.0 - fr.y) * 1.7);
    let frame = 1.0 - joint(fd, 0.025, fw);
    var b = mix(vec3f(0.5, 0.52, 0.55), vec3f(0.03, 0.05, 0.1), m);
    b = mix(b, vec3f(0.65, 0.66, 0.68), frame);
    var o = mt(b, 0.0, mix(0.15, 0.4, frame));
    o.f0 = 0.08;
    if (layer == 1u) {
        // tables of four rows, a walkway after each and a gap every twelve panels; no two tables stand quite alike, and
        // from afar they are as rough as their tilts together (or a whole roof would flash like one mirror)
        let size = vec2f(12.6, 7.6);
        let t = floor(uv / size);
        let way = max(part_every(uv.x, 12.0, 12.6, size.x, fw), part_every(uv.y, 6.8, 7.6, size.y, fw));
        let each = 1.0 - smoothstep(0.3, 1.2, fw);
        let c = floor(uv / vec2f(1.0, 1.7));
        o.alb = mix(o.alb * (0.75 + 0.5 * h1(t, 285u)), vec3f(0.3, 0.31, 0.32), way);
        o.rough = mix(mix(0.5, o.rough, each), 0.6, way);
        o.f0 = mix(mix(0.012 + 0.025 * h1(t, 291u), 0.045, each), 0.04, way);
        o.g += ((vec2f(h1(c, 286u), h1(c, 287u)) - 0.5) * 0.02 * each + (vec2f(h1(t, 288u), h1(t, 289u)) - 0.5) * 0.05) * (1.0 - way);
    }
    return o;
}

// ------------------------------------------------------------------ ground

// One integer hash per feature point gives jitter and stone colour. Compare squared
// distances in the loop. The gap between the nearest two gives the chipped edges.
fn road_cells(p: vec2f, seed: u32) -> vec3f {
    let cell = vec2i(floor(p));
    let f = fract(p);
    var first = 9.0;
    var second = 9.0;
    var tone = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let bits = hash2(cell.x + i, cell.y + j, seed);
            let jitter = vec2f(vec2u(bits, bits >> 8u) & vec2u(255u)) * (0.8 / 255.0);
            let delta = vec2f(f32(i), f32(j)) + 0.1 + jitter - f;
            let d = dot(delta, delta);
            second = min(second, max(first, d));
            tone = select(tone, f32(bits >> 16u) / 65535.0, d < first);
            first = min(first, d);
        }
    }
    let r = sqrt(first);
    return vec3f(r, tone, sqrt(second) - r);
}

// Box-filter a stripe in metres. Coverage falls with width once it is subpixel.
fn line_aa(d: f32, width: f32, footprint: f32) -> f32 {
    let px = max(footprint, 0.0008);
    return clamp((0.5 * (width + px) - abs(d)) / px, 0.0, min(1.0, width / px));
}

// Used by both the kit's lane stripes and roadnet's separate arrows, crossings and lines.
fn paint_coverage(uv: vec2f, fw: f32, age: f32) -> f32 {
    let worn = vn(uv * vec2f(0.83, 2.7), 196u) * (1.0 - smoothstep(0.12, 0.45, fw));
    var keep = clamp(0.96 - age * (0.28 + 0.22 * worn), 0.3, 1.0);
    if (fw < 0.08) {
        let scuff = smoothstep(0.38, 0.88, vn(uv * 14.0, 231u) + worn * 0.32);
        keep *= 1.0 - scuff * age * 0.63 * (1.0 - smoothstep(0.022, 0.08, fw));
    }
    if (fw < 0.017) {
        let chip = smoothstep(0.35, 0.73, vn(uv * 73.0, 230u) + worn * 0.24);
        // (old, scrubbed lines come with an age over 1: less than no paint would take its yellow out of the asphalt, and the
        // chips would turn blue)
        keep *= 1.0 - min(chip * age, 1.0) * (1.0 - smoothstep(0.004, 0.017, fw));
    }
    return keep;
}

// A lane is 3.5 m wide at most (src/roadnet: the cars keep to the same ones), 3.75 m on a highway. What is left of the
// width lies along the kerbs, for parking.
fn lane_width(half: f32, lanes: f32) -> f32 {
    return min(half * 2.0 / max(lanes, 1.0), 3.5);
}

// Tracks and gutters also determine where a wet road collects water.
fn road_wear(y: f32, half: f32, lanes: f32, across: f32, lw: f32) -> vec3f {
    if (lanes < 1.0 || half < 0.8) { return vec3f(0.0); }
    let side = 0.5 * lw * lanes;
    // (0 in the middle of a lane, and out of all of them at the kerb side of the last)
    let center = select(abs(fract((y + side) / lw) - 0.5) * lw, 0.5 * lw + abs(y) - side, abs(y) > side);
    let fade = 1.0 - smoothstep(0.26, 1.2, across);
    let track = 1.0 - smoothstep(0.07, 0.49, abs(center - min(0.79, lw * 0.24)));
    let gutter = smoothstep(half - 0.68, half - 0.04, abs(y));
    return vec3f(track, gutter, 1.0 - smoothstep(0.08, 0.42, center)) * fade;
}

// Kit UVs are continuous metres along and across the road, even across mesh boundaries.
// The two components of px matter separately at grazing angles, especially for lane paint.
// A line that wanders the way a crack does: broad bends, smaller ones on them, a ragged edge. `t`: metres along it.
fn crack_wander(t: f32, s: u32, fw: f32) -> f32 {
    var w = 0.30 * vn(vec2f(t * 0.19, 0.5), s) + 0.11 * vn(vec2f(t * 0.83, 1.5), s);
    if (fw < 0.05) { w += 0.036 * vn(vec2f(t * 3.7, 2.5), s) + 0.013 * vn(vec2f(t * 14.0, 3.5), s) * (1.0 - smoothstep(0.012, 0.05, fw)); }
    return w;
}

// A crack that runs along `t` (m); `d`: metres from its line, `there`: how far it has come here (it tapers off at its ends).
// x: the open crack's cover, y: that of the tar poured over it. It gapes in one place and closes to a hair in another,
// splits round an island and joins again, and sends short spurs out to either side.
fn crack_run(d: f32, t: f32, there: f32, sealed: bool, s: u32, fw: f32) -> vec2f {
    if (there <= 0.0 || abs(d) > 0.8) { return vec2f(0.0); }
    let gape = 0.35 + 1.25 * smoothstep(-0.45, 0.7, vn(vec2f(t * 1.3, 4.5), s));
    if (sealed) {
        // poured by hand from a lance: the band swells and thins
        return vec2f(0.0, line_aa(d, 0.075 * smoothstep(0.0, 0.25, there) * (0.62 + 0.45 * gape), fw));
    }
    var c = line_aa(d, 0.013 * there * gape, fw);
    if (fw < 0.03) {
        let part = vn(vec2f(t * 0.45, 5.5), s);
        let off = sign(part) * 0.42 * max(abs(part) - 0.16, 0.0);
        if (off != 0.0) { c = max(c, line_aa(d - off - 0.02 * vn(vec2f(t * 7.0, 6.5), s), 0.008 * there, fw)); }
        let k = floor(t / 1.7);
        let bits = hash2(i32(k), 7, s);
        let out = d * select(-1.0, 1.0, (bits & 1u) == 0u);
        let len = 0.15 + 0.6 * f32((bits >> 1u) & 63u) / 63.0;
        if (out > 0.0 && out < len) {
            let at = (k + 0.4 + 0.2 * f32((bits >> 7u) & 63u) / 63.0) * 1.7;
            let lean = (f32((bits >> 13u) & 63u) / 63.0 - 0.5) * 1.1;
            c = max(c, line_aa(t - at - lean * out - 0.05 * vn(vec2f(out * 6.0, k), s), 0.009 * there * (1.0 - out / len), fw));
        }
    }
    return vec2f(c, 0.0);
}

// Fallen leaves, blown paper and grit lie where the wind and the sweeper leave them. `where_`: 0 none .. 1 a gutter in
// autumn. Changes the surface under them.
fn street_litter(m: ptr<function, Mt>, uv: vec2f, where_: f32, fw: f32) {
    if (where_ <= 0.01 || fw > 0.045) { return; }
    let see = 1.0 - smoothstep(0.015, 0.045, fw);
    for (var k = 0u; k < 2u; k++) {
        let q = rot2(uv + vec2f(3.7, 9.1) * f32(k)) * 2.9;
        let c = floor(q);
        let bits = hash2(i32(c.x), i32(c.y), 311u + k);
        if (f32(bits & 1023u) / 1023.0 > where_) { continue; }
        let at = vec2f(f32((bits >> 10u) & 63u), f32((bits >> 16u) & 63u)) / 63.0 * 0.6 + 0.2;
        let ang = f32((bits >> 22u) & 63u) * 0.0997;
        let d = (fract(q) - at) / 5.8;
        let r = vec2f(cos(ang) * d.x + sin(ang) * d.y, cos(ang) * d.y - sin(ang) * d.x);
        let kind = f32(bits >> 28u) / 15.0;
        let size = 0.026 + 0.020 * f32((bits >> 4u) & 15u) / 15.0;
        // pointed at both ends, a notch cut into the sides here and there
        let e = abs(r.y) / max(0.46 * size * (1.0 - (r.x * r.x) / (size * size)) * (1.0 - 0.25 * step(0.6, fract(r.x * 90.0))), 1e-4);
        let leaf = step(abs(r.x), size) * (1.0 - smoothstep(0.85, 1.15, e)) * see;
        if (leaf > 0.0) {
            let col = mix(mix(vec3f(0.075, 0.050, 0.030), vec3f(0.17, 0.125, 0.055), kind), vec3f(0.075, 0.085, 0.03), step(0.88, kind));
            let rib = 1.0 - 0.3 * (1.0 - smoothstep(0.0, 0.0022, abs(r.y)));
            (*m).alb = mix((*m).alb, col * rib, leaf);
            (*m).rough = mix((*m).rough, 0.7, leaf);
            (*m).h += leaf * 0.0016;
            (*m).ao *= 1.0 - 0.2 * leaf * smoothstep(0.5, 1.0, e);
        }
    }
}

// Kit UVs are continuous metres along and across the road, even across mesh boundaries.
// The two components of px matter separately at grazing angles, especially for lane paint.
// The mix itself, without covers and paint. `use_wear`: 0 new .. 1 broken up, or below 0 for a town's street, which is a bit
// of everything. `wq`: the place in the world (m). What changes over many metres is read there, so that a road goes on in
// the one it joins, and where roads run into each other (a junction: no lanes) so is all the rest: the pieces that
// overlap there are one surface. `age_out`: how old it is here; `cut_out`: cracks through paint and all.
fn road_mix(uv_in: vec2f, base: vec3f, px: vec2f, lanes: f32, half: f32, use_wear: f32, wq: vec2f, age_out: ptr<function, f32>, cut_out: ptr<function, f32>) -> Mt {
    let town = use_wear < 0.0;
    let open = town && lanes < 1.0;
    let uv = select(uv_in, wq, open);
    let x = uv.x;
    let y = uv.y;
    let fw = max(px.x, px.y);
    let lane = select(half * 2.0 / max(lanes, 1.0), lane_width(half, lanes), town);
    let wear = road_wear(uv_in.y, half, lanes, px.y, lane);
    let track = wear.x;
    let gutter = wear.y;
    let near = 1.0 - smoothstep(0.003, 0.015, fw);
    let mid_fade = 1.0 - smoothstep(0.045, 0.16, fw);

    // A varying age and occasional new overlays, sometimes on just one carriageway.
    let drift = vn(wq * 0.023, 199u);
    let slow = vn(wq * 0.0071, 198u);
    var age = clamp(0.60 + 0.24 * slow + 0.12 * drift, 0.0, 1.0);
    if (!town) { age = clamp(0.04 + use_wear * 0.95 + 0.1 * slow + 0.09 * drift, 0.0, 1.0); }
    if (town && !open) {
        // a city lays its lanes anew one at a time, a block or two at once: each stretch of each lane has an age of its own
        let strip = floor((y + 0.5 * lane * lanes) / lane);
        let block = floor(x / 130.0 + 7.0 * h1(vec2f(strip, 3.0), 270u));
        age = clamp(age + 0.75 * (h1(vec2f(block, strip), 271u) - 0.62), 0.08, 1.0);
    }
    var seam = 0.0;
    var fresh = 0.0;
    let repairs = 1.0 - smoothstep(0.5, 1.8, fw);
    if (repairs > 0.0 && !open) {
        // Trenches: a strip taken out along the road for a pipe, or a square round a leak, filled with newer mix. Inside
        // each cell a margin is left, including the filtered edge of the saw cut.
        let size = vec2f(27.0, 3.6);
        let q = uv / size + vec2f(0.0, 0.5);
        let cell = floor(q);
        // (a city street has one in every such length, in a row picked by lot, and more by chance: by chance alone whole
        // views of an avenue had none)
        let rows = max(floor(lane * lanes / size.y), select(3.0, 1.0, town));
        let sure = (town || h1(vec2f(cell.x, 9.0), 278u) < smoothstep(0.25, 0.55, use_wear)) && cell.y == floor(h1(vec2f(cell.x, 5.0), 278u) * rows) - floor(0.5 * rows);
        if (sure || h1(cell, 193u) > select(1.0 - 0.45 * use_wear, 0.70, town)) {
            let f = fract(q) * size;
            let long = h1(cell, 194u) > 0.45;
            let lo = vec2f(0.7 + select(16.0, 4.0, long) * h1(cell, 211u), 0.38 + 0.9 * h1(cell, 212u));
            let hi = min(lo + vec2f(select(1.2 + 3.0 * h1(cell, 213u), 9.0 + 12.0 * h1(cell, 213u), long), select(1.1, 0.65, long) + 0.8 * h1(cell, 214u)), size - vec2f(0.6, 0.38));
            // (sawn by eye: not quite square to the road; broken out here and there along the cut)
            let g = f + vec2f(0.07 * (h1(cell, 251u) - 0.5) * (f.y - lo.y), 0.05 * (h1(cell, 252u) - 0.5) * (f.x - lo.x));
            let edge = min(g - lo, hi - g);
            var pd = min(edge.x, edge.y) + (0.014 * vn(uv * 5.3, 216u) - 0.07 * smoothstep(0.25, 0.7, vn(uv * 1.9, 253u))) * mid_fade;
            var aa = clamp(fw * 0.5, 0.003, 0.36);
            if (!town) {
                // On a country road nobody saws: the mix is tipped into the hole, spread with a rake and driven flat. Its
                // corners are round, its side wanders, and it thins out over the old surface and crumbles there.
                let round_ = min(0.35 + 0.35 * h1(cell, 256u), 0.45 * min(hi.x - lo.x, hi.y - lo.y));
                let in_corner = round_ - length(max(vec2f(round_) - edge, vec2f(0.0)));
                let wander = 0.15 * vn(uv * 0.83, 257u) + 0.075 * vn(uv * 2.3, 258u) * (1.0 - smoothstep(0.15, 0.4, fw)) + 0.03 * vn(uv * 8.1, 259u) * mid_fade;
                pd = min(in_corner, min(edge.x, edge.y)) - 0.10 + wander;
                aa = max(aa, 0.025 + 0.05 * h1(cell, 260u));
            }
            fresh = repairs * smoothstep(-aa, aa, pd);
            // raked and rolled by hand: open and pale in one place, fat with tar in another, dusty where it has sunk
            let lay = fbm_aa(uv * 1.6, 4u, 254u, 1.6, fw);
            age = mix(age, clamp(age * (0.08 + 0.46 * h1(cell, 215u)) + 0.12 * lay, 0.0, 1.0), fresh);
            // the tar along the cut wears off in stretches
            let kept = smoothstep(-0.50, 0.0, vn(uv * 0.8 + cell, 255u));
            seam = line_aa(pd, 0.05 * (0.55 + 0.6 * kept), fw) * mid_fade * kept * step(0.2, h1(cell, 195u)) * select(0.45, 1.0, town);
        }
    }

    // Fresh binder gives way to the bare stone's grey.
    let tint = clamp(base / 0.034, vec3f(0.65), vec3f(1.35));
    var b = mix(vec3f(0.0252, 0.0265, 0.0264), vec3f(0.094, 0.097, 0.0915), age) * tint;
    let stain = vn(wq * 0.21, 191u);
    b *= 1.0 + 0.08 * drift + 0.10 * stain;
    if (!town) {
        // where the tar has gone the stones lie bare and pale, in patches drawn out along the road
        let bare_stone = smoothstep(0.05, 0.5, vn(uv * vec2f(0.11, 0.42), 330u) + 0.45 * vn(uv * vec2f(0.6, 1.9), 331u)) * smoothstep(0.25, 0.7, use_wear);
        b *= 1.0 + 0.30 * bare_stone;
    }
    if (fw < 0.45) {
        // the paver's pull and the tyres draw everything out along the road
        if (open) {
            b *= 1.0 + 0.075 * fbm_aa(uv * 1.3, 3u, 206u, 1.3, fw);
        } else {
            b *= 1.0 + 0.045 * vn(uv * vec2f(0.05, 2.3), 206u) * (1.0 - smoothstep(0.1, 0.4, px.y))
                + 0.05 * vn(uv * vec2f(0.21, 9.0) + vec2f(0.0, 0.3 * drift), 204u) * (1.0 - smoothstep(0.03, 0.1, px.y));
        }
    }
    var rough = mix(0.74, 0.9, age) + 0.02 * stain;
    var h = -track * 0.003 - fresh * 0.0015;
    if (fw < 0.09) {
        // Clumps of coarse mix are still visible after the individual stones disappear.
        let mix_noise = fbm_aa(rot2(uv) * 7.3, 5u, 212u, 14.6, fw);
        b *= 1.0 + 0.15 * mix_noise;
        rough += 0.042 * mix_noise;
        // (barely a relief: a low lamp makes crumpled foil of lumps the size of a hand)
        h += 0.0002 * mix_noise;
    }
    // The stones of the mix. (By the piece's own uv, not the world's: the slopes are along u and v. Where two pieces of a
    // junction meet, stones the size of a pea do not show it.)
    var slope = vec2f(0.0);
    var ao = 1.0;
    let far = smoothstep(0.03, 0.12, fw);
    if (far < 1.0) {
        let t = ground_grain(S_ASPHALT, uv_in);
        // tar hides them on a new road, years of tyres and frost bring them out
        // (traffic fills the gaps between them with dust and rubber: from some metres off they are a fine grain, not gravel;
        // at one's feet each stone shows)
        let close = 1.0 - smoothstep(0.004, 0.011, sqrt(px.x * px.y));
        let bare = mix(0.55, 1.0, close) * (0.45 + 0.65 * age) * (1.0 - far) * mix(1.15, 0.6, track);
        b *= mix(vec3f(1.0), t.c, bare);
        rough += (t.rough - 0.85) * 0.7 * bare;
        // How far they stand out changes from hand to hand: rolled flat here, washed bare there. The same all over, a low lamp
        // makes hammered metal of them.
        let worn = clamp(0.5 + 0.55 * vn(uv * 2.7, 331u) + 0.45 * vn(uv * 9.1, 332u) * (1.0 - smoothstep(0.03, 0.08, fw)), 0.12, 1.0);
        slope = mix(0.4, 0.8, close) * worn * t.g * (0.55 + 0.45 * age) * mix(1.2, 0.4, track) * (1.0 - far);
        // the sand between the stones, finer than the picture of them holds: grains lighter and darker, some of them bright
        let fine = 1.0 - smoothstep(0.003, 0.008, sqrt(px.x * px.y));
        if (fine > 0.0) {
            let sand = vn(rot2(uv_in) * 190.0, 333u) + 0.6 * vn(uv_in * 410.0, 334u);
            b *= 1.0 + fine * (0.20 * sand + 0.35 * smoothstep(0.75, 1.2, sand));
            rough += 0.05 * fine * sand;
        }
        ao = mix(1.0, t.ao, bare);
        g_grain = (t.h - 0.55) * 0.004 * near;
    }

    // Wheels polish two paths a lane, oil drips between them, dirt washes to the kerb.
    let streak = vn(uv * vec2f(0.24, 2.1), 208u) * (1.0 - smoothstep(0.14, 0.55, fw));
    // (never quite gone along a lane, and black where cars wait or the traffic is slow)
    let slow_here = smoothstep(-0.35, 0.5, vn(vec2f(x * 0.037, floor(y / lane)), 272u));
    let drip = wear.z * max(smoothstep(-0.24, 0.72, streak + stain * 0.35), 0.5) * mix(0.75, 1.25, slow_here);
    let polish = track * (0.55 + 0.43 * age + 0.19 * streak);
    // (tyres blacken a new road; on an old one they rub the tar off the stones, and the lane shows as two pale paths with
    // the oil between them)
    b *= 1.0 + polish * mix(-0.25, 0.12, smoothstep(0.35, 0.7, age)) - 0.72 * drip;
    rough -= 0.15 * polish + 0.1 * drip;
    // (water stands in the wheel paths, with ragged edges, and drains off between them; long smooth strokes looked like
    // brushed metal)
    let pooled = track * smoothstep(-0.55, 0.25, vn(uv * vec2f(0.55, 1.7), 321u) + 0.4 * vn(uv * vec2f(2.3, 5.1), 322u) * mid_fade);
    g_sheen = clamp(0.62 + 0.08 * streak + 0.26 * stain + 0.42 * pooled, 0.40, 1.0);
    // where they stop, oil in round drips; on open ground here and there
    if (fw < 0.05) {
        let o = road_cells(uv * 1.7, 209u);
        let big = fract(o.y * 57.0);
        // (many small, few large, in groups where cars stopped, some fresh and some nearly gone)
        let r = o.x - 0.03 - 0.24 * big * big * big;
        let often = 0.95 - (0.16 + 0.16 * wear.z) * smoothstep(-0.1, 0.5, vn(uv * vec2f(0.13, 0.4), 323u));
        let drop = (1.0 - smoothstep(-0.07, 0.07, r + 0.07 * vn(uv * 9.0, 210u) + 0.04 * vn(uv * 31.0, 209u))) * step(often, o.y) * (1.0 - smoothstep(0.02, 0.05, fw));
        b *= 1.0 - (0.14 + 0.46 * fract(o.y * 131.0)) * drop;
        rough -= 0.12 * drop;
    }
    // Beyond the lanes cars stand: nobody rubs the dust off, and each leaves its drips
    let side_of = 0.5 * lane * lanes;
    var parked = 0.0;
    if (town && !open && half > side_of + 1.2) {
        parked = smoothstep(side_of - 0.1, side_of + 0.5, abs(uv_in.y));
        let spot = smoothstep(0.05, 0.6, vn(uv * vec2f(0.42, 0.9), 273u) + 0.3 * vn(uv * 3.1, 274u) * mid_fade);
        b *= mix(vec3f(1.0), vec3f(0.86, 0.84, 0.81), parked) * (1.0 - 0.42 * parked * spot);
        rough = mix(rough, 0.93, parked * (1.0 - spot));
    }
    let grime = max(gutter, 0.45 * parked * smoothstep(half - 1.7, half - 0.4, abs(uv_in.y) + 0.35 * stain)) * (0.68 + 0.23 * stain + 0.09 * streak);
    b *= mix(vec3f(1.0), vec3f(0.78, 0.68, 0.56), grime);
    rough = mix(rough, 0.96, grime);
    if (gutter * near > 0.0) {
        let grit = smoothstep(0.54, 0.92, vn(uv * 76.0, 210u));
        b = mix(b, vec3f(0.13, 0.105, 0.074), grit * gutter * near * 0.62);
    }

    var cut = 0.0;
    if (mid_fade > 0.0) {
        let old = select(smoothstep(0.18, 0.52, age), smoothstep(0.32, 0.72, age), town) * (1.0 - fresh);
        if (old > 0.0) {
            // Cold opens a crack across every dozen metres or so, seldom from kerb to kerb; the joint between two strips laid side by side opens
            // along the road; sooner or later both are sealed. In a junction they run by the world's lattice.
            let run = 12.0;
            let ic = floor(x / run);
            let r = hash2(i32(ic), select(0, i32(floor(y / 19.0)), open), 221u);
            // Each strip the paver laid cracks for itself: the line steps aside where one meets the next, and is missing in
            // many.
            let lw = select(lane, 9.0, open);
            let side = select(0.5 * lane * lanes, 0.0, open);
            let strip = floor((y + side) / lw);
            let own = hash2(i32(strip) + 31, i32(ic), 256u);
            let place = (ic + 0.2 + 0.6 * f32(r & 255u) / 255.0) * run + 2.6 * (f32(own & 255u) / 255.0 - 0.5);
            let come = (old * 1.25 - f32((r >> 8u) & 255u) / 255.0) * 1.6 + 1.5 * vn(vec2f(y * 0.23, ic), 222u) - select(0.7, 1.5, town) * step(0.5, f32((own >> 8u) & 255u) / 255.0);
            var c = vec2f(0.0);
            if (come > 0.0 && abs(x - place) < 1.3) {
                let t = y + ic * 37.0 + strip * 11.0;
                // (the crew with the tar kettle did some whole, some in part)
                let tar = f32((r >> 16u) & 255u) / 255.0 + 0.35 * vn(vec2f(t * 0.21, 7.5), 223u) < 0.62;
                c = crack_run(x - place - crack_wander(t, 223u, fw), t, min(come, 1.0), tar, 223u, fw);
            }
            let jl = round((y + side) / lw);
            let jy = y + side - jl * lw;
            let part = floor(x / 41.0);
            let q = hash2(i32(part), i32(jl), 225u);
            if (f32(q & 255u) / 255.0 < 0.75 * old) {
                let reach = clamp(1.4 * old + 1.1 * vn(vec2f(x * 0.09, jl), 226u) - 0.35, 0.0, 1.0);
                let t = x + jl * 53.0;
                if (reach > 0.0 && abs(jy + 0.22) < 1.1) { c = max(c, crack_run(jy + 0.22 + 0.5 * crack_wander(t, 227u, fw), t, reach, ((q >> 8u) & 255u) < 150u && !open, 227u, fw)); }
            }
            let crazing = max(track, select(0.0, 0.6, open)) * smoothstep(0.06, 0.70, stain + 0.4 * drift) * (1.0 - smoothstep(0.018, 0.055, fw));
            if (crazing > 0.0) {
                let warp = vec2f(vn(uv * 5.7, 217u), vn(uv * 5.9, 218u)) * 0.45 + vec2f(vn(uv * 23.0, 217u), vn(uv * 21.0, 218u)) * 0.12;
                let cell = road_cells(uv * 7.7 + warp, 224u);
                // the web grows from its middle: hairs that come and go at its edge, every crack open where it is worst
                let come = 0.5 + 0.55 * vn(uv * 2.9, 219u);
                let grown = smoothstep(come - 0.22, come + 0.22, crazing);
                c.x = max(c.x, line_aa(cell.z / 15.4, (0.005 + 0.004 * cell.y) * (0.35 + 0.65 * grown), fw) * grown);
                // damp and fine dirt come up through it
                b *= 1.0 - 0.10 * crazing;
            }
            c *= mid_fade;
            b *= 1.0 - 0.82 * c.x;
            h -= c.x * 0.0035;
            seam = max(seam, c.y);
            cut = c.x;
        }
        b = mix(b, vec3f(0.015, 0.0148, 0.0155), seam);
        // (dulled by tyres and dust: glossier, a lamp or a low sun turns the black band into the brightest line of the street)
        rough = mix(rough, 0.68, seam);
        h += seam * 0.0014;
    }

    *age_out = age;
    *cut_out = max(cut, seam);
    var o = mt(b, h, rough);
    o.g = slope * (1.0 - seam);
    o.ao = mix(ao, 1.0, seam);
    return o;
}

// A round iron cover (radius `size`) or a square one (`size` < 0, half its side) round `d`: x its iron, y the gap round it,
// z the raised pattern.
fn iron_cover(d: vec2f, size: f32, fw: f32) -> vec3f {
    let s = abs(size);
    let r = select(max(abs(d.x), abs(d.y)), length(d), size > 0.0);
    if (r > s + 0.05) { return vec3f(0.0); }
    let lid = line_aa(r, 2.0 * s, fw);
    let rim = line_aa(r - s + 0.012, 0.03, fw);
    var g = 0.0;
    if (fw < 0.02) {
        let q = d / 0.052;
        // studs in a lattice, inside a plain ring
        let stud = smoothstep(0.28, 0.38, abs(fract(q.x + q.y) - 0.5)) * smoothstep(0.28, 0.38, abs(fract(q.x - q.y) - 0.5));
        g = (1.0 - stud) * step(r, s - 0.06) * (1.0 - smoothstep(0.006, 0.02, fw));
        // (dirt fills the pattern in part)
        g *= 0.35 + 0.65 * smoothstep(-0.25, 0.3, vn(d * 5.0, 240u));
        g *= step(0.018, r) * (1.0 - step(length(vec2f(abs(d.x) - s * 0.62, d.y)), 0.02));
    }
    return vec3f(lid, rim, g);
}
fn lay_iron(m: ptr<function, Mt>, c: vec3f, d: vec2f, fade: f32, fw: f32) {
    let lid = c.x * fade;
    if (lid <= 0.0) { return; }
    let rust = 0.5 + 0.5 * vn(d * 9.0, 229u);
    // raised metal is kept bright by the tyres, the rest rusts and fills with dirt
    let iron = mix(mix(vec3f(0.034, 0.028, 0.023), vec3f(0.026, 0.025, 0.024), rust), vec3f(0.046, 0.042, 0.037), c.z);
    (*m).alb = mix((*m).alb, iron, lid);
    (*m).alb = mix((*m).alb, vec3f(0.012), c.y * fade);
    (*m).rough = mix((*m).rough, 0.86 - 0.12 * c.z, lid);
    (*m).h += lid * c.z * 0.0022 - c.y * fade * 0.003;
    (*m).f0 = mix((*m).f0, 0.06, lid * c.z);
}

// `kind`: bit 0 a yellow double centre line (the Americas), bit 1 a kerb at both edges.
fn asphalt(uv: vec2f, base: vec3f, px: vec2f, layer: u32, kind: u32, wq: vec2f) -> Mt {
    let x = uv.x;
    let y = uv.y;
    let fw = max(px.x, px.y);
    let lanes = f32(layer & 15u);
    let half = f32(layer >> 4u) * 0.125;
    let yellow = (kind & 1u) != 0u;
    let kerbed = (kind & 2u) != 0u && half > 1.5;
    var age = 0.0;
    var cut = 0.0;
    var m = road_mix(uv, base, px, lanes, half, -1.0, wq, &age, &cut);
    let near = 1.0 - smoothstep(0.003, 0.015, fw);
    let from_kerb = half - abs(y);

    // In the Americas the gutter is a strip of concrete cast with the kerb.
    let pan = select(0.0, line_aa(max(from_kerb, 0.0), 0.84, px.y), kerbed && yellow);
    if (pan > 0.0) {
        let part = floor(x / 3.0);
        let own = h1(vec2f(part, sign(y)), 306u);
        let n = fbm_aa(uv * 6.0, 4u, 307u, 6.0, fw);
        var c = mix(vec3f(0.215, 0.212, 0.202), vec3f(0.155, 0.152, 0.143), 0.6 * age + 0.4 * own) * (1.0 + 0.12 * n);
        // silt lies in the low line against the kerb
        c = mix(c, vec3f(0.085, 0.072, 0.056), 0.78 * smoothstep(0.36, 0.02, from_kerb + 0.07 * vn(uv * vec2f(0.6, 2.0), 308u)));
        let jd = (fract(x / 3.0 + 0.5) - 0.5) * 3.0;
        let j = max(line_aa(jd, 0.012, fw), line_aa(from_kerb - 0.42, 0.02, px.y));
        c *= 1.0 - 0.6 * j * (1.0 - smoothstep(0.08, 0.3, fw));
        m.alb = mix(m.alb, c, pan);
        m.rough = mix(m.rough, 0.85, pan);
        m.h = mix(m.h, n * 0.0008 - j * 0.002, pan);
        let t = ground_grain(S_PAVE, uv);
        m.alb *= mix(vec3f(1.0), t.c, pan * 0.9);
        m.g = mix(m.g, t.g * 0.8, pan);
        m.ao = mix(m.ao, t.ao, pan);
        cut = max(cut * (1.0 - pan), j * pan);
    }

    if (kerbed && from_kerb < 0.9 && px.y < 0.5) {
        // What the street sheds ends up here: silt in long tongues, leaves and paper swept into heaps, bare in between
        let swept = smoothstep(-0.55, 0.35, vn(vec2f(x * 0.19, 3.5 * sign(y)), 312u) + 0.3 * vn(vec2f(x * 0.9, 1.5 * sign(y)), 313u));
        let reach = 0.16 + 0.55 * swept + 0.16 * vn(uv * vec2f(1.3, 3.0), 314u);
        let lies = smoothstep(reach + 0.06 + px.y, reach - 0.12, from_kerb) * (0.35 + 0.65 * swept);
        let bits = fbm_aa(uv * vec2f(11.0, 17.0), 4u, 315u, 17.0, fw);
        let heap = smoothstep(-0.15, 0.55, bits + 0.45 * swept - 0.3);
        let silt = mix(vec3f(0.084, 0.076, 0.065), vec3f(0.047, 0.038, 0.029), heap) * (1.0 + 0.5 * bits);
        m.alb = mix(m.alb, silt, 0.84 * lies * smoothstep(-0.75, 0.1, bits + 0.5 * swept));
        m.rough = mix(m.rough, 0.95, lies);
        m.h += 0.004 * lies * heap;
        cut = max(cut, lies * 0.8);
    }

    // Covers of sewers (round, in the lanes), of valves (hand-sized), and gullies at the kerb.
    let lid_fade = 1.0 - smoothstep(0.14, 0.55, fw);
    if (lanes > 0.0 && half > 2.0 && lid_fade > 0.0) {
        let cell = vec2f(floor(x / 26.0), 9.0);
        if (h1(cell, 226u) > 0.08) {
            let lane = floor(h1(cell, 227u) * lanes);
            let d = uv - vec2f(cell.x * 26.0 + 4.0 + 18.0 * h1(cell, 228u), (lane + 0.5 - 0.5 * lanes) * lane_width(half, lanes) + 0.3);
            if (max(abs(d.x), abs(d.y)) < 0.9) {
                // set in a collar of newer mix
                let collar = 1.0 - smoothstep(0.58 - fw, 0.60 + fw, length(d) + 0.03 * vn(uv * 5.0, 309u));
                m.alb *= 1.0 - 0.38 * collar * lid_fade;
                lay_iron(&m, iron_cover(d, 0.33, fw), d, lid_fade, fw);
            }
        }
        let vc = vec2f(floor(x / 29.0), 11.0);
        if (h1(vc, 230u) > 0.4 && fw < 0.1) {
            let d = uv - vec2f((vc.x + 0.1 + 0.8 * h1(vc, 231u)) * 29.0, (h1(vc, 232u) - 0.5) * (half * 2.0 - 2.4));
            let r = select(0.09, -0.11, h1(vc, 233u) > 0.5);
            lay_iron(&m, iron_cover(d, r, fw), d, 1.0 - smoothstep(0.03, 0.1, fw), fw);
        }
        if (kerbed) {
            let gc = floor(x / 34.0);
            let d = vec2f(x - (gc + 0.3 + 0.4 * h1(vec2f(gc, sign(y)), 234u)) * 34.0, from_kerb - 0.24);
            if (abs(d.x) < 0.32 && abs(d.y) < 0.25) {
                let frame = max(abs(d.x) - 0.27, abs(d.y) - 0.20);
                let inside = 1.0 - smoothstep(-0.5 * fw, 0.5 * fw, frame);
                let slot = line_aa((fract(d.x / 0.054) - 0.5) * 0.054, 0.030, fw) * step(abs(d.y), 0.165) * step(abs(d.x), 0.243) * step(0.012, abs(d.y));
                m.alb = mix(m.alb, vec3f(0.055, 0.047, 0.040) * (1.0 + 0.4 * vn(uv * 22.0, 235u)), inside * lid_fade);
                m.alb = mix(m.alb, vec3f(0.003), slot * lid_fade);
                m.alb *= 1.0 - 0.6 * line_aa(frame, 0.018, fw) * lid_fade;
                m.rough = mix(m.rough, 0.6, inside);
                m.f0 = mix(m.f0, 0.2 * (1.0 - slot), inside * lid_fade);
                m.ao *= 1.0 - 0.7 * slot * lid_fade;
                m.h -= 0.006 * slot * lid_fade * near;
                cut = max(cut, inside);
            }
        }
    }

    if (lanes >= 2.0 && half > 2.4) {
        // (a kerb says where the road ends: only a road without one has a line along its edge)
        let edge = select(line_aa(abs(y) - (half - 0.35), 0.12, px.y), 0.0, kerbed);
        let lw = lane_width(half, lanes);
        // Only the closest divider can contribute. Average the dash cycle in the distance.
        let index = clamp(round(y / lw + 0.5 * lanes), 1.0, lanes - 1.0);
        let offset = y + (0.5 * lanes - index) * lw;
        let center = index == floor(lanes * 0.5);
        let dash = line_aa((fract((x - 1.5) / 12.0 + 0.5) - 0.5) * 12.0, 3.0, px.x);
        let cycle = mix(dash, 0.25, smoothstep(4.0, 12.0, px.x));
        var stripe = line_aa(offset, 0.12, px.y) * select(cycle, 1.0, center && lanes >= 4.0);
        var col = vec3f(0.62, 0.62, 0.59);
        if (yellow && center) {
            stripe = line_aa(offset - 0.1, 0.1, px.y) + line_aa(offset + 0.1, 0.1, px.y);
            // (turning cars and those that cut the corner scrub it, and leave their rubber on it)
            let scrub = smoothstep(-0.1, 0.45, vn(vec2f(x * 0.13, 5.5), 277u) + 0.4 * vn(uv * vec2f(0.9, 2.0), 278u));
            if (stripe > edge) { col = vec3f(0.52, 0.325, 0.05) * (1.0 - 0.38 * scrub); }
        }
        let mark = max(edge, stripe) * (1.0 - smoothstep(0.65, 2.4, px.y));
        if (mark > 0.0) {
            // (some stretches were painted last year, others are nearly gone, most where tyres cross them)
            let gone = smoothstep(-0.25, 0.55, vn(vec2f(x * 0.055, index), 275u) + 0.35 * vn(vec2f(x * 0.31, index), 276u));
            let worn = max(age, 0.35) + 0.55 * gone;
            col *= 1.0 - 0.22 * gone;
            let coverage = mark * paint_coverage(uv, fw, worn) * (1.0 - 0.9 * cut);
            // (tyres and dirt grey it)
            col *= 0.86 + 0.14 * vn(uv * vec2f(0.7, 3.0), 236u);
            m.alb = mix(m.alb, col, coverage);
            m.rough = mix(m.rough, 0.59, coverage);
            m.h += 0.0008 * coverage;
            m.g *= 1.0 - 0.35 * coverage;
        }
    }
    street_litter(&m, uv, select(0.012, 0.012 + 0.85 * smoothstep(0.8, 0.05, from_kerb), kerbed) * max(0.45 + 0.9 * vn(wq * 0.17, 310u), 0.0), fw);
    m.rough = clamp(m.rough, 0.3, 0.98);
    return m;
}

// Concrete laid in slabs, a lane wide and 5 m long, with sawn joints; the wheels polish it, joints spall and slabs crack
// and get replaced as it ages.
fn road_slabs(uv: vec2f, px: vec2f, lw: f32, half: f32, lanes: f32, wear: f32) -> Mt {
    let fw = max(px.x, px.y);
    let q = vec2f(uv.x / 5.0, (uv.y + half) / lw);
    let cell = floor(q);
    let f = fract(q) * vec2f(5.0, lw);
    let r = h1(cell, 281u);
    let fresh = h1(cell, 282u) < wear * 0.16;
    let age = select(wear, 0.1, fresh);
    let n = fbm_aa(uv * 0.9, 4u, 283u, 0.9, fw);
    var b = mix(vec3f(0.36, 0.355, 0.335), vec3f(0.235, 0.225, 0.2), age) * (0.95 + 0.1 * (r - 0.5)) * (1.0 + 0.09 * n);
    var h = 0.0;
    // tined across for grip
    let tine = 1.0 - smoothstep(0.003, 0.009, px.x);
    if (tine > 0.0) {
        let g = smoothstep(0.55, 0.9, abs(fract(uv.x / 0.022) * 2.0 - 1.0));
        h -= g * 0.0012 * tine;
        b *= 1.0 - 0.08 * g * tine;
    }
    let grain = fbm_aa(uv * 24.0, 3u, 284u, 24.0, fw);
    b *= 1.0 + 0.1 * grain;
    let track = road_wear(uv.y, half, lanes, px.y, half * 2.0 / lanes);
    b *= 1.0 - 0.13 * track.x * (0.4 + wear) - 0.2 * track.z * wear;
    // joints: sealed with tar, spalled where old
    let d = min(min(f.x, 5.0 - f.x), min(f.y, lw - f.y));
    let spall = wear * 0.05 * max(vn(uv * 3.1, 285u), 0.0);
    let j = line_aa(d, 0.024 + 0.03 * wear + spall, fw);
    b = mix(b, vec3f(0.045, 0.042, 0.04), j * 0.85);
    h -= j * 0.003;
    if (!fresh && h1(cell, 286u) < wear * 0.7 && fw < 0.2) {
        let bend = 0.3 * vn(uv * 0.9, 287u) + 0.05 * vn(uv * 6.0, 288u);
        let along = h1(cell, 289u) < 0.4;
        let c = select(f.x - 1.2 - 2.6 * r + bend, f.y - lw * (0.3 + 0.4 * r) + bend, along);
        let crack = line_aa(c, 0.012 + 0.012 * wear, fw) * (1.0 - smoothstep(0.08, 0.2, fw));
        b *= 1.0 - 0.75 * crack;
        h -= crack * 0.003;
    }
    return mt(b, h, 0.82 - 0.08 * track.x);
}

// Highways (src/architect/highways/draw.rs). info: r = distance to the edge of the paving / 16 m, g = how worn it is
// (0 new, 1 breaking up), b = 1 where lanes are painted; `lines` = 1 where the edge is. See kit.rs M_HIGHWAY for the layer.
fn highway(uv: vec2f, info: vec3f, lines: f32, px: vec2f, layer: u32, wq: vec2f) -> Mt {
    let y = uv.y;
    let fw = max(px.x, px.y);
    let lanes = f32(layer & 15u);
    let lw = 2.7 + 0.15 * f32((layer >> 4u) & 7u);
    let rim = info.r * 16.0;
    let half = select(lanes * lw * 0.5, abs(y) + rim, lanes < 0.5);
    // The planner gives a road one age from end to end; the ground under it, frost and the money for repairs change on the
    // way. Only a road just opened (0) is new all along.
    let stretch = smoothstep(-0.35, 0.5, vn(vec2f(uv.x * 0.0061, 2.5), 316u) + 0.4 * vn(vec2f(uv.x * 0.027, 4.5), 317u));
    // (a motorway is laid anew every dozen years, a country road when it falls apart)
    let kept = smoothstep(2.5, 4.5, lanes);
    let wear = info.g + (1.0 - info.g) * smoothstep(0.0, 0.04, info.g) * mix(0.32 + 0.34 * stretch, 0.14 + 0.30 * stretch, kept);
    let bad = smoothstep(0.45, 1.0, wear);
    var age = wear;
    var cut = 0.0;
    var m = mt(vec3f(0.0), 0.0, 0.8);
    if ((layer & 128u) != 0u) {
        m = road_slabs(uv, px, max(lw, 2.7), half, max(lanes, 1.0), wear);
    } else {
        // (the two carriageways of a divided road are each other's mirror image: their wear must not be)
        let other = select(0.0, 517.0, g_dux.x * g_duy.y < g_dux.y * g_duy.x);
        m = road_mix(uv + vec2f(other, 0.0), vec3f(0.034), px, max(lanes, select(0.0, 2.0, lanes < 0.5)), half, wear, wq, &age, &cut);
    }
    // the hard shoulder is rolled apart from the lanes and hardly driven on
    if (lanes > 0.5) {
        let off = smoothstep(half + 0.12, half + 0.2, abs(y));
        m.alb *= mix(1.0, 1.1 + 0.05 * vn(uv * 0.21, 290u), off);
        m.alb *= 1.0 - 0.5 * line_aa(abs(y) - half - 0.16, 0.03, px.y) * wear;
    }
    // paint
    if (lanes > 0.5) {
        let edge = line_aa(abs(y) - (half - 0.08), 0.15, px.y) * smoothstep(0.45, 0.55, lines);
        let style = (layer >> 9u) & 3u;
        let yellow = (layer & 256u) != 0u;
        let index = clamp(round((y + half) / lw), 1.0, max(lanes - 1.0, 1.0));
        let offset = y + half - index * lw;
        let center = style != 3u && index == floor(lanes * 0.5);
        let dash = line_aa((fract(uv.x / 12.0 + 0.5) - 0.5) * 12.0, 4.0, px.x);
        let cycle = mix(dash, 0.333, smoothstep(4.0, 12.0, px.x));
        let twin = line_aa(offset - 0.11, 0.11, px.y) + line_aa(offset + 0.11, 0.11, px.y);
        let one = line_aa(offset, 0.13, px.y) * cycle;
        var stripe = select(0.0, select(one, twin, center && (style == 2u || lanes >= 4.0)), lanes >= 2.0 && style != 0u);
        stripe *= smoothstep(0.45, 0.55, info.b);
        let gold = yellow && ((center && stripe > edge) || (style == 3u && y < 0.0 && edge > stripe));
        let mark = max(edge, stripe) * (1.0 - smoothstep(0.9, 3.0, px.y));
        if (mark > 0.0) {
            // (tyres cut the inside of a bend and grind some stretches away; dust greys the rest)
            let gone = smoothstep(-0.15, 0.55, vn(vec2f(uv.x * 0.047, 6.5 + index), 275u) + 0.4 * vn(vec2f(uv.x * 0.29, 8.5 + index), 276u));
            let coverage = mark * paint_coverage(uv, fw, clamp(age * 1.1 + 1.0 * gone * wear, 0.0, 1.0)) * (1.0 - 0.9 * cut) * (1.0 - bad * (0.45 + 0.4 * vn(uv * vec2f(0.4, 1.7), 291u))) * (1.0 - 0.55 * gone * smoothstep(0.25, 0.7, wear));
            m.alb = mix(m.alb, select(vec3f(0.62, 0.62, 0.59), vec3f(0.56, 0.35, 0.05), gold) * (1.0 - (0.18 + 0.30 * gone) * wear), coverage);
            m.rough = mix(m.rough, 0.59, coverage);
            m.h += 0.00055 * coverage;
        }
    }
    // breaking up: potholes down to the stone under the paving, weeds in what the wheels leave alone
    let see = 1.0 - smoothstep(0.25, 1.1, fw);
    if (bad > 0.0 && see > 0.0) {
        let q = uv / vec2f(3.4, 2.1) + vec2f(0.0, 0.37);
        let cell = floor(q);
        if (h1(cell, 292u) < bad * 0.42) {
            let c = (vec2f(h1(cell, 293u), h1(cell, 294u)) * 0.5 + 0.25) * vec2f(3.4, 2.1);
            let size = 0.16 + 0.42 * h1(cell, 295u) * bad;
            let d = length((fract(q) * vec2f(3.4, 2.1) - c) * vec2f(0.75, 1.1)) + 0.13 * vn(uv * 3.3, 296u) + 0.035 * vn(uv * 13.0, 297u);
            let hole = 1.0 - smoothstep(size - 0.03 - fw * 0.5, size + 0.02 + fw * 0.5, d);
            let grit = fbm_aa(uv * 16.0, 3u, 298u, 16.0, fw);
            m.alb = mix(m.alb, vec3f(0.15, 0.125, 0.095) * (0.85 + 0.4 * grit), hole * see);
            m.rough = mix(m.rough, 0.95, hole);
            m.h -= hole * (0.035 - 0.006 * grit);
            m.ao *= 1.0 - 0.35 * hole * smoothstep(size * 0.4, size, d);
        }
        let quiet = 1.0 - road_wear(y, half, max(lanes, 2.0), 0.0, half * 2.0 / max(lanes, 2.0)).x;
        let weed = smoothstep(0.5, 0.75, vn(uv * vec2f(1.1, 1.6), 299u) + 0.35 * vn(uv * 7.0, 300u) + 0.25 * bad - 0.12) * smoothstep(0.6, 1.0, wear) * quiet;
        m.alb = mix(m.alb, vec3f(0.075, 0.1, 0.035) * (0.8 + 0.4 * vn(uv * 21.0, 301u)), weed * see * 0.8);
        m.rough = mix(m.rough, 0.92, weed);
    }
    // Wind and wheels carry soil and grit onto the edge, in tongues that reach the line and past it in places
    if (rim < 2.2) {
        let blown = smoothstep(-0.3, 0.5, vn(vec2f(uv.x * 0.071, sign(y) * 3.5), 318u) + 0.45 * vn(vec2f(uv.x * 0.41, sign(y) * 5.5), 319u));
        let grains = fbm_aa(uv * vec2f(3.0, 7.0), 4u, 320u, 7.0, fw);
        let dust = smoothstep(0.35 + 1.5 * blown, 0.0, rim + 0.35 * grains) * (0.25 + 0.75 * blown) * smoothstep(0.0, 0.25, wear);
        m.alb = mix(m.alb, vec3f(0.150, 0.128, 0.098) * (1.0 + 0.35 * grains), 0.72 * dust);
        m.rough = mix(m.rough, 0.95, dust);
        // gravel from the shoulder, thrown up by the wheels that ran off
        for (var k = 0u; k < 2u; k++) {
            let many = select(17.0, 43.0, k == 1u);
            let st = loose_stones(rot2(uv) * 0.5 + vec2f(f32(k) * 5.3), many, 0.7 * dust * smoothstep(1.3, 0.1, rim), 324u + k, fw);
            if (st.x > 0.0) {
                m.alb = mix(m.alb, vec3f(0.165, 0.15, 0.128) * (0.55 + 0.95 * st.y), st.x);
                m.rough = mix(m.rough, 0.85, st.x);
                m.h += st.z * 0.3 / many;
                m.g *= 1.0 - st.x;
            }
        }
    }
    // the edge crumbles into the verge, more on old roads
    let ragged = rim + 0.20 * vn(uv * 0.9, 302u) + 0.11 * vn(uv * 4.3, 303u) * see + 0.05 * vn(uv * 17.0, 326u) * (1.0 - smoothstep(0.03, 0.1, fw));
    let lost = 1.0 - smoothstep(0.0, 0.03 + fw, ragged - 0.02 - 0.5 * bad - 0.34 * wear);
    // (the broken edge casts a line of shade on what lies below it)
    m.alb *= 1.0 - 0.45 * (1.0 - smoothstep(0.0, 0.07 + fw, ragged - 0.05 - 0.5 * bad - 0.34 * wear)) * see;
    if (lost > 0.0) {
        let grit = fbm_aa(uv * 13.0, 4u, 305u, 13.0, fw);
        var bed = vec3f(0.150, 0.128, 0.098) * (0.9 + 0.35 * grit);
        // grass roots in it, in tufts and not as a green breath
        let tuft = smoothstep(0.12, 0.32, vn(uv * 0.8, 304u) + 0.45 * vn(uv * 4.7, 327u) + 0.30 * grit - 0.05);
        if (tuft > 0.0) { bed = mix(bed, lawn_mat(uv, vec3f(0.080, 0.092, 0.042), fw, wq).alb, tuft); }
        m.alb = mix(m.alb, bed, lost);
    }
    m.rough = mix(m.rough, 0.95, lost);
    m.h -= 0.02 * lost * see;
    return m;
}

// fields: u along the rows, v across them (metres). layer = crop. info.r = nearness to the field edge
// (1 on the boundary, fading over the first grid cell), info.g = the field's own random number.
fn crop(uv_in: vec2f, fw: f32, layer: u32, info: vec3f) -> Mt {
    let seed = info.g;
    // (whole rows of every crop, so that the plants grass.wgsl grows stand in them: crop_ground in planet.wgsl)
    let uv = uv_in + vec2f(floor(seed * 5.99), floor(fract(seed * 17.3) * 6.0)) * 2244.0;
    if (layer == 8u) { return garden_soil(uv, fw, info); }
    var o = crop_rows(uv, fw, layer);
    // each field its own tone, and broad patches (soil, moisture, lodging) that read from far away
    let ft = seed - 0.5;
    o.alb *= vec3f(1.0 + ft * 0.3, 1.0 + ft * 0.16, 1.0 - ft * 0.12);
    let big = fbm_aa(uv * 0.025, 3u, 267u, 0.025, fw);
    o.alb *= 0.9 + 0.2 * big;
    // sprayer passes every 24 m: faint bands that survive distance
    let spray = abs(fract(uv.y / 24.0) * 2.0 - 1.0);
    o.alb *= 0.96 + 0.07 * smoothstep(0.75, 1.0, spray);
    // the headland round the edge: trampled grass and bare soil where the machines turn
    if (layer != 5u) {
        let hn = vn(uv * 0.45, 268u) * 0.5 + 0.5;
        let hl = smoothstep(0.22, 0.80, info.r + (hn - 0.5) * 0.55);
        // (grown over from the margin, grass.wgsl; the bare places are few)
        let head = mix(vec3f(0.098, 0.096, 0.044), vec3f(0.118, 0.096, 0.058), smoothstep(0.45, 0.90, hn));
        o.alb = mix(o.alb, head, hl);
        o.h *= 1.0 - hl;
    }
    return o;
}

// A kitchen garden's bed (gardens.rs): earth dug by hand, dark and full of dung, clods and a little of last year's leaf in it,
// weeds and the grass of the paths round its edge.
fn garden_soil(uv: vec2f, fw: f32, info: vec3f) -> Mt {
    let n = fbm_aa(uv * 0.7 + info.g * 91.0, 3u, 346u, 0.7, fw);
    let clod = surf_at(S_FIELD, 1.3, uv + vec2f(0.4, 0.9), false);
    var o = field_soil(uv, vec3f(0.052, 0.040, 0.029) * (0.85 + 0.3 * info.g + 0.35 * n), fw);
    o.alb *= mix(vec3f(1.0), clod.c, 0.6);
    // (drawn up along the rows with a hoe)
    let near = 1.0 - smoothstep(0.08, 0.3, fw);
    o.h += (clod.h * 0.03 + 0.012 * vn(uv * vec2f(1.1, 5.0), 347u)) * near;
    o.g += clod.g * 0.6;
    o.ao *= clod.ao;
    let green = 0.8 * smoothstep(0.35, 0.8, info.r + 0.35 * vn(uv * 2.3, 350u) + 0.3 * vn(uv * 9.0, 351u) * near);
    let weed = lawn_mat(uv, vec3f(0.080, 0.092, 0.042), fw, uv);
    return mt_over(o, weed, green);
}

// The soil of a field: the scan at two sizes, so that no tile shows, in the tone the place asks for.
fn field_soil(uv: vec2f, tone: vec3f, fw: f32) -> Mt {
    let t = surf(S_FIELD, uv);
    let u = surf_at(S_FIELD, 7.3, vec2f(uv.y, -uv.x) + 3.1, false);
    var o = mt(tone * t.c * mix(vec3f(1.0), u.c, 0.6), 0.0, 0.95);
    o.h = t.h * 0.02;
    o.g = t.g + u.g * 0.3;
    o.ao = t.ao;
    return o;
}

// `a` with `b` laid over it, `k` of the way
fn mt_over(a: Mt, b: Mt, k: f32) -> Mt {
    var o = a;
    o.alb = mix(a.alb, b.alb, k);
    o.h = mix(a.h, b.h, k);
    o.g = mix(a.g, b.g, k);
    o.rough = mix(a.rough, b.rough, k);
    o.ao = mix(a.ao, b.ao, k);
    o.f0 = mix(a.f0, b.f0, k);
    return o;
}

// leaves of a crop seen from above: the turf scan in the crop's own green
fn field_leaf(uv: vec2f, size: f32, tone: vec3f) -> Mt {
    let t = surf_at(S_TURF, size, uv, false);
    var o = mt(tone * mix(vec3f(1.0), t.c, 1.2), t.h * 0.03, 0.85);
    o.g = t.g;
    o.ao = t.ao;
    return o;
}

// Loose straw on the ground, stalk by stalk, lying across each other every way: x how far a stalk covers the place, y its
// tone, z how far the place is in the shade of one; `much` how much of it lies there, 0 to 1. A stalk thinner than a pixel (fw) covers it in part.
fn loose_straw(uv: vec2f, fw: f32, much: f32) -> vec3f {
    var o = vec3f(0.0);
    for (var i = 0u; i < 6u; i++) {
        // (each layer its own way round and its own size, from broken bits to whole stalks)
        let a = 0.35 + f32(i) * 2.0944 + select(0.0, 0.62, i > 2u);
        let size = 1.25 - 0.15 * f32(i);
        var q = (vec2f(dot(uv, vec2f(cos(a), sin(a))), dot(uv, vec2f(-sin(a), cos(a)))) + f32(i) * vec2f(1.37, 2.11)) / size;
        // (one stalk a cell, 21 by 4 cm, at most; no two rows of cells start alike, or bare bands run through it all)
        q.x += 0.21 * h1(vec2f(floor(q.y / 0.04), 0.0), 331u + i);
        let c = floor(q / vec2f(0.21, 0.04));
        let r = h1(c, 301u + i);
        if (r > 0.08 + 0.90 * much) { continue; }
        let r2 = h1(c, 311u + i);
        let r3 = h1(c, 321u + i);
        let e = q - (c + 0.5) * vec2f(0.21, 0.04);
        let along = e.x - (r2 - 0.5) * 0.05;
        let bow = 0.9 * (r3 - 0.5) * along * along;
        let off = e.y - (r3 - 0.5) * 0.014 - along * (fract(r * 91.0) - 0.5) * 0.24 - bow;
        let half = 0.0009 + 0.0013 * fract(r * 53.0);
        let on = (1.0 - smoothstep(half, half + fw / size + 0.0004, abs(off))) * step(abs(along), 0.035 + 0.045 * r2) * min(1.0, 3.0 * half * size / max(fw, 1e-4));
        o.z = max(o.z, (1.0 - smoothstep(0.0, 0.007, abs(off - 0.003))) * step(abs(along), 0.035 + 0.045 * r2));
        if (on > o.x * 0.5) { o = vec3f(max(on, o.x), (0.55 + 0.75 * fract(r * 37.0)) * (1.0 - 0.35 * min(off * off / (half * half), 1.0)), o.z); }
    }
    return o;
}

fn crop_rows(uv: vec2f, fw: f32, layer: u32) -> Mt {
    let n = fbm_aa(uv * 0.08, 4u, 261u, 0.08, fw);
    let n2 = fbm_aa(uv * 0.9, 3u, 262u, 0.9, fw);
    // (rows are never ruled: the drill wanders a hand or so over a few metres)
    let wob = 0.05 * vn(uv * vec2f(0.21, 0.6), 269u) + 0.02 * vn(uv * vec2f(0.9, 2.0), 270u);
    let y = uv.y + wob;
    let soil_c = vec3f(0.115, 0.082, 0.056) * (0.85 + 0.25 * n) * (0.9 + 0.2 * n2);
    let detail = 1.0 - smoothstep(0.08, 0.3, fw);
    let ground = field_soil(uv, soil_c, fw);
    // (the plants themselves stand in the rows, grass.wgsl; the painted ones take over where those thin out)
    let paint = smoothstep(0.03, 0.14, fw);
    switch layer {
        case 0u, 7u: {
            // ripe cereal (0) or stubble with windrows of straw (7): stalks along the rows, tramlines every 12 m
            let st = surf_at(S_THATCH, 1.1, vec2f(uv.y, uv.x), false);
            let st2 = surf_at(S_THATCH, 4.7, vec2f(uv.y + 0.6 * n2, uv.x), false);
            var b = vec3f(0.225, 0.176, 0.100) * (0.82 + 0.36 * n + 0.16 * n2);
            var cover = 0.92;
            var lies = 0.0;
            if (layer == 7u) {
                b = vec3f(0.25, 0.205, 0.12) * (0.85 + 0.25 * n);
                let row = smoothstep(0.55, 0.9, abs(fract(y / 6.0) * 2.0 - 1.0) + 0.15 * n2);
                // stubble in drill rows 17 cm apart (where grass.wgsl stands its stalks) with soil between, under the windrows
                // a thick mat
                let r = smoothstep(0.35, 0.75, abs(fract(uv.y / 0.17) * 2.0 - 1.0) + 0.35 * (st.h - 0.5) + 0.2 * n2);
                cover = mix(mix(0.62, 0.35 + 0.55 * r, detail), 0.96, row);
                b = mix(b, vec3f(0.29, 0.225, 0.11), row * 0.6);
                // loose straw: thick in the windrows, elsewhere what the rake left, in wisps caught along the rows
                let wisp = smoothstep(-0.10, 0.55, vn(uv * vec2f(0.55, 1.3), 341u) + 0.5 * n2);
                lies = max(row, wisp * (0.22 + 0.36 * r));
            }
            var o = mt(b * mix(vec3f(1.0), st.c, 1.1) * mix(vec3f(1.0), st2.c, 0.6), st.h * 0.03 * detail, 0.92);
            o.g = vec2f(st.g.y, st.g.x) + vec2f(st2.g.y, st2.g.x) * 0.4;
            o.ao = st.ao;
            let tl = fract(y / 12.0) * 12.0;
            let tram = 1.0 - smoothstep(0.12, 0.3, min(abs(tl - 5.0), abs(tl - 6.9)) + 0.06 * n2);
            // (between the stalks: earth with chaff and broken straw on it)
            var mat = smoothstep(0.35, 0.8, st.h + 0.25 * n2) * select(0.45, 0.75, layer == 7u);
            let close = 1.0 - smoothstep(0.012, 0.075, fw);
            if (layer == 7u && close > 0.0) {
                // (close by the scan of a thatch is a crust of chips: there the straw is stalks, on earth with a little chaff)
                mat = mix(mat, 0.10 + 0.55 * lies + 0.10 * n2, close);
                o.h *= 1.0 - close;
                o.g *= 1.0 - 0.7 * close;
                // (fw is a pixel's long side on the ground; its mean one is what a stalk lying any way has to cover)
                let ls = loose_straw(uv + 0.01 * n2, min(fw, sqrt(fw * 0.004)), lies * (1.0 - 0.8 * tram));
                var base = mt_over(ground, o, mix(mat, cover, paint) * (1.0 - 0.8 * tram));
                base.ao *= 1.0 - 0.35 * ls.z * close;
                var stalk = mt(vec3f(0.300, 0.240, 0.140) * ls.y, base.h, 0.7);
                stalk.g = base.g * 0.3;
                return mt_over(base, stalk, ls.x * close);
            }
            return mt_over(ground, o, mix(mat, cover, paint) * (1.0 - 0.8 * tram));
        }
        case 1u: {
            // young cereal: green rows over soil
            let lf = field_leaf(uv, 0.9, vec3f(0.062, 0.098, 0.03) * (0.85 + 0.3 * n2));
            let r = abs(fract(y / 0.17) * 2.0 - 1.0);
            let cover = mix(0.45, 0.85, smoothstep(-0.4, 0.5, n));
            let k = smoothstep(1.0 - cover - 0.1, 1.0 - cover + 0.35, 1.0 - r + 0.7 * (lf.h / 0.03 - 0.5)) * detail + cover * (1.0 - detail);
            return mt_over(ground, lf, k * paint);
        }
        case 2u: {
            // vegetables: clumps in rows 0.75 m apart
            let cell = vec2f(floor(uv.x / 0.4), floor(y / 0.75));
            let ry = fract(y / 0.75) - 0.5 + 0.10 * (h1(cell, 273u) - 0.5);
            let rx = fract(uv.x / 0.4) - 0.5 + 0.25 * (h1(cell, 274u) - 0.5);
            let g = mix(vec3f(0.045, 0.085, 0.032), vec3f(0.085, 0.12, 0.05), h1(cell, 264u));
            let lf = field_leaf(uv, 0.7, g);
            let big = 0.8 + 0.4 * h1(cell, 275u);
            let clump = 1.0 - smoothstep(0.16 * big, 0.31 * big, length(vec2f(rx * 0.4 / 0.75, ry)) + 0.06 * n2 - 0.10 * (lf.h / 0.03 - 0.5));
            var o = mt_over(ground, lf, mix(0.3, clump, detail) * paint);
            o.h += 0.10 * clump * detail * paint;
            o.ao *= mix(1.0, mix(0.75, 1.0, clump), paint);
            return o;
        }
        case 3u: {
            // ploughed: furrows, the slices broken into clods
            let f = abs(fract(y / 0.34) * 2.0 - 1.0);
            let clod = surf_at(S_FIELD, 0.95, uv + vec2f(0.4, 0.9), false);
            var o = ground;
            o.alb = o.alb * mix(vec3f(1.0), clod.c, 0.7) * (0.80 + 0.28 * f);
            o.h = (smoothstep(0.1, 0.9, f + 0.4 * (clod.h - 0.5)) * 0.07 + clod.h * 0.03) * detail;
            o.g += clod.g;
            o.ao = ground.ao * clod.ao * mix(0.7, 1.0, f);
            return o;
        }
        case 5u: {
            // paddy: still water with rows of rice
            let r = abs(fract(y / 0.3) * 2.0 - 1.0);
            let plant = smoothstep(0.6, 0.9, r + 0.1 * n2) * smoothstep(-0.2, 0.4, n + 0.2) * paint;
            let lf = field_leaf(uv, 0.6, vec3f(0.08, 0.13, 0.04));
            var o = mt(mix(vec3f(0.03, 0.04, 0.035), lf.alb, plant), plant * 0.04, mix(0.08, 0.8, plant));
            o.g = lf.g * plant;
            o.f0 = mix(0.06, 0.04, plant);
            return o;
        }
        case 6u: {
            // vineyard / orchard rows: dark green rows 2.2 m apart, grassy alleys
            let r = abs(fract(y / 2.2) * 2.0 - 1.0);
            let lf = field_leaf(uv, 1.6, vec3f(0.04, 0.065, 0.024));
            let row = smoothstep(0.55, 0.8, r + 0.1 * n2 + 0.2 * (lf.h / 0.03 - 0.5));
            let alley = mt_over(ground, field_leaf(uv + 3.3, 1.4, vec3f(0.085, 0.098, 0.045)), smoothstep(-0.3, 0.4, n2 + 0.3));
            var o = mt_over(alley, lf, row);
            o.h += row * 0.4 * detail;
            o.ao *= mix(0.75, 1.0, row);
            return o;
        }
        default: {
            // pasture
            return field_leaf(uv, 1.4, mix(vec3f(0.06, 0.085, 0.032), vec3f(0.10, 0.108, 0.045), smoothstep(-0.5, 0.6, n)) * (0.9 + 0.2 * n2));
        }
    }
}

// A clipped hedge: small leaves lying over each other in every direction, dark between them, the outer growth paler.
// Layer 1: one leaf standing out of it (kit.rs Kb::hedge; uv.x is its tone, uv.y runs from stalk to tip).
// (the kit's colour is the hedge's as a whole, hollows and all; a leaf in the light is as pale as a tree's)
const HEDGE_LEAF: f32 = 1.35;
fn hedge(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    if (layer == 1u) {
        var one = mt(base * HEDGE_LEAF * vec3f(1.15, 1.12, 0.9) * (0.65 + 0.7 * uv.x) * (0.8 + 0.3 * uv.y), 0.0, 0.55);
        one.ao = 0.9;
        return one;
    }
    let big = fbm_aa(uv * 0.8, 3u, 272u, 0.8, fw);
    let mid = fbm_aa(uv * 5.0, 3u, 271u, 5.0, fw);
    // how it looks from further off: clumps, their hollows in shade
    let clump = smoothstep(-0.45, 0.45, mid);
    var tone = 0.72 + 0.32 * clump;
    var ao = 0.72 + 0.28 * clump;
    var h = mid * 0.03 + big * 0.05;
    // the sprigs it is grown of, a hand across: each its own way round and its own green, dark hollows between them. They are
    // what one sees of a hedge from across a street
    let sprig = 1.0 - smoothstep(0.022, 0.060, fw);
    if (sprig > 0.0) {
        let p = (uv + 0.02 * vec2f(vn(uv * 19.0, 281u), vn(uv * 19.0 + 7.3, 281u))) / 0.085;
        let c0 = floor(p);
        var d1 = 9.0;
        var d2 = 9.0;
        var id = 0.0;
        for (var k = 0; k < 9; k++) {
            let c = c0 + vec2f(f32(k % 3) - 1.0, f32(k / 3) - 1.0);
            let q = p - c - 0.5 - (vec2f(h1(c, 282u), h1(c, 283u)) - 0.5) * 0.9;
            let d = dot(q, q);
            if (d < d1) { d2 = d1; d1 = d; id = h1(c, 284u); } else if (d < d2) { d2 = d; }
        }
        let gap = smoothstep(0.0, 0.30, sqrt(d2) - sqrt(d1));
        tone *= mix(1.0, (0.42 + 0.66 * gap) * (0.72 + 0.62 * id), sprig);
        ao *= mix(1.0, 0.45 + 0.55 * gap, sprig);
        h += sprig * 0.022 * (1.0 - min(d1, 1.0)) * (0.5 + id);
    }
    // (from further off, where the sprigs run together: boughs that stand out into the light, gaps one looks into, and here
    // and there a piece that is browner or paler. Without them it is a green tube.)
    let off = 1.0 - sprig;
    if (off > 0.0) {
        let bough = fbm_aa(uv * 2.6, 2u, 285u, 2.6, fw * 0.5);
        tone *= 1.0 + off * (0.85 * bough + 0.45 * big);
        ao *= 1.0 - off * 0.45 * smoothstep(0.05, -0.45, bough);
    }
    // (the single leaves, too small to tell apart, are still a grain)
    let grain = fbm_aa(uv * 23.0, 2u, 276u, 23.0, fw);
    tone *= 1.0 + 0.9 * grain + 0.7 * fbm_aa(uv * 11.0, 1u, 278u, 11.0, fw);
    ao *= 1.0 - 0.5 * clamp(-grain * 2.0, 0.0, 1.0);
    h += grain * 0.008;
    let near = 1.0 - smoothstep(0.009, 0.024, fw);
    if (near > 0.0) {
        let p = uv / 0.030;
        let c0 = floor(p);
        var top = -1.0;
        // (between them the next layer of leaves, in the shade of these)
        var lt = 0.16 + 0.26 * smoothstep(0.35, 0.65, vn(uv * vec2f(47.0, 61.0), 277u) * 0.5 + 0.5);
        var lh = -0.012;
        for (var k = 0; k < 9; k++) {
            let c = c0 + vec2f(f32(k % 3) - 1.0, f32(k / 3) - 1.0);
            let r1 = h1(c, 273u);
            let r2 = h1(c, 274u);
            let r3 = h1(c, 275u);
            let a = r3 * 6.2831853;
            var q = p - c - 0.5 - (vec2f(r1, r2) - 0.5) * 0.8;
            q = vec2f(q.x * cos(a) + q.y * sin(a), q.y * cos(a) - q.x * sin(a));
            // an oval leaf 4 cm long with a point, folded along its rib
            let w = 0.40 * (1.0 - q.x * q.x / 0.62) * (1.0 - 0.25 * q.x);
            let order = fract(r1 * 7.0 + r2 * 3.0);
            if (abs(q.y) < w && order > top) {
                top = order;
                let rim = 1.0 - abs(q.y) / max(w, 0.01);
                lt = (0.55 + 0.75 * order) * (0.82 + 0.36 * r2) * (0.90 + 0.16 * smoothstep(0.0, 0.12, abs(q.y)));
                lh = order * 0.012 + abs(q.y) * 0.004 + q.x * (r1 - 0.5) * 0.012 + 0.002 * min(rim * 4.0, 1.0);
            }
        }
        tone = mix(tone, lt * (0.45 + 0.65 * tone), near);
        ao = mix(ao, clamp(0.25 + 0.9 * top, 0.15, 1.0), near);
        h += lh * near;
    }
    var b = base * HEDGE_LEAF * tone * (0.9 + 0.25 * big);
    b = mix(b, b * vec3f(1.25, 1.12, 0.75), smoothstep(0.2, 0.7, big + 0.3 * mid) * 0.5);
    var o = mt(b, h, mix(0.85, 0.62, near));
    o.ao = ao;
    return o;
}

// Stone streets. Layer 0: squared setts laid in rows across the street; 1: rounded cobbles as they came from the river.
// `loose`: 0 on the street, 1 where its edge has gone into the ground (kit.rs `road`)
fn cobbles(uv: vec2f, base: vec3f, fw: f32, layer: u32, wq: vec2f, loose: f32) -> Mt {
    // the bed gave way here and there: dips a cart's width across
    let sag = vn(uv * vec2f(0.45, 0.8), 252u);
    // wheels and feet keep the middle bright, dirt and moss gather towards the walls
    let used = clamp(0.62 + 0.5 * vn(wq * 0.21, 253u) - 0.10 * abs(uv.y), 0.0, 1.0);
    var stone = 0.0;  // 1 on the stone, 0 in the joint
    var dome = 0.0;   // its rounded top
    var r = 0.5;
    var r2 = 0.5;
    var size = 0.12;
    if (layer == 1u) {
        size = 0.125;
        // (stretched here and squeezed there: no two loads from the river were alike)
        let warp = vec2f(vn(uv * 3.1, 254u), vn(uv * 3.1, 255u)) * 0.20 + vec2f(vn(uv * 0.9, 261u), vn(uv * 0.9, 262u)) * 0.4;
        let c = road_cells(uv * 8.0 + warp, 201u);
        r = c.y;
        r2 = fract(c.y * 37.0);
        // 0 at its middle, 1 where it meets the next one; a pebble has no corners, so the earth fills them
        let q = 2.0 * c.x / max(2.0 * c.x + c.z, 1e-3) + 0.05 * vn(uv * 31.0, 256u) * (1.0 - smoothstep(0.004, 0.02, fw));
        let out = max(q, 0.55 + (c.x - 0.30) * 1.7);
        // some stand proud, some have sunk until the earth covers all but their crown
        let rim = 0.93 + 0.05 * r - 0.22 * smoothstep(0.55, 1.0, r2) * (1.0 - 0.6 * used);
        stone = 1.0 - smoothstep(rim - 0.09, rim + 0.03, out);
        // wheels and shoes have worn the tops flat: only the shoulders are still round
        dome = pow(clamp(1.0 - pow(out, mix(2.6, 4.5, used)), 0.0, 1.0), 0.6);
    } else {
        // each row its own width, each sett its own length
        let k = uv.x / 0.118 + 0.10 * vn(uv * vec2f(0.6, 1.1), 254u);
        let row = floor(k);
        let across = uv.y + 0.013 * vn(uv * 4.0, 255u);
        let len = 0.15 + 0.06 * h1(vec2f(row, 3.0), 200u);
        let cv = across / len + h1(vec2f(row, 0.0), 201u) * 7.0;
        let q = floor(cv);
        // the joint between two setts wanders off its place
        let shift = (h1(vec2f(row, q), 204u) - 0.5) * 0.24;
        let next = (h1(vec2f(row, q + 1.0), 204u) - 0.5) * 0.24;
        let f = fract(cv);
        let past = select(0.0, 1.0, f > 1.0 + min(next, 0.0));
        let before = select(0.0, -1.0, f < max(shift, 0.0));
        let cell = vec2f(row, q + past + before);
        let dv = min(abs(f - max(shift, 0.0)), abs(f - 1.0 - min(next, 0.0))) * len;
        let fu = fract(k) * 0.118;
        // split by hand: no edge is straight, and here and there a corner is chipped off
        let round = (0.0028 * vn(uv * 27.0, 256u) + 0.0022 * vn(uv * 83.0, 256u)) * (1.0 - smoothstep(0.004, 0.02, fw));
        let d = min(min(fu, 0.118 - fu), dv) + round - 0.002 * h1(cell, 257u);
        r = h1(cell, 202u);
        r2 = h1(cell, 203u);
        stone = joint(d, 0.006, fw);
        // (rounded along and across on their own: the smaller of the two would crease the top like a hipped roof)
        dome = smoothstep(-0.004, 0.030, min(fu, 0.118 - fu) + round) * smoothstep(-0.004, 0.034, dv + round);
    }
    let many = 1.0 - smoothstep(size * 0.6, size * 2.4, fw);
    // towards the edge the stones have come loose one by one and sunk away, and the grass has grown in
    let out_ = smoothstep(0.42, 0.52, loose + 0.24 * vn(wq * 1.1, 272u) + 0.14 * vn(wq * 3.7, 273u) + 0.20 * (r - 0.5) * many) * step(0.002, loose);
    stone *= 1.0 - out_;
    dome *= 1.0 - out_;
    r = mix(0.5, r, many);
    r2 = mix(0.5, r2, many);
    dome = mix(0.75, dome, many);
    // granite grey, a bluish basalt, a rusty one
    var b = base * (0.66 + 0.55 * r);
    b *= mix(mix(vec3f(0.92, 0.98, 1.06), vec3f(1.0), smoothstep(0.0, 0.4, r2)), vec3f(1.09, 0.99, 0.87), smoothstep(0.80, 1.0, r2));
    let n = fbm_aa(uv * 14.0, 4u, 258u, 14.0, fw);
    b *= (1.0 + 0.20 * n) * (0.94 + 0.17 * fbm_aa(wq * 0.4, 4u, 268u, 0.4, fw)) * (1.0 + 0.22 * fbm_aa(wq * 2.3, 3u, 269u, 2.3, fw));
    if (fw < 0.006) {
        let c = road_cells(uv * 170.0, 259u);
        b *= 1.0 + (c.y - 0.5) * 0.55 * (1.0 - smoothstep(0.0025, 0.006, fw));
    }
    // the face of the stone itself: crystals, pits and scratches
    var slope = vec2f(0.0);
    let skin = 1.0 - smoothstep(0.008, 0.03, fw);
    if (skin > 0.0) {
        let t = ground_grain(S_PAVE, uv + vec2f(3.7 * r, 5.1 * r2) * many);
        b *= max(mix(vec3f(1.0), t.c, 1.5 * skin), vec3f(0.3));
        slope = t.g * skin * stone;
    }
    // worn tops shine
    let top = smoothstep(0.55, 1.0, dome) * used;
    b *= 1.0 + 0.14 * top;
    // earth between the stones, moss where nobody treads, spilling over the lower ones
    let moss = smoothstep(0.25, 0.75, vn(wq * 0.8, 260u) + 0.5 * vn(uv * 5.3, 263u) + 0.40 - 1.1 * used);
    // (sand, grit and dust trodden in up to the shoulders of the stones, not a black gap)
    let grit = 1.0 + 0.5 * n + 0.35 * fbm_aa(uv * 60.0, 2u, 271u, 60.0, fw);
    var earth = mix(vec3f(0.062, 0.053, 0.042) * grit, vec3f(0.050, 0.060, 0.026), moss);
    if (out_ > 0.0) {
        let turf = lawn_mat(uv, vec3f(0.062, 0.068, 0.030), fw, wq);
        let bald = smoothstep(0.0, 0.5, vn(wq * 0.9, 274u) + 0.5 * vn(wq * 4.1, 275u));
        earth = mix(earth, mix(turf.alb, vec3f(0.092, 0.078, 0.056) * grit, 0.75 * bald), out_);
    }
    let fill = clamp(1.0 - stone + 0.55 * moss * (1.0 - dome) + 0.35 * smoothstep(0.35, 0.8, -sag) * (1.0 - dome), 0.0, 1.0);
    var o = mt(mix(b, earth, fill), max(dome * 0.009, 0.0042 + 0.0012 * n) + (r - 0.5) * 0.004 * many * stone + sag * 0.012 + n * 0.0012, mix(0.93, 0.66 - 0.16 * top, 1.0 - fill));
    o.ao = mix(0.55, 1.0, mix(0.7, smoothstep(0.0, 0.45, dome), many));
    o.g = slope * (1.0 - fill);
    street_litter(&o, uv, 0.05 * max(0.4 + 1.1 * vn(wq * 0.17, 310u), 0.0), fw);
    return o;
}

// Loose stones on the ground: x how much of this spot a stone covers, y its tone, z its height (0..1). `n`: stones a metre.
fn loose_stones(uv: vec2f, n: f32, share: f32, s: u32, fw: f32) -> vec3f {
    let see = 1.0 - smoothstep(0.12, 0.45, fw * n);
    if (see <= 0.0) { return vec3f(0.0); }
    let c = road_cells(uv * n, s);
    let on = step(1.0 - share, fract(c.y * 53.0));
    let r = 0.22 + 0.2 * fract(c.y * 17.0);
    let cover = clamp((min(r - c.x, c.z * 0.5)) / 0.08, 0.0, 1.0) * on * see;
    return vec3f(cover, c.y, cover * clamp(1.0 - c.x / r, 0.0, 1.0));
}

// A railway's ballast: broken stone a hand's breadth across, pile on pile, dark between. Rust and oil off the wheels
// colour it beside the rails. `uv.y`: metres from the middle of the line.
fn ballast(uv: vec2f, base: vec3f, fw: f32, wq: vec2f) -> Mt {
    let n = fbm_aa(wq * 0.5, 4u, 331u, 0.5, fw);
    let off = abs(abs(abs(uv.y) - 2.0) - 0.752);
    let rust = exp(-off * off * 9.0) * step(abs(uv.y), 3.7);
    let four = 1.0 - smoothstep(0.5, 1.2, abs(abs(uv.y) - 2.0));
    let tint = mix(vec3f(1.0), vec3f(0.92, 0.70, 0.54), clamp(0.55 * rust + 0.22 * four + 0.15 * n, 0.0, 0.8));
    var o = mt(base * tint * (0.86 + 0.22 * n), 0.0, 0.92);
    let see = 1.0 - smoothstep(0.012, 0.045, fw);
    if (see > 0.0) {
        // two sizes: what lies on top, and what shows in the gaps
        let a = road_cells(rot2(uv) * 15.0, 332u);
        let c = road_cells(uv * 24.0 + 3.7, 333u);
        let up = smoothstep(0.02, 0.10, a.z) * step(0.25, a.y);
        let low = smoothstep(0.02, 0.12, c.z);
        let tone = mix(0.45 + 0.75 * c.y, 0.62 + 0.85 * fract(a.y * 37.0), up);
        let gap = mix(low * 0.75 + 0.25, 1.0, up);
        let warm = mix(vec3f(1.0), vec3f(1.10, 1.0, 0.87), fract(mix(c.y, a.y, up) * 91.0));
        o.alb = mix(o.alb, base * tint * warm * tone * gap, see);
        o.h = see * mix(low * 0.008, 0.012 + 0.018 * clamp(a.z * 1.6, 0.0, 1.0) + 0.006 * a.y, up);
        o.ao = mix(1.0, mix(0.45 + 0.4 * low, 1.0, up), see);
        o.rough = mix(0.92, 0.82, see * up);
    }
    return o;
}

// How far a footpath is worn to the earth at a point across it (m from its middle), 1 to 0 at its ragged edge: a stride wide,
// wider where people step round a wet place, grown over for a few paces here and there.
fn trail_worn(uv: vec2f, fw: f32, wq: vec2f) -> f32 {
    let bend = 0.14 * vn(vec2f(uv.x * 0.35, 3.5), 335u);
    let half = 0.42 + 0.20 * vn(vec2f(uv.x * 0.16, 8.5), 336u) - 0.16 * smoothstep(0.25, 0.7, vn(vec2f(uv.x * 0.09, 1.5), 337u));
    let frayed = 0.13 * vn(wq * 3.1, 338u) + 0.09 * vn(wq * 9.0, 339u) * (1.0 - smoothstep(0.05, 0.15, fw));
    return 1.0 - smoothstep(half - 0.22 - 0.5 * min(fw, 0.4), half + 0.28, abs(uv.y + bend) + frayed);
}

// The same of a yard or a way to a door, `inside` metres in from its edge: bare in the middle, grass along the edges and in
// islands where nobody steps.
fn yard_worn(inside: f32, fw: f32, wq: vec2f) -> f32 {
    let frayed = 0.22 * vn(wq * 0.9, 342u) + 0.16 * vn(wq * 3.1, 338u) + 0.10 * vn(wq * 9.0, 339u) * (1.0 - smoothstep(0.05, 0.15, fw));
    let island = 0.8 * smoothstep(0.25, 0.6, vn(wq * 0.33, 343u)) * smoothstep(0.75, 1.0, inside);
    // (tufts stand on out in the bare earth, close along its edge and few further in: a clean wavy outline was the rim of a puddle
    // of mud)
    let clump = smoothstep(0.10, 0.42, vn(wq * 1.9, 346u) + 0.45 * vn(wq * 5.3, 347u) + 0.40 * vn(wq * 0.27, 348u) - 0.30 * inside);
    return smoothstep(0.12, 0.85, inside + frayed - island - 0.85 * clump);
}

// Slopes of town earth worked out where they are made, metres up per metre of ground (east, south). Taken from the heights
// of neighbouring pixels, two by two, the rim of a print or a stone was a flight of steps.
var<private> g_land_tilt: vec2f;

// People have crossed this sand: tracks of shoes, left and right in turn, each way across the open ground, plain here and
// blown shut there. How deep this spot is trodden, 0..1; `k` how much is left of them (into g_land_tilt too).
fn shoe_prints(q: vec2f, fw: f32, k: f32) -> f32 {
    let see = k * (1.0 - smoothstep(0.018, 0.055, fw));
    if (see <= 0.0) { return 0.0; }
    var o = 0.0;
    var tilt = vec2f(0.0);
    for (var w = 0u; w < 4u; w++) {
        let a = 0.35 + 0.83 * f32(w);
        let c = vec2f(cos(a), sin(a));
        var p = vec2f(dot(q, c), dot(q, vec2f(-c.y, c.x)));
        p.y += 0.20 * sin(p.x * 0.41 + 1.7 * f32(w)) + 0.11 * sin(p.x * 0.93);
        let lane = floor(p.y / 1.15);
        if (h1(vec2f(lane, floor(p.x / 9.0)), 352u + w) > 0.55) { continue; }
        let pace = 0.66 + 0.10 * h1(vec2f(lane, 3.0), 356u);
        let n = floor(p.x / pace);
        let side = select(-1.0, 1.0, i32(n) % 2 == 0);
        let j = vec2f(h1(vec2f(n, lane), 357u), h1(vec2f(n, lane), 358u)) - 0.5;
        var d = vec2f((fract(p.x / pace) - 0.5) * pace - 0.12 * j.x, p.y - (lane + 0.5) * 1.15 - side * 0.095 - 0.05 * j.y);
        d.y -= side * 0.18 * d.x;
        // (a sole: long, narrower at the instep)
        let half = vec2f(0.140, 0.044 + 0.010 * smoothstep(-0.02, 0.07, d.x) + 0.006 * smoothstep(0.03, 0.09, -d.x));
        let r = length(d / half);
        if (r > 1.8) { continue; }
        let left = 0.35 + 0.65 * h1(vec2f(n, lane), 359u);
        let t = clamp((r - 0.62) / 0.43, 0.0, 1.0);
        let e = clamp((r - 1.05) / 0.70, 0.0, 1.0);
        // up over the edge of the sole, down the rim of sand pushed out by it
        let rise = 0.011 * 6.0 * t * (1.0 - t) / 0.43 - 0.005 * 6.0 * e * (1.0 - e) / 0.70;
        let g = d / (half * half) / max(r, 0.05) * rise * left;
        tilt += c * g.x + vec2f(-c.y, c.x) * g.y;
        o = max(o, left * (1.0 - t));
    }
    g_land_tilt += tilt * (1.35 * see);
    return o * see;
}

// Stones that lie loose on town earth (`q` in metres on the ground, `n` cells to the metre): cover, tone, how much of its
// foot is in shade. They are half sunk, no two of one shape.
fn earth_stones(q: vec2f, n: f32, share: f32, s: u32, fw: f32) -> vec3f {
    let see = 1.0 - smoothstep(0.12, 0.45, fw * n);
    if (see <= 0.0 || share <= 0.0) { return vec3f(0.0); }
    let p = q * n;
    let cell = vec2i(floor(p));
    let f = fract(p);
    // (no stone reaches further than half a cell: the four nearest cells will do)
    let low = vec2i(select(vec2f(0.0), vec2f(-1.0), f < vec2f(0.5)));
    var near = 9.0;
    var d = vec2f(0.0);
    var id = 0u;
    for (var k = 0; k < 4; k++) {
        let c = low + vec2i(k & 1, k >> 1u);
        let bits = hash2(cell.x + c.x, cell.y + c.y, s);
        let e = f - vec2f(c) - 0.2 - vec2f(vec2u(bits, bits >> 6u) & vec2u(63u)) * (0.6 / 63.0);
        let far = select(dot(e, e), 9.0, f32(bits >> 20u) / 4096.0 > share);
        if (far < near) { near = far; d = e; id = bits; }
    }
    if (near > 0.36) { return vec3f(0.0); }
    // (longer one way than the other, and with a corner to it)
    let a = f32((id >> 12u) & 255u) * 0.0246;
    let l = vec2f(dot(d, vec2f(cos(a), sin(a))), dot(d, vec2f(-sin(a), cos(a))) * (1.25 + 0.6 * fract(a * 7.3)));
    let size = 0.16 + 0.24 * fract(a * 3.7) * fract(a * 11.9);
    let best = (length(l) + 0.25 * (abs(l.x) + abs(l.y))) / (1.25 * size);
    let at = d / size;
    let on = 1.0 - smoothstep(0.86, 1.0 + 0.5 * fw * n, best);
    // (flat on top, round at the edge)
    g_land_tilt -= at * (0.75 * best * best * on * see / max(length(at), 0.3));
    return vec3f(on * see, fract(f32(id & 0xffffu) * 0.00731), see * (1.0 - on) * (1.0 - smoothstep(1.0, 1.45, best)));
}

// Earth and gravel. Layer: 1 gravel, 2 a road's verge, 4 no road (so no ruts), 2 + 4 a verge kept as lawn, 8 bark mulch,
// 16 a street of beaten earth in a town, 32 a railway's ballast.
// 64 a footpath worn into the grass (trails.rs), 128 a yard or a way to a door, trodden bare (yards.rs).
// `run`: 1 along a street of beaten earth, 0 where another joins it.
fn dirt(uv: vec2f, base: vec3f, fw: f32, layer: u32, wq: vec2f, run: f32) -> Mt {
    if ((layer & 32u) != 0u) { return ballast(uv, base, fw, wq); }
    if ((layer & 6u) == 6u) {
        // (a bank below a town pavement is kept grass, thin and trodden to the earth in places)
        // (beside a mown lawn, dry and full of thatch, it was a stripe of green paint)
        var o = lawn_mat(uv, vec3f(0.090, 0.096, 0.052), fw, wq);
        o.alb = mix(o.alb, vec3f(0.118, 0.108, 0.062), 0.35);
        let worn = 0.80 * smoothstep(-0.15, 0.5, fbm_aa(wq * 1.7, 4u, 320u, 1.7, fw) + 0.35 * vn(wq * 0.4, 321u));
        o.alb = mix(o.alb, vec3f(0.092, 0.078, 0.056) * (1.0 + 0.35 * fbm_aa(wq * 14.0, 3u, 322u, 14.0, fw)), worn);
        return o;
    }
    if ((layer & 8u) == 8u) {
        // bark mulch: chips lying every way, dark between them
        let m = fbm_aa(uv * 0.7, 5u, 211u, 0.7, fw);
        let q = uv + 0.02 * vec2f(sin(uv.y * 31.0), sin(uv.x * 27.0));
        let c1 = vn(vec2f(q.x * 0.8 + q.y * 0.6, q.y * 0.8 - q.x * 0.6) * vec2f(26.0, 78.0), 215u);
        let c2 = vn(vec2f(q.x * 0.4 - q.y * 0.9, q.y * 0.4 + q.x * 0.9) * vec2f(24.0, 71.0), 216u);
        let top = max(c1, c2);
        let show = 1.0 - smoothstep(0.006, 0.03, fw);
        let b = base * (0.85 + 0.2 * m) * mix(1.0, mix(0.35, 1.45, smoothstep(-0.25, 0.6, top)), show) * (1.0 + 0.25 * m);
        return mt(b, top * 0.012 * show + m * 0.02, 0.95);
    }
    let gravel = (layer & 1u) == 1u;
    // (a town's earth has its grain by the place, not by the street: at the rim of a square the street's own measure is drawn out
    // into streaks)
    let town = (layer & 16u) == 16u;
    let gq = select(uv, wq, town);
    let n = fbm_aa(wq * 0.7, 5u, 211u, 0.7, fw);
    let fine = fbm_aa(gq * 14.0, 4u, 212u, 14.0, fw);
    // damp and trodden places are darker, dust and dried clay pale
    var b = base * (0.80 + 0.26 * n) * (0.95 + 0.20 * fine);
    // (not so in dry country: sand is dry within the hour, and dark clouds on it were stains)
    let sandy = select(0.0, smoothstep(2.3, 2.7, base.r / max(base.b, 1e-3)), town);
    b = mix(b, b * vec3f(0.62, 0.58, 0.54), smoothstep(0.15, 0.7, vn(wq * 0.27, 264u) + 0.3 * n) * (1.0 - 0.80 * sandy));
    var h = n * 0.02 + fine * 0.005;
    var rough = 0.95;
    var ruts = 0.0;
    var grown = 0.0;
    var kerb_stones = 0.0;
    var few = 1.0;
    if (town) {
        // feet, hooves and wheels over the whole width: beaten flat and pale in the middle, loose dust and sand blown
        // up along the walls
        let trod = clamp(0.75 + 0.5 * vn(wq * 0.23, 253u) - 0.13 * abs(uv.y), 0.0, 1.0);
        let loose = smoothstep(0.35, 0.8, 1.0 - trod + 0.35 * n);
        b *= mix(1.0 + 0.10 * trod, 1.16, loose);
        // here swept and dry, there still dark from the morning's water and the slops of a kitchen, with grit washed
        // out of it, and straw off the carts
        let wet_ = smoothstep(0.12, 0.55, fbm_aa(wq * 0.38 + 17.0, 4u, 276u, 0.38, fw) + 0.25 * vn(wq * 0.09, 277u)) * (1.0 - 0.75 * sandy);
        b *= mix(vec3f(1.10, 1.09, 1.06), vec3f(0.66, 0.63, 0.61), wet_);
        rough -= 0.12 * wet_;
        let straw = smoothstep(0.62, 0.8, vn(rot2(uv) * vec2f(9.0, 95.0), 278u)) * smoothstep(0.0, 0.5, vn(wq * 0.55, 279u)) * (1.0 - smoothstep(0.004, 0.02, fw));
        b = mix(b, vec3f(0.36, 0.29, 0.16), 0.55 * straw);
        // the ways most people take, one on either side of the carts: dry, pale and smooth, winding a little
        let sway = 0.55 * vn(vec2f(uv.x * 0.06, 4.5), 268u) + 0.18 * vn(vec2f(uv.x * 0.31, 6.5), 268u);
        // (nor on a square, nor across a junction, where the lines of two streets would be cut off at each other)
        let along = select(run, 0.0, (layer & 4u) != 0u);
        let way = along * (1.0 - smoothstep(0.18, 0.62, abs(abs(uv.y + sway) - 1.75) + 0.16 * n));
        b = mix(b, b * vec3f(1.42, 1.38, 1.30), 0.75 * way);
        // two pairs of cart ruts that cross and part again, deep and damp where they hold, trodden shut in places
        for (var k = 0u; k < 2u; k++) {
            let s = f32(k);
            let axle = uv.y + 0.75 * vn(vec2f(uv.x * 0.045, 2.5 + 9.0 * s), 265u) + 0.10 * vn(vec2f(uv.x * 0.7, 3.5 + 9.0 * s), 265u);
            let off = abs(abs(axle) - 0.74);
            let held = smoothstep(-0.35, 0.25, vn(vec2f(uv.x * 0.11, 1.5 + 9.0 * s), 266u));
            let aa = 0.4 * fw;
            ruts = max(ruts, (1.0 - smoothstep(0.05 - min(aa, 0.04), 0.13 + aa, off + 0.03 * fine)) * held * (1.0 - 0.6 * s));
            h += 0.008 * held * smoothstep(0.10, 0.17, off) * (1.0 - smoothstep(0.17, 0.32, off));
        }
        ruts *= along * (1.0 - smoothstep(0.12, 0.4, fw));
        b *= 1.0 - 0.42 * ruts;
        h += n * -0.008 + fine * mix(-0.003, 0.001, loose) - ruts * 0.022;
        // kicked out of the way, the stones gather along the edges
        kerb_stones = along * smoothstep(2.1, 3.3, abs(uv.y) + 0.7 * n);
        // wind and feet leave the loose sand in small waves
        let wave = sin(uv.x * 34.0 + 5.0 * vn(uv * 1.7, 267u) + uv.y * 9.0) * (1.0 - smoothstep(0.02, 0.06, fw));
        h += wave * 0.0022 * loose;
        rough -= 0.10 * trod * (1.0 - loose);
        ruts = max(ruts, 0.8 * max(trod * (1.0 - loose), way));
        // where the land is dry the street is sand: blown into low drifts with a lip, with the wheels and shoes of the day in it
        if (sandy > 0.0) {
            let broad = vn(wq * 0.19, 360u);
            let patch_ = vn(wq * 0.61, 361u);
            let lie = 0.75 * broad + 0.35 * patch_ + 0.10 * n;
            let drift = sandy * (1.0 - 0.8 * way) * smoothstep(0.10, 0.17 + 0.4 * fw, lie);
            b *= mix(vec3f(1.0), vec3f(1.17, 1.15, 1.10), drift);
            // (its lip stands a finger's breadth over the trodden ground)
            h += 0.022 * drift;
            // ripples across the wind, a hand apart
            let see_w = drift * (1.0 - smoothstep(0.02, 0.05, fw));
            if (see_w > 0.0) {
                let at_w = dot(wq, vec2f(0.83, 0.56)) * 58.0 + 3.2 * vn(wq * 1.3, 362u) + 1.6 * fine;
                let crest = see_w * smoothstep(-0.2, 0.3, 0.2 - patch_);
                g_land_tilt += vec2f(0.83, 0.56) * (0.17 * cos(at_w) * crest);
                b *= 1.0 + 0.08 * sin(at_w) * crest;
            }
            // carts cross the open places too: tracks that come out of a drift and fade into the next
            if (along < 1.0 && fw < 0.35) {
                let q = vec2f(dot(wq, vec2f(0.94, 0.34)), dot(wq, vec2f(-0.34, 0.94)));
                let lane = floor(q.y / 7.0);
                let axle = (fract(q.y / 7.0) - 0.5) * 7.0 + 1.3 * vn(vec2f(q.x * 0.05, lane * 3.0 + 0.5), 365u) + 0.07 * sin(q.x * 0.9 + lane);
                let off = abs(abs(axle) - 0.72);
                let held = smoothstep(-0.10, 0.35, vn(vec2f(q.x * 0.10, lane * 5.0 + 0.5), 366u)) * (1.0 - 0.75 * drift) * (1.0 - along);
                let cut = held * sandy * (1.0 - smoothstep(0.05, 0.12 + 0.4 * fw, off + 0.02 * fine)) * (1.0 - smoothstep(0.10, 0.35, fw));
                b *= 1.0 - 0.26 * cut;
                h += 0.007 * held * sandy * smoothstep(0.10, 0.16, off) * (1.0 - smoothstep(0.16, 0.30, off)) - 0.020 * cut;
                ruts = max(ruts, cut);
            }
            let sole = shoe_prints(wq, fw, sandy * (0.6 + 0.4 * drift) * smoothstep(-0.45, 0.0, 0.25 - broad));
            b *= 1.0 - 0.40 * sole;
            ruts = max(ruts, max(0.9 * drift, sole));
            // (stones lie where the sand was blown off them, not one to every square metre)
            few = mix(1.0, 0.10 + 1.3 * smoothstep(0.05, 0.55, -0.6 * broad - 0.7 * patch_ - 0.6 * drift), sandy);
        }
    } else if ((layer & 6u) == 0u) {
        // two ruts a cart's width apart, wandering a little; washboard and hoof marks between
        let wander = 0.18 * vn(vec2f(uv.x * 0.11, 0.5), 265u) + 0.05 * vn(vec2f(uv.x * 0.9, 1.5), 265u);
        let at = abs(abs(uv.y + wander) - 0.76);
        ruts = (1.0 - smoothstep(0.10, 0.34, at)) * (0.75 + 0.35 * vn(uv * vec2f(0.5, 1.0), 266u));
        b *= 1.0 - 0.24 * ruts;
        h -= ruts * 0.045;
        h += 0.02 * smoothstep(0.30, 0.42, at) * (1.0 - smoothstep(0.42, 0.62, at)); // the earth pushed up beside them
        rough -= 0.08 * ruts;
        // grass on the crown of a lane and at its edges
        let calm = max(1.0 - smoothstep(0.15, 0.42, abs(uv.y + wander)), smoothstep(1.1, 2.0, abs(uv.y + wander)));
        grown = calm * smoothstep(-0.05, 0.45, n + 0.5 * fine + 0.25 * vn(wq * 0.09, 267u)) * select(0.85, 0.25, gravel);
        if (grown > 0.0) {
            let turf = lawn_mat(uv, vec3f(0.095, 0.105, 0.05), fw, wq);
            b = mix(b, turf.alb, grown);
            h = mix(h, turf.h + 0.02, grown);
            rough = mix(rough, 0.95, grown);
            ruts = max(ruts, grown);
        }
    }
    var slope = vec2f(0.0);
    var ao = 1.0;
    let far = smoothstep(0.03, 0.12, fw);
    if (far < 1.0) {
        let t = ground_grain(S_SOIL, gq);
        let on = (1.0 - far) * (1.0 - 0.8 * grown);
        b *= mix(vec3f(1.0), t.c, on);
        if (town) { g_land_tilt += t.g * (on * 0.6); } else { slope = t.g * on; }
        ao = mix(1.0, t.ao, on);
    }
    // stones: a few in earth, everything in gravel, thrown out of the ruts
    let clear = (1.0 - 0.75 * ruts) * (1.0 + 2.5 * kerb_stones) * few;
    for (var k = 0u; k < 2u; k++) {
        let many = select(13.0, 41.0, k == 1u);
        if (town) {
            // stones of the land itself, dusty, with a little shade where they stand in the earth
            let es = earth_stones(wq + vec2f(f32(k) * 7.3), select(6.0, 21.0, k == 1u), 0.20 * clear, 213u + k, fw);
            let own = mix(vec3f(dot(base, vec3f(0.33))), base, 0.72) * (0.50 + 0.62 * es.y);
            b = mix(b * (1.0 - 0.42 * es.z), own, es.x);
            rough = mix(rough, 0.85, es.x);
            continue;
        }
        let st = loose_stones(rot2(uv) * 0.5 + vec2f(f32(k) * 7.3), many, select(0.10, select(0.55, 0.95, k == 1u), gravel) * clear, 213u + k, fw);
        if (st.x > 0.0) {
            let grey = mix(vec3f(dot(base, vec3f(0.33))), base, 0.45) * (0.55 + 0.95 * st.y);
            b = mix(b, grey * mix(vec3f(1.0), vec3f(1.12, 1.0, 0.86), fract(st.y * 91.0)), st.x);
            h += st.z * 0.35 / many;
            rough = mix(rough, 0.8, st.x);
            slope *= 1.0 - st.x;
        }
    }
    if ((layer & 5u) == 5u) {
        // a gravel shoulder nobody weeds: tufts come up through it
        let tuft = smoothstep(0.15, 0.36, 0.8 * vn(wq * 0.55, 328u) + 0.45 * vn(wq * 3.9, 329u) + 0.35 * fine);
        if (tuft > 0.0) {
            let turf = lawn_mat(uv, vec3f(0.080, 0.092, 0.042), fw, wq);
            b = mix(b, turf.alb, 0.9 * tuft);
            h = mix(h, turf.h + 0.01, tuft);
            slope *= 1.0 - tuft;
        }
    }
    if ((layer & 2u) == 2u) {
        // the verge: dirt giving way to grass
        let g = smoothstep(-0.22, 0.18, n + fine * 0.6);
        let turf = lawn_mat(uv, vec3f(0.085, 0.105, 0.045), fw, wq);
        b = mix(b, turf.alb, g * 0.9);
        h = mix(h, turf.h, g);
        slope *= 1.0 - g;
    }
    var o = mt(b, h, rough);
    o.g = slope;
    o.ao = ao;
    return o;
}

// Layer: 1 a town's pavement of cast squares, 2 aprons and quays, 1 + 4 small blocks, 1 + 8 flags in broken courses, 16
// more: those of a square, with bands of dark granite, 0 old flagstones.
// `px`: a pixel's size along u and v. Seen flat over the ground it is long one way only: a joint that runs with the view shows
// much further off than one across it.
fn paving(uv: vec2f, base: vec3f, px: vec2f, layer: u32, wq: vec2f) -> Mt {
    let fw = max(px.x, px.y);
    let walk = (layer & 1u) == 1u;
    let bay = (layer & 2u) == 2u;
    let block = walk && (layer & 4u) != 0u;
    let flags = walk && (layer & 8u) != 0u;
    let place = flags && (layer & 16u) != 0u;
    let poured = walk && !block && !flags;
    var size = vec2f(0.9, 0.6);
    var cell = vec2f(0.0);
    var f = vec2f(0.0);
    var gap = 0.006;
    if (bay || poured) {
        // aprons and quays: concrete cast in six-metre bays; pavements: squares of five feet
        size = vec2f(select(1.52, 6.0, bay));
        cell = floor(uv / size);
        f = fract(uv / size) * size;
        gap = select(0.007, 0.014, bay);
    } else if (block) {
        // blocks of 20 by 10 cm in pairs, each pair turned against the next
        let pair = floor(uv / 0.2);
        var g = fract(uv / 0.2) * 0.2;
        let turned = (i32(pair.x) + i32(pair.y)) % 2 != 0;
        if (turned) { g = g.yx; }
        let second = step(0.1, g.y);
        size = vec2f(0.2, 0.1);
        cell = pair * 2.0 + select(vec2f(0.0, second), vec2f(second, 0.0), turned);
        f = vec2f(g.x, g.y - 0.1 * second);
        gap = 0.0035;
    } else if (flags) {
        // sawn flags across the walk, every other course moved on by half
        size = vec2f(0.60, 0.75);
        let row = floor(uv.x / size.x);
        let v = uv.y / size.y + select(0.5 * abs(row % 2.0), 0.0, place);
        cell = vec2f(row, floor(v));
        f = vec2f(fract(uv.x / size.x), fract(v)) * size;
    } else {
        // flagstones in courses of random length
        let row = floor(uv.y / size.y);
        let len = mix(0.5, 1.1, h1(vec2f(row, 1.0), 221u));
        size.x = len;
        let cu = (uv.x + h1(vec2f(row, 2.0), 222u) * len) / len;
        cell = vec2f(floor(cu), row);
        f = vec2f(fract(cu) * len, fract(uv.y / size.y) * size.y);
        gap = 0.011;
    }
    let small = min(size.x, size.y);
    let dd = min(f, size - f) + select(0.0, 0.004 * vn(uv * 17.0, 243u), !walk && !bay && fw < 0.03);
    let d = min(dd.x, dd.y);
    // (the pairs of blocks are turned: their sides are not u and v)
    let pj = select(px, vec2f(fw), block);
    let m = min(joint(dd.x, gap, pj.x), joint(dd.y, gap, pj.y));
    let near = 1.0 - smoothstep(0.002, 0.009, fw);
    let mid = 1.0 - smoothstep(0.03, 0.12, fw);
    // each slab its own pour or quarry bed: tone, a little hue, and its own age; the odd one was laid anew
    let slab = select((1.0 - smoothstep(size.x * 0.2, size.x * 0.78, px.x)) * (1.0 - smoothstep(size.y * 0.2, size.y * 0.78, px.y)), 1.0 - smoothstep(small * 0.2, small * 0.78, fw), block);
    let r = mix(0.5, h1(cell, 223u), slab);
    let r2 = mix(0.5, h1(cell, 232u), slab);
    let anew = select(0.0, slab, poured && r2 > 0.93 && (layer & 32u) == 0u);
    var b = base * mix(1.0, 0.86 + 0.28 * r, select(select(1.15, 0.4, bay), 1.0, block)) * mix(vec3f(1.0), vec3f(1.05, 1.0, 0.93), r2);
    b *= 1.0 + 0.16 * anew;
    if (place) {
        // stone from several beds, laid as it came, and a grid of darker bands, one slab wide
        b *= 0.80 + 0.40 * r;
        let band = max(line_aa((fract(uv.x / 4.8) - 0.0625) * 4.8, 0.6, px.x), line_aa((fract(uv.y / 6.0) - 0.0625) * 6.0, 0.75, px.y));
        b *= mix(1.0, 0.56, band);
    }
    // years of rain, soles and dust, read in the world: it runs on over the joints
    let n = fbm_aa(uv * 5.0, 4u, 224u, 5.0, fw);
    let broad = fbm_aa(wq * 0.33, 4u, 233u, 0.33, fw);
    b *= (1.0 + select(0.10, 0.17, poured) * n) * (0.91 + 0.36 * broad * (1.0 - anew));
    let blot = smoothstep(0.30, 0.75, broad + 0.35 * n) * (1.0 - anew);
    b *= mix(vec3f(1.0), select(vec3f(0.62, 0.60, 0.56), vec3f(0.64, 0.62, 0.58), place), blot);
    var h = m * 0.004 + n * 0.0012;
    var rough = mix(0.95, 0.84, m) - 0.05 * blot;
    // frost and roots leave no two slabs quite level
    if (slab > 0.0 && !bay) {
        h += slab * ((r - 0.5) * (f.x - size.x * 0.5) + (r2 - 0.5) * (f.y - size.y * 0.5)) * select(0.010, 0.05, block);
    }
    // dirt gathers along the joints and slab edges
    let along = exp(-dd * select(20.0, 70.0, block)) * (1.0 - smoothstep(vec2f(0.05), vec2f(0.25), pj));
    b *= 1.0 - 0.34 * max(along.x, along.y) * (1.0 - anew);
    if (poured) {
        // the edger leaves a smooth border round each square, the broom fine lines across the walk
        let rim = 1.0 - smoothstep(0.045, 0.052, d);
        b *= 1.0 + 0.05 * rim * mid;
        rough -= 0.06 * rim * mid;
        let broom = vn(vec2f(uv.x * 260.0, uv.y * 5.0), 244u) * (1.0 - rim) * (1.0 - smoothstep(0.0012, 0.004, fw));
        b *= 1.0 + 0.07 * broom;
        h += 0.00035 * broom;
        // rounded shoulders of the joint
        h -= 0.004 * (1.0 - smoothstep(0.0, 0.014, d)) * mid;
    }
    // the face of the slab, moved on from one to the next: concrete worn to its sand, or sawn stone
    let old_stone = !walk && !bay;
    var slope = vec2f(0.0);
    var ao = 1.0;
    let far = smoothstep(0.03, 0.12, fw);
    if (far < 1.0) {
        var t: Srf;
        if (old_stone) { t = surf(S_STONE, uv + vec2f(r * 9.0, r2 * 6.0)); } else { t = ground_grain(S_PAVE, uv + vec2f(r * 9.0, r2 * 6.0) * slab); }
        let on = m * (1.0 - far);
        b *= mix(vec3f(1.0), t.c, on);
        rough += (t.rough - 0.88) * 0.6 * on;
        slope = t.g * on * select(0.85, 1.0, old_stone);
        ao = mix(1.0, t.ao, on);
        g_grain = (t.h - 0.5) * 0.003 * near;
    }
    if (walk && fw < 0.02) {
        // chewing gum trodden into dark spots, thick in some places and none in others
        let g = road_cells(wq * 4.3, 235u);
        let busy = smoothstep(-0.2, 0.5, vn(wq * 0.13, 245u));
        let gum = (1.0 - smoothstep(0.045, 0.062, g.x + 0.02 * vn(uv * 60.0, 246u))) * step(1.0 - 0.42 * busy, g.y) * (1.0 - smoothstep(0.007, 0.02, fw));
        b = mix(b, vec3f(0.075, 0.072, 0.069) * (0.8 + 0.7 * fract(g.y * 31.0)), gum * 0.75);
        rough = mix(rough, 0.6, gum);
    }
    // the odd cracked slab: a meandering crack from side to side
    if (!block && h1(cell, 247u) > select(0.86, 0.80, poured) && fw < 0.12 && anew == 0.0) {
        let q = f - size * 0.5;
        let slant = (r - 0.5) * 1.6;
        let cd = select(q.x - slant * q.y, q.y - slant * q.x, r2 > 0.55) + 0.55 * crack_wander(select(uv.y, uv.x, r2 > 0.55) * 2.0 + r * 90.0, 236u, fw);
        let ck = line_aa(cd, 0.007, fw) * mid;
        b *= 1.0 - 0.75 * ck;
        h -= ck * 0.003;
        // the two halves settled apart
        h += 0.0016 * smoothstep(-0.004, 0.004, cd) * near;
    }
    // moss and weeds in the joints, away from the busiest line
    let weed = (1.0 - m) * smoothstep(0.15, 0.6, vn(wq * 0.7, 237u) + 0.4 * vn(uv * 5.1, 248u)) * 0.85;
    let joint_col = mix(select(b * 0.36, vec3f(0.16, 0.14, 0.11), block), vec3f(0.055, 0.075, 0.022), weed);
    var o = mt(mix(joint_col, b, m), h, rough);
    o.g = slope;
    o.ao = mix(0.6, ao, m);
    if (walk) { street_litter(&o, uv, 0.05 * max(0.4 + 1.1 * vn(wq * 0.17, 310u), 0.0), fw); }
    return o;
}

// Kerb stones: v runs up the face and over the top (0 at the gutter, 0.15 at the back).
fn curb(uv: vec2f, base: vec3f, fw: f32, up_px: f32) -> Mt {
    let n = fbm_aa(uv * vec2f(9.0, 30.0), 3u, 231u, 30.0, fw);
    let len = 1.83;
    let k = floor(uv.x / len);
    let f = fract(uv.x / len) * len;
    let m = joint(min(f, len - f), 0.006, fw);
    // (and only while the arris is some pixels high, `up_px` metres each: thinner than that, it was a bright line in steps
    // under every street lamp in the rain)
    let fade = (1.0 - smoothstep(0.02, 0.08, fw)) * (1.0 - smoothstep(0.0025, 0.006, up_px));
    // the face stands steep, then turns over a worn arris to the level top: the bump makes both of the one sloping strip
    let v = uv.y;
    var h = fade * (0.020 * smoothstep(0.0, 0.10, v) - 0.030 * smoothstep(0.085, 0.15, v) * 0.6);
    // each kerb stone its own tone; road grime splashed up the lower part
    var b = base * (0.88 + 0.20 * h1(vec2f(k, 0.0), 238u)) * (0.92 + 0.16 * n);
    b *= 0.92 + 0.15 * fbm_aa(vec2f(uv.x * 0.4, v), 3u, 239u, 0.4, fw);
    let splash = (1.0 - smoothstep(0.005, 0.12, v + 0.03 * vn(vec2f(uv.x * 2.3, 0.5), 249u))) * (0.5 + 0.2 * n);
    b *= mix(vec3f(1.0), vec3f(0.36, 0.33, 0.29), splash);
    // black rubber where wheels rubbed along it, chips knocked out of the edge
    let rub = smoothstep(0.45, 0.8, vn(vec2f(uv.x * 0.5, 0.5), 240u)) * smoothstep(0.0, 0.6, vn(uv * vec2f(1.7, 60.0), 241u)) * smoothstep(0.03, 0.05, v) * (1.0 - smoothstep(0.10, 0.13, v));
    b = mix(b, vec3f(0.028), rub * 0.7 * (1.0 - smoothstep(0.012, 0.045, fw)));
    let chip = smoothstep(0.52, 0.62, vn(uv * vec2f(5.0, 14.0), 250u)) * smoothstep(0.075, 0.10, v) * (1.0 - smoothstep(0.115, 0.14, v)) * fade;
    b = mix(b, base * 1.12, chip * 0.6);
    let t = surf(S_PAVE, uv + vec2f(k * 0.37, 0.0));
    let far = smoothstep(0.03, 0.12, fw);
    b *= mix(t.c, vec3f(1.0), far);
    // (the line where the gutter meets the stone is never clean)
    b *= 1.0 - 0.5 * (1.0 - smoothstep(0.0, 0.012 + fw, v));
    var o = mt(b * mix(0.45, 1.0, m), h + n * 0.0008 + m * 0.002, 0.8 + splash * 0.12);
    o.g = t.g * (1.0 - far);
    o.ao = mix(t.ao, 1.0, far);
    return o;
}

// Where single blades of a lawn are read (m). A place on the planet is a large number, too coarse for blades 2 mm wide, so
// this counts from the origin near the camera: that steps now and then, which nobody can see in blades.
var<private> g_blade_at: vec2f;

// Mown turf seen as a surface: the sward's tone wanders, paths are trodden thin, clover and seed heads fleck it, and close by
// it breaks up into blades.
fn lawn_mat(uv: vec2f, base: vec3f, fw: f32, wq: vec2f) -> Mt {
    let broad = fbm_aa(wq * 0.12, 4u, 312u, 0.12, fw);
    let patch_n = fbm_aa(wq * 1.1, 4u, 313u, 1.1, fw);
    let tuft = fbm_aa(wq * 9.0, 3u, 314u, 9.0, fw);
    let g = base * vec3f(0.62, 0.62, 0.5);
    var b = mix(g, g * vec3f(1.38, 1.18, 0.98), smoothstep(-0.35, 0.65, broad + 0.6 * patch_n));
    b *= 1.0 + 0.22 * tuft + 0.10 * patch_n;
    // straw thatch and worn earth
    b = mix(b, vec3f(0.115, 0.112, 0.052), 0.30 * smoothstep(0.35, 0.95, patch_n - 0.4 * broad + 0.35 * tuft));
    b = mix(b, vec3f(0.095, 0.078, 0.052), 0.6 * smoothstep(0.80, 1.1, patch_n + 0.5 * broad + 0.3 * tuft));
    // clover: darker, bluer islands
    b = mix(b, vec3f(0.030, 0.062, 0.022), 0.5 * smoothstep(0.35, 0.55, vn(wq * 0.55, 315u) + 0.3 * tuft));
    var h = tuft * 0.012;
    let near = 1.0 - smoothstep(0.003, 0.014, fw);
    if (near > 0.0) {
        // blades lie every way: two sets of short strokes, each bent by a noise
        let bend = vec2f(vn(wq * 13.0, 316u), vn(wq * 13.0, 317u)) * 0.05;
        let s1 = vn((g_blade_at + bend) * vec2f(420.0, 48.0), 318u);
        let s2 = vn((g_blade_at.yx + bend) * vec2f(390.0, 44.0), 319u);
        let s = max(s1, s2);
        b *= 1.0 + near * (0.75 * s - 0.12);
        h += near * s * 0.006;
    }
    var o = mt(b, h, 0.95);
    o.ao = 0.92;
    return o;
}

// The hollows of a road with lanes: wheels press them into the asphalt, so they lie along it, long and narrow, in the
// tracks, and the crown in the middle stays clear. (Round dips alone gave puddles joined like cells.) The last noise
// leaves the water's edge wide in one place and thin in the next. Some stretches are worn hollow and hold much water, others
// were laid well and hold next to none: with the same share everywhere all puddles were strips of one width. `wear`: road_wear.
fn road_low(dip: f32, uv: vec2f, wear: vec3f, half: f32, wq: vec2f, fw: f32) -> f32 {
    if (half < 0.8) { return dip * 0.8; }
    let long = vn(vec2f(uv.x * 0.24, uv.y * 0.62), 267u) * 0.5 + 0.5;
    let sunk = vn(wq * 0.083 + vec2f(3.7, 1.9), 277u);
    var ragged = 0.0;
    if (fw < 0.18) { ragged = vn(vec2f(uv.x * 1.1, uv.y * 2.9), 268u) * 0.045 * (1.0 - smoothstep(0.09, 0.18, fw)); }
    if (fw < 0.06) { ragged += vn(wq * 8.3, 269u) * 0.02 * (1.0 - smoothstep(0.03, 0.06, fw)); }
    let crown = 1.0 - smoothstep(0.0, 0.45, abs(uv.y) / half);
    return dip * 0.52 + long * 0.20 + wear.x * (0.11 + 0.13 * sunk) + 0.13 * sunk + 0.035 + ragged - crown * 0.05;
}

// How low a spot of a town surface lies, 0 a crest .. 1 the deepest hollow (puddle_cover fills them in that order):
// broad dips a few metres across that no road is laid without, then each surface's own: the gutters along the kerbs
// and the wheel ruts of a road, the joints between setts and slabs, the ruts of a dirt track. `h`: the material's
// relief (Mt.h), `layer` its packed dimensions.
// `wq`: the place in the world, so that a puddle runs on from one piece of a junction to the next.
fn town_lowness(mid: u32, uv: vec2f, h: f32, layer: u32, px: vec2f, wq: vec2f) -> f32 {
    let across = px.y;
    let fw = max(px.x, px.y);
    // (the finest unevenness only where a pixel can show it)
    var fine = 0.0;
    if (fw < 0.14) { fine = vn(wq * 3.7, 265u) * 0.10 * (1.0 - smoothstep(0.07, 0.14, fw)); }
    let dip = (vn(wq * 0.31, 261u) * 0.60 + vn(wq * 0.93, 262u) * 0.30 + fine) * 0.5 + 0.5;
    switch mid {
        case 43u: {
            let half = f32(layer >> 4u) * 0.125;
            let wear = road_wear(uv.y, half, f32(layer & 15u), across, lane_width(half, f32(layer & 15u)));
            return road_low(dip, uv, wear, half, wq, fw) + wear.y * 0.3 - h * 20.0;
        }
        case 66u: {
            let lanes = f32(layer & 15u);
            let lw = 2.7 + 0.15 * f32((layer >> 4u) & 7u);
            let wear = road_wear(uv.y, lanes * lw * 0.5, lanes, across, lw);
            return road_low(dip, uv, wear, lanes * lw * 0.5, wq, fw) - h * 20.0;
        }
        case 44u: { return dip * 0.72 + (1.0 - clamp(h / 0.02, 0.0, 1.0)) * 0.3; }
        case 46u: { return dip * 0.8 + (1.0 - clamp(h / 0.004, 0.0, 1.0)) * 0.22; }
        case 45u: { return dip * 0.6 + clamp(0.5 - h * 15.0, 0.0, 1.0) * 0.45; }
        default: { return dip * 0.7; }
    }
}

// The colour of a box, a bottle or a coat in a shop: mostly paper, board and dull print, now and then a loud one.
fn goods_colour(c: vec2f) -> vec3f {
    let a = h1(c, 256u);
    let b = h1(c, 257u);
    let hue = 0.5 + 0.5 * cos(6.2832 * (vec3f(0.0, 0.33, 0.67) + a));
    // most packaging is pale, brown or dark, a few things shout
    let box_ = mix(vec3f(0.62, 0.58, 0.50), vec3f(0.24, 0.17, 0.11), a) * (0.35 + 0.85 * b);
    return mix(box_, hue * hue * (0.18 + 0.35 * b) + 0.05, 0.12 + 0.5 * step(0.74, h1(c, 258u)));
}

// How far across a limb from `a` to `b` (radius `ra` to `rb`) the point is: under 1 inside it, and its sign the side.
fn limb(p: vec2f, a: vec2f, b: vec2f, ra: f32, rb: f32) -> vec2f {
    let ab = b - a;
    let t = clamp(dot(p - a, ab) / dot(ab, ab), 0.0, 1.0);
    let q = p - a - ab * t;
    let r = mix(ra, rb, t);
    return vec2f(length(q) / r, r);
}

// A dressed figure in a shop window, `x` from its middle and `y` over the stage, in metres: colour, and how much of
// the pixel it covers. Shop dummies as they are: white, grey or black, many without a head, the weight on one leg,
// one arm bent, in a coat, a jacket over a shirt, a dress or a jumper.
fn mannequin(x_: f32, y: f32, k: vec2f, soft: f32) -> vec4f {
    let kind = h1(k, 261u);
    let flip = select(-1.0, 1.0, h1(k, 275u) > 0.5);
    let turn = 0.25 * flip; // the light falls from the window's side of the figure
    let dress = kind > 0.62;
    let coat = kind < 0.26;
    let headless = h1(k, 276u) > 0.42;
    // the hips stand over the leg that carries, the shoulders lean back the other way
    let sway = flip * (0.028 * smoothstep(0.0, 0.95, y) - 0.036 * smoothstep(1.0, 1.42, y));
    let x = x_ - sway;
    let body_c = mix(vec3f(0.60, 0.58, 0.55), vec3f(0.045, 0.045, 0.05), step(0.72, h1(k, 277u)));
    let tone = h1(k, 262u);
    let top = mix(goods_colour(k + 3.0), vec3f(dot(goods_colour(k + 3.0), vec3f(0.3333))), 0.45) * 0.75;
    let low = mix(vec3f(0.035, 0.045, 0.075), vec3f(0.23, 0.20, 0.15), step(0.6, tone));
    let shirt = mix(vec3f(0.62, 0.61, 0.58), vec3f(0.10, 0.12, 0.17), step(0.65, h1(k, 278u)));
    var c = vec3f(0.0);
    var cover = 0.0;
    let p = vec2f(x, y);
    // legs: one straight, one with the knee let go
    let hem = select(select(0.90, 0.52 + 0.3 * tone, dress), 0.62, coat);
    for (var s = -1.0; s < 2.0; s += 2.0) {
        let loose = s * flip > 0.0;
        let foot = vec2f(s * select(0.085, 0.135, loose), 0.05);
        let knee = vec2f(s * select(0.082, 0.125, loose), 0.48);
        let hip = vec2f(s * 0.078, 0.90);
        let shin = limb(p, foot, knee, select(0.062, 0.034, dress), select(0.066, 0.050, dress));
        let thigh = limb(p, knee, hip, select(0.068, 0.050, dress), select(0.086, 0.075, dress));
        let l = select(thigh, shin, shin.x < thigh.x);
        let in_ = 1.0 - smoothstep(1.0 - soft / l.y, 1.0 + soft / l.y, l.x);
        if (in_ > cover && y > 0.0) {
            let across = clamp((x - mix(foot.x, hip.x, y / 0.9)) / l.y, -1.0, 1.0);
            let shade = 0.34 + 0.66 * max(dot(vec2f(across, sqrt(max(1.0 - across * across, 0.0))), vec2f(turn, 0.97)), 0.0);
            let shoe = y < 0.10 && !dress;
            c = select(select(low, body_c, dress), vec3f(0.05, 0.035, 0.028), shoe) * shade * (1.0 - 0.18 * select(sin(y * 46.0 + 5.0 * across) * smoothstep(0.35, 0.0, y), 0.0, dress));
            cover = in_;
        }
    }
    // the trunk by height: skirt or coat, waist, chest, slope of the shoulders, neck
    var w = 0.0;
    if (y >= hem && y < 1.06) {
        w = mix(select(select(0.150, 0.215, dress), 0.195, coat), select(0.140, 0.118, dress), smoothstep(hem, 1.06, y));
    } else if (y >= 1.06 && y < 1.34) {
        w = mix(select(0.140, 0.118, dress), select(0.182, 0.160, dress), smoothstep(1.06, 1.30, y));
    } else if (y >= 1.34 && y < 1.50) {
        w = mix(select(0.182, 0.160, dress), 0.052, pow(smoothstep(1.34, 1.49, y), 1.6));
    } else if (y >= 1.50 && y < select(1.58, 1.535, headless)) {
        w = 0.047;
    }
    if (w > 0.0) {
        let in_ = 1.0 - smoothstep(w - soft, w + soft, abs(x));
        if (in_ > 0.0) {
            let u = clamp(x / w, -1.0, 1.0);
            var g = select(top, body_c, y > 1.475);
            if (!dress && kind < 0.46 && y < 1.475) {
                // an open jacket or coat: lapels, and a shirt in the gap that narrows towards the button
                let gap = 0.075 * smoothstep(1.08, 1.45, y) + 0.010 + 0.05 * smoothstep(1.0, 0.6, y);
                g = select(g, shirt, abs(x) < gap && y > hem + 0.04);
                g *= 1.0 - 0.35 * step(abs(abs(x) - gap - 0.03 * smoothstep(1.15, 1.32, y) * smoothstep(1.46, 1.36, y)), 0.006);
            } else if (dress && abs(y - 1.06) < 0.018) {
                g *= 0.35; // a belt
            } else if (!dress && y > 0.98 && y < 1.02) {
                g *= 0.7; // the welt of a jumper
            }
            if (!dress && !coat && y < 0.96) { g = low; }
            let folds = sin(x * 58.0 + 1.6 * sin(y * 4.0 + kind * 20.0) + kind * 9.0) * select(0.07, 0.22, dress || coat) * smoothstep(1.1, 0.75, y) + 0.09 * sin(y * 34.0 + 9.0 * u + kind * 30.0) * smoothstep(1.25, 1.08, y) * smoothstep(0.95, 1.05, y);
            let shade = 0.30 + 0.70 * max(dot(vec2f(u, sqrt(max(1.0 - u * u, 0.0))), vec2f(turn, 0.97)), 0.0);
            c = mix(c, g * shade * (1.0 + folds), in_);
            cover = max(cover, in_);
        }
    }
    // arms: one down, one bent with the hand on the hip or held before the body
    for (var s = -1.0; s < 2.0; s += 2.0) {
        let bent = s * flip < 0.0 && h1(k, 279u) > 0.3;
        let sh = vec2f(s * select(0.172, 0.150, dress), 1.37);
        let elbow = vec2f(s * select(0.215, 0.275, bent), 1.10);
        let hand = select(vec2f(s * 0.222, 0.84), vec2f(s * 0.150, 1.00), bent);
        let up = limb(p, sh, elbow, 0.048, 0.040);
        let fore = limb(p, elbow, hand, 0.039, 0.026);
        let l = select(up, fore, fore.x < up.x);
        let in_ = 1.0 - smoothstep(1.0 - soft / l.y, 1.0 + soft / l.y, l.x);
        if (in_ > 0.0) {
            let bare = distance(p, hand) < 0.075 || (dress && y < 1.25);
            let shade = 0.38 + 0.62 * sqrt(max(1.0 - l.x * l.x, 0.0));
            c = mix(c, select(top, body_c, bare) * shade * 0.92, in_);
            cover = max(cover, in_);
        }
    }
    if (!headless) {
        // an egg with the hint of a face, no features
        let q = vec2f(x / 0.076, (y - 1.665) / 0.112);
        let e = length(vec2f(q.x * (1.0 + 0.16 * smoothstep(0.2, -1.0, q.y)), q.y));
        let in_ = 1.0 - smoothstep(1.0 - soft / 0.08, 1.0 + soft / 0.08, e);
        let shade = 0.32 + 0.68 * max(dot(vec3f(q, sqrt(max(1.0 - dot(q, q), 0.0))), normalize(vec3f(turn, 0.45, 0.85))), 0.0);
        c = mix(c, body_c * shade * (1.0 - 0.22 * exp(-40.0 * (q.y - 0.12) * (q.y - 0.12)) * step(abs(q.x), 0.75)), in_);
        cover = max(cover, in_);
    }
    return vec4f(c, cover * step(0.0, y));
}

// The entrance hall of an office block or tower, one long room behind all its panes: a floor of polished slabs, a row
// of columns, seats and plants near the glass, a desk, and a stone wall with the lifts at the back.
// `o` = where the ray enters (x along the front, y over the floor), `d` its way (along, up, in), `high` = the ceiling,
// `sky` = daylight at the glass, `sun` = sunshine and `l` its way in the same frame, `fw` = metres to a pixel.
fn hall_room(o: vec3f, d: vec3f, high: f32, glass_top: f32, sky: vec3f, sun: vec3f, l: vec3f, lamp: vec3f, fw: f32) -> vec3f {
    let deep = 7.0;
    let look = g_house;
    let ty = select(-o.y / d.y, (high - o.y) / d.y, d.y > 0.0);
    let tz = deep / d.z;
    let t = min(abs(ty), tz);
    let p = o + d * t;
    let f = fw * (1.0 + p.z * 0.15);
    let stone = mix(vec3f(0.60, 0.57, 0.52), vec3f(0.33, 0.34, 0.35), step(0.6, look.x));
    let timber = mix(vec3f(0.27, 0.16, 0.085), vec3f(0.42, 0.29, 0.17), look.y);
    // rows of thin lights along the ceiling
    var c = vec3f(0.74, 0.73, 0.70);
    var glow = 0.0;
    var mirror = vec3f(0.0);
    let back_lit = sky * 0.07 + lamp * 0.85;
    if (t == tz) {
        // slabs of stone, a stretch of timber behind the desk, and the lifts in pairs
        let slab = vec2f(floor(p.x / 1.5), floor(p.y / 1.0));
        c = stone * (0.90 + 0.16 * h1(slab, 290u)) * (0.94 + 0.12 * vn(p.xy * vec2f(1.6, 5.0), 291u));
        c *= 1.0 - 0.45 * max(part_every(p.x, 0.0, 0.012, 1.5, f), part_every(p.y, 0.0, 0.012, 1.0, f));
        let bay = 15.0;
        let b = p.x - floor(p.x / bay) * bay;
        if (b < 6.0) {
            c = timber * (0.85 + 0.3 * h1(vec2f(floor(p.x / 0.12), 0.0), 292u)) * (1.0 - 0.6 * part_every(p.x, 0.0, 0.03, 0.12, f));
            // the name of the house as a strip of light letters
            let w = abs(b - 3.0);
            let letter = floor((b - 1.9) / 0.17);
            let ink = step(0.12, h1(vec2f(letter, floor(p.x / bay)), 293u)) * part_every(b - 1.9, 0.025, 0.14, 0.17, f);
            c = mix(c, vec3f(0.80, 0.78, 0.72), ink * step(w, 1.1) * part_in(p.y, 2.05, 2.24, f));
        } else if (b > 8.0 && b < 13.6 && p.y < 2.55) {
            let q = (b - 8.0) - floor((b - 8.0) / 1.9) * 1.9;
            let leaf = part_in(q, 0.35, 1.45, f) * part_in(p.y, 0.0, 2.2, f);
            let round_ = part_in(q, 0.25, 1.55, f) * part_in(p.y, 0.0, 2.3, f);
            c = mix(c, vec3f(0.16, 0.16, 0.165), round_);
            let steel = vec3f(0.44, 0.45, 0.46) * (0.80 + 0.35 * smoothstep(0.3, 1.9, p.y) + 0.10 * sin(q * 9.0 + look.z * 6.0));
            c = mix(c, steel * (1.0 - 0.7 * part_in(q, 0.892, 0.908, f)), leaf);
            glow = 0.9 * part_in(q, 0.80, 1.0, f) * part_in(p.y, 2.36, 2.44, f);
        }
        // light let into the ceiling washes down the wall
        c *= 0.75 + 0.75 * exp(-(high - p.y) * 1.3);
    } else if (d.y > 0.0) {
        glow = 2.4 * part_every(p.x, 0.3, 2.1, 2.4, f) * part_every(p.z, 0.70, 0.80, 1.4, f);
    } else {
        let tile = floor(p.xz / 0.9);
        c = mix(vec3f(0.33, 0.31, 0.28), vec3f(0.12, 0.12, 0.125), step(0.5, look.z)) * (0.92 + 0.14 * h1(tile, 294u));
        c *= 1.0 - 0.35 * max(part_every(p.x, 0.0, 0.01, 0.9, f), part_every(p.z, 0.0, 0.01, 0.9, f));
        // what the polish shows: the ceiling's lights, and the wall at the back
        let r = vec3f(d.x, -d.y, d.z);
        let up = high / r.y;
        let far = (deep - p.z) / r.z;
        let F = 0.05 + 0.95 * pow(1.0 - clamp(r.y, 0.0, 1.0), 5.0);
        if (up < far) {
            let q = p + r * up;
            mirror = F * (lamp * (0.5 + 2.4 * part_every(q.x, 0.3, 2.1, 2.4, f * 3.0) * part_every(q.z, 0.68, 0.82, 1.4, f * 3.0)));
        } else {
            mirror = F * stone * back_lit;
        }
    }
    // daylight falls off quickly; the lamps do the rest
    let into = p.z / deep;
    var got = c * (sky * 0.40 * (1.0 - 0.85 * smoothstep(0.0, 1.0, into)) + lamp * 0.85) + lamp * glow + mirror;
    if (l.z > 0.02) {
        let y = p.y + l.y * (p.z / l.z);
        let lit = smoothstep(-0.02, 0.02, glass_top - y - 0.02 * p.z) * step(0.0, y);
        got += c * sun * (lit * select(max(l.y, 0.0), l.z, t == tz) * select(0.0, 1.0, d.y < 0.0 || t == tz) + 0.05 * l.z * (1.0 - 0.6 * into));
    }
    // what stands in the hall, from the back to the glass
    // the desk, a block of stone with a dark top, a screen and a lamp's glow at its foot
    {
        let s = 5.1 / d.z;
        let q = o + d * s;
        let b = q.x - floor(q.x / 15.0) * 15.0 - 3.0;
        if (s < t && abs(b) < 1.7 && q.y < 1.42) {
            let day = sky * 0.16 + lamp * 0.8;
            if (q.y < 1.08) {
                let top = part_in(q.y, 1.03, 1.08, f);
                got = mix(mix(stone, timber, step(0.5, look.y)) * (0.75 + 0.35 * q.y), vec3f(0.05), top) * day + lamp * 0.5 * part_in(q.y, 0.05, 0.10, f);
            } else if (abs(abs(b) - 0.75) < 0.27) {
                got = vec3f(0.035) * day;
            }
        }
    }
    // columns
    {
        let s = 3.3 / d.z;
        let q = o + d * s;
        let x = (q.x / 7.5 - floor(q.x / 7.5) - 0.5) * 7.5 / 0.34;
        if (s < t && abs(x) < 1.0) {
            let m = sqrt(max(1.0 - x * x, 0.0));
            let col = mix(vec3f(0.66, 0.64, 0.60), stone, step(0.5, look.z));
            got = col * (sky * 0.34 * (0.15 + 0.85 * m) + lamp * (0.45 + 0.35 * abs(x)) + sun * 0.03);
        }
    }
    // seats round a low table, and plants in tubs, turn about
    {
        let s = 1.7 / d.z;
        let q = o + d * s;
        let k = floor(q.x / 5.0);
        let x = q.x - (k + 0.5) * 5.0 - 0.8 * (h1(vec2f(k, 0.0), 295u) - 0.5);
        let light = sky * 0.42 + lamp * 0.7 + sun * 0.10;
        if (s < t && q.y < 2.4) {
            if (h1(vec2f(k, 1.0), 296u) > 0.42) {
                var cloths = array<vec3f, 5>(vec3f(0.09, 0.10, 0.12), vec3f(0.30, 0.14, 0.07), vec3f(0.40, 0.37, 0.32), vec3f(0.08, 0.15, 0.14), vec3f(0.17, 0.095, 0.055));
                let cloth = cloths[u32(fract(look.x * 7.0 + look.z * 3.0) * 4.99)];
                let a = abs(abs(x) - 1.15);
                if (a < 0.42 && q.y > 0.12 && q.y < 0.78 - 0.5 * max(a - 0.34, 0.0)) {
                    // an armchair: arms, a seat pushed in between, the back above it
                    let arm = step(0.30, a);
                    let high_ = select(q.y, q.y - 0.12, arm > 0.5);
                    if (arm < 0.5 || q.y < 0.60) {
                        got = cloth * light * (0.55 + 0.75 * smoothstep(0.1, 0.75, high_)) * (1.0 - 0.45 * part_in(q.y, 0.40, 0.44, f) * (1.0 - arm)) * (1.0 - 0.4 * smoothstep(0.26, 0.30, a) * (1.0 - arm));
                    }
                } else if (a < 0.36 && a > 0.32 && q.y < 0.12) {
                    got = vec3f(0.05) * light;
                } else if (abs(x) < 0.5 && abs(q.y - 0.38) < 0.02) {
                    got = timber * 1.4 * light;
                } else if (abs(abs(x) - 0.38) < 0.015 && q.y < 0.37) {
                    got = vec3f(0.05) * light;
                }
            } else {
                let y = q.y - 0.55;
                if (abs(x) < 0.26 + 0.05 * q.y && y < 0.0) {
                    got = mix(vec3f(0.50, 0.49, 0.46), vec3f(0.06), step(0.5, look.x)) * light * (0.45 + 0.55 * sqrt(max(1.0 - x * x * 9.0, 0.0)));
                } else if (y >= 0.0) {
                    // long leaves that rise from the tub and bend over
                    var leaf = 0.0;
                    var shade = 1.0;
                    for (var j = 0; j < 9; j++) {
                        let h = h1(vec2f(k, f32(j)), 298u);
                        let lean = (f32(j) - 4.0) * 0.17 + 0.12 * (h - 0.5);
                        let tall = 1.75 - 0.9 * abs(lean) - 0.35 * h;
                        let v = y / tall;
                        if (v < 1.0) {
                            let wide = 0.075 * sqrt(v) * (1.0 - v) * 2.2 + 0.006;
                            let off = abs(x - lean * v * v * 1.25 - lean * 0.15);
                            let in_ = 1.0 - smoothstep(wide - f, wide + f, off);
                            if (in_ > 0.3) { shade = (0.55 + 0.7 * h) * (0.6 + 0.6 * v) * (1.0 - 0.35 * step(off, 0.006)); }
                            leaf = max(leaf, in_);
                        }
                    }
                    got = mix(got, vec3f(0.055, 0.12, 0.035) * light * shade * 1.4, leaf);
                }
            }
        }
    }
    return got;
}

// What is on the glass of a shop window: the haze of hands and of a wet cloth, and in some panes a sheet with the hours
// and a few stickers beside it. True where paper covers the glass.
fn shop_glass(s: ptr<function, Surface>, uv: vec2f, layer: u32, fw: f32) -> bool {
    let size = vec2f(max(f32(layer) * 0.1, 0.4), max(floor(uv.y) * 0.1, 0.4));
    let p = fract(uv) / 0.98 * size;
    let who = vec2f(floor(uv.x), floor(g_house.x * 97.0));
    // the cloth went round in arcs; hands and noses touch the glass at one height
    let c = p - vec2f(size.x * h1(who, 327u), -0.4);
    let arc = vn(vec2f(length(c) * 16.0, atan2(c.x, c.y) * 1.6 + who.x), 328u) * (1.0 - smoothstep(0.02, 0.05, fw));
    let touch = smoothstep(0.35, 0.75, vn(p * 5.0 + who * 3.0, 329u)) * smoothstep(0.35, 0.75, p.y) * smoothstep(1.35, 0.95, p.y);
    (*s).albedo += vec3f(0.30, 0.29, 0.27) * (0.035 * smoothstep(0.1, 0.8, arc) + 0.05 * touch);
    (*s).rough += 0.05 * touch;
    if (size.y < 1.5 || h1(who, 330u) < 0.55) { return false; }
    let side = select(0.14, size.x - 0.14, h1(who, 331u) > 0.5);
    let q = p - vec2f(side, 1.02);
    let ink = goods_colour(who + 5.0);
    if (abs(q.x) < 0.075 && abs(q.y) < 0.105) {
        // seven lines of hours under a coloured head
        let line = (q.y + 0.09) / 0.02;
        var a = vec3f(0.62, 0.61, 0.57);
        if (q.y > 0.06) { a = mix(ink, vec3f(0.05), 0.35); }
        else if (line > 0.0) { a = mix(a, vec3f(0.10), (1.0 - smoothstep(0.004, 0.012, fw)) * step(abs(fract(line) - 0.5), 0.2) * (step(abs(q.x + 0.042), 0.018) + step(abs(q.x - 0.032), 0.028))); }
        (*s).albedo = a;
        (*s).rough = 0.45;
        return true;
    }
    let k = floor((q.x + 0.09) / 0.06);
    let e = vec2f(q.x + 0.09 - (k + 0.5) * 0.06, q.y + 0.15);
    if (k >= 0.0 && k < 3.0 && abs(e.x) < 0.025 && abs(e.y) < 0.017 && h1(who + vec2f(k, 0.0), 332u) > 0.3) {
        let d = goods_colour(who + vec2f(k * 7.0, 3.0));
        (*s).albedo = mix(mix(d, vec3f(0.60), 0.35), vec3f(0.62, 0.61, 0.58), step(length(e / vec2f(0.015, 0.009)), 1.0));
        (*s).rough = 0.3;
        return true;
    }
    return false;
}

// A shoe from the side, `p` from the middle of its sole, 0.28 m long. What it is follows from `k`: trainers, laced shoes,
// heels, or (`boots`) ankle boots. a = 1 where there is one.
fn shoe(p_in: vec2f, k: vec2f, boots: bool) -> vec4f {
    let s = p_in.x / 0.28 * select(-1.0, 1.0, h1(k, 362u) > 0.3) + 0.5; // 0 the heel, 1 the toe
    if (s < 0.0 || s > 1.0 || p_in.y < 0.0) { return vec4f(0.0); }
    let kind = h1(k, 363u);
    let sport = !boots && kind < 0.42;
    let heels = !boots && kind > 0.74;
    let lift = select(0.0, 0.070 * (1.0 - smoothstep(0.12, 0.66, s)), heels);
    let round_ = sqrt(max(1.0 - pow(max(s - 0.72, 0.0) / 0.28, 2.0), 0.0)) * sqrt(min(s / 0.05, 1.0));
    let shaft = select(select(0.034, 0.052, sport), 0.150, boots) * (1.0 - smoothstep(0.30, select(0.66, 0.52, boots), s));
    let dip = select(0.0, 0.026 * smoothstep(0.10, 0.30, s) * (1.0 - smoothstep(0.45, 0.70, s)), heels);
    let top = (0.050 + shaft - dip) * round_;
    let y = p_in.y - lift;
    let hue = h1(k, 364u);
    let leather = mix(vec3f(0.20, 0.10, 0.05), vec3f(0.035, 0.03, 0.03), step(0.45, hue));
    if (heels && s < 0.07 && y < 0.0) { return vec4f(leather * 0.6, 1.0); }
    if (y < 0.0 || y > top) { return vec4f(0.0); }
    let sole = select(0.010, 0.024, sport);
    if (y < sole) { return vec4f(select(vec3f(0.05, 0.045, 0.04), vec3f(0.58, 0.57, 0.54), sport), 1.0); }
    var c = leather;
    if (sport) {
        c = mix(vec3f(0.58, 0.57, 0.55), goods_colour(k + 5.0), step(0.45, hue));
        // (a stripe on the side, the laces)
        c = mix(c, goods_colour(k + 9.0) * 0.8, step(abs(s - 0.46 - (y - 0.045) * 3.0), 0.05));
    } else if (heels) {
        c = mix(leather, goods_colour(k + 5.0), step(0.6, hue));
    }
    c = mix(c, c * 0.4 + vec3f(0.06), step(abs(s - 0.58 + y * 1.8), 0.05) * step(0.045, y) * select(1.0, 0.0, heels));
    return vec4f(c * (0.55 + 0.65 * smoothstep(0.0, 1.0, (y - sole) / max(top - sole, 0.01))), 1.0);
}

// Cut flowers in a bucket, `p` from the middle of its foot, about 0.5 m high. a = 1 where there is something.
fn bouquet(p: vec2f, k: vec2f) -> vec4f {
    if (abs(p.x) > 0.17 || p.y < 0.0 || p.y > 0.56) { return vec4f(0.0); }
    if (p.y < 0.20) {
        if (abs(p.x) > 0.075 + 0.14 * p.y) { return vec4f(0.0); }
        let tin = mix(vec3f(0.30, 0.31, 0.32), vec3f(0.07, 0.075, 0.075), step(0.6, h1(k, 365u)));
        return vec4f(tin * (1.15 - 6.0 * abs(p.x + 0.02)) * select(1.0, 1.4, p.y > 0.19), 1.0);
    }
    let q = (p - vec2f(0.0, 0.36)) / vec2f(0.165, 0.18);
    let edge = length(q) + 0.22 * (vn(p * 26.0 + k * 5.0, 366u) - 0.5);
    if (edge > 1.0) { return vec4f(0.0); }
    // heads in rows that lie over each other, leaves between them
    let size = mix(0.036, 0.062, h1(k, 367u));
    let row = floor(p.y / size);
    let gx = p.x / size + 0.5 * fract(row * 0.5) * 2.0;
    let one = vec2f(floor(gx) + k.x * 7.0, row + k.y * 3.0);
    let e = vec2f(fract(gx) - 0.5 + 0.3 * (h1(one, 368u) - 0.5), fract(p.y / size) - 0.5 + 0.3 * (h1(one, 369u) - 0.5));
    let green = mix(vec3f(0.035, 0.075, 0.02), vec3f(0.09, 0.14, 0.05), vn(p * 60.0 + k, 370u)) * (0.5 + 0.8 * q.y * 0.5 + 0.25);
    let r = length(e);
    if (p.y < 0.29 || r > 0.46 || h1(one, 371u) < 0.18) { return vec4f(green, 1.0); }
    var sorts = array<vec3f, 6>(vec3f(0.62, 0.05, 0.07), vec3f(0.62, 0.27, 0.36), vec3f(0.64, 0.62, 0.55), vec3f(0.66, 0.42, 0.05), vec3f(0.30, 0.16, 0.46), vec3f(0.64, 0.24, 0.07));
    let hue = sorts[u32(h1(k, 372u) * 5.99)];
    let petal = 0.75 + 0.25 * cos(atan2(e.y, e.x) * 5.0 + h1(one, 373u) * 6.0);
    return vec4f(mix(hue * petal * (0.55 + 0.9 * r), select(hue * 0.5, vec3f(0.45, 0.28, 0.04), hue.x > 0.63), step(r, 0.10)) * (0.80 + 0.35 * q.y), 1.0);
}

// Goods on shelves: `x` along them, `y` over the lowest board, `fw` = metres to a pixel. Stretches of one product side
// by side, boxes and jars and bottles, a price strip along each board. `stock`: 0 all sorts, 1 folded clothes, 2 books,
// 3 bread, 5 shoes, 6 pot plants.
fn shelf_goods(x: f32, y: f32, key: f32, fw: f32, stock: i32) -> vec3f {
    let pitch = 0.38;
    let sh = floor(y / pitch);
    let v = y - sh * pitch;
    let kin = vec2f(floor(x / 0.55), sh + key * 11.0);
    let r = h1(kin, 270u);
    let per = mix(0.075, 0.20, r * r);
    let g = floor(x / per);
    let one = vec2f(g, sh + key * 11.0);
    let kind = h1(kin, 271u);
    let high = pitch * mix(0.42, 0.84, h1(kin, 272u)) * (1.0 - 0.10 * step(0.8, h1(one, 273u)));
    let u = abs(fract(x / per) - 0.5) * 2.0;
    let back = vec3f(0.085, 0.080, 0.075) * (0.45 + 1.2 * v);
    if (stock > 0) {
        let board = mix(vec3f(0.30, 0.20, 0.12), vec3f(0.50, 0.48, 0.45), step(0.5, h1(vec2f(key, 1.0), 277u)));
        if (v > pitch - 0.03) { return board; }
        var b = board * (0.30 + 0.9 * v);
        var mean = vec3f(0.20, 0.18, 0.17);
        if (stock == 1) {
            // piles, each piece a fold with its shadow below
            let pile = vec2f(floor(x / 0.36), sh + key * 11.0);
            let n = floor(2.0 + 5.0 * h1(pile, 309u));
            let w = abs(fract(x / 0.36) - 0.5);
            let i = floor(v / 0.042);
            if (w < 0.41 + 0.02 * h1(vec2f(i, pile.x), 310u) && i < n) {
                let dye = goods_colour(vec2f(pile.x, pile.y + floor(i / 2.0)));
                b = mix(dye, vec3f(lum(dye)), 0.5) * 1.1 * (0.45 + 0.65 * smoothstep(0.0, 0.4, fract(v / 0.042)));
            }
        } else if (stock == 2) {
            mean = vec3f(0.19, 0.14, 0.12);
            let g2 = floor(x / 0.034);
            let bk = vec2f(g2, sh + key * 11.0);
            let tall = mix(0.18, 0.31, 0.6 * h1(vec2f(floor(g2 / 9.0), bk.y), 311u) + 0.4 * h1(bk, 312u));
            let w = abs(fract(x / 0.034) - 0.5);
            if (v < tall && h1(vec2f(floor(g2 / 5.0), bk.y), 313u) > 0.06) {
                let hue = 0.5 + 0.5 * cos(6.2832 * (vec3f(0.0, 0.33, 0.67) + h1(bk, 314u)));
                b = mix(vec3f(0.50, 0.47, 0.40), mix(vec3f(lum(hue * hue)), hue * hue, 0.55) * 0.24 + 0.02, step(0.35, h1(bk, 315u))) * (0.45 + 0.75 * sqrt(1.0 - 3.6 * w * w));
                b = mix(b, vec3f(0.55, 0.48, 0.32), 0.6 * step(abs(v / tall - 0.72), 0.07));
            }
        } else if (stock == 5) {
            // single shoes on boards close over each other, their boxes in the lowest rows
            mean = board * 0.55;
            if (sh < 2.0) {
                let bx = vec2f(floor(x / 0.33), sh * 3.0 + floor(v / 0.115) + key * 11.0);
                if (v < 0.345) {
                    let e = min(0.5 - abs(fract(x / 0.33) - 0.5), (0.5 - abs(fract(v / 0.115) - 0.5)) * 0.35);
                    b = mix(mix(vec3f(0.50, 0.44, 0.36), goods_colour(vec2f(floor(bx.x / 4.0), key)), 0.65), vec3f(0.58, 0.57, 0.54), step(0.75, h1(bx, 374u)));
                    b *= (0.72 + 0.2 * h1(bx, 375u)) * mix(0.35, 1.0, smoothstep(0.0, 0.02, e));
                    b = mix(b, vec3f(0.62, 0.61, 0.58), step(abs(fract(x / 0.33) - 0.72), 0.14) * step(abs(fract(v / 0.115) - 0.5), 0.26));
                    mean = vec3f(0.34, 0.31, 0.27);
                }
            } else {
                let deck = floor(v / 0.19);
                let y2 = v - 0.19 * deck;
                if (y2 > 0.176) { return board; }
                let one5 = vec2f(floor(x / 0.36), sh * 2.0 + deck + key * 11.0);
                let sh5 = shoe(vec2f((fract(x / 0.36) - 0.5) * 0.36, y2), vec2f(floor(one5.x / 2.0), one5.y), false);
                b = mix(board * (0.45 + 2.0 * y2), sh5.rgb, sh5.a);
            }
        } else if (stock == 6) {
            mean = vec3f(0.09, 0.12, 0.055);
            let one6 = vec2f(floor(x / 0.34), sh + key * 11.0);
            let q6 = vec2f((fract(x / 0.34) - 0.5) * 0.34, v);
            if (v < 0.11) {
                if (abs(q6.x) < 0.05 + 0.2 * v) { b = mix(vec3f(0.34, 0.15, 0.09), vec3f(0.50, 0.48, 0.44), step(0.5, h1(one6, 376u))) * (1.15 - 7.0 * abs(q6.x)); }
            } else {
                let leaf = pot_plant(q6 - vec2f(0.0, 0.10), 0.23, one6);
                b = mix(b, leaf.rgb * 1.3, leaf.a);
            }
        } else {
            mean = vec3f(0.27, 0.16, 0.075);
            // a tray or basket to every 0.6 m, each with one sort: big round loaves, rolls in a heap, tin loaves, sticks
            // stood on end (4: in the window they lie), or what the morning has left of them
            let bin = floor(x / 0.6);
            let kin3 = vec2f(bin, sh + key * 11.0);
            let bx = x - (bin + 0.5) * 0.6;
            let sort = h1(kin3, 316u);
            let few = h1(kin3, 318u);
            let sticks = sort > 0.68 && sort < 0.88;
            var long = 0.10;
            var tall = 0.042;
            var rows = 3.0;
            if (sort < 0.30) { long = 0.27; tall = 0.115; rows = 1.0; }
            else if (sort > 0.88) { long = 0.17; tall = 0.075; rows = 1.0; }
            else if (sort > 0.52 && !sticks) { long = 0.145; tall = 0.13; rows = 1.0; }
            else if (sticks && stock == 4) { long = 0.52; tall = 0.055; rows = 2.0; }
            let tint_ = h1(kin3, 319u);
            if (sticks && stock != 4) {
                // sticks lean in a basket
                let lean = bx + 0.10 * (v - 0.1) * (tint_ - 0.5) * 3.0;
                let n = floor(lean / 0.062);
                let one3 = vec2f(n + 9.0 * bin, kin3.y);
                let e = abs(fract(lean / 0.062) - 0.5) * 2.1;
                if (abs(bx) < 0.24 && v < 0.27 + 0.07 * h1(one3, 317u) && e < 1.0 && h1(one3, 320u) > 0.2) {
                    b = mix(vec3f(0.50, 0.29, 0.11), vec3f(0.30, 0.14, 0.05), h1(one3, 317u)) * (0.45 + 0.70 * sqrt(1.0 - e * e)) * (1.0 + 0.30 * step(0.7, fract((v + bx * 0.5) / 0.055)));
                }
            } else {
                let row = clamp(floor(v / (tall * 1.55)), 0.0, rows - 1.0);
                let lx = (bx + 0.29) / long + 0.5 * row;
                let one3 = vec2f(floor(lx) + 9.0 * bin, kin3.y + row * 3.0);
                let own = h1(one3, 317u);
                let size = 0.84 + 0.22 * h1(one3, 321u);
                let q = vec2f((fract(lx) - 0.5) * 2.05 + 0.16 * (own - 0.5), (v - tall * (0.62 + 1.45 * row)) / (tall * size));
                // (tin loaves are square below and round on top)
                let e = select(length(q), max(abs(q.x) * 1.08, length(vec2f(q.x * 0.72, max(q.y, 0.0) + 0.25 * step(q.y, 0.0)))), tall > 0.12);
                // a heap is higher in its middle, and some are sold
                let there = abs(bx) < 0.27 - 0.075 * row && h1(one3, 320u) > select(0.06 + 0.25 * few, 0.55, sort > 0.88);
                if (e < 1.0 && there) {
                    let bake = mix(mix(vec3f(0.52, 0.31, 0.12), vec3f(0.40, 0.25, 0.13), tint_), vec3f(0.21, 0.095, 0.04), own * 0.8);
                    b = bake * (0.42 + 0.72 * sqrt(max(1.0 - e * e, 0.0))) * (0.85 + 0.3 * smoothstep(-0.8, 0.8, q.y));
                    // cuts in the crust, flour on some sorts
                    b *= 1.0 + 0.55 * step(0.78, fract(q.x * 1.3 + q.y * 0.5 + own)) * step(e, 0.72);
                    b = mix(b, vec3f(0.60, 0.55, 0.47), 0.45 * step(0.6, tint_) * smoothstep(0.9, 0.2, e) * smoothstep(-0.2, 0.6, q.y));
                }
            }
            // the rim of the basket or tray, and its price on a card
            if (v < 0.045 && abs(bx) < 0.285) {
                b = mix(vec3f(0.30, 0.20, 0.10), vec3f(0.16, 0.10, 0.05), step(0.5, fract(x / 0.03 + 0.5 * floor(v / 0.012))));
                if (few > 0.5 && tint_ > 0.3) { b = vec3f(0.34, 0.34, 0.33); }
            }
            if (abs(bx - 0.10) < 0.042 && v > 0.008 && v < 0.066) { b = mix(vec3f(0.60, 0.58, 0.53), vec3f(0.07), step(abs(v - 0.036), 0.012) * step(abs(bx - 0.10), 0.026)); }
        }
        b *= 1.0 - 0.35 * smoothstep(pitch * 0.5, pitch, v);
        return mix(b, mean, smoothstep(0.04, 0.12, fw));
    }
    var c = back;
    // bottles draw in towards the neck
    var wide = 0.93;
    if (kind > 0.62) { wide = 0.80 * mix(1.0, 0.36, smoothstep(0.58, 0.74, v / high)); }
    // (a shop in the middle of its day: a hole where the last ones went, some pushed back, a box turned or taken for a
    // taller one)
    let hole = h1(vec2f(floor(x / (per * 3.0)), one.y), 291u) < 0.13;
    let own = h1(one, 292u);
    let turned = kind <= 0.62 && own > 0.86;
    if (turned) { wide = 0.62; }
    let deep = select(1.0, 0.62, fract(own * 7.0) < 0.22);
    if (v < high * (1.0 - 0.12 * fract(own * 13.0) * step(0.55, kind)) && u < wide && !hole && h1(one, 274u) > 0.07) {
        c = goods_colour(select(kin, one, h1(kin, 275u) > 0.82));
        let l = v / high;
        let across = (fract(x / per) - 0.5) * 2.0;
        let ink = goods_colour(kin + 31.0);
        // (small print: gone before it is finer than a pixel)
        let fine = 1.0 - smoothstep(0.004, 0.012, fw);
        let style = h1(kin, 323u);
        if (kind > 0.62) {
            let bend = sqrt(max(1.0 - u * u / (wide * wide), 0.0));
            c *= 0.42 + 0.68 * bend;
            // a cap, a label with a mark and lines of print, light down one side of the glass
            if (l > 0.90) { c = mix(ink, vec3f(0.05), step(0.5, style)) * (0.5 + 0.6 * bend); }
            let ly = (l - 0.13) / 0.40;
            if (ly > 0.0 && ly < 1.0) {
                var p = mix(vec3f(0.62, 0.60, 0.54), mix(ink, vec3f(0.08, 0.07, 0.06), 0.4), step(0.72, style));
                // (the mark: a band, a tall shape, a crest or none)
                let w = vec2f(across, ly - 0.68);
                let sort = floor(h1(kin, 333u) * 4.0);
                let mark = select(select(select(0.0, step(abs(w.x) + 2.6 * abs(w.y), 0.42), sort == 2.0), step(max(abs(w.x) * 2.2, abs(w.y) * 2.6), 0.42), sort == 1.0), step(abs(w.y), 0.13), sort == 0.0);
                p = mix(p, ink * 0.8, min(mark + step(0.93, ly), 1.0));
                p = mix(p, vec3f(0.12), 0.65 * fine * step(ly, 0.40) * step(0.5, fract(ly * 8.0)) * step(abs(across), 0.35 + 0.25 * fract(floor(ly * 8.0) * 0.618)));
                c = p * (0.45 + 0.6 * bend);
            } else {
                c += vec3f(0.16) * fine * step(abs(across + 0.5 * wide), 0.07);
            }
        } else {
            // the face of a box: a band of another colour, or a picture under a name, or two halves
            let at = mix(0.35, 0.65, r);
            let pale = mix(ink, vec3f(0.62, 0.60, 0.55), 0.5);
            var name_at = at;
            if (style < 0.4) {
                c = mix(c, pale, step(abs(l - at), 0.17));
            } else if (style < 0.75) {
                name_at = 0.80;
                c = mix(c, pale, step(l, 0.66));
                c = mix(c, mix(goods_colour(kin + 47.0), ink, 0.4), step(length(vec2f(across * 0.9 + 0.15 * sin(l * 11.0), (l - 0.34) * 2.6)), 0.55));
            } else {
                name_at = 0.60;
                c = mix(c, ink, step(l + 0.25 * across, 0.45));
            }
            let word = step(0.22, h1(vec2f(floor(across * 5.0), kin.x + kin.y), 324u));
            c = mix(c, select(vec3f(0.06), vec3f(0.66, 0.64, 0.58), lum(c) < 0.16), 0.8 * step(abs(l - name_at), 0.045) * step(u, 0.62) * mix(0.7, word, fine));
            c = mix(c, vec3f(0.15), 0.45 * fine * step(abs(l - name_at + 0.11), 0.025) * step(u, 0.45));
            c *= 1.0 - 0.35 * smoothstep(0.80, 0.93, u);
            // (its plain side)
            if (turned) { c = goods_colour(kin) * 0.6; }
        }
        c *= deep * (0.88 + 0.24 * fract(own * 29.0));
        // what stands under the next board is in its shade
        c *= 1.0 - 0.45 * smoothstep(pitch * 0.5, pitch, v);
    } else {
        // the row behind it, in the shade; where a sort has nearly gone one sees the back of the shelf
        let g2 = x / per + 0.43;
        let two = vec2f(floor(g2), one.y);
        let u2 = abs(fract(g2) - 0.5) * 2.0;
        if (v < high * 0.94 && u2 < wide * 0.94 && h1(vec2f(floor(x / (per * 5.0)), one.y), 325u) > 0.38 && h1(two, 326u) > 0.12) {
            c = goods_colour(select(kin, two, h1(kin, 275u) > 0.82)) * 0.36 * (1.0 - 0.5 * u2 * u2) * (1.0 - 0.5 * smoothstep(pitch * 0.4, pitch, v));
        }
    }
    // the board, with its strip of prices: a card to every sort, a few of them yellow
    let edge = step(pitch - 0.035, v);
    c = mix(c, vec3f(0.40, 0.395, 0.38), edge);
    let card = step(abs(fract(x / 0.55) * 0.55 - 0.12 - 0.2 * r), 0.026) * step(pitch - 0.031, v) * step(v, pitch - 0.004);
    c = mix(c, select(vec3f(0.66, 0.65, 0.62), vec3f(0.62, 0.50, 0.12), h1(kin, 276u) > 0.82), card);
    // (rows melt into one tone before they are finer than a pixel)
    return mix(c, vec3f(0.20, 0.175, 0.15), smoothstep(0.05, 0.15, fw));
}

// Clothes on a rail, 1.5 m up: rgb and how much is covered. `x` along the rail.
fn clothes_rail(x: f32, y: f32, key: f32, fw: f32) -> vec4f {
    let grp = vec2f(floor(x / 0.45), key);
    let per = 0.055 + 0.03 * h1(grp, 283u);
    let g = floor(x / per);
    let r = h1(vec2f(g, key), 284u);
    let foot = 1.42 - mix(0.55, 1.05, h1(grp, 285u)) + 0.035 * r;
    let u = fract(x / per) - 0.5;
    if (abs(y - 1.50) < 0.013) { return vec4f(vec3f(0.42), 1.0); }
    if (y > 1.42 && y < 1.49 && abs(u) < 0.10) { return vec4f(vec3f(0.30), 1.0); } // hooks
    if (y < foot || y > 1.42 || h1(vec2f(floor(x / 0.21), key), 286u) < 0.10) { return vec4f(0.0); }
    let dye = goods_colour(grp + 5.0);
    var c = mix(dye, vec3f(lum(dye)), 0.45) * (0.72 + 0.5 * r);
    if (h1(grp, 287u) > 0.62) { c = mix(vec3f(0.035, 0.042, 0.06), vec3f(0.55, 0.53, 0.49), step(0.5, h1(grp, 288u))) * (0.8 + 0.35 * r); }
    c *= mix(0.40 + 0.85 * (0.5 + u), 0.82, smoothstep(0.03, 0.09, fw));
    return vec4f(c * (0.80 + 0.25 * smoothstep(foot, 1.42, y)), 1.0);
}

// The leaves of a plant in a pot, seen from the side: `p` from the middle of the pot's rim, `high` metres tall. Long
// arching blades, or stalks with a broad leaf at the end of each. a = 1 where there is one.
fn pot_plant(p: vec2f, high: f32, k: vec2f) -> vec4f {
    if (abs(p.x) > 0.30 || p.y < -0.06 || p.y > high * 1.15) { return vec4f(0.0); }
    let broad = h1(k, 344u) > 0.45;
    let hue = mix(vec3f(0.045, 0.085, 0.022), vec3f(0.085, 0.13, 0.05), h1(k, 345u));
    var got = vec4f(0.0);
    for (var i = 0; i < 13; i++) {
        let e = k + vec2f(f32(i) * 17.0, 3.0);
        let a = (f32(i) + h1(e, 354u)) / 13.0 * 2.0 - 1.0;
        let len = high * (0.60 + 0.45 * h1(e, 355u)) * (1.0 - 0.25 * abs(a));
        // the blade rises and bends outwards: how far out it is at this height
        let v = p.y / len;
        if (v < 0.0 || v > 1.0) { continue; }
        let out = 0.21 * a * (0.35 * v + 0.65 * v * v);
        let x = p.x - out;
        var w = 0.013 * sqrt(max(1.0 - v, 0.0)) + 0.002;
        if (broad) { w = 0.0025 + 0.042 * sqrt(max(1.0 - pow((v - 0.80) / 0.20, 2.0), 0.0)) * step(0.60, v); }
        if (abs(x) < w) {
            let lit_ = (0.55 + 0.75 * v) * (0.70 + 0.6 * h1(e, 360u)) * select(0.80, 1.15, x * a > 0.0) * (1.0 - 0.25 * smoothstep(0.75, 1.0, abs(x) / w));
            got = vec4f(hue * lit_, 1.0);
        }
    }
    return got;
}

// How much of the lamp over the table reaches a rounded part of a guest: `e` = -1 on the edge towards the table to 1 on the
// edge away from it, `up` = how far that spot faces upwards. By day the windows fill in part of the shade.
fn round_lit(e: f32, up: f32) -> f32 {
    let x = clamp(e, -1.0, 1.0);
    let sun = max(-0.66 * x + 0.34 * sqrt(1.0 - x * x) + 0.60 * up, 0.0);
    return mix(0.58 + 0.62 * sun, 0.20 + 1.25 * sun, after_dark());
}

// Someone sitting at a table, from the side: `p.x` outwards from the middle of the table, `p.y` over the floor.
// `thin` = how narrow their flat picture looks from here (they are drawn wider to make up for it), `turn` = 1 where they
// face us, -1 where we see their backs. a = 1 where there is one.
fn guest(p: vec2f, k: vec2f, thin: f32, turn: f32) -> vec4f {
    let lean = 0.05 * h1(k, 392u);
    let tall = 0.94 + 0.10 * h1(k, 393u);
    // (no table of colours: an array picked from by number costs every pixel of this shader)
    let tone = h1(k, 394u);
    let skin = mix(vec3f(0.115, 0.068, 0.048), vec3f(0.62, 0.44, 0.35), smoothstep(0.05, 0.70, tone));
    // clothes: navy to grey, some wine red or pale (never the brown of the panelling behind them)
    let wear = h1(k, 400u);
    var coat = mix(vec3f(0.018, 0.028, 0.058), vec3f(0.085, 0.095, 0.105), h1(k, 401u)) * (0.6 + 0.9 * fract(wear * 7.0));
    if (wear > 0.72) { coat = vec3f(0.42, 0.41, 0.39); } else if (wear < 0.14) { coat = vec3f(0.12, 0.022, 0.026); }
    // the head: hair over its top and back, longer on some
    let h = (p - vec2f(0.575 - lean, 1.17 * tall)) * vec2f(1.12 * thin, 0.92);
    // (narrower to the chin, a nose in front, a dark eye)
    let r = length(vec2f((h.x + 0.012) * (1.0 + 2.4 * max(-h.y, 0.0)) - 0.012, h.y));
    if (r < 0.098 || length(h - vec2f(-0.098, -0.012)) < 0.014) {
        let hair = mix(vec3f(0.035, 0.024, 0.018), vec3f(0.20, 0.13, 0.075), pow(h1(k, 395u), 2.0));
        let back_ = h.x + 0.42 * h.y > -0.006 + 0.085 * turn || h.y > 0.062 - 0.026 * max(turn, 0.0);
        let ear = length((h - vec2f(0.018, -0.012)) * vec2f(1.4, 1.0)) < 0.017;
        let eye = length((h - vec2f(-0.064, 0.012)) * vec2f(1.0, 1.7)) < 0.010 && turn > -0.4;
        let face = skin * select(1.0, 0.25, eye);
        // (in the shade under the brow, the nose and the chin)
        let under = 1.0 - 0.35 * smoothstep(0.016, 0.0, abs(h.y - 0.014)) - 0.45 * smoothstep(-0.045, -0.095, h.y);
        return vec4f(select(face * under, select(hair, skin * 0.75, ear), back_) * round_lit(h.x / 0.098, h.y / 0.098), 1.0);
    }
    if (h1(k, 396u) > 0.55 && h.x > 0.02 && h.x < 0.10 && h.y < 0.0 && h.y > -0.20) { return vec4f(vec3f(0.045, 0.030, 0.022) * 0.6, 1.0); }
    if (abs(p.x - 0.60 + lean) * thin < 0.045 && p.y > 0.98 && p.y < 1.10 * tall) { return vec4f(skin * 0.32, 1.0); }
    // the back, narrower to the waist
    let v = (p.y - 0.46) / (0.56 * tall);
    if (v > 0.0 && v < 1.0) {
        let mid = 0.625 - lean * v;
        let wide = 0.128 * sqrt(max(1.0 - pow(abs(v * 1.7 - 0.85), 4.0) * 0.9, 0.0));
        // an arm: from the shoulder to the elbow, and on to the hand on the table
        let sh_ = vec2f(0.605 - lean, 0.93 * tall);
        let el = vec2f(0.535, 0.765);
        let up = clamp(dot(p - sh_, el - sh_) / dot(el - sh_, el - sh_), 0.0, 1.0);
        let fore = clamp((0.535 - p.x) / 0.20, 0.0, 1.0);
        if (length(p - mix(sh_, el, up)) < 0.043) { return vec4f(coat * 1.1 * round_lit((p.x - mix(sh_, el, up).x) / 0.043, 0.5 - 0.7 * up), 1.0); }
        if (length(p - mix(el, vec2f(0.335, 0.80), fore)) < mix(0.036, 0.022, fore)) { return vec4f(select(coat * 1.1, skin, fore > 0.78) * round_lit(-0.2, (p.y - mix(0.765, 0.80, fore)) / 0.036), 1.0); }
        let across = (p.x - mid) * thin;
        if (abs(across) < wide) { // (the shoulders catch the light, the arm leaves a shadow behind it, below the table it is dim)
            let hid = 1.0 - 0.45 * smoothstep(0.085, 0.035, length(p - mix(sh_, el, up) - vec2f(0.022, -0.012)));
            return vec4f(coat * round_lit(across / wide, smoothstep(0.66, 1.0, v)) * hid * mix(0.5, 1.0, smoothstep(0.10, 0.52, v)), 1.0); }
    }
    // thighs on the seat, shins down to the shoes
    let cloth = mix(vec3f(0.035, 0.042, 0.062), vec3f(0.10, 0.085, 0.07), h1(k, 397u));
    if (p.x > 0.30 && p.x < 0.70 && abs(p.y - 0.525) < 0.068) { return vec4f(cloth * (0.55 + 5.0 * (p.y - 0.525)), 1.0); }
    if (abs(p.x - 0.345 + 0.05 * (0.5 - p.y)) < 0.050 && p.y < 0.52) { return vec4f(select(cloth, vec3f(0.03, 0.025, 0.022), p.y < 0.08), 1.0); }
    return vec4f(0.0);
}

// What a jeweller sets out: a necklace on a bust, three rings on cones or a watch on a cushion, `p` from the middle of its
// foot. `velvet` = what the stands are covered with. Pieces thinner than a pixel (`fw`) fade instead of flickering.
// a = 1 where there is one.
fn jewel(p: vec2f, k: vec2f, velvet: vec3f, fw: f32) -> vec4f {
    if (p.y < 0.0 || p.y > 0.26 || abs(p.x) > 0.13) { return vec4f(0.0); }
    let kind = h1(k, 379u);
    let metal = select(vec3f(0.95, 0.62, 0.22), vec3f(0.85, 0.86, 0.88), h1(k, 380u) > 0.55);
    var gems = array<vec3f, 5>(vec3f(1.5, 1.55, 1.6), vec3f(1.5, 1.55, 1.6), vec3f(0.55, 0.03, 0.05), vec3f(0.04, 0.12, 0.60), vec3f(0.03, 0.42, 0.16));
    let gem = gems[u32(h1(k, 381u) * 4.99)];
    if (kind < 0.42) {
        let high = 0.20 + 0.05 * h1(k, 382u);
        let v = p.y / high;
        let half = mix(mix(0.060, 0.092, smoothstep(0.0, 0.40, v)), 0.032, smoothstep(0.50, 0.82, v));
        if (v > 1.0 || abs(p.x) > half) { return vec4f(0.0); }
        let e = p.x / half;
        var c = velvet * (0.45 + 0.65 * sqrt(max(1.0 - e * e, 0.0))) * (0.75 + 0.35 * v);
        // the chain hangs from the neck, a stone at its lowest point
        let low = high * mix(0.32, 0.55, h1(k, 383u));
        let bend = p.x / 0.045;
        let slope = 2.0 * bend * (high * 0.80 - low) / 0.045;
        let off = abs(p.y - low - bend * bend * (high * 0.80 - low)) / sqrt(1.0 + slope * slope);
        let thin = 0.0022;
        c = mix(c, metal, (1.0 - smoothstep(thin, thin + fw, off)) * min(1.0, 2.0 * thin / fw) * step(p.y, high * 0.82));
        c = mix(c, gem, 1.0 - smoothstep(0.007, 0.007 + fw, length(p - vec2f(0.0, low - 0.008))));
        return vec4f(c, 1.0);
    }
    if (kind < 0.74) {
        let g = floor(p.x / 0.075 + 0.5);
        let x = p.x - g * 0.075;
        if (abs(g) > 1.0 || p.y > 0.092) { return vec4f(0.0); }
        let r = 0.024 * (1.0 - p.y / 0.11);
        let own = gems[u32(h1(k + vec2f(g, 0.0), 384u) * 4.99)];
        if (length(vec2f(x, p.y - 0.050)) < 0.0065) { return vec4f(own, 1.0); }
        if (abs(p.y - 0.044) < 0.0035 && abs(x) < r + 0.003) { return vec4f(metal * (1.1 - 0.5 * abs(x) / r), 1.0); }
        if (abs(x) < r && p.y < 0.078) { return vec4f(velvet * (1.05 - 0.6 * abs(x) / r), 1.0); }
        return vec4f(0.0);
    }
    // the watch: strap over a cushion, a dial with two hands
    let q = p - vec2f(0.0, 0.075);
    let dial = length(q);
    if (dial < 0.021) {
        let hands = min(abs(q.x - 0.4 * q.y) + step(q.y, 0.0), abs(q.y - 0.3 * q.x) + step(q.x, 0.0));
        return vec4f(select(vec3f(0.62, 0.61, 0.57), vec3f(0.03), h1(k, 385u) > 0.6 || hands < 0.0016), 1.0);
    }
    if (dial < 0.026) { return vec4f(metal, 1.0); }
    if (abs(q.x) < 0.013 && abs(q.y) < 0.062) { return vec4f(select(metal * 0.7, vec3f(0.10, 0.045, 0.025), h1(k, 386u) > 0.5), 1.0); }
    let pad = abs(q) - vec2f(0.026, 0.048);
    if (length(max(pad, vec2f(0.0))) < 0.022) { return vec4f(velvet * (0.95 - 5.0 * abs(q.x)), 1.0); }
    return vec4f(0.0);
}

// A shop, one room behind all its panes (`Kb::shop_pane`): what stands in the window, aisles or tables behind it, a
// counter, and the walls. `o` = where the ray enters (x along the front from the end of the shop, y over the floor),
// `d` its way, `size` = width, height, depth; `kind_in` as `Kb::show` 1 to 4, 6 to 10; `key` = the shop. The rest as `hall_room`.
// Goes from the glass inwards and stops at the first thing it meets.
fn shop_room(kind_in: i32, key: f32, o: vec3f, d: vec3f, size: vec3f, glass_top: f32, sky: vec3f, sun: vec3f, l: vec3f, lamp: vec3f, fw0: f32) -> vec3f {
    let tx = select(-o.x / d.x, (size.x - o.x) / d.x, d.x > 0.0);
    let ty = select(-o.y / d.y, (size.y - o.y) / d.y, d.y > 0.0);
    let tz = size.z / d.z;
    let t = min(min(abs(tx), abs(ty)), tz);
    let sill = 0.45;
    // bakeries (6) are laid out as shops with tables, bookshops (7) as those with aisles,
    // shoe shops (8), florists (9) and jewellers (10) have tables too
    let bread = kind_in == 6;
    let books = kind_in == 7;
    let shoes = kind_in == 8;
    let flowers = kind_in == 9;
    let jewels = kind_in == 10;
    let kind = select(select(kind_in, 3, bread || shoes || flowers || jewels), 2, books);
    var stock = select(select(select(0, 1, kind == 1), 3, bread), 2, books);
    if (shoes) { stock = 5; }
    if (flowers) { stock = 6; }
    let look = vec2f(key, floor(g_house.x * 97.0));
    let r0 = h1(look, 300u);
    let r1 = h1(look, 301u);
    let r2 = h1(look, 302u);
    let timber = mix(vec3f(0.24, 0.14, 0.075), vec3f(0.44, 0.32, 0.20), r1);
    // the light on what stands in the window, and further in
    // (where people eat, the lamps over the tables are the light after dark: the rest of the room stands back)
    let hush = select(1.0, 1.0 - 0.66 * after_dark(), kind == 4);
    let front = sky * 0.50 + sun * (0.55 * max(l.z, 0.0)) + lamp * 0.80 * hush;
    var veil = vec4f(0.0); // a figure's soft outline before the rest

    // ---- in the window
    if (kind == 1) {
        let s = 0.70 / d.z;
        let q = o + d * s;
        if (s < t && q.y < sill + 0.12) { return vec3f(0.38, 0.35, 0.31) * front * 0.7; }
        if (s < t && q.y < sill + 2.1) {
            let g = floor(q.x / 1.15);
            let k = vec2f(g + 19.0 * key, look.y);
            if (h1(k, 269u) > 0.25 && q.x > 0.2 && q.x < size.x - 0.2) {
                let m = mannequin(q.x - (g + 0.5 + 0.22 * (h1(k, 266u) - 0.5)) * 1.15, q.y - sill - 0.12, k, max(fw0, 0.003));
                if (m.a > 0.98) { return m.rgb * front; }
                veil = vec4f(m.rgb * front, m.a);
            }
        }
    } else if (kind == 4) {
        // many have a counter along the glass with stools before it, others plants on the inner sill
        let plan = h1(look, 350u);
        let bar_ = o + d * (0.32 / d.z);
        if (0.32 / d.z < t && bar_.x > 0.25 && bar_.x < size.x - 0.25) {
            let g = floor(bar_.x / 0.62);
            let k = vec2f(g, key + look.y);
            let x = (bar_.x / 0.62 - g - 0.5) * 0.62 + 0.12 * (h1(k, 351u) - 0.5);
            let foot_ = select(sill + 0.02, 1.13, plan < 0.55);
            let y = bar_.y - foot_;
            if (plan < 0.55 && abs(y + 0.025) < 0.025) { return timber * select(0.7, 1.25, y > -0.012) * front; }
            let what_ = h1(k, 352u);
            if (y > 0.0 && what_ < 0.20) {
                // a plant in a pot
                let high = 0.26 + 0.26 * h1(k, 353u);
                if (y < 0.14) {
                    if (abs(x) < 0.06 + 0.15 * y) { return mix(vec3f(0.46, 0.44, 0.40), vec3f(0.32, 0.14, 0.085), step(0.5, r1)) * (1.1 - 5.0 * abs(x)) * front; }
                } else {
                    let leaf = pot_plant(vec2f(x, y - 0.13), high, k);
                    if (leaf.a > 0.5) { return leaf.rgb * front; }
                }
            } else if (plan < 0.55 && y > 0.0 && what_ < 0.5 && y < 0.10 && abs(x) < 0.036 + 0.1 * y) {
                return vec3f(0.62, 0.60, 0.56) * (1.1 - 9.0 * abs(x)) * front; // a cup
            }
            if (plan < 0.55) {
                let st = o + d * (0.62 / d.z);
                let sg = (fract(st.x / 0.72 + r2) - 0.5) * 0.72;
                if (0.62 / d.z < t && st.x > 0.3 && st.x < size.x - 0.3) {
                    if (abs(st.y - 0.80) < 0.03 && abs(sg) < 0.17) { return timber * select(0.5, 1.1, st.y > 0.80) * front; }
                    if (st.y < 0.78 && (abs(abs(sg) - 0.10 - 0.07 * (0.78 - st.y)) < 0.012 || (abs(st.y - 0.30) < 0.012 && abs(sg) < 0.14))) { return vec3f(0.045) * front; }
                }
            }
        }
        // tables and chairs in two rows, a lamp over each
        for (var row = 0; row < 2; row++) {
            let z = 0.80 + 1.5 * f32(row);
            let s = z / d.z;
            if (s > t) { break; }
            let q = o + d * s;
            let y = q.y - 0.15 * f32(1 - row);
            let per = 1.95;
            let qx = q.x / per + 0.5 * f32(row);
            let k = vec2f(floor(qx), f32(row) + key);
            let x = (fract(qx) - 0.5) * per + 0.2 * (h1(k, 280u) - 0.5);
            let a = abs(x);
            let side = a - 0.58;
            // (chairs of one shop are of one make: wood, black or painted, each a little more or less worn)
            let make = select(select(goods_colour(look + 3.0) * 0.8, vec3f(0.045, 0.045, 0.05), r0 < 0.7), timber * 0.75, r0 < 0.4) * (0.75 + 0.5 * h1(k + vec2f(step(0.0, x), 0.0), 336u));
            let low = 0.45 + 0.55 * smoothstep(0.0, 0.45, y);
            // the lamp over the table: a warm pool on it and on those who sit there, strongest after dark
            let pool = exp(-2.2 * a * a) * smoothstep(1.80, 1.30, y) * smoothstep(-0.3, 0.8, y);
            let lit_ = front * (1.0 - 0.3 * f32(row)) + lamp * (1.7 + 2.6 * (1.0 - hush)) * pool;
            // about half of the tables are taken, more in the evening
            let taken = step(1.0 - mix(0.55, 0.90, after_dark()), h1(k, 398u));
            let seat = k + vec2f(step(0.0, x) * 37.0, 11.0);
            if (taken > 0.5 && a > 0.22 && a < 0.92 && y > 0.0 && y < 1.36 && h1(seat, 399u) > 0.16 && !(abs(y - 0.74) < 0.018 && a < 0.36)) {
                let who = guest(vec2f(a, y), seat, max(d.z / length(d.xz), 0.5), d.x * sign(x) / length(d.xz));
                if (who.a > 0.5) { return who.rgb * lit_; }
            }
            var c = vec3f(-1.0);
            if (abs(y - 0.74) < 0.018 && a < 0.36) { c = select(timber * 1.3, vec3f(0.56, 0.54, 0.50), r2 > 0.6) * select(0.55, 1.0, y > 0.735); }
            else if (y > 0.0 && y < 0.73 && a < 0.022 + 0.16 * exp(-y * 30.0)) { c = vec3f(0.04) * (0.6 + 1.6 * smoothstep(0.022, 0.0, abs(x + 0.008))); }
            else if (y > 0.755 && y < 0.85 && abs(a - 0.16) < 0.036 && h1(k, 282u) > 0.35) { c = vec3f(0.62, 0.60, 0.56); }
            else if (abs(y - 0.44) < 0.022 && abs(side + 0.02) < 0.19) { c = make * select(0.5, 1.15, y > 0.445); }
            else if (y > 0.0 && y < 0.44 && abs(abs(side + 0.02) - 0.16) < 0.014) { c = make * 0.7 * low; }
            else if (y > 0.44 && y < 0.88 && abs(side - 0.16 - 0.06 * (y - 0.44)) < 0.02) { c = make * (0.7 + 0.4 * smoothstep(0.5, 0.85, y)); }
            else if (y > 1.78 && y < 1.96 && a < 0.05 + 0.13 * (1.96 - y) / 0.18) { c = vec3f(0.05, 0.05, 0.055); }
            else if (y >= 1.96 && a < 0.006) { c = vec3f(0.03); }
            if (y > 1.745 && y <= 1.78 && a < 0.07) { return lamp * (2.6 + 8.0 * (1.0 - hush)); }
            if (c.x >= 0.0) { return c * lit_; }
        }
    } else {
        // a printed board in some panes, close behind the glass (not at a jeweller's)
        let b = o + d * (0.10 / d.z);
        let cell = floor(b.x / 1.6);
        let bk = vec2f(cell + key * 7.0, look.y);
        if (h1(bk, 303u) > 0.72 && !jewels) {
            let u = (b.x / 1.6 - cell - 0.5) * 1.6 / 0.42;
            let w = (b.y - sill - 1.35) / 0.55;
            if (abs(u) < 1.0 && abs(w) < 1.0) {
                let hue = goods_colour(bk + 9.0);
                let blob = length(vec2f(u * 0.9 + 0.2 * sin(w * 5.0 + r1 * 9.0), (w - 0.35) * 1.4));
                var c = select(vec3f(0.60, 0.58, 0.53), mix(vec3f(0.66, 0.62, 0.55) * (0.5 + 0.5 * r0), mix(hue, vec3f(0.62, 0.60, 0.55), 0.25), smoothstep(0.42, 0.47, blob)), w > -0.28);
                c = mix(c, vec3f(0.09, 0.08, 0.08), step(abs(w + 0.48), 0.09) * step(abs(u), 0.72) * step(0.32, h1(vec2f(floor(u * 9.0), cell), 264u)));
                return c * front;
            }
        }
        if (kind == 2) {
            // the backs and tops of a low shelf along the glass
            let s = 0.45 / d.z;
            let q = o + d * s;
            if (s < t && q.y < 1.42) { return shelf_goods(q.x, q.y - 0.28, key + 3.0, fw0, stock) * front; }
        } else if (bread) {
            // the baker fills the window: four steps of bread, and lamps hung over them
            let hang = o + d * (0.62 / d.z);
            let hx = (fract(hang.x / 0.95 + r1) - 0.5) * 0.95;
            if (hang.y > 2.02 && 0.62 / d.z < t) {
                if (hang.y < 2.05 && abs(hx) < 0.10) { return lamp * vec3f(1.0, 0.80, 0.52) * 2.4; }
                if (hang.y < 2.22 && abs(hx) < 0.05 + 0.10 * (2.22 - hang.y) / 0.2) { return mix(vec3f(0.05, 0.05, 0.055), vec3f(0.36, 0.22, 0.09), step(0.5, r2)) * front; }
                if (hang.y >= 2.22 && abs(hx) < 0.007) { return vec3f(0.03); }
            }
            for (var row = 0; row < 4; row++) {
                let s = (0.28 + 0.23 * f32(row)) / d.z;
                let q = o + d * s;
                let y = q.y - sill - 0.04 - 0.255 * f32(row);
                if (s > t) { break; }
                if (y < 0.255) {
                    let near_ = front * (1.0 - 0.10 * f32(row));
                    if (y <= 0.0) { return timber * near_ * 0.7; }
                    // (loaves a third larger than on the shelves behind)
                    return shelf_goods(q.x * 0.75, y * 0.75, key + 3.0 * f32(row), fw0, 4) * near_ * (1.0 + 0.25 * lamp);
                }
            }
        } else if (shoes || flowers) {
            // shoes in pairs on three steps, or buckets of cut flowers with a plant here and there
            for (var row = 0; row < 3; row++) {
                let s = (0.30 + 0.27 * f32(row)) / d.z;
                if (s > t) { break; }
                let q = o + d * s;
                let y = q.y - sill - 0.06 - 0.21 * f32(row);
                let near_ = front * (1.0 - 0.13 * f32(row));
                if (y <= 0.0) { return mix(vec3f(0.44, 0.42, 0.38), timber, step(0.5, r2)) * near_ * select(0.62, 1.0, y > -0.025); }
                let per = select(0.38, 0.52, shoes);
                let gx = q.x / per + 0.37 * f32(row);
                let one = vec2f(floor(gx) + 57.0 * f32(row), key + look.y);
                let x = (fract(gx) - 0.5) * per;
                if (h1(one, 251u) < 0.14) { continue; }
                var got_ = vec4f(0.0);
                if (shoes) {
                    // (the near one of a pair, and the other a little behind and beside it)
                    let boots = row == 2 && h1(one, 377u) > 0.35;
                    got_ = shoe(vec2f(x + 0.05, y), one, boots);
                    if (got_.a < 0.5) { got_ = shoe(vec2f(x - 0.05, y - 0.012), one, boots) * vec4f(0.62, 0.62, 0.62, 1.0); }
                } else if (h1(one, 378u) > 0.80) {
                    if (y < 0.16) { if (abs(x) < 0.065 + 0.18 * y) { got_ = vec4f(mix(vec3f(0.34, 0.15, 0.09), vec3f(0.50, 0.48, 0.44), step(0.5, r1)) * (1.1 - 5.0 * abs(x)), 1.0); } }
                    else { got_ = pot_plant(vec2f(x, y - 0.15), 0.50, one); }
                } else {
                    got_ = bouquet(vec2f(x, y), one);
                }
                if (got_.a > 0.5) { return got_.rgb * near_; }
            }
        } else if (jewels) {
            // few pieces on two steps under dark cloth, a cloth behind them, a row of small lamps above
            var cloths = array<vec3f, 5>(vec3f(0.007, 0.007, 0.008), vec3f(0.008, 0.012, 0.030), vec3f(0.032, 0.007, 0.010), vec3f(0.007, 0.019, 0.015), vec3f(0.012, 0.010, 0.009));
            let cloth = cloths[u32(r2 * 4.99)];
            let velvet = select(vec3f(0.52, 0.49, 0.43), vec3f(0.17, 0.15, 0.135), r0 > 0.6);
            let rail = o + d * (0.50 / d.z);
            let spot = (fract(rail.x / 0.42 + r1) - 0.5) * 0.42;
            let hang = rail.y - sill - 1.42;
            if (0.50 / d.z < t && hang > 0.0 && hang < 0.10) {
                if (hang < 0.018 && abs(spot) < 0.022) { return lamp * 7.0 + vec3f(0.30, 0.26, 0.20); }
                if (abs(spot) < 0.026 || hang > 0.085) { return vec3f(0.10, 0.095, 0.085) * front; }
            }
            for (var row = 0; row < 2; row++) {
                let s = (0.34 + 0.26 * f32(row)) / d.z;
                if (s > t) { break; }
                let q = o + d * s;
                let y = q.y - sill - 0.36 - 0.24 * f32(row);
                // (each lamp lights a pool of the step below it)
                let pool = 0.55 + 0.75 * exp(-pow((fract(q.x / 0.42 + r1) - 0.5) * 2.6, 2.0));
                let lit_ = front + lamp * 0.9 * pool;
                // (a pale rail along the edge of each step: from below it is all one sees of the step)
                if (y <= 0.0 && y > -0.028) { return mix(vec3f(0.42, 0.29, 0.12), vec3f(0.36, 0.34, 0.31), step(0.5, r1)) * lit_ * select(0.45, 1.0, y > -0.018); }
                if (y <= 0.0) { return cloth * lit_ * (0.70 + 0.30 * smoothstep(-0.16, 0.0, y)) * (0.86 + 0.28 * vn(vec2f(q.x * 9.0, y * 2.0), 387u)); }
                let per = 0.36;
                let gx = q.x / per + 0.43 * f32(row);
                let one = vec2f(floor(gx) + 57.0 * f32(row), key + look.y);
                if (h1(one, 251u) < 0.24) { continue; }
                let x = (fract(gx) - 0.5) * per + 0.05 * (h1(one, 388u) - 0.5);
                // blocks under the same cloth lift the pieces to three heights
                let lift = 0.075 * floor(h1(one, 391u) * 3.0);
                if (y < lift && abs(x) < 0.115) { return (velvet * select(0.20, 0.62, y > lift - 0.012) + cloth) * lit_ * (1.0 - 0.25 * step(0.10, abs(x))); }
                let got_ = jewel(vec2f(x, y - lift), one, velvet, max(fw0, 0.0012));
                if (got_.a > 0.5) { return got_.rgb * lit_; }
            }
            let s = 0.78 / d.z;
            let q = o + d * s;
            if (s < t && q.y < sill + 1.30) {
                // each lamp throws a cone of light down the cloth
                let under = sill + 1.42 - q.y;
                let off = (fract(q.x / 0.42 + r1) - 0.5) * 0.42 / (0.03 + 0.24 * under);
                let pool = exp(-off * off * 2.0) * exp(-under * 1.3);
                return (cloth * (front * 0.8 + lamp * (0.4 + pool)) + (velvet * 0.12 + cloth * 2.0) * lamp * pool) * (0.80 + 0.40 * vn(vec2f(q.x * 7.0, q.y * 0.5), 389u));
            }
        } else {
            // goods set out on two steps
            for (var row = 0; row < 2; row++) {
                let s = (0.36 + 0.34 * f32(row)) / d.z;
                if (s > t) { break; }
                let q = o + d * s;
                let y = q.y - sill - 0.06 - 0.16 * f32(row);
                let per = 0.17 + 0.06 * f32(row);
                let g = floor(q.x / per);
                let one = vec2f(g + 57.0 * f32(row), key + look.y);
                let kin = vec2f(floor(g / 3.0) + 57.0 * f32(row), key + look.y);
                let high = mix(0.10, 0.38, mix(h1(one, 254u), h1(kin, 252u), 0.7)) * (1.0 + 0.3 * f32(row));
                let x = (q.x / per - g - 0.5) * per;
                let flask = h1(kin, 253u) > 0.5;
                var half = per * mix(0.26, 0.44, h1(kin, 255u));
                if (flask) { half = min(half, 0.05) * mix(1.0, 0.36, smoothstep(0.62, 0.74, y / high)); }
                if (y <= 0.0) { return mix(vec3f(0.40, 0.37, 0.33), timber, step(0.5, r2)) * front * 0.75; }
                if (h1(kin, 251u) > 0.2 && y < high && abs(x) < half) {
                    var c = goods_colour(select(kin, one, h1(one, 256u) > 0.75));
                    let lx = x / half;
                    let ly = y / high;
                    if (abs(ly - 0.38) < 0.17 && abs(lx) < 0.82) {
                        c = mix(c, vec3f(0.62, 0.60, 0.54), 0.75) * (1.0 - 0.55 * step(0.55, fract(ly * 14.0)) * step(abs(lx + 0.12), 0.45));
                    }
                    c *= select(select(1.0, 0.72, lx > 0.72), 0.45 + 0.65 * sqrt(max(1.0 - lx * lx, 0.0)), flask);
                    return c * front * (0.62 + 0.38 * smoothstep(0.0, 0.10, y)) * (1.0 - 0.2 * f32(row));
                }
            }
        }
    }

    // ---- the floor of the shop: two rows of furniture that the way between them splits
    var got = vec3f(0.0);
    var hit = false;
    for (var row = 0; row < 2 && kind != 4 && !bread; row++) {
        let z = 2.5 + 1.9 * f32(row);
        let s = z / d.z;
        if (s > t) { break; }
        let q = o + d * s;
        let light = sky * (0.30 - 0.12 * f32(row)) + lamp * 0.85;
        let per = select(3.1, 2.4, kind == 3);
        let qx = q.x / per + 0.37 * f32(row) + r0;
        let k = floor(qx);
        let x = (qx - k - 0.5) * per;
        let rk = key * 5.0 + f32(row) * 3.0 + k;
        let f = fw0 * (1.0 + 0.15 * z);
        if (kind == 1) {
            if (abs(x) < 1.05) {
                let c = clothes_rail(x + 40.0, q.y, rk, f);
                if (c.a > 0.5) { got = c.rgb * light; hit = true; break; }
                if (abs(abs(x) - 1.03) < 0.014 && q.y < 1.51) { got = vec3f(0.40) * light; hit = true; break; }
            }
        } else if (kind == 2) {
            if (abs(x) < 1.22 && q.y < 1.62) { got = shelf_goods(x + 40.0, q.y - 0.10, rk, f, stock) * light; hit = true; break; }
        } else if (abs(x) < 0.8 && q.y < 1.25) {
            if (jewels) {
                // a glass case on a cabinet, lit from inside
                if (q.y < 0.82) { got = timber * 0.55 * light * (1.0 - 0.5 * step(0.72, abs(x))); hit = true; break; }
                if (q.y < 1.02 && abs(x) < 0.78) {
                    let g = vec2f(floor(x / 0.055), floor(q.y / 0.05) + rk);
                    got = mix(vec3f(0.30, 0.28, 0.25), vec3f(0.95, 0.75, 0.42), step(0.72, h1(g, 390u))) * (light + lamp * 0.8);
                    if (q.y > 1.0) { got = vec3f(0.42) * light; }
                    hit = true;
                    break;
                }
                continue;
            }
            // a table with goods piled on it
            if (abs(q.y - 0.80) < 0.03) { got = timber * 1.2 * light; hit = true; break; }
            if (q.y < 0.78 && abs(x) > 0.70 && abs(x) < 0.76) { got = timber * 0.6 * light; hit = true; break; }
            if (shoes || flowers) {
                let gx = x / 0.36;
                let one = vec2f(floor(gx) + 9.0 * k, rk);
                let e = vec2f((fract(gx) - 0.5) * 0.36, q.y - 0.83);
                let on_ = select(bouquet(e, one), shoe(e, one, false), shoes);
                if (on_.a > 0.5 && abs(x) < 0.72) { got = on_.rgb * light; hit = true; break; }
                continue;
            }
            let g = floor(x / 0.2);
            if (q.y > 0.82 && q.y < 0.90 + 0.30 * h1(vec2f(g, rk), 304u) && abs(x) < 0.72) {
                got = goods_colour(vec2f(floor(g / 2.0), rk)) * light * (1.0 - 0.4 * step(0.40, abs(fract(x / 0.2) - 0.5)));
                hit = true;
                break;
            }
        }
    }
    // the counter with a till, before the back wall
    if (!hit) {
        let s = (size.z - 1.3) / d.z;
        let q = o + d * s;
        let long = kind == 4 || bread;
        let from_ = select(size.x * (0.1 + 0.4 * r2), 0.25, long);
        let to_ = select(from_ + 1.9, size.x - 1.1, long);
        if (s < t && q.x > from_ && q.x < to_ && q.y < 1.45) {
            let light = sky * 0.12 + lamp * 0.9;
            let x = q.x - from_;
            if (q.y < 1.02) {
                let slat = 1.0 - 0.35 * part_every(x, 0.0, 0.02, 0.16, fw0 * 1.8);
                got = select(mix(vec3f(0.50, 0.48, 0.45), vec3f(0.10, 0.11, 0.12), step(0.5, r0)), timber * 0.8, r1 > 0.45) * slat * light * (0.45 + 0.55 * q.y) * select(1.0, 0.25, q.y < 0.10);
                hit = true;
            } else if (q.y < 1.06) {
                got = vec3f(0.55, 0.53, 0.49) * light;
                hit = true;
            } else if (kind == 4 && x > 0.5 && x < 1.35 && q.y < 1.43) {
                // the coffee machine
                got = vec3f(0.42, 0.42, 0.43) * light * (0.5 + 0.8 * fract(q.y * 6.0)) * select(1.0, 0.25, q.y < 1.26 && abs(x - 0.92) < 0.32);
                hit = true;
            } else if ((kind == 4 || bread) && x > 1.7 && x < 3.3 && q.y < 1.36) {
                // cakes under glass, lit from above
                let tray = fract((q.y - 1.06) / 0.15);
                got = select(vec3f(0.55, 0.52, 0.46), mix(goods_colour(vec2f(floor(x / 0.13), floor(q.y / 0.15))), vec3f(0.42, 0.24, 0.11), 0.78) * (0.7 + 0.6 * h1(vec2f(floor(x / 0.13), floor(q.y / 0.15)), 322u)), tray < 0.5) * (light + lamp * 0.6);
                hit = true;
            } else if (kind != 4 && abs(x - 1.3) < 0.17 && q.y < 1.36) {
                got = vec3f(0.04) * light;
                hit = true;
            }
        }
    }
    // ---- walls, floor and ceiling
    if (!hit) {
        let p = o + d * t;
        let into = clamp(p.z / size.z, 0.0, 1.0);
        let f = fw0 * (1.0 + 0.15 * p.z);
        var paints = array<vec3f, 5>(vec3f(0.68, 0.66, 0.62), vec3f(0.60, 0.58, 0.54), vec3f(0.64, 0.60, 0.50), vec3f(0.23, 0.23, 0.235), vec3f(0.31, 0.235, 0.19));
        var c = paints[u32(r2 * 4.99)];
        var glow = 0.0;
        var extra = vec3f(0.0);
        if (t == abs(ty)) {
            if (d.y > 0.0) {
                c = select(vec3f(0.74, 0.73, 0.70), vec3f(0.09), r0 > 0.7 && kind != 2);
                // shops of food have rows of tubes, the others spots on a track
                glow = select(3.0 * part_every(p.x, 0.9, 1.05, 1.7, f) * part_every(p.z, 0.6, 0.72, 0.9, f), 2.2 * part_every(p.x, 0.8, 0.95, 2.1, f) * part_every(p.z, 0.2, 1.6, 1.8, f), kind == 2);
            } else {
                if (kind == 2 || r1 < 0.4) {
                    c = mix(vec3f(0.42, 0.41, 0.38), vec3f(0.27, 0.27, 0.27), step(0.5, r0)) * (0.94 + 0.1 * h1(floor(p.xz / 0.6), 305u));
                    c *= 1.0 - 0.3 * max(part_every(p.x, 0.0, 0.008, 0.6, f), part_every(p.z, 0.0, 0.008, 0.6, f));
                } else {
                    let plank = vec2f(floor(p.z / 0.14), floor(p.x / 1.7 + h1(vec2f(floor(p.z / 0.14), key), 306u)));
                    c = timber * 0.8 * (0.80 + 0.35 * h1(plank, 307u)) * (1.0 - 0.4 * part_every(p.z, 0.0, 0.006, 0.14, f));
                }
                // the ceiling's light on the polish
                let F = 0.04 + 0.60 * pow(1.0 - clamp(-d.y, 0.0, 1.0), 5.0);
                extra = F * lamp * 1.2;
                if (kind == 4) {
                    // the shade that tables and chairs stand in (their places as above)
                    let row = step(1.55, p.z);
                    let qx = p.x / 1.95 + 0.5 * row;
                    let x = (fract(qx) - 0.5) * 1.95 + 0.2 * (h1(vec2f(floor(qx), row + key), 280u) - 0.5);
                    let far = length(vec2f(x / 0.98, (p.z - 0.80 - 1.5 * row) / 0.60));
                    let foot = length(vec2f(abs(abs(x) - 0.58) - 0.16, abs(p.z - 0.80 - 1.5 * row) - 0.17));
                    let shade = (1.0 - 0.55 * (1.0 - smoothstep(0.25, 1.05, far))) * (1.0 - 0.4 * (1.0 - smoothstep(0.01, 0.09, foot)));
                    c *= shade;
                    extra = extra * shade * hush + c * lamp * (3.2 - 2.3 * hush) * exp(-1.1 * far * far);
                }
                c *= 1.0 - 0.45 * (1.0 - smoothstep(0.0, 0.5, size.z - 1.3 - p.z)) * step(p.z, size.z - 1.3) * select(0.0, 1.0, kind == 4 || bread);
                c *= 0.75 + 0.25 * smoothstep(0.0, 0.5, min(p.x, size.x - p.x));
            }
        } else {
            // the side walls and the back carry goods as well; `w` runs along whichever it is
            let side = t != tz;
            let w = select(p.x, p.z + 20.0 + 9.0 * step(0.0, d.x), side);
            let room = select(1.0, step(1.2, p.z), side);
            if (kind == 2 && !side && !books) {
                // coolers: lit from inside, doors with frames
                let q = fract(w / 0.8);
                if (p.y < 2.1 && p.y > 0.12) {
                    c = shelf_goods(w, p.y - 0.12, key + 7.0, f, 0) * 1.25;
                    glow = 0.0;
                    extra = c * vec3f(0.75, 0.88, 1.0) * 0.55;
                    c = mix(c, vec3f(0.06), step(0.46, abs(q - 0.5)));
                    extra *= step(abs(q - 0.5), 0.46);
                } else {
                    c = select(vec3f(0.10), mix(goods_colour(vec2f(key, 4.0)), vec3f(0.5), 0.3), p.y > 2.1 && p.y < 2.5);
                }
            } else if (kind == 1) {
                let g = clothes_rail(w, p.y, key + 5.0 + select(0.0, 3.0, side), f);
                c = mix(c, g.rgb * 1.1, g.a * room * step(fract(w / 2.6), 0.78));
                // folded things on two boards over the rail
                if (p.y > 1.68 && p.y < 2.35 && room > 0.5) { c = mix(c, shelf_goods(w, p.y - 1.69, key + 9.0, f, 1), step(fract(w / 2.6), 0.78)); }
            } else if (kind == 4 || bread) {
                if (!side) {
                    // tiles behind the counter, boards with the prices, a shelf of cups and bottles
                    c = mix(vec3f(0.62, 0.61, 0.57), vec3f(0.12, 0.13, 0.13), step(0.55, r2));
                    c *= 1.0 - 0.25 * max(part_every(p.y, 0.0, 0.006, 0.075, f), part_every(w + 0.075 * step(0.5, fract(p.y / 0.15)), 0.0, 0.006, 0.15, f));
                    if (abs(p.y - 2.30) < 0.30) {
                        let b = fract(w / 1.1);
                        if (abs(b - 0.5) < 0.45) {
                            c = vec3f(0.028, 0.032, 0.03);
                            let line = fract(p.y / 0.085);
                            c += vec3f(0.45) * step(0.55, line) * step(abs(b - 0.42), 0.30) * step(0.35, h1(vec2f(floor(w / 0.035), floor(p.y / 0.085)), 308u)) * (1.0 - smoothstep(0.012, 0.03, f));
                        }
                    } else if (bread && p.y > 1.05 && p.y < 1.81) {
                        // the day's bread behind the counter
                        c = shelf_goods(w, p.y - 1.05, key + 2.0, f, 3);
                    } else if (!bread && p.y > 1.44 && p.y < 1.82) {
                        c = shelf_goods(w, p.y - 1.44, key + 2.0, f, 0);
                    }
                } else {
                    // panelling to the waist: wood, or painted boards, with a rail on top
                    let board = select(timber * 0.62, mix(goods_colour(look + 8.0), vec3f(0.22, 0.24, 0.23), 0.78), r0 > 0.45) * (0.88 + 0.24 * h1(vec2f(floor(p.z / 0.12), key), 337u));
                    c = mix(c, board * (1.0 - 0.45 * part_every(p.z, 0.0, 0.01, 0.12, f)) * (0.55 + 0.45 * smoothstep(0.0, 0.7, p.y)), step(p.y, 1.1));
                    c = mix(c, board * 1.35, step(abs(p.y - 1.1), 0.022));
                    if (r1 > 0.62 && p.y > 1.12) {
                        // bare brick above it
                        let rowb = floor(p.y / 0.075);
                        let bx = p.z / 0.225 + 0.5 * fract(rowb * 0.5) * 2.0;
                        let brick = vec3f(0.36, 0.17, 0.11) * (0.65 + 0.7 * h1(vec2f(floor(bx), rowb), 356u));
                        let joint = max(part_every(p.y, 0.0, 0.011, 0.075, f), part_every(bx * 0.225, 0.0, 0.011, 0.225, f));
                        c = mix(brick, vec3f(0.42, 0.39, 0.35), joint * 0.8);
                    } else if (p.y > 1.12) {
                        c *= 0.94 + 0.12 * vn(p.zy * vec2f(1.1, 0.8) + key, 357u);
                    }
                    let pic = abs(vec2f(fract(p.z / 1.7) - 0.5, (p.y - 1.75) / 1.7)) - vec2f(0.20, 0.17);
                    c = mix(c, vec3f(0.05), step(max(pic.x, pic.y), 0.0));
                    let ink = goods_colour(vec2f(floor(p.z / 1.7), key + 6.0));
                    // a print in a pale mount: hills under a sky, or shapes on paper
                    let at_ = vec2f(fract(p.z / 1.7) - 0.5, (p.y - 1.75) / 1.7);
                    let pk = vec2f(floor(p.z / 1.7), key + 8.0);
                    let hill = 0.05 * (vn(vec2f(at_.x * 9.0 + pk.x * 3.0, 0.5), 358u) - 0.5);
                    let land = mix(mix(ink, vec3f(0.5), 0.7), mix(ink, vec3f(lum(ink)), 0.5) * 0.5, smoothstep(-0.01, 0.01, hill - 0.01 - at_.y));
                    let shape = mix(vec3f(0.52, 0.49, 0.43), mix(ink, vec3f(lum(ink)), 0.3), smoothstep(0.01, -0.01, length(at_ - vec2f(0.03, 0.02)) - 0.075));
                    c = mix(c, vec3f(0.62, 0.61, 0.58), step(max(pic.x, pic.y), -0.012));
                    c = mix(c, select(shape, land, h1(pk, 359u) > 0.45), step(max(pic.x + 0.045, pic.y + 0.045), 0.0));
                }
            } else if (jewels) {
                // panels to the ceiling, with a lit niche in every other one
                let e = abs(vec2f(fract(w / 1.1) - 0.5, (p.y - 1.45) / 1.1));
                c = mix(timber * 0.55, vec3f(0.30, 0.28, 0.25), step(0.6, r1)) * (1.0 - 0.5 * part_every(w, 0.0, 0.014, 1.1, f));
                if (fract(floor(w / 1.1) * 0.5) < 0.25 && e.x < 0.30 && e.y < 0.32 && room > 0.5) {
                    c = vec3f(0.50, 0.46, 0.38) * (0.6 + 0.5 * e.y);
                    extra = c * lamp * 0.7;
                }
            } else if (p.y < 2.25 && room > 0.5) {
                c = shelf_goods(w, p.y - 0.10, key + 7.0 + select(0.0, 4.0, side), f, stock);
            }
            // lamps wash down the wall, and corners keep some dark
            c *= 0.80 + 0.45 * exp(-(size.y - p.y) * 1.1);
            c *= 0.70 + 0.30 * smoothstep(0.0, 0.6, select(min(p.x, size.x - p.x), size.z - p.z, side));
        }
        // (the wall beside a row of lamps catches some of their light, below the shades)
        let near_ = max(exp(-6.0 * (p.z - 0.80) * (p.z - 0.80)), exp(-6.0 * (p.z - 2.30) * (p.z - 2.30))) * smoothstep(1.95, 1.45, p.y);
        got = c * (sky * 0.40 * (1.0 - 0.80 * into) + lamp * 0.85 * mix(1.0, hush, 1.0 - 0.75 * near_)) + lamp * glow * hush + extra;
        if (l.z > 0.02) {
            // sunshine through the glazing on the floor and the walls
            let y = p.y + l.y * (p.z / l.z);
            let x = p.x + l.x * (p.z / l.z);
            let in_ = smoothstep(-0.02, 0.02, glass_top - y - 0.02 * p.z) * step(sill, y) * step(0.0, x) * step(x, size.x);
            let onto = select(select(abs(l.x), l.z, t == tz), max(l.y, 0.0) * step(d.y, 0.0), t == abs(ty));
            got += c * sun * (in_ * onto + 0.05 * l.z * (1.0 - 0.6 * into));
        }
    }
    return mix(got, veil.rgb, veil.a);
}

// A window: returns the light from the room behind the glass (interior mapping in the window's own frame:
// u across, v up, w into the room). The reflection comes from lit() with a glassy surface.
fn glass_room(i: VOut, n: vec3f, fw: f32, layer: u32, Tin: vec3f) -> vec3f {
    let id = floor(i.uv.x);
    let fx = fract(i.uv.x) / 0.98;
    let hu = floor(i.uv.y);
    let fy = fract(i.uv.y) / 0.98;
    let dist = length(i.rel);
    let v = -i.rel / max(dist, 1e-4);
    let nov = clamp(dot(n, v), 0.0, 1.0);
    let F = 0.05 + 0.95 * pow(1.0 - nov, 5.0);
    if (layer == 255u) {
        return i.color * 0.04 * sky_ambient(vec3f(0.0, 1.0, 0.0));
    }
    let ww = max(f32(layer) * 0.1, 0.4);
    let wh = max(hu * 0.1, 0.4);
    let T = level_along(i.rel, n, Tin);
    var Bu = normalize(cross(T, n));
    if (Bu.y < 0.0) {
        Bu = -Bu;
    }
    let Tu = normalize(cross(Bu, n));
    let rd = normalize(i.rel);
    var d = vec3f(dot(rd, Tu), dot(rd, Bu), -dot(rd, n));
    let what = i32(round(i.color.b * 255.0)); // `Kb::show`
    let shop = what < 6;
    let rw = max(ww + 1.6, 3.2);
    let rh = select(2.6, max(wh + 0.6, 3.0), shop);
    let rdp = select(4.0, 6.0, shop);
    let sill = select(0.9, 0.45, shop);
    // which side of the window is u = 0 depends on the facade: mirror so the room is consistent
    let ox = select(fx - 0.5, 0.5 - fx, dot(Tu, Tin) < 0.0) * ww;
    let o = vec3f(ox, fy * wh + sill, 0.0); // floor at y = 0
    d.z = max(d.z, 1e-3);
    let tx = select((-rw * 0.5 - o.x) / d.x, (rw * 0.5 - o.x) / d.x, d.x > 0.0);
    let ty = select((0.0 - o.y) / d.y, (rh - o.y) / d.y, d.y > 0.0);
    let tz = (rdp - o.z) / d.z;
    let t = min(min(abs(tx), abs(ty)), tz);
    let p = o + d * t;
    let sun_in = vec3f(dot(G.sun_dir.xyz, Tu), dot(G.sun_dir.xyz, Bu), dot(n, G.sun_dir.xyz));
    if ((what > 0 && what < 5) || (what > 5 && what < 11)) {
        // a shop (`Kb::shop_pane`): which of its panes, of how many, and which shop
        let code = u32(id);
        let way = select(1.0, -1.0, dot(Tu, Tin) < 0.0);
        let along = (f32(code & 15u) + fx) * ww;
        let wide = f32(((code >> 4u) & 15u) + 1u) * ww;
        let at_glass = shadow_factor(i.rel, n, dist) * G.sun_dir.w;
        let lamp = mix(vec3f(1.0, 0.93, 0.82), vec3f(1.0, 0.82, 0.60), step(0.5, f32(what & 1))) * (0.52 + 2.1 * after_dark());
        let turn = vec3f(way, 1.0, 1.0);
        // (cafes and restaurants are dimmer and warmer in the evening than shops: their light hangs over the tables)
        let glow = select(lamp, vec3f(1.0, 0.74, 0.46) * (0.50 + 0.85 * after_dark()), what == 4);
        return shop_room(what, f32(code >> 8u), vec3f(along, fy * wh + 0.15, 0.0), vec3f(d.x * way, d.y, d.z), vec3f(wide, wh + 0.2, select(7.0, 4.6, what == 6)), wh + 0.15, indoors(sky_ambient(n)), G.sun_color.rgb * (0.8 * at_glass), sun_in * turn, glow, fw * ww) * i.color.rgg * (1.0 - F);
    }
    if (what == 5) {
        // (the panes of one hall look into one room; the glazing starts a step over its floor)
        let way = select(1.0, -1.0, dot(Tu, Tin) < 0.0);
        // (each house has its desk, lifts and seats at another place along the front)
        let along = ox + (id + 0.5) * ww * way + 15.0 * g_house.x + 2.5 * g_house.y;
        // a low pane is the light over the doors
        let foot = select(0.15, 2.45, wh < 1.6);
        let at_glass = shadow_factor(i.rel, n, dist) * G.sun_dir.w;
        let light = vec3f(1.0, 0.87, 0.70) * (0.42 + 1.5 * after_dark());
        return hall_room(vec3f(along, fy * wh + foot, 0.0), d, foot + wh + 0.3, foot + wh, indoors(sky_ambient(n)), G.sun_color.rgb * (0.8 * at_glass), sun_in, light, fw * ww) * i.color.rgg * (1.0 - F);
    }
    let rid = hash2(i32(id), i32(hu), 251u);
    let r0 = f32(rid & 255u) / 255.0;
    let r1 = f32((rid >> 8u) & 255u) / 255.0;
    let r2 = f32((rid >> 16u) & 255u) / 255.0;
    // walls: a colour of paint or paper per room; floor: boards or carpet; ceiling: white
    var paints = array<vec3f, 6>(vec3f(0.62, 0.58, 0.50), vec3f(0.55, 0.56, 0.52), vec3f(0.42, 0.50, 0.53), vec3f(0.58, 0.47, 0.36), vec3f(0.36, 0.42, 0.34), vec3f(0.66, 0.64, 0.60));
    var c = paints[(rid >> 24u) % 6u] * (0.85 + 0.2 * r2);
    var lightk = 1.0;
    var lamp_on = 0.0; // the lamp or the ceiling lights themselves
    if (t == abs(ty) && d.y < 0.0) {
        c = mix(vec3f(0.26, 0.16, 0.09), vec3f(0.22, 0.20, 0.19), step(0.6, r1)) * (0.8 + 0.25 * fract(p.x * 5.0 + floor(p.z * 1.5) * 0.37));
        // a rug, a table, a bed: dark and pale blocks on the floor
        let q = abs(vec2f(p.x - (r1 - 0.5) * rw * 0.4, p.z - 1.9)) - vec2f(0.9, 0.6);
        c = mix(c, paints[(rid >> 20u) % 6u] * 0.45, step(max(q.x, q.y), 0.0) * select(1.0, 0.0, shop));
        lightk = 0.8;
    } else if (t == abs(ty)) {
        c = vec3f(0.80, 0.79, 0.76);
        lightk = 0.9;
        if (shop) {
            // rows of ceiling lights
            lamp_on = step(abs(fract(p.x / 1.8) - 0.5), 0.09) * step(abs(fract(p.z / 1.5) - 0.5), 0.36);
        }
    } else if (t == tz) {
        // the back wall: a door ajar on the dark, a picture, a cupboard or a sofa against it
        let door_x = (r1 - 0.5) * rw * 0.7;
        let sofa_x = (0.5 - r0) * rw * 0.5;
        if (!shop) {
            c = mix(c, vec3f(0.62, 0.60, 0.56), step(abs(p.x - door_x), 0.50) * step(p.y, 2.12));
            c = mix(c, vec3f(0.045, 0.04, 0.035), step(abs(p.x - door_x), 0.42) * step(p.y, 2.04) * step(0.4, r0));
            let pic = abs(vec2f(p.x - sofa_x, p.y - 1.65)) - vec2f(0.28 + 0.25 * r2, 0.24);
            c = mix(c, vec3f(0.10, 0.08, 0.06), step(max(pic.x, pic.y), 0.0));
            c = mix(c, paints[(rid >> 16u) % 6u] * 0.7, step(max(pic.x, pic.y), -0.04));
            c = mix(c, paints[(rid >> 18u) % 6u] * 0.30, step(abs(p.x - sofa_x), 0.95) * step(p.y, 0.55 + 0.30 * step(0.6, abs(p.x - sofa_x))));
        } else {
            // shelves of goods up the wall
            let sh = p.y / 0.42;
            let gx = floor(p.x / 0.13);
            let g = h1(vec2f(gx, floor(sh) + id * 7.0), 253u);
            let goods = step(fract(sh), 0.35 + 0.5 * g) * step(p.y, 2.2);
            c = mix(vec3f(0.12, 0.11, 0.10), goods_colour(vec2f(floor(gx / (1.0 + floor(g * 3.0))), floor(sh) + id)), goods);
            c = mix(c, vec3f(0.38, 0.35, 0.31), step(0.93, fract(sh)) * step(p.y, 2.3));
        }
    }
    // daylight from the window, falling off into the room; after dark some rooms have the lamps on
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let sky = indoors(sky_ambient(n));
    let amb = sky * 0.34 * (1.0 - smoothstep(0.0, rdp, p.z) * 0.75);
    var inner = c * amb * lightk;
    // sunshine through the window: a bright patch on the floor and the walls that moves with the hour, and its bounce
    var sunny = vec3f(0.0);
    let facing = dot(n, G.sun_dir.xyz);
    if (facing > 0.02 && G.sun_dir.w > 0.01) {
        sunny = G.sun_color.rgb * (G.sun_dir.w * 0.8 * shadow_factor(i.rel, n, dist));
        let l = vec3f(dot(G.sun_dir.xyz, Tu), dot(G.sun_dir.xyz, Bu), facing);
        let q = p.xy + l.xy * (p.z / l.z);
        let soft = 0.008 + 0.012 * p.z + fw * ww;
        let in_ = vec2f(ww * 0.5 - abs(q.x), wh * 0.5 - abs(q.y - sill - wh * 0.5));
        let patch_ = smoothstep(-soft, soft, in_.x) * smoothstep(-soft, soft, in_.y);
        let onto = select(select(l.z, abs(l.x), t == abs(tx)), max(l.y, 0.0), t == abs(ty) && d.y < 0.0);
        inner += c * sunny * (patch_ * onto + 0.05 * facing * (1.0 - 0.6 * smoothstep(0.0, rdp, p.z)));
    }
    let night = max(1.0 - smoothstep(0.0, 0.25, day), after_dark());
    let lit_room = select(step(0.55, r0), 1.0, shop);
    let lamp = select(mix(vec3f(1.0, 0.66, 0.36), vec3f(1.0, 0.82, 0.60), r1), vec3f(1.0, 0.86, 0.68), shop) * select(1.4, 2.2, shop) * lit_room * select(night, 0.22 + night, shop);
    inner += c * lamp * (0.6 + 0.4 * smoothstep(rh, 0.0, p.y)) + lamp * lamp_on * 3.0;
    let fine = 1.0 - smoothstep(0.004, 0.02, fw * ww);
    if (shop) {
        // the display in the window: two rows of boxes, bottles and jars on a low stage behind the glass
        let shine = sky * 0.55 + sunny * max(facing, 0.0) * 0.8 + lamp * 0.9;
        var got = d.z <= 0.05;
        // what a tall window shows runs on over several panes: dressed figures, shelves up to the lintel, or goods
        let run = vec2f(floor(id / 4.0), hu);
        let show = select(1.0, h1(run, 263u), wh > 1.7);
        let blur = max(fw * ww, 0.003);
        if (!got && show < 0.72) {
            let along = o.x + (id + 0.5) * ww * select(1.0, -1.0, dot(Tu, Tin) < 0.0);
            // a printed board hangs in some panes, close behind the glass
            let b = o + d * (0.10 / d.z);
            let bw = min(ww * 0.36, 0.55);
            let by = b.y - sill - wh * 0.60;
            if (r2 > 0.70 && abs(b.x) < bw && abs(by) < bw * 1.25) {
                let hue = goods_colour(run + 9.0);
                let u = b.x / bw;
                let w = by / (bw * 1.25);
                // a picture on top (a pale shape on a coloured ground), print below
                let ground_ = mix(hue, vec3f(0.62, 0.60, 0.55), 0.25);
                let blob = length(vec2f(u * 0.9 + 0.2 * sin(w * 5.0 + r1 * 9.0), (w - 0.35) * 1.4));
                var c2 = select(vec3f(0.60, 0.58, 0.53), mix(vec3f(0.66, 0.62, 0.55) * (0.5 + 0.5 * r0), ground_, smoothstep(0.42, 0.47, blob)), w > -0.28);
                c2 = mix(c2, vec3f(0.09, 0.08, 0.08), step(abs(w + 0.48), 0.09) * step(abs(u), 0.72) * step(0.32, h1(vec2f(floor(u * 9.0), id), 264u)));
                c2 = mix(c2, vec3f(0.30, 0.28, 0.26), step(abs(w + 0.75), 0.03) * step(abs(u), 0.5) * step(0.3, h1(vec2f(floor(u * 16.0), id), 265u)));
                inner = c2 * shine;
                got = true;
            } else if (show < 0.40) {
                // figures, one a metre or so, on a low stage in front of a hung cloth or the open shop
                let q = o + d * (0.75 / d.z);
                let qx = along + d.x * (0.75 / d.z);
                let g = floor(qx / 1.15);
                let k = vec2f(g, run.x);
                let m = mannequin(qx - (g + 0.5 + 0.22 * (h1(k, 266u) - 0.5)) * 1.15, q.y - sill - 0.12, k, blur);
                let back = o + d * (1.35 / d.z);
                if (h1(run, 267u) > 0.4 && back.y < sill + 2.3) {
                    inner = paints[u32(h1(run, 268u) * 5.99)] * shine * (0.42 + 0.10 * sin(back.x * 30.0 + 2.0 * sin(back.x * 7.0)) * fine);
                }
                if (q.y < sill + 0.12) {
                    inner = vec3f(0.34, 0.31, 0.27) * shine * 0.7;
                } else if (h1(k, 269u) > 0.18) {
                    inner = mix(inner, m.rgb * shine, m.a);
                }
                got = true;
            } else {
                // shelves of goods from the sill to over a man's head
                let qx = along + d.x * (0.55 / d.z);
                let y = o.y + d.y * (0.55 / d.z) - sill;
                let pitch = 0.36;
                let sh = floor(y / pitch);
                let fy_ = y - sh * pitch;
                if (y < 1.95) {
                    let kin = vec2f(floor(qx / 0.62), sh + run.x * 5.0);
                    let per = mix(0.09, 0.24, h1(kin, 270u));
                    let g = floor(qx / per);
                    let high = pitch * mix(0.35, 0.82, h1(kin, 271u)) * (0.92 + 0.16 * h1(vec2f(g, sh), 272u));
                    let x = abs(fract(qx / per) - 0.5);
                    var c2 = vec3f(0.10, 0.09, 0.08) * (0.5 + fy_);
                    if (fy_ < high && x < 0.44 && y > 0.0 && h1(vec2f(g, sh), 273u) > 0.12) {
                        c2 = goods_colour(select(kin, vec2f(g, sh), h1(kin, 274u) > 0.75));
                        c2 = mix(c2, vec3f(0.60, 0.58, 0.52), 0.6 * step(abs(fy_ / high - 0.45), 0.14) * step(x, 0.34));
                        c2 *= 1.0 - 0.5 * smoothstep(0.30, 0.46, x);
                    }
                    c2 = mix(c2, vec3f(0.42, 0.39, 0.34), step(pitch - 0.03, fy_));
                    // the board above throws its shadow on what stands under it
                    c2 *= 1.0 - 0.45 * smoothstep(pitch * 0.55, pitch, fy_);
                    // (rows melt into one tone before they are finer than a pixel)
                    c2 = mix(c2, vec3f(0.17, 0.15, 0.13), smoothstep(0.05, 0.14, blur));
                    c2 = mix(c2, vec3f(0.42, 0.39, 0.34), step(abs(fract(qx / 1.24) - 0.5), 0.016));
                    inner = c2 * shine;
                    got = true;
                }
            }
        }
        for (var row = 0; row < 2 && !got; row++) {
            let q = o + d * ((0.38 + 0.34 * f32(row)) / d.z);
            let base_y = sill + 0.06 + 0.12 * f32(row);
            let per = 0.17 + 0.05 * f32(row);
            let g = floor(q.x / per + 40.0);
            let key = vec2f(g + 57.0 * f32(row), id * 3.0 + hu);
            let k = h1(key, 254u);
            let kind = h1(key, 253u);
            let x = (fract(q.x / per + 40.0) - 0.5) * per;
            let y = q.y - base_y;
            // (whole stretches stand empty, or hold rows of the same thing)
            let kin = vec2f(floor(g / 3.0), key.y);
            let high = mix(0.10, 0.36, mix(k, h1(kin, 252u), 0.6)) * (1.0 + 0.3 * f32(row));
            var half = per * mix(0.24, 0.44, h1(kin, 255u));
            var round_ = 0.0;
            if (kind > 0.55) {
                // bottles and jars: shoulders, a neck, a cap
                round_ = 1.0;
                half = min(half, 0.05) * mix(1.0, 0.36, smoothstep(0.62, 0.74, y / high));
            }
            if (h1(kin, 251u) > 0.24 && y > 0.0 && y < high && abs(x) < half) {
                var col = goods_colour(select(kin, key, k > 0.7));
                // a label with a line or two of print
                let lx = x / half;
                let ly = y / high;
                if (ly > 0.22 && ly < 0.55 && abs(lx) < 0.8) {
                    col = mix(col, vec3f(0.62, 0.60, 0.54), 0.75);
                    col *= 1.0 - 0.55 * step(0.55, fract(ly * 14.0)) * step(abs(lx + 0.12), 0.45) * fine;
                }
                col *= mix(1.0, 0.45 + 0.65 * sqrt(max(1.0 - lx * lx, 0.0)), round_);
                col *= select(1.0, 0.72, round_ < 0.5 && lx > 0.72); // the side of a box
                inner = col * shine * (0.62 + 0.38 * smoothstep(0.0, 0.10, y)) * (1.0 - 0.25 * f32(row));
                got = true;
            } else if (y <= 0.0) {
                inner = vec3f(0.34, 0.31, 0.27) * shine * 0.75;
                got = true;
            }
        }
    } else {
        // curtains, blinds and nets, a hand behind the glass; they catch the daylight
        let q = o + d * (0.09 / max(d.z, 0.12));
        let cx = clamp(q.x / ww + 0.5, 0.0, 1.0);
        let cy = clamp((q.y - sill) / wh, 0.0, 1.0);
        var cover = 0.0;
        var fold = 1.0;
        var net = false;
        let wave = sin(cx * ww * 52.0 + 2.5 * sin(cx * ww * 9.0 + r1 * 20.0));
        if (r2 > 0.72) {
            // a net over the whole window: denser in its folds, and the room shows through it
            let sway = sin(cx * ww * 17.0 + 1.7 * sin(cx * ww * 6.0 + r0 * 20.0));
            cover = 0.50 + 0.16 * sway + 0.06 * wave * fine;
            fold = 1.0 + 0.10 * sway + 0.08 * wave * fine;
            net = true;
        } else if (r2 > 0.44) {
            // a roller blind, let down to where someone left it, its bar at the foot
            let foot = 1.0 - (0.10 + 0.75 * r0 * r0);
            cover = smoothstep(foot - 0.004 - fw, foot + 0.004 + fw, cy);
            fold = 1.0 - 0.35 * cover * (1.0 - smoothstep(0.012, 0.02, cy - foot));
        }
        if (r2 > 0.14 && r2 < 0.74) {
            // drapes drawn to the sides, one further than the other
            let l = 0.10 + 0.20 * r1;
            let r = 0.10 + 0.24 * r0 * r0;
            let hang = 0.012 * wave;
            let drape = max(1.0 - smoothstep(l - 0.004 - fw, l + 0.004 + fw, cx + hang), smoothstep(1.0 - r - 0.004 - fw, 1.0 - r + 0.004 + fw, cx + hang));
            fold = mix(fold, 0.80 + 0.26 * wave * fine, drape);
            cover = max(cover, drape);
            net = net && drape < 0.5;
        }
        var cloths = array<vec3f, 5>(vec3f(0.62, 0.59, 0.52), vec3f(0.54, 0.51, 0.45), vec3f(0.36, 0.20, 0.17), vec3f(0.27, 0.31, 0.35), vec3f(0.46, 0.41, 0.28));
        let cloth = select(cloths[(rid >> 27u) % 5u], vec3f(0.66, 0.65, 0.61), net) * fold;
        inner = mix(inner, cloth * (sky * 0.80 + sunny * max(facing, 0.0) + lamp * 0.45) * (0.72 + 0.28 * cy), cover);
    }
    return inner * select(i.color, i.color.rgg, shop) * (1.0 - F); // (blue 0 marks a shop)
}

// ------------------------------------------------------------------ towers

// A tower's wall (kit.rs M_FACADE): one quad holds the windows of a whole face, so everything a window is made of is
// worked out here: a frame of solid parts, glass set back behind it (the reveals and their shadows by looking into the
// opening along the ray and towards the sun), panels under the windows, thin mullions, and the rooms behind.
// Lines are filtered by how much of them a pixel covers, so a wall fades to its average far away without shimmering.
struct Facade { alb: vec3f, rough: f32, f0: f32, ao: f32, sun: f32, n: vec3f, emit: vec3f };

// Share of the pixel [x - f/2, x + f/2] that lies in [a, b].
fn part_in(x: f32, a: f32, b: f32, f: f32) -> f32 {
    return clamp((min(x + f * 0.5, b) - max(x - f * 0.5, a)) / f, 0.0, 1.0);
}

// The same for [a, b] repeated every `per` (0 <= a < b <= per).
fn part_every(x: f32, a: f32, b: f32, per: f32, f_in: f32) -> f32 {
    let f = max(f_in, 1e-4);
    let mean = (b - a) / per;
    if (f > per * 1.5) { return mean; }
    let q = x - floor(x / per) * per;
    let c = part_in(q, a, b, f) + part_in(q - per, a, b, f) + part_in(q + per, a, b, f);
    return mix(min(c, 1.0), mean, smoothstep(per * 0.7, per * 1.5, f));
}

// The level direction along a wall, the way `T_in` runs. That one comes from differences between neighbouring pixels,
// whose rounding breaks what is seen deep in a room (its ceiling lights above all) into dust; the wall's normal is exact.
fn level_along(rel: vec3f, n: vec3f, T_in: vec3f) -> vec3f {
    let own = normalize(T_in - n * dot(T_in, n));
    let c = cross(local_up(rel), n);
    let l = length(c);
    if (l < 0.3) { return own; }
    let t = c / l;
    let along = dot(t, own);
    if (abs(along) < 0.98) { return own; }
    return select(-t, t, along > 0.0);
}

// The room behind a window: `o` where the ray enters (metres: across, over the floor), `d` its way (across, up, in).
// Daylight as it is in a room: it has come off walls, floors and the street and lost most of the sky's blue.
fn indoors(sky: vec3f) -> vec3f {
    return mix(vec3f(lum(sky)) * vec3f(1.05, 1.0, 0.92), sky, 0.35);
}

// How brightly a block of 2^`lod` rooms and floors is lit by night, 1 on average (offices: in stretches of a floor).
fn far_lights(room: vec2f, lod: f32, homes: bool) -> f32 {
    let s = exp2(lod);
    let c = floor(room / vec2f(s * select(3.0, 1.0, homes), s));
    let h = hashf(i32(c.x), i32(c.y), 283u + u32(lod));
    return 4.0 * h * h * h;
}

fn tower_room(cell: vec2f, o: vec2f, d_in: vec3f, w: f32, h: f32, homes: bool, amb: vec3f, sun: vec3f, fw: f32, night: f32) -> vec3f {
    let d = vec3f(d_in.xy, max(d_in.z, 0.02));
    let deep = select(9.0, 5.5, homes);
    let r = hash2(i32(cell.x), i32(cell.y), 271u);
    let r0 = f32(r & 255u) / 255.0;
    let r1 = f32((r >> 8u) & 255u) / 255.0;
    let r2 = f32((r >> 16u) & 255u) / 255.0;
    // offices: whole stretches of a floor share their lights; homes: each its own
    // (but for the rooms with walls of their own, `walled`)
    let zone = select(vec2f(floor(cell.x / 6.0), cell.y), cell + vec2f(select(500.0, 0.0, homes), 0.0), homes || r1 > 0.72);
    let on = step(select(0.5, 0.52, homes), hashf(i32(zone.x), i32(zone.y), 272u)) * select(step(0.12, r2), 1.0, homes);
    let warm = select(mix(vec3f(1.0, 0.86, 0.66), vec3f(0.86, 0.94, 1.0), step(0.6, hashf(i32(zone.x), i32(zone.y), 273u))), mix(vec3f(1.0, 0.68, 0.38), vec3f(1.0, 0.82, 0.58), r1), homes);
    let lamp = warm * on * mix(select(0.22, 0.0, homes), select(1.5, 1.2, homes), night);
    let ceil_h = h - 0.35;
    let tx = select(-o.x / d.x, (w - o.x) / d.x, d.x > 0.0);
    let ty = select(-o.y / d.y, (ceil_h - o.y) / d.y, d.y > 0.0);
    let tz = deep / d.z;
    // (side walls only between homes and in some of the offices)
    let walled = homes || r1 > 0.72;
    let t = min(select(1e6, abs(tx), walled), min(abs(ty), tz));
    let p = vec3f(o, 0.0) + d * t;
    let into = clamp(p.z / deep, 0.0, 1.0);
    var c = mix(vec3f(0.66, 0.64, 0.6), vec3f(0.55, 0.58, 0.62), r1);
    var glow = 0.0;
    if (t == abs(ty)) {
        if (d.y > 0.0) {
            c = vec3f(0.78);
            // rows of light panels in the ceiling
            // (each firm has its own: square panels, strips along or across, spots; some tubes are out, and by day they hardly
            // show against the light from the windows)
            let firm = hashf(i32(zone.x), i32(zone.y), 287u);
            let wide = fw * 3.0;
            var g = 0.0;
            var cell_ = vec2f(2.4, 2.4);
            if (firm < 0.34) { g = part_every(p.x, 0.9, 1.5, 2.4, wide) * part_every(p.z, 0.8, 1.4, 2.4, wide); }
            else if (firm < 0.56) { cell_ = vec2f(3.0, 1.8); g = part_every(p.x, 0.6, 1.9, 3.0, wide) * part_every(p.z, 0.7, 0.83, 1.8, wide) * 1.5; }
            else if (firm < 0.78) { cell_ = vec2f(2.1, 3.0); g = part_every(p.x, 0.9, 1.03, 2.1, wide) * part_every(p.z, 0.4, 2.4, 3.0, wide) * 1.5; }
            else { cell_ = vec2f(1.3, 1.3); g = part_every(p.x, 0.5, 0.68, 1.3, wide) * part_every(p.z, 0.5, 0.68, 1.3, wide) * 1.8; }
            let tube = vec2f(floor(p.x / cell_.x) + 13.0 * cell.x, floor(p.z / cell_.y) + 7.0 * cell.y);
            g *= mix(1.0, 0.55 + 0.45 * h1(tube, 288u), 1.0 - smoothstep(0.1, 0.4, fw)) * step(0.10, h1(tube, 289u));
            glow = select(g * mix(2.2, 5.0, night), 0.0, homes);
        } else {
            c = select(vec3f(0.2, 0.21, 0.23), vec3f(0.32, 0.22, 0.14), homes);
            // desks and beds as dark blocks near the glass
            c *= 1.0 - 0.5 * part_every(p.x + r0 * 3.0, 0.3, 1.9, 2.8, fw * 3.0) * part_every(p.z, 0.9, 2.0, 2.9, fw * 3.0);
        }
    } else if (t == tz && p.y < 1.4 && fract(r0 * 7.0 + p.x * 0.31) < 0.45) {
        c *= 0.4;
    }
    var o_c = c * (amb * (1.0 - 0.85 * smoothstep(0.0, 0.7, into)) + lamp * (0.55 + 0.45 * smoothstep(ceil_h, 0.0, p.y)) * 0.55) + lamp * glow;
    // blinds let down to some height, or curtains at the sides
    // (offices: a whole stretch often has them at one height, some hang half down on their own)
    let zone_ = hashf(i32(zone.x), i32(zone.y), 279u);
    let level = select(r0 * r0, mix(zone_, r0, step(0.6, r1)), !homes);
    // (nobody pulls two blinds to quite one height, and few go down all the way)
    let drop = select(0.0, h * clamp(select(0.18, 0.10, homes) + select(0.52, 0.72, homes) * level + 0.16 * (r1 - 0.5), 0.06, 0.86), r2 > select(select(0.66, 0.42, zone_ > 0.55), 0.5, homes));
    var cover = part_in(o.y, h - drop, h, max(fw, 0.01));
    if (homes && r1 > 0.45) {
        cover = max(cover, 1.0 - part_in(o.x, w * (0.1 + 0.16 * r0), w * (0.92 - 0.14 * r2), max(fw, 0.01)));
    }
    let cloth = select(vec3f(0.72, 0.71, 0.68), mix(vec3f(0.8, 0.77, 0.7), vec3f(0.42, 0.4, 0.44), step(0.7, r0)), homes) * (0.93 + 0.07 * part_every(select(o.y, o.x, homes), 0.0, 0.03, 0.06, fw))
        // each its own age, in soft waves, in the shade of the head, with a bar in the hem
        * (0.80 + 0.32 * fract(r0 * 11.0 + r1 * 3.0)) * (1.0 + 0.09 * vn(vec2f(o.x * 2.6 + r0 * 40.0, o.y * 0.35), 285u))
        * (1.0 - 0.38 * smoothstep(0.75, 0.0, h - o.y))
        * (1.0 - select(0.45 * part_in(o.y, h - drop, h - drop + 0.05, max(fw, 0.01)), 0.0, homes));
    // (cloth hangs right behind the glass, in nearly full daylight)
    return mix(o_c, cloth * (amb * select(2.5, 1.9, homes) + sun * select(0.7, 1.0, homes) + lamp * 0.35), cover);
}

// What stands on an office's window sill and on the desk behind it: plants, files, a box; the back of a screen.
fn on_sill(cell: vec2f, o: vec3f, d: vec3f, sill_: f32, w: f32, fw: f32) -> vec4f {
    let q = o + d * (0.14 / max(d.z, 0.05));
    // (glass down to the floor: low cupboards along it carry them)
    let sill = select(sill_, sill_ + 0.45, sill_ < 0.3);
    if (sill > sill_ && q.y < sill && h1(vec2f(floor(q.x / 0.9) + cell.x * 3.0, cell.y), 361u) < 0.6) {
        return vec4f(vec3f(0.34, 0.34, 0.33) * (1.0 - 0.5 * step(0.485, abs(fract(q.x / 0.45) - 0.5))) * select(1.0, 1.3, q.y > sill - 0.025), 1.0);
    }
    let y = q.y - sill;
    if (y > 0.0 && y < 0.62 && q.x > 0.04 && q.x < w - 0.04) {
        let g = floor(q.x / 0.42);
        let k = vec2f(g + cell.x * 11.0, cell.y);
        let what = h1(k, 340u);
        let x = (q.x / 0.42 - g - 0.5) * 0.42 + 0.10 * (h1(k, 341u) - 0.5);
        if (what < 0.16) {
            // a plant in its pot
            let high = 0.22 + 0.30 * h1(k, 342u);
            if (y < 0.12) {
                if (abs(x) < 0.055 + 0.15 * y) { return vec4f(mix(vec3f(0.42, 0.40, 0.37), vec3f(0.30, 0.13, 0.08), step(0.5, h1(k, 343u))) * (1.0 - 5.0 * abs(x)), 1.0); }
            } else {
                let leaf = pot_plant(vec2f(x, y - 0.11), high, k);
                if (leaf.a > 0.5) { return leaf; }
            }
        } else if (what < 0.30) {
            // files and books, one leaning on the next
            let b = floor((x + 0.21) / 0.055);
            if (abs(x) < 0.165 && y < 0.24 + 0.07 * h1(k + vec2f(b, 7.0), 346u)) {
                return vec4f(mix(goods_colour(k + vec2f(floor(b / 2.0), 3.0)), vec3f(0.35), 0.5) * (1.0 - 0.5 * step(0.42, abs(fract((x + 0.21) / 0.055) - 0.5))), 1.0);
            }
        } else if (what < 0.36 && abs(x) < 0.15 && y < 0.2) {
            return vec4f(vec3f(0.36, 0.26, 0.16) * (1.0 - 0.3 * step(abs(x), 0.02)), 1.0);
        }
    }
    let m = o + d * (0.85 / max(d.z, 0.05));
    let g = floor(m.x / 1.5);
    let k = vec2f(g + cell.x * 5.0, cell.y + 0.5);
    let x = (m.x / 1.5 - g - 0.5) * 1.5 + 0.4 * (h1(k, 347u) - 0.5);
    if (h1(k, 348u) < 0.6 && m.x > 0.1 && m.x < w - 0.1) {
        if (abs(x) < 0.29 && m.y > 0.90 && m.y < 1.27) { return vec4f(vec3f(0.035, 0.036, 0.04) * (1.0 + 1.5 * step(abs(m.y - 1.08), 0.02) * step(abs(x), 0.03)), 1.0); }
        if (abs(x) < 0.03 && m.y > 0.74 && m.y <= 0.90) { return vec4f(vec3f(0.12), 1.0); }
    }
    return vec4f(0.0);
}

// The room behind an office's modelled pane: the same desks, ceiling lights and blinds as behind a tower's drawn ones.
// `up` is the height above the building's foot.
fn office_room(i: VOut, n: vec3f, layer: u32, T: vec3f, up: f32, fw: f32) -> vec3f {
    let ww = max(f32(layer) * 0.1, 0.4);
    let wh = max(floor(i.uv.y) * 0.1, 0.4);
    let sill = clamp(3.2 - wh, 0.0, 0.9);
    let h = max(wh + sill + 0.35, 3.0);
    let rd = normalize(i.rel);
    let up_ = local_up(i.rel);
    let d = vec3f(dot(rd, T), dot(rd, up_), max(-dot(rd, n), 0.0));
    let sun_up = dot(G.sun_dir.xyz, n);
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let night = max(1.0 - smoothstep(0.0, 0.25, day), after_dark());
    let amb = indoors(sky_ambient(n)) * 0.35;
    var sun = vec3f(0.0);
    if (sun_up > 0.02) { sun = G.sun_color.rgb * (G.sun_dir.w * sun_up * 0.5 * shadow_factor(i.rel, n, length(i.rel))); }
    let cell = vec2f(floor(i.uv.x), floor((up + (0.5 - fract(i.uv.y) / 0.98) * wh) / 3.8)); // (by the pane's middle: one floor a pane)
    let far = smoothstep(0.3, 0.8, fw / min(ww, wh));
    let mean = vec3f(0.5) * amb * 0.42 + vec3f(0.42, 0.40, 0.34) * mix(0.05, 0.42, night);
    if (far >= 1.0) { return mean; }
    let o = vec2f(fract(i.uv.x) / 0.98 * ww, fract(i.uv.y) / 0.98 * wh + sill);
    var c = tower_room(cell, o, d, ww, h, false, amb, sun, fw, night);
    let near_ = 1.0 - smoothstep(0.05, 0.12, fw);
    if (near_ > 0.0) {
        let t = on_sill(cell, vec3f(o, 0.0), d, sill, ww, fw);
        c = mix(c, t.rgb * (amb * 1.9 + sun * 0.6), t.a * near_);
    }
    return mix(c, mean, far);
}

// What coated office glass mirrors besides the sky: the other side of the street. It is made up, not looked up: a row of
// houses of several heights and colours `STREET_W` away, a taller row behind it, the carriageway below. Ray tracing puts
// the real street in its place where it reaches (`lit`). `n` is the wall's normal, `nn` the pane's, `T` runs along the
// wall, `at` is the point from the building's foot, `fw` a pixel's size on the glass.
const STREET_W: f32 = 24.0;
// A building is drawn as a mesh of size 1 about its middle, scaled to its own: the way to a point from the middle of its foot.
fn from_foot(rel: vec3f, ent: u32) -> vec3f {
    return rel - ents[ent].model[3].xyz + 0.5 * ents[ent].model[1].xyz;
}

fn facing_houses(n: vec3f, nn: vec3f, T: vec3f, at: vec3f, rel: vec3f, fw: f32) -> vec4f {
    let dist = max(length(rel), 0.1);
    let r = reflect(rel / dist, nn);
    let away = dot(r, n);
    if (away < 0.01 || abs(n.y) > 0.5) { return vec4f(0.0); }
    let along = dot(r, T);
    let sun = G.sun_color.rgb * G.sun_dir.w;
    let sky = sky_ambient(vec3f(0.0, 1.0, 0.0));
    let L = G.sun_dir.xyz;
    let face = max(-dot(L, n), 0.0); // the sun on the houses opposite, which look this way
    let dark = after_dark();
    // the row it looks at: which wall it is, so that the sides of a building do not mirror the same houses
    let side = i32(floor(atan2(n.x, n.z) * 2.546 + 0.5));
    // toughened glass is never flat: soft waves from the rollers of its oven bend straight lines, and no image in it is
    // as sharp as the thing itself
    let on_glass = vec2f(dot(at, T), at.y);
    let wave = vec2f(vn(on_glass * vec2f(0.9, 2.1), 380u), vn(on_glass * vec2f(1.3, 0.8) + 9.0, 381u)) * (1.0 - smoothstep(0.1, 0.5, fw));
    let veil = 0.004 + 0.003 * vn(on_glass * 0.23, 382u);
    for (var row = 0; row < 2; row++) {
        let far = f32(row);
        let t = STREET_W * (1.0 + 2.2 * far) / away;
        let y = at.y + r.y * t + wave.y * 0.005 * t;
        if (y < 0.0) {
            // the street: a pavement on the far side, asphalt before it
            let across = STREET_W * at.y / max(at.y - y, 1e-3);
            let lit_ = max(L.y, 0.0) * sun * 0.45 + sky * 0.6;
            return vec4f(mix(vec3f(0.085), vec3f(0.24, 0.23, 0.21), smoothstep(STREET_W - 5.2, STREET_W - 4.8, across)) * lit_, 1.0);
        }
        let u = dot(at, T) + along * t + wave.x * 0.0055 * t;
        if (row == 0) {
            // trees along the far pavement, in the shade of this side or in the sun
            let tt = (STREET_W - 3.5) / away;
            let ty = at.y + r.y * tt;
            let tu = (dot(at, T) + along * tt) / 9.0;
            let k = floor(tu);
            let hk = hash2(i32(k), side * 7 + 5, 294u);
            let big = 1.9 + 1.3 * f32(hk & 255u) / 255.0;
            let q = vec2f((tu - k - 0.5) * 9.0 + 1.6 * (f32((hk >> 8u) & 255u) / 255.0 - 0.5), ty - 3.2 - big);
            let ft = fw * (1.0 + tt / dist);
            let rag = 0.38 * (vn(vec2f(tu * 9.0, ty) * 1.3, 295u) - 0.5) + 0.22 * (vn(vec2f(tu * 9.0, ty) * 4.1, 296u) - 0.5) * (1.0 - smoothstep(0.1, 0.4, ft));
            let edge = big * (1.0 + rag) - length(q * vec2f(1.0, 0.85));
            if ((hk >> 16u) % 100u < 62u && (edge > 0.0 || (abs(q.x) < 0.14 && q.y < 0.0 && ty > 0.0))) {
                let leaf = mix(vec3f(0.045, 0.075, 0.022), vec3f(0.10, 0.14, 0.04), vn(vec2f(tu * 9.0, ty) * 2.7, 297u));
                let in_sun = smoothstep(-1.0, 1.0, ty - 21.0 + (STREET_W - 3.5) * max(L.y, 0.0) / max(face, 0.05));
                let light = sky * (0.35 + 0.45 * smoothstep(-big, big, q.y)) + sun * in_sun * (0.35 * face + 0.25 * max(L.y, 0.0));
                return vec4f(select(vec3f(0.07, 0.055, 0.045), leaf, edge > 0.0) * light, 1.0);
            }
        }
        let plot = 21.0 + 13.0 * far;
        // (no two plots of one width: a row as regular as the windows would show the same picture in each of them)
        var c = floor(u / plot);
        var from_ = (c + 0.36 * (hashf(i32(c), side * 7 + row, 290u) - 0.5)) * plot;
        var to_ = (c + 1.0 + 0.36 * (hashf(i32(c) + 1, side * 7 + row, 290u) - 0.5)) * plot;
        if (u < from_) {
            c -= 1.0;
            to_ = from_;
            from_ = (c + 0.36 * (hashf(i32(c), side * 7 + row, 290u) - 0.5)) * plot;
        } else if (u >= to_) {
            c += 1.0;
            from_ = to_;
            to_ = (c + 1.0 + 0.36 * (hashf(i32(c) + 1, side * 7 + row, 290u) - 0.5)) * plot;
        }
        let width = to_ - from_;
        let h = hash2(i32(c), side * 7 + row, 291u);
        let h0 = f32(h & 255u) / 255.0;
        let h1_ = f32((h >> 8u) & 255u) / 255.0;
        let h2_ = f32((h >> 16u) & 255u) / 255.0;
        let x = u - from_;
        // storeys set back at one end or the other, a stair head and tanks on the roof: no roofline runs straight for long
        let storey = mix(2.8, 4.6, h2_);
        let back = step(0.35, h2_) * select(step(width * 0.62, x), step(x, width * 0.4), h1_ > 0.5);
        let eaves = 4.4 + storey * floor((mix(5.0, 25.0, h0) + far * mix(4.0, 45.0, h1_ * h1_)) / storey - 2.0 * back) + 1.0;
        let hut = width * mix(0.2, 0.7, fract(h0 * 17.0));
        let high = select(0.0, 2.6, abs(x - hut) < 2.2) + select(0.0, 1.7, abs(x - fract(h1_ * 31.0) * width) < 0.8);
        let top = eaves + high;
        if (y > top || h2_ < 0.08) { continue; }
        // a pixel on that wall
        let f = fw * (1.0 + t / dist) / max(away, 0.15) + veil * t;
        // (neighbours are never of one family: brick, pale stone, grey)
        var walls = array<vec3f, 6>(vec3f(0.31, 0.19, 0.14), vec3f(0.36, 0.28, 0.21), vec3f(0.52, 0.47, 0.39), vec3f(0.60, 0.56, 0.49), vec3f(0.40, 0.39, 0.37), vec3f(0.27, 0.28, 0.29));
        let family = ((i32(c) + row + side) % 3 + 3) % 3;
        var wall = walls[family * 2 + i32((h >> 24u) & 1u)] * (0.85 + 0.3 * h1_);
        // its windows with their frames, the shade under each head, sills, a course at every floor or balconies, a cornice
        let bay = mix(2.6, 4.2, h1_);
        let fy = y - 4.4;
        let body = step(0.0, fy) * step(y, eaves - 1.0) * part_in(x, 0.8, width - 0.8, max(f, 0.01));
        let wide = select(vec2f(0.24, 0.76), vec2f(0.06, 0.94), h0 > 0.6) * bay;
        let foot = select(0.9, 0.35, h0 > 0.6);
        let head = storey - 0.75;
        let hole = part_every(x, wide.x, wide.y, bay, f) * part_every(fy, foot, head, storey, f) * body;
        let mid = 0.5 * (wide.x + wide.y);
        let light_ = part_every(x, wide.x + 0.07, mid - 0.035, bay, f) + part_every(x, mid + 0.035, wide.y - 0.07, bay, f);
        let win = light_ * part_every(fy, foot + 0.07, head - 0.07, storey, f) * body;
        let shop = part_every(x, 0.5, 4.6, 5.2, f) * part_in(y, 0.5, 3.3, max(f, 0.01));
        let open = max(win, shop);
        wall = mix(wall, select(vec3f(0.55, 0.54, 0.51), vec3f(0.09, 0.09, 0.10), h2_ > 0.6), max(hole - win, 0.0));
        wall *= 1.0 + 0.22 * part_every(fy, foot - 0.14, foot, storey, f) * part_every(x, wide.x - 0.08, wide.y + 0.08, bay, f) * body;
        wall *= 1.0 - 0.28 * part_every(fy, storey - 0.22, storey - 0.10, storey, f) * body;
        wall *= 1.0 - 0.35 * part_in(y, eaves - 0.9, eaves - 0.6, max(f, 0.01)) - 0.25 * part_in(y, 3.6, 3.8, max(f, 0.01));
        wall *= 0.88 + 0.24 * vn(vec2f(u * 0.5, y * 0.16), 298u) + 0.16 * vn(vec2f(u * 0.13, y * 0.09), 299u);
        // (what is grimy, and the shade one house throws on the next)
        wall *= 0.72 + 0.28 * smoothstep(0.0, 1.6, min(x, width - x));
        let rail = step(0.45, h2_) * step(h2_, 0.75) * part_every(fy, 0.0, 1.0, storey, f) * part_every(x, 0.3, bay * 2.0 - 1.2, bay * 2.0, f) * body;
        // the sun comes over the roofs of this side: a line of shade across the houses, sharp enough to see
        let line = 21.0 - STREET_W * (1.0 + 2.2 * far) * max(L.y, 0.0) / max(face, 0.05);
        let lit_ = smoothstep(line - 0.4 - f, line + 0.4 + f, y);
        var col = wall * (sun * face * lit_ + sky * (0.48 + 0.27 * clamp(y / 25.0, 0.0, 1.0)) + sun * (max(L.y, 0.0) * 0.09));
        let room = vec2f(floor(x / bay), floor(fy / storey));
        let on = step(0.55, hashf(i32(room.x + c * 16.0), i32(room.y), 292u));
        // (glass mirrors sky in its upper part, the street in its lower; some have cloth behind; the reveal shades the head)
        let own = hashf(i32(room.x + c * 16.0), i32(room.y), 293u);
        let up_ = clamp((fract(fy / storey) * storey - foot) / (head - foot), 0.0, 1.0);
        let deep = 1.0 - 0.55 * part_every(fy, head - 0.35, head, storey, f);
        let pane = sky * (mix(0.05, 0.13, up_) + 0.22 * step(0.72, own) + 0.05 * own) * deep + vec3f(1.0, 0.74, 0.45) * (0.45 * dark * max(on * step(0.0, fy), shop));
        col = mix(col, pane, open);
        col = mix(col, wall * 0.5 * sky + vec3f(0.55, 0.60, 0.62) * (sky * 0.30 + sun * face * lit_ * 0.35), rail * 0.6);
        // (far down the street the air takes it; and from a long way off no roofline is one sharp edge across a tower: every
        // pane is a little out of true, and what they show runs into one soft tone, thinner towards its top)
        let soft = smoothstep(50.0, 200.0, dist);
        col = mix(col, wall * 0.45 * (sun * face * lit_ + sky), 0.45 * soft);
        // (glass keeps a little of every colour back, and the image thins out over its roofline)
        col = mix(col, vec3f(lum(col)) * vec3f(0.94, 1.0, 1.05), 0.30);
        return vec4f(col, 0.86 * (1.0 - smoothstep(top - 0.4 - 2.5 * f, top, y)) * exp(-t / 420.0) * (1.0 - 0.35 * soft) * (1.0 - soft * smoothstep(top * 0.35, top, y)));
    }
    return vec4f(0.0);
}

fn facade(i: VOut, n: vec3f, layer: u32, T_in: vec3f, B_in: vec3f, px: vec2f) -> Facade {
    var o: Facade;
    let pat = layer & 15u;
    let kind = (layer >> 4u) & 7u;
    let under = (layer >> 7u) & 7u;
    var bays = array<f32, 4>(1.5, 3.0, 4.5, 6.0);
    let bw = bays[(layer >> 10u) & 3u];
    let fh = max(i.tint * 8.0, 2.4);
    let wall = i.color;
    // metres along the wall and up it; a pixel's size in both
    let q = vec2f(i.uv.x * bw, (i.uv.y - 64.0) * fh);
    let f = max(px * vec2f(bw, fh), vec2f(1e-4));
    let fm = max(f.x, f.y);
    let dist = length(i.rel);
    g_town = mix(1.0, 0.3, smoothstep(12.0, 80.0, q.y));
    let rd = i.rel / max(dist, 1e-4);
    let T = level_along(i.rel, n, T_in);
    let b_ = cross(n, T);
    let B = select(-b_, b_, dot(b_, B_in) > 0.0);
    let vd = vec3f(dot(rd, T), dot(rd, B), max(-dot(rd, n), 0.0));
    let L = G.sun_dir.xyz;
    let sd = vec3f(dot(L, T), dot(L, B), dot(L, n));

    // the pattern: a cell (cw x ch) with an opening [x0, x1] x [y0, y1] set back by `deep`; in it a panel up to `sp`
    // over the floor, and `subs` panes side by side
    var cw = bw;
    var ch = fh;
    var x0 = 0.04;
    var x1 = 0.04; // (margins)
    var y0 = 0.05;
    var y1 = 0.05;
    var deep = 0.1;
    var sp = 0.0;
    var subs = 1.0;
    var stone = 0.55; // roughness of the solid parts
    var homes = false;
    switch pat {
        case 0u: { sp = 0.27 * fh; subs = max(round(bw / 1.5), 1.0); deep = 0.09; stone = 0.38; }
        case 1u: { x0 = 0.0; x1 = 0.0; y0 = 0.27 * fh; y1 = 0.13 * fh; deep = 0.22; subs = max(round(bw / 1.5), 1.0); stone = 0.6; }
        case 2u: { x0 = 0.13 * bw; x1 = x0; y0 = 0.0; y1 = 0.0; deep = 0.38; sp = 0.3 * fh; subs = 2.0; stone = 0.7; }
        case 3u: { x0 = 0.21 * bw; x1 = x0; y0 = 0.27 * fh; y1 = 0.17 * fh; deep = 0.24; subs = 2.0; stone = 0.8; }
        case 4u: { cw = bw * 0.5; x0 = 0.03; x1 = 0.03; deep = 0.07; stone = 0.42; }
        case 5u: { ch = fh * 2.0; x0 = 0.3; x1 = 0.3; y0 = 0.32; y1 = 0.32; deep = 0.5; subs = 2.0; stone = 0.5; }
        case 6u: { x0 = 0.012; x1 = 0.012; y0 = 0.012; y1 = 0.012; deep = 0.015; subs = max(round(bw / 1.5), 1.0); stone = 0.3; }
        case 7u: { x0 = 0.0; x1 = 0.0; ch = fh / 5.0; y0 = 0.0; y1 = 0.07; deep = 0.4; stone = 0.4; }
        case 8u: { x0 = 0.15 * bw; x1 = x0; y0 = 0.17 * fh; y1 = 0.12 * fh; deep = 0.75; subs = 2.0; stone = 0.85; }
        case 9u: { x0 = 0.0; x1 = 0.0; ch = 0.3; y0 = 0.0; y1 = 0.09; deep = 0.2; stone = 0.45; }
        case 10u: { x0 = 0.05; x1 = 0.05; y0 = 0.16; y1 = 0.16; deep = 0.16; subs = 2.0; stone = 0.65; homes = true; }
        default: { x0 = 0.19 * bw; x1 = x0; y0 = 0.0; y1 = 0.04; sp = 0.31 * fh; deep = 0.32; subs = 2.0; stone = 0.8; }
    }
    if (i.ao < 0.5) { deep = max(deep, 0.3); }
    let ax = x0;
    let bx_ = cw - x1;
    let ay = y0;
    let by = ch - y1;

    // the ray goes on to the back of the opening: beyond its edge it has met the reveal
    let near = 1.0 - smoothstep(0.35, 1.0, fm / max(deep, 0.02) * 0.5);
    let slip = clamp(vd.xy / max(vd.z, 0.12), vec2f(-4.0), vec2f(4.0)) * deep * near;
    let open_x = select(part_every(q.x, ax, bx_, cw, f.x), 1.0, x0 + x1 == 0.0);
    let open_y = select(part_every(q.y, ay, by, ch, f.y), 1.0, y0 + y1 == 0.0);
    let open = open_x * open_y;
    let g = q + slip;
    // (whether it is still the same opening: within its cell)
    let cell0 = floor(q / vec2f(cw, ch));
    let l = g - cell0 * vec2f(cw, ch);
    var seen = 1.0;
    if (near > 0.0) {
        let ix = select(part_in(l.x, ax, bx_, max(f.x, 0.004)), 1.0, x0 + x1 == 0.0);
        let iy = select(part_in(l.y, ay, by, max(f.y, 0.004)), 1.0, y0 + y1 == 0.0);
        seen = mix(1.0, ix * iy, near);
    }
    // the sun on the back: the way to it crosses the opening, or the solid parts shade it
    var sunlit = 1.0;
    if (sd.z > 0.02) {
        let shift = clamp(sd.xy / max(sd.z, 0.08), vec2f(-6.0), vec2f(6.0)) * deep;
        let c = l + shift;
        let soft = vec2f(0.03) + f;
        let ix = select(part_in(c.x, ax, bx_, soft.x), 1.0, x0 + x1 == 0.0);
        let iy = select(part_in(c.y, ay, by, soft.y), 1.0, y0 + y1 == 0.0);
        // (far away: the share of the opening that the shade takes)
        let share = clamp(1.0 - abs(shift.x) / max(bx_ - ax, 0.1) * step(1e-4, x0 + x1), 0.0, 1.0) * clamp(1.0 - abs(shift.y) / max(by - ay, 0.1) * step(1e-4, y0 + y1), 0.0, 1.0);
        sunlit = mix(share, ix * iy, 1.0 - smoothstep(0.3, 0.9, fm / min(cw, ch) * 1.5));
    }

    // ---- the pane: its number, and the storey it belongs to
    let floor_n = floor(g.y / fh);
    let fy = g.y - floor_n * fh;
    let pane_w = cw / subs;
    let pane = vec2f(floor(g.x / pane_w), floor_n);
    let room_w = max(pane_w * select(1.0, 2.0, pane_w < 2.0), 2.4);
    let hp = hash2(i32(pane.x), i32(pane.y), 274u);
    let h0 = f32(hp & 255u) / 255.0;
    let h1_ = f32((hp >> 8u) & 255u) / 255.0;
    let h2_ = f32((hp >> 16u) & 255u) / 255.0;
    // from cells of a pixel's size on, what differs from pane to pane averages out
    let each = 1.0 - smoothstep(0.35, 0.9, max(f.x / pane_w, f.y / fh));

    // panels: under the windows, or whole panes of some patterns
    var panel = 0.0;
    if (sp > 0.0) { panel = part_every(g.y, 0.0, sp, fh, f.y); }
    if (pat == 4u) { panel = mix(0.42, step(h0, 0.42), each); }
    if (pat == 5u) { panel = part_every(g.y - fh + 0.25, 0.0, 0.5, ch, f.y); }
    if (pat == 7u) { panel = part_every(g.y, 0.0, 0.2 * fh, fh, f.y); }
    if (pat == 10u) { panel = mix(0.3, step(hashf(i32(pane.x), i32(floor(pane.y / 3.0)), 278u), 0.3), each); } // (the same for three storeys)
    if (pat == 9u) { panel = 1.0; }
    var pcol = wall;
    var prough = stone;
    var pf0 = 0.04;
    var sheet = 0.0; // 1: the panels are painted glass, which mirrors like the windows do
    switch under {
        case 0u: { pcol = vec3f(0.02, 0.028, 0.034); prough = 0.05; pf0 = 0.14; sheet = 1.0; }
        case 1u: { pcol = vec3f(0.018, 0.018, 0.02); prough = 0.25; pf0 = 0.05; }
        case 2u: { pcol = vec3f(0.2, 0.21, 0.22); prough = 0.4; pf0 = 0.08; }
        case 3u: { pcol = vec3f(0.62, 0.62, 0.6); prough = 0.35; pf0 = 0.05; }
        case 4u: { pcol = vec3f(0.13, 0.085, 0.05); prough = 0.38; pf0 = 0.14; }
        case 5u: { pcol = vec3f(0.036, 0.066, 0.1); prough = 0.05; pf0 = 0.16; sheet = 1.0; }
        case 6u: { pcol = vec3f(0.042, 0.074, 0.062); prough = 0.05; pf0 = 0.16; sheet = 1.0; }
        default: { pcol = wall * 0.86; }
    }
    if (pat == 9u) { pcol = wall * 0.12; }
    pcol *= 1.0 + (h1_ - 0.5) * 0.14 * each;
    // cast ornament on the panels of the old towers: an upright groove or three
    if (pat == 11u || pat == 2u) {
        let gx = g.x - floor(g.x / cw) * cw;
        pcol *= 1.0 - 0.45 * part_every(gx, 0.0, 0.05, 0.3, f.x) * part_in(fy, sp * 0.18, sp * 0.82, max(f.y, 0.01));
    }

    // mullions between the panes, a transom in tall ones
    var bars = 0.0;
    // (single windows in masonry have a frame all round, and each house its own way to divide them)
    let punched = pat == 3u || pat == 8u;
    let bar_w = select(select(0.05, 0.022, pat == 6u), 0.07, punched);
    if (subs > 1.0 || pat == 1u || pat == 7u) { bars = part_every(g.x + bar_w * 0.5, 0.0, bar_w, pane_w, f.x); }
    if (pat == 11u) { bars = max(bars, part_every(g.y - 0.62 * fh, 0.0, 0.05, fh, f.y)); }
    if (punched) {
        let way = fract(g_house.x * 7.0 + g_house.y * 3.0);
        if (way < 0.75) { bars = max(bars, part_every(g.y - select(select(0.62, 0.52, way < 0.5), 0.40, way < 0.25) * fh, 0.0, 0.06, fh, f.y)); }
        let rim = 1.0 - part_in(l.x, ax + 0.085, bx_ - 0.085, f.x) * part_in(l.y, ay + 0.085, by - 0.085, f.y);
        bars = max(bars, rim);
    }
    if (homes || pat == 5u) { bars = max(bars, part_every(g.y - 1.05, 0.0, 0.04, fh, f.y)); }
    if (pat == 7u) { bars = max(bars, part_every(g.x, 0.0, 0.04, 1.5, f.x)); }

    // ---- the glass
    var tr = vec3f(0.52, 0.555, 0.55);
    var gf0 = 0.11;
    var galb = vec3f(0.004);
    switch kind {
        case 1u: { tr = vec3f(0.22, 0.30, 0.37); gf0 = 0.21; galb = vec3f(0.004, 0.012, 0.024); }
        case 2u: { tr = vec3f(0.22, 0.31, 0.28); gf0 = 0.20; galb = vec3f(0.004, 0.018, 0.013); }
        case 3u: { tr = vec3f(0.30, 0.24, 0.165); gf0 = 0.18; galb = vec3f(0.012, 0.0095, 0.005); }
        case 4u: { tr = vec3f(0.2, 0.22, 0.24); gf0 = 0.4; galb = vec3f(0.012); }
        case 5u: { tr = vec3f(0.09, 0.095, 0.1); gf0 = 0.07; galb = vec3f(0.002); }
        case 6u: { tr = vec3f(0.3, 0.2, 0.07); gf0 = 0.26; galb = vec3f(0.14, 0.085, 0.022); }
        case 7u: { tr = vec3f(0.78, 0.82, 0.81); gf0 = 0.05; }
        default: {}
    }
    let F = gf0 + (1.0 - gf0) * pow(1.0 - vd.z, 5.0);
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let night = max(1.0 - smoothstep(0.0, 0.25, day), after_dark());
    let amb = indoors(sky_ambient(n)) * 0.35;
    // far away the rooms are their average: dim by day, some lit by night
    let lit_mean = select(vec3f(0.92, 0.86, 0.74) * 0.46, vec3f(1.0, 0.74, 0.46) * 0.42, homes);
    var some = 1.0;
    // (not one even glow, though: offices are lit by the floor and flats here and there, so blocks of rooms a pixel or two
    // in size still differ, few bright and most dark. `some` is 1 on average.)
    let wide = max(f.x / room_w, f.y / fh) * 1.6;
    if (night > 0.0 && wide > 0.3) {
        let lod = max(log2(wide), 0.0);
        some = mix(far_lights(vec2f(g.x / room_w, g.y / fh), floor(lod), homes), far_lights(vec2f(g.x / room_w, g.y / fh), floor(lod) + 1.0, homes), fract(lod));
    }
    var inner = vec3f(0.5) * amb * 0.42 + lit_mean * mix(select(0.05, 0.0, homes), 0.62 * some, night);
    let rfade = 1.0 - smoothstep(0.3, 0.8, max(f.x / room_w, f.y / fh));
    if (rfade > 0.0 && i.ao >= 0.5) {
        let rc = vec2f(floor(g.x / room_w), floor_n);
        let in_sun = G.sun_color.rgb * (G.sun_dir.w * max(sd.z, 0.0) * sunlit * 0.5);
        var r = tower_room(rc, vec2f(g.x - rc.x * room_w, fy), vd, room_w, fh, homes, amb, in_sun, fm, night);
        let near_ = 1.0 - smoothstep(0.05, 0.12, fm);
        if (!homes && near_ > 0.0) {
            let t = on_sill(rc, vec3f(g.x - rc.x * room_w, fy, 0.0), vd, sp, room_w, fm);
            r = mix(r, t.rgb * (amb * 1.9 + in_sun), t.a * near_);
        }
        inner = mix(inner, r, rfade);
    }
    var glass = 1.0 - max(panel, bars * (1.0 - panel));
    if (pat == 9u) { glass = 0.0; }
    if (i.ao < 0.5) { inner = vec3f(0.0); gf0 = 0.0; galb = vec3f(0.004); tr = vec3f(0.0); }
    // each pane sits a hair out of true, so what it mirrors breaks at its edges; old ones bulge a little too
    var nn = n;
    let still = each * (1.0 - smoothstep(500.0, 1500.0, dist) * 0.5);
    let tilt = select(0.030, 0.009, pat == 6u);
    let bulge = (vec2f(fract(g.x / pane_w), fract(g.y / fh)) - 0.5) * 0.013;
    // in homes a few stand open, tilted in at the head: they mirror another piece of sky
    let ajar = select(0.0, 0.16, homes && fract(h0 * 13.0 + h1_ * 7.0) > 0.92);
    nn = normalize(n + (T * ((h1_ - 0.5) * tilt + bulge.x) + B * ((h2_ - 0.5) * tilt + bulge.y + ajar)) * still * max(glass, panel * sheet) * open);
    let mirrors = max(glass, panel * sheet) * open;
    if (i.ao >= 0.5 && mirrors > 0.01) {
        g_facing = facing_houses(n, nn, T, from_foot(i.rel, i.ent), i.rel, fm);
        g_facing.a *= mirrors * seen;
    }

    // ---- the solid parts: stone or metal in its joints, streaked by the rain
    var solid = wall;
    let rough_stone = smoothstep(0.5, 0.75, stone);
    g_dux *= vec2f(bw, fh);
    g_duy *= vec2f(bw, fh);
    let skin = surf(select(S_METAL, S_STONE, stone > 0.5), q);
    let st1 = stains(q);
    let st2 = stains(q * vec2f(0.31, 0.12) + 3.7);
    // (fired and quarried stuff is duller than its rule colour; no two deliveries match, and rain and wind keep the
    // upper storeys cleaner than the street does)
    solid = sat(solid, mix(0.9, 0.66, rough_stone)) * mix(vec3f(1.0), skin.c, 0.55 + 0.45 * rough_stone);
    let load = vn(vec2f(q.x * 0.03, q.y * 0.085), 280u) + 0.6 * vn(vec2f(q.x * 0.21, floor(q.y / fh) * 1.7), 281u);
    solid *= 1.0 + rough_stone * (0.10 * load + 0.16 * smoothstep(10.0, 130.0, q.y) - 0.08);
    // soot in clouds, runs down the piers, more under each sill; metal and glass skins are washed by the rain
    let dirt = (0.35 + 0.65 * g_age) * mix(0.35, 1.0, rough_stone);
    solid *= 1.0 - 0.30 * dirt * smoothstep(0.35, 0.95, st1.g * 0.45 + st2.g * 0.55);
    solid *= 1.0 - 0.26 * dirt * st1.r * smoothstep(0.2, 0.8, st2.r + 0.3 * (1.0 - smoothstep(0.1, 0.7, fract(q.y / fh))));
    solid *= 1.0 + (h1(vec2f(floor(q.x / cw + 0.5), floor(q.y / fh)), 277u) - 0.5) * 0.06 * each;
    let jt = part_every(q.y, 0.0, 0.015, select(fh, 0.6, rough_stone > 0.5), f.y);
    let ju = select(part_every(q.x - ax * 0.5, 0.0, 0.015, cw, f.x), part_every(q.x + 0.45 * floor(q.y / 0.6 + 0.01), 0.0, 0.015, 0.9, f.x), rough_stone > 0.5 && pat != 11u && pat != 2u);
    // cut stone: no two blocks of one tone, their edges worn round towards the joints
    var bevel = vec2f(0.0);
    let ashlar = rough_stone > 0.5 && pat != 11u && pat != 2u;
    let blocks = 1.0 - smoothstep(0.15, 0.5, fm);
    if (ashlar && blocks > 0.0) {
        let row = floor(q.y / 0.6 + 0.01);
        let at = vec2f((q.x + 0.45 * row) / 0.9, q.y / 0.6 + 0.01);
        let id = vec2f(floor(at.x), row);
        let tone = h1(id, 370u) - 0.5;
        let hue = h1(id, 371u) - 0.5;
        solid *= 1.0 + blocks * (0.34 * tone + 0.12 * vn(q * 2.3 + id * 5.0, 372u));
        solid *= mix(vec3f(1.0), vec3f(1.0 + 0.16 * hue, 1.0, 1.0 - 0.26 * hue), blocks);
        let c = fract(at) - 0.5;
        let edge = smoothstep(vec2f(0.5) - vec2f(0.035) / vec2f(0.9, 0.6), vec2f(0.5), abs(c));
        bevel = sign(c) * edge * 0.45 * (1.0 - smoothstep(0.01, 0.05, fm));
    }
    // round single windows: a sill with its shade and the dirt that runs off it, and a lintel or an architrave
    var dressed = 0.0;
    if (punched && i.ao >= 0.5) {
        let c = q - cell0 * vec2f(cw, ch);
        let ledge = part_in(c.y, ay - 0.16, ay, f.y) * part_in(c.x, ax - 0.13, bx_ + 0.13, f.x);
        if (g_house.y < 0.55) { dressed = part_in(c.y, by, by + 0.32, f.y) * part_in(c.x, ax - 0.20, bx_ + 0.20, f.x); }
        else { dressed = part_in(c.y, ay, by + 0.17, f.y) * part_in(c.x, ax - 0.17, bx_ + 0.17, f.x); }
        let trim = max(dressed, ledge);
        let pale = mix(vec3f(lum(solid)) * vec3f(1.05, 1.0, 0.91), solid, 0.35) * 1.25;
        solid = mix(solid, pale, trim * 0.85);
        // (its upper edge in the light, the shade below it and below the lintel's foot)
        solid *= 1.0 + 0.22 * part_in(c.y, ay - 0.035, ay, f.y) * ledge;
        solid *= 1.0 - 0.50 * part_in(c.y, ay - 0.27, ay - 0.16, f.y) * part_in(c.x, ax - 0.10, bx_ + 0.10, f.x);
        let down = ay - 0.16 - c.y;
        if (down > 0.0) {
            let runs = smoothstep(-0.15, 0.75, vn(vec2f(q.x * 6.0, q.y * 0.35), 373u) + 0.5 * vn(vec2f(q.x * 17.0, q.y * 0.5), 374u));
            let ends = exp(-min(abs(c.x - ax + 0.05), abs(c.x - bx_ - 0.05)) * 7.0);
            solid *= 1.0 - (0.22 + 0.30 * g_age) * exp(-down * 1.5) * part_in(c.x, ax - 0.15, bx_ + 0.15, max(f.x, 0.08)) * clamp(runs + 0.7 * ends, 0.0, 1.2);
        }
        dressed = trim;
        bevel *= 1.0 - trim;
    }
    solid *= 1.0 - 0.4 * max(jt, ju) * select(1.0, 0.7, rough_stone > 0.5) * (1.0 - 0.9 * dressed);

    // whole panels between the panes: sheets with an open joint round them and one across, plain on some houses, ribbed on
    // others, dust washed down from the joints and splashed up from the sill
    var rib = 0.0;
    if ((pat == 4u || pat == 10u) && panel > 0.0 && open > 0.0) {
        let e = g.x - pane.x * pane_w;
        let edge = part_every(e + 0.045, 0.0, 0.09, pane_w, f.x);
        let across = part_every(g.y - 1.05, 0.0, 0.03, fh, f.y);
        if (g_house.x > 0.5) {
            let fine = 1.0 - smoothstep(0.15, 0.5, f.x / 0.15);
            let w = fract(g.x / 0.15);
            rib = (smoothstep(0.0, 0.14, w) - smoothstep(0.5, 0.64, w) - 0.5) * fine;
            pcol *= 1.0 + 0.10 * rib;
            rib = (part_in(w, 0.0, 0.14, 0.05) - part_in(w, 0.5, 0.64, 0.05)) * 0.5 * fine;
        } else {
            // (flat sheets, three to a storey, none quite of one tone with the next)
            let sheet_n = select(select(2.0, 1.0, fy < 2.1), 0.0, fy < 1.05);
            pcol *= 1.0 + 0.20 * (h1(vec2f(pane.x, floor_n * 3.0 + sheet_n), 284u) - 0.5) * each;
            pcol *= 1.0 - 0.6 * part_every(g.y - 2.1, 0.0, 0.03, fh, f.y);
        }
        let run = smoothstep(-0.1, 0.8, vn(vec2f(q.x * 4.3, q.y * 0.21), 283u));
        let under_ = exp(-fract((g.y - 1.05) / fh * -1.0) * fh * 0.9);
        pcol *= 1.0 - (0.18 + 0.24 * g_age) * run * (0.35 + 0.65 * under_);
        pcol *= 1.0 - (0.08 + 0.14 * g_age) * smoothstep(0.3, 0.9, st1.g * 0.5 + st2.g * 0.5);
        pcol *= mix(vec3f(1.0), vec3f(0.80, 0.77, 0.72), (1.0 - smoothstep(0.0, 0.45, fy)) * 0.7);
        pcol *= (1.0 - 0.55 * edge) * (1.0 - 0.55 * across);
    }

    // ---- put together: solid front | reveal | panel, bars or glass at the back
    let back_glass = glass * seen;
    var frames = array<vec3f, 4>(vec3f(0.045, 0.045, 0.05), vec3f(0.12, 0.085, 0.055), vec3f(0.52, 0.51, 0.48), vec3f(0.07, 0.10, 0.09));
    let bars_c = select(wall * 0.55, vec3f(0.05, 0.05, 0.055), pat == 11u || pat == 2u || homes);
    let bars_k = select(bars_c, frames[u32(fract(g_house.x * 5.0 + g_house.y * 11.0) * 3.99)], punched);
    var back = mix(mix(bars_k, pcol, clamp(panel, 0.0, 1.0)), galb, glass);
    if (pat == 9u) { back = pcol; }
    // the reveal: the side of the solid parts, darker under the head than on the sill
    let side = mix(0.5, 0.95, clamp(0.5 - slip.y / max(deep, 0.01) * 0.5, 0.0, 1.0));
    back = mix(solid * side, back, seen);
    o.alb = mix(solid, back, open);
    let gl = back_glass * open;
    let rough_solid = mix(stone, prough, panel * open * seen);
    o.rough = mix(rough_solid, 0.045, smoothstep(0.15, 0.75, gl));
    o.f0 = mix(mix(select(0.045, 0.2, stone < 0.45), pf0, panel * open), gf0, gl);
    o.ao = mix(1.0, mix(0.55, 0.85, clamp(0.1 / max(deep, 0.02), 0.0, 1.0)), open * (1.0 - gl * 0.6));
    o.sun = mix(1.0, sunlit, open);
    o.n = normalize(nn - (T * skin.g.x + B * skin.g.y) * (1.0 - open) * mix(0.3, 0.8, rough_stone) + (T * bevel.x + B * bevel.y) * (1.0 - open) - T * rib * panel * open);
    o.emit = inner * tr * (1.0 - F) * gl;
    return o;
}

// ------------------------------------------------------------------ rain on things

// Rain on what does not soak it up (paint, glass, chrome): drops that stand on it, each a small lens, and on steep
// faces drops that run down and leave a trail of small ones. `n`: the surface; the drops are laid out in the entity's
// own frame, so they ride along with a car.
struct Beads { n: vec3f, cover: f32, rough: f32 };

// One layer of standing drops in cells of `cell` metres, `fill` of them taken: xy the slope of the water, z 1 inside.
fn bead_layer(q: vec2f, cell: f32, fill: f32, seed: u32) -> vec3f {
    let p = q / cell;
    let c = floor(p);
    let k = hash2(i32(c.x), i32(c.y), seed);
    let r = vec4f(f32(k & 255u), f32((k >> 8u) & 255u), f32((k >> 16u) & 255u), f32(k >> 24u)) / 255.0;
    if (r.x > fill) { return vec3f(0.0); }
    let rad = mix(0.12, 0.36, r.y * sqrt(r.y)) * (0.6 + 0.4 * fill);
    var d = (p - c - 0.5 - (r.zw - 0.5) * (0.96 - 2.0 * rad)) / rad;
    // (none quite round)
    d *= 1.0 + 0.16 * sin(atan2(d.y, d.x) * 2.0 + r.w * 6.28);
    let l = dot(d, d);
    if (l > 1.0) { return vec3f(0.0); }
    return vec3f(d * (0.35 + 0.85 * l), 1.0);
}

// Drops running down a steep face (q.y up, metres): they stick, let go and run, and what they leave breaks into beads.
fn bead_runs(q: vec2f, seed: u32) -> vec3f {
    let w = 0.034;
    let c = floor(q.x / w);
    let k = hash2(i32(c), 3, seed);
    let r = vec4f(f32(k & 255u), f32((k >> 8u) & 255u), f32((k >> 16u) & 255u), f32(k >> 24u)) / 255.0;
    let span = 0.5 + 0.7 * r.y;
    let t = G.cam_pos.w * (0.05 + 0.13 * r.z) + r.w * 9.0;
    // (in fits and starts)
    let y = q.y + t + 0.035 * sin(t * 21.0 + r.x * 6.0) * smoothstep(0.1, 0.4, r.x);
    let row = floor(y / span);
    let k2 = hash2(i32(c), i32(row), seed + 1u);
    if ((k2 & 255u) > 190u) { return vec3f(0.0); }
    let up = y - row * span - 0.03; // metres above the drop's middle
    let path = (0.5 + 0.28 * vn(vec2f(q.y * 9.0, c * 3.1), seed + 2u)) * w;
    let dx = q.x - c * w - path;
    let head = 0.0040;
    var d = vec2f(dx, up * select(1.0, 0.55, up > 0.0)) / head;
    let l = dot(d, d);
    if (l < 1.0) { return vec3f(d * (0.35 + 0.85 * l), 1.0); }
    if (up > 0.0 && up < span * 0.7) {
        let thin = 0.0021 * (1.0 - up / (span * 0.7)) * (0.7 + 0.5 * vn(vec2f(q.y * 160.0, c), seed + 3u));
        if (abs(dx) < thin) { return vec3f(dx / thin * 0.7, 0.0, 0.8); }
    }
    return vec3f(0.0);
}

fn rain_beads(e: Ent, rel: vec3f, n: vec3f, fwm: f32) -> Beads {
    var o = Beads(n, 0.0, 0.0);
    let wet = G.wet.x * (1.0 - g_indoors);
    let up = dot(n, local_up(rel));
    let open = smoothstep(-0.35, 0.05, up);
    let amount = smoothstep(0.04, 0.5, wet) * open;
    if (amount <= 0.01) { return o; }
    // unresolved, the drops only break the reflection up a little
    o.rough = 0.05 * amount * smoothstep(0.001, 0.006, fwm);
    if (fwm > 0.02) { return o; }
    let ax = normalize(e.model[0].xyz);
    let ay = normalize(e.model[1].xyz);
    let az = normalize(e.model[2].xyz);
    let p = rel - e.model[3].xyz;
    let l = vec3f(dot(p, ax), dot(p, ay), dot(p, az));
    let a = abs(vec3f(dot(n, ax), dot(n, ay), dot(n, az)));
    // the plane of the entity's frame the face lies nearest to
    var q = l.xz;
    var T = ax;
    var B = az;
    if (a.y < 0.62) {
        if (a.x > a.z) { q = l.zy; T = az; } else { q = l.xy; T = ax; }
        B = ay;
    }
    let small = 1.0 - smoothstep(0.0006, 0.0016, fwm);
    let large = 1.0 - smoothstep(0.0028, 0.0105, fwm);
    let steep = 1.0 - smoothstep(0.45, 0.85, up);
    var g = vec3f(0.0);
    if (steep > 0.02 && a.y < 0.62) {
        g = bead_runs(q, 951u) * large * steep * min(smoothstep(0.0, 0.15, G.wet.z) + 0.25 * amount, 1.0);
    }
    if (g.z <= 0.0) { g = bead_layer(q, 0.016, amount * mix(0.9, 0.72, steep), 954u) * large; }
    if (g.z <= 0.0 && small > 0.0) { g = bead_layer(q + 0.31, 0.0058, amount * 0.8, 955u) * small; }
    if (g.z <= 0.0) { return o; }
    o.cover = g.z;
    let t = T * g.x + B * g.y;
    o.n = normalize(n + (t - n * dot(t, n)) * 1.5);
    return o;
}

// Rain runs down a wall in streaks: some of it stays nearly dry under what sticks out, some soaks right through.
// Returns how much water a spot holds against the even share (lighting.wgsl g_soak).
fn wall_runs(rel: vec3f, n: vec3f, fwm: f32) -> f32 {
    let steep = 1.0 - smoothstep(0.25, 0.6, abs(n.y));
    if (G.wet.x < 0.02 || steep <= 0.0) { return 1.0; }
    let p = G.cam_pos.xyz + rel;
    // Laid on along x and along z, and one blended into the other round a corner. (Measured along the wall itself, from
    // an origin kilometres off, the least bend of the surface moved the streaks by metres: whatever was round, a column
    // or a sleeve, got a fine grain like wood.)
    let side = smoothstep(0.35, 0.65, n.x * n.x / max(n.x * n.x + n.z * n.z, 1e-6));
    var k = 0.0;
    if (side < 1.0) { k += (1.0 - side) * wall_streaks(vec2f(p.x, p.y), fwm); }
    if (side > 0.0) { k += side * wall_streaks(vec2f(p.z, p.y), fwm); }
    // (the wetter it gets the more the streaks run together; drying, they are the last to go)
    let even = smoothstep(0.75, 1.0, G.wet.x) * 0.2;
    return mix(1.0, clamp(mix(k, 1.6, even), 0.12, 2.6), steep);
}

// The streaks at `q` on a wall: metres along it and up.
fn wall_streaks(q: vec2f, fwm: f32) -> f32 {
    let wide = vn(vec2f(q.x * 0.55, q.y * 0.16), 961u);
    let mid = vn(vec2f(q.x * 2.3 + wide, q.y * 0.21), 962u) * (1.0 - smoothstep(0.12, 0.4, fwm));
    let thin = vn(vec2f(q.x * 9.0 + mid, q.y * 0.35), 963u) * (1.0 - smoothstep(0.03, 0.1, fwm));
    return 0.2 + 2.5 * smoothstep(-0.38, 0.34, 0.65 * wide + 0.8 * mid + 0.45 * thin);
}

// ------------------------------------------------------------------ the built-in cars

// Finishes of material 68 (src/vehicle/procedural/piece.rs `finish`): the layer byte.
const M_CAR: u32 = 68u;

// Digits and letters for number plates, as the stamps of the plate makers draw them: up to six strokes a sign on a
// grid 22 wide and 44 high (from the top). A stroke is a line (6 bits each: ax, ay, bx, by) or, with a kind in the
// top byte, a part of a circle (centre x, y, radius): 1 upper half, 2 lower, 3 right, 4 left, 5 whole, quarters
// 6 upper right, 7 lower right, 8 lower left. 0: no more strokes.
const CAR_FONT: array<u32, 186> = array<u32, 186>(
    0x100b2cbu, 0x200b84bu, 0x8402c0u, 0x8562d6u, 0x0u, 0x0u, 0xb0c00cu, 0x20400cu, 0x0u, 0x0u, 0x0u, 0x0u,
    0x100b2cbu, 0x4942d6u, 0xb00494u, 0xb16b00u, 0x0u, 0x0u, 0x300b2cbu, 0x300b84bu, 0xb002u, 0x58b587u, 0xb0bb01u, 0x0u,
    0x80000eu, 0x816800u, 0xb10510u, 0x0u, 0x0u, 0x0u, 0x3014u, 0x4c1003u, 0x4894c1u, 0x300d7c9u, 0xb09b00u, 0x0u,
    0x500b84bu, 0xf741u, 0x0u, 0x0u, 0x0u, 0x0u, 0x16000u, 0xb07016u, 0x0u, 0x0u, 0x0u, 0x0u,
    0x500b2cbu, 0x500b84bu, 0x0u, 0x0u, 0x0u, 0x0u, 0x500b2cbu, 0xb073d5u, 0x0u, 0x0u, 0x0u, 0x0u,
    0xbb00u, 0xbb16u, 0x792784u, 0x0u, 0x0u, 0x0u, 0xb00000u, 0x300b2cbu, 0x300b84bu, 0xb000u, 0x58b580u, 0xb0bb00u,
    0x100b2cbu, 0x200b84bu, 0x8402c0u, 0x3162d6u, 0x856816u, 0x0u, 0xb00000u, 0xb000u, 0xb0bb00u, 0x600b2cbu, 0x700b84bu, 0x8562d6u,
    0xb00000u, 0x15000u, 0x592580u, 0xb15b00u, 0x0u, 0x0u, 0xb00000u, 0x15000u, 0x592580u, 0x0u, 0x0u, 0x0u,
    0x100b2cbu, 0x200b84bu, 0x8402c0u, 0x856616u, 0x61660du, 0x3162d6u, 0xb00000u, 0xb16016u, 0x596580u, 0x0u, 0x0u, 0x0u,
    0x200b84bu, 0x856016u, 0x0u, 0x0u, 0x0u, 0x0u, 0xb00000u, 0x6c0015u, 0xb16488u, 0x0u, 0x0u, 0x0u,
    0xb00000u, 0xb15b00u, 0x0u, 0x0u, 0x0u, 0x0u, 0xb00000u, 0xb16016u, 0x64b000u, 0x64b016u, 0x0u, 0x0u,
    0xb00000u, 0xb16016u, 0xb16000u, 0x0u, 0x0u, 0x0u, 0xb00000u, 0x300c30au, 0xa000u, 0x60a600u, 0x0u, 0x0u,
    0xb00000u, 0x300c30au, 0xa000u, 0x60a600u, 0xb1660cu, 0x0u, 0x100b2cbu, 0x800b2cbu, 0x600b84bu, 0x200b84bu, 0x0u, 0x0u,
    0x16000u, 0xb0b00bu, 0x0u, 0x0u, 0x0u, 0x0u, 0x200b84bu, 0x840000u, 0x856016u, 0x0u, 0x0u, 0x0u,
    0xb16000u, 0xb00016u, 0x0u, 0x0u, 0x0u, 0x0u, 0x5cb000u, 0x5cb016u, 0xb0b5cbu, 0x0u, 0x0u, 0x0u,
    0x16000u, 0xb00016u, 0xb16b00u, 0x0u, 0x0u, 0x0u,
);

// One sign of a plate's font at q (0..1 across, 0..1 down): the distance to the edge of its ink, negative inside, in
// 1/50 of the sign's height.
fn car_sign(k: u32, q: vec2f) -> f32 {
    let p = q * vec2f(28.6, 50.6) - 3.3;
    var d = 99.0;
    for (var j = 0u; j < 6u; j++) {
        let g = CAR_FONT[min(k, 30u) * 6u + j];
        if (g == 0u) { break; }
        let a = vec2f(f32(g & 63u), f32((g >> 6u) & 63u));
        let kind = g >> 24u;
        if (kind == 0u) {
            let b = vec2f(f32((g >> 12u) & 63u), f32((g >> 18u) & 63u)) - a;
            d = min(d, length(p - a - b * clamp(dot(p - a, b) / dot(b, b), 0.0, 1.0)));
            continue;
        }
        let r = f32((g >> 12u) & 63u);
        // (each part of a circle by the side of its centre it lies on; past its ends other strokes go on)
        let c = p - a;
        let up = kind == 1u || kind == 6u;
        let down = kind == 2u || kind == 7u || kind == 8u;
        let right = kind == 3u || kind == 6u || kind == 7u;
        let left = kind == 4u || kind == 8u;
        if ((up && c.y > 0.0) || (down && c.y < 0.0) || (right && c.x < 0.0) || (left && c.x > 0.0)) { continue; }
        d = min(d, abs(length(c) - r));
    }
    return d - 3.3;
}

// A number plate, two letters, two digits, three letters, embossed (uv 0..1 across, 0..1 up).
fn car_plate(uv: vec2f, seed: u32, fw: f32) -> Mt {
    let old = 0.5 + 0.5 * vn(uv * vec2f(14.0, 4.0), seed);
    var ink = 99.0;
    let x = (uv.x - 0.08) / 0.84 * 7.6;
    // (a gap after the fourth sign)
    let k = select(floor(x), floor(x - 0.6), x > 4.0);
    let left = select(k, k + 0.6, x > 4.0);
    let q = vec2f((x - left - 0.12) / 0.76, 1.0 - (uv.y - 0.17) / 0.66);
    if (k >= 0.0 && k < 7.0 && all(q > vec2f(0.0)) && all(q < vec2f(1.0)) && !(x > 4.0 && x < 4.6)) {
        let r = hash2(i32(k), i32(seed), 911u);
        let digit = k == 2.0 || k == 3.0;
        ink = car_sign(select(10u + r % 21u, r % 10u, digit), q);
    }
    let w = clamp(fw * 55.0, 0.35, 8.0);
    let far = smoothstep(0.1, 0.35, fw);
    let on = mix(1.0 - smoothstep(-w, w, ink), 0.35 * step(0.17, uv.y) * step(uv.y, 0.83), far);
    let rim = max(abs(uv.x - 0.5) * 2.0 - 0.975, abs(uv.y - 0.5) * 2.0 - 0.9);
    var m = mt(mix(vec3f(0.70, 0.70, 0.66) * (0.8 + 0.2 * old), vec3f(0.012, 0.013, 0.02), max(on, step(0.0, rim) * (1.0 - far))), (1.0 - smoothstep(-1.6, 0.8, ink)) * 0.0008, 0.32);
    m.f0 = 0.045;
    return m;
}

struct Car { m: Mt, coat: vec2f };

// The share of the daylight outside that reaches the seats and linings of a cabin through its glass: seen from the
// street a cabin is dark, and that is what the sky mirrored in its panes stands out against.
const CABIN_LIGHT: f32 = 0.3;

// uv: where on the car the point was when it was built, in metres (along, up; from 2 on: the bonnet, windows and roof);
// amounts in Ent.shade: y dirt, z the plate's number, w flakes in the paint.
// worn: 0 sound .. 1 crushed (src/vehicle/bend.rs, in the vertex's occlusion byte).
// What a coloured lens shows behind it when seen from g_vt: a bowl 22 mm deep, faceted in cells of 26 by 17 mm that each
// throw back one bright spot from above, with dark joints between them. x how light it is (times the lens' colour),
// y how much of the lamp's light comes from here while it is lit.
fn lamp_inside(uv: vec2f, fw: f32) -> vec2f {
    let side = g_vt.xy / 1.5;
    let q = uv - side / sqrt(max(1.0 - dot(side, side), 0.2)) * 0.022;
    let cell = vec2f(0.026, 0.017);
    let c = q / cell;
    let f = fract(c) - 0.5;
    let a = abs(f);
    let up = normalize(g_vt + normalize(vec3f(0.25, 0.75, 0.6)));
    let glint = exp(-dot(f * 1.5 - up.xy, f * 1.5 - up.xy) * 22.0);
    let joint = smoothstep(0.36, 0.49, max(a.x, a.y));
    // the lens itself is fluted on its inside, 4 mm a flute
    let flute = (0.5 + 0.5 * sin(uv.x * 1570.0)) * (1.0 - smoothstep(0.0008, 0.002, fw));
    let seen = 1.0 - smoothstep(0.004, 0.011, fw);
    let look = (0.16 + 0.95 * glint) * (1.0 - 0.65 * joint) * (0.85 + 0.3 * flute);
    let bulb = (0.45 + 1.5 * exp(-dot(f, f) * 14.0)) * (1.0 - 0.4 * joint);
    return mix(vec2f(0.36, 1.0), vec2f(look, bulb), seen);
}

fn car_surface(uv: vec2f, base: vec3f, fw: f32, layer: u32, e: Ent, nov: f32, worn: f32) -> Car {
    var o: Car;
    var m = mt(base, 0.0, 0.5);
    o.coat = vec2f(0.0, 0.03);
    let near = 1.0 - smoothstep(0.0015, 0.006, fw);
    // road film: from the sills up in streaks, a haze over the rest
    let grime = e.shade.y;
    let side = uv.y < 1.3;
    let n1 = fbm_aa(uv * vec2f(2.3, 5.0), 4u, 701u, 5.0, fw);
    // (what ran down the doors: here a few broad runs, there many fine ones, elsewhere none)
    let runs = smoothstep(-0.15, 0.45, vn(vec2f(uv.x * 2.1, uv.y * 0.7), 707u));
    let n2 = (vn(vec2f(uv.x * 47.0 + uv.y * 1.5, uv.y * 2.2), 702u) * runs * 0.9 + vn(vec2f(uv.x * 9.0, uv.y * 1.6), 708u) * 0.8)
        * (1.0 - smoothstep(0.012, 0.04, fw));
    let low = select(0.0, 1.0 - smoothstep(0.16, 0.30 + 0.34 * grime, uv.y + n1 * 0.09 + n2 * 0.035), side);
    var film = clamp(low * (0.25 + grime * 0.75) + grime * 0.16 * (0.6 + n1 * 0.45), 0.0, 0.95);
    let mud = vec3f(0.135, 0.115, 0.092);
    switch layer {
        case 0u, 23u: { // paint: colour and flakes under a clear coat (23: on a bumper's plastic)
            let flake = e.shade.w;
            let edge = pow(1.0 - nov, 2.0);
            // (silver and grey are mostly aluminium flakes: they mirror the sky and the street as a blur, light above
            // and dark along the flanks, and have little colour of their own)
            let silver = flake * smoothstep(0.55, 0.9, min(base.r, min(base.g, base.b)) / max(max(base.r, max(base.g, base.b)), 1e-3));
            m.alb = base * mix(1.0, mix(1.22, 0.55, edge), flake) * (1.0 - 0.84 * silver)
                // (what the flakes mirror they do not scatter, and lacquer is deep: pale and even all over, a car was a plastic toy)
                * mix(0.52, mix(0.42, 1.0, silver), flake);
            // (grains of 0.4 mm, there only while a pixel can hold one: any further off they were a coarse speckle)
            let grain = flake * (1.0 - smoothstep(0.0003, 0.0011, fw));
            if (grain > 0.0) {
                m.alb *= 1.0 + (step(0.93, h1(uv * 2600.0, 703u)) * 0.8 - 0.056) * grain;
            }
            m.rough = mix(0.5, 0.33, flake);
            m.f0 = mix(0.03, 0.03 + mix(0.75, 1.15, silver) * lum(base), flake);
            // (flakes lie under tinted varnish: a blue car mirrors a blue sky, not a grey one. One metallic paint in four
            // holds mica as well, whose thin layers turn its hue where the body bends away)
            let kind = hash2(i32(max(e.shade.z, 0.0)), 19, 913u);
            let pearl = flake * (step(f32(kind & 255u), 64.0) * (0.36 - 0.16 * silver) + step(f32(kind & 255u), 6.0) * 0.7);
            let film_nm = 330.0 + f32((kind >> 8u) & 255u);
            g_metal = mix(vec3f(1.0), metal_hue(base), flake * (1.0 - silver) * 0.85) * mix(vec3f(1.0), thin_film(nov, film_nm), min(pearl, 1.0) * 0.6);
            // orange peel: the coat is not quite flat, a few micrometres over some millimetres (gone where a
            // pixel is as large as a third of a bump: there it broke the edge of a lamp's image into grains)
            m.h = vn(uv * 210.0, 704u) * 0.0000025 * (1.0 - smoothstep(0.0004, 0.0014, fw)) + vn(uv * 7.0, 705u) * 0.00003;
            o.coat = vec2f(1.0, 0.035);
            g_coat_f0 = 0.08;
            if (worn > 0.02) {
                // crushed: the coat crazes and flakes off along the creases, down to grey primer, then to bright
                // steel; what scraped along it left scores
                let a = fbm_aa(uv * vec2f(9.0, 13.0), 4u, 731u, 13.0, fw) * 0.5 + 0.5;
                let b = abs(vn(uv * vec2f(31.0, 24.0) + a * 1.3, 732u));
                let score = smoothstep(0.62, 0.8, vn(vec2f(uv.x * 3.0, uv.y * 260.0), 733u) + a * 0.35) * (1.0 - smoothstep(0.002, 0.008, fw));
                let crack = 1.0 - smoothstep(0.02, 0.05 + fw * 12.0, b);
                let k = worn * 1.25 + a * 0.75 - 1.05;
                let primer = clamp(smoothstep(0.0, 0.06, k) + (crack * 0.7 + score) * smoothstep(0.08, 0.5, worn), 0.0, 1.0);
                let steel = clamp(smoothstep(0.16, 0.22, k) + score * smoothstep(0.35, 0.7, worn) * 0.7, 0.0, 1.0);
                if (layer == 23u) {
                    // (a bumper: scuffs and cracks down to black plastic, pale where it was bent)
                    let bare = clamp(max(primer * 0.55, smoothstep(0.12, 0.2, k)), 0.0, 1.0);
                    m.alb = mix(m.alb, vec3f(0.03) + 0.05 * crack * (1.0 - steel), bare);
                    m.rough = mix(m.rough, 0.62, bare);
                    m.f0 = mix(m.f0, 0.035, bare);
                } else {
                    m.alb = mix(m.alb, vec3f(0.2, 0.2, 0.195), primer);
                    m.alb = mix(m.alb, vec3f(0.16, 0.155, 0.15), steel);
                    m.rough = mix(mix(m.rough, 0.7, primer), 0.38, steel);
                    m.f0 = mix(mix(m.f0, 0.04, primer), 0.45, steel);
                }
                o.coat.x = 1.0 - max(primer, smoothstep(0.3, 0.9, worn) * 0.5);
            }
        }
        case 1u: { // moulded plastic, grained
            let g = vn(uv * 900.0, 706u) * near;
            m.h = g * 0.00006;
            m.alb = base * (1.0 + 0.12 * n1);
            m.rough = 0.56;
            // (torn plastic is pale)
            m.alb = mix(m.alb, vec3f(0.12), smoothstep(0.55, 0.8, worn * 0.8 + n1 * 0.4) * step(0.05, worn));
        }
        case 2u, 10u: { // rubber, and the tread
            m.alb = base * (1.0 + 0.2 * n1);
            m.rough = select(0.6, 0.86, layer == 10u);
            film = select(film, clamp(0.12 + grime * 0.42 + n1 * 0.12, 0.0, 0.8), layer == 10u);
        }
        case 11u: { // a tyre's side: moulded rings, a ribbed band, raised lettering
            let r = uv.y;
            let ribs = sin(uv.x * 6.2832 * 190.0) * smoothstep(0.80, 0.83, r) * (1.0 - smoothstep(0.93, 0.96, r));
            let rings = smoothstep(0.02, 0.0, abs(r - 0.18)) + smoothstep(0.012, 0.0, abs(r - 0.74)) + smoothstep(0.012, 0.0, abs(r - 0.30));
            var word = 0.0;
            let a = fract(uv.x * 3.0) * 26.0;
            let k = floor(a);
            if (k < 9.0 && r > 0.40 && r < 0.64) {
                word = 1.0 - smoothstep(-1.6, 0.4, car_sign(10u + hash2(i32(k), 7, 912u) % 20u, vec2f((fract(a) - 0.1) / 0.8, (0.64 - r) / 0.24)));
            }
            let relief = near * (ribs * 0.4 + rings + word * 1.1);
            m.h = relief * 0.0007;
            m.alb = base * (1.0 + 0.25 * word * near + 0.15 * n1);
            m.rough = 0.66 - 0.1 * word * near;
            film = clamp(0.03 + grime * 0.34 + n1 * 0.08, 0.0, 0.7);
        }
        case 3u, 7u: { // chrome and mirror reflectors
            m.alb = base * 0.08;
            m.f0 = 0.80;
            m.rough = select(0.05, 0.14, layer == 7u);
            film *= 0.5;
        }
        case 4u: { // lacquered alloy
            m.alb = base * 0.3;
            m.f0 = clamp(lum(base) * 1.2, 0.05, 0.75);
            m.rough = 0.24;
            // (dished, between the tyre and the arch: it sees less of the sky than its face would)
            m.ao = 0.72;
            o.coat = vec2f(0.6, 0.06);
            film = clamp(0.06 + grime * 0.5 + n1 * 0.08, 0.0, 0.7);
        }
        case 5u: { // gloss black
            m.rough = 0.12;
            m.f0 = 0.05;
        }
        case 18u: { // varnished wood inside a carriage
            m = room_wood(uv, base, vec2f(fw), false, false, false);
            m.rough *= 0.72;
            m.f0 = 0.045;
            m.ao = CABIN_LIGHT;
            film = 0.0;
        }
        case 6u, 15u: { m.rough = 0.92; m.f0 = 0.02; m.ao = select(1.0, CABIN_LIGHT, layer == 15u); }
        case 8u: { // woven cloth
            let w = sin(uv.x * 2600.0) * sin(uv.y * 2600.0) * near;
            m.alb = base * (1.0 + 0.25 * w + 0.1 * n1);
            m.rough = 0.9;
            m.f0 = 0.03;
            m.ao = CABIN_LIGHT;
        }
        case 9u: { m.h = vn(uv * 420.0, 707u) * 0.00008 * near; m.rough = 0.48; m.ao = CABIN_LIGHT; }
        case 12u: { // turned steel: rings, a skin of rust where the pads do not reach
            m.alb = base * (0.5 + 0.12 * sin(length(uv) * 2400.0) * near);
            m.f0 = 0.42;
            m.rough = 0.34;
            film = 0.12;
        }
        case 13u: { m = car_plate(uv, u32(max(e.shade.z, 0.0)) + 17u, fw); film = clamp(grime * 0.4 * (0.6 + n1), 0.0, 0.6); }
        case 14u: { m.rough = 1.0; m.f0 = 0.0; film = 0.0; }
        case 16u: { // glass from outside, the dark of the cabin behind it
            m.rough = 0.03;
            m.f0 = 0.055;
            film *= 0.3;
        }
        case 17u: { // a coloured lens: ribs inside, smooth outside
            let k = lamp_inside(uv, fw);
            m.alb = base * k.x;
            m.rough = 0.05;
            m.f0 = 0.05;
            film *= 0.5;
        }
        case 25u: { // a reflex reflector: corner cubes in rows 4 mm apart, each a dark or a bright one as one moves by
            let c = uv * vec2f(250.0, 290.0) + vec2f(0.5 * floor(uv.y * 290.0), 0.0);
            let flash = hashf(i32(floor(c.x + g_vt.x * 7.0)), i32(floor(c.y + g_vt.y * 7.0)), 291u);
            let seen = 1.0 - smoothstep(0.0012, 0.003, fw);
            // (further off: patches of cubes that catch the light together, and its moulded rim)
            let patchy = 0.30 + 0.30 * (1.0 - smoothstep(0.004, 0.012, fw)) * vn(uv * vec2f(60.0, 90.0) + g_vt.xy * 3.0, 292u);
            m.alb = base * mix(patchy, 0.12 + 1.1 * flash * flash * flash, seen);
            m.rough = 0.06;
            m.f0 = 0.05;
            film *= 0.6;
        }
        case 19u: { m.rough = 0.4; }
        case 20u: { m.rough = 0.35; o.coat = vec2f(1.0, 0.04); }
        case 26u: { // the inside of a load bed: paint gone dull, scored lengthwise by what was pushed in
            let score = smoothstep(0.35, 0.75, vn(vec2f(uv.x * 90.0, uv.y * 3.0), 747u)) * (1.0 - smoothstep(0.004, 0.015, fw));
            m.alb = base * (0.80 + 0.12 * n1) * (1.0 - 0.35 * score);
            m.alb = mix(m.alb, vec3f(0.16, 0.155, 0.15), 0.35 * smoothstep(0.1, 0.6, n1));
            m.rough = 0.5;
            // (its walls keep half of the sky from it)
            m.ao = 0.62;
            film = clamp(0.08 + grime * 0.35, 0.0, 0.6);
        }
        case 24u: { // a gap between panels, from some way off
            // (narrower than a pixel there, it shows in some pixels and not in others: the darker, the more it breaks
            // up into dashes)
            m.alb = base * mix(mix(0.05, 0.28, smoothstep(0.001, 0.005, fw)), 0.72, smoothstep(0.006, 0.025, fw));
            m.rough = 0.7;
            // (what a pixel holds beside it is paint, and mirrors: without that a line on a dark car was black)
            o.coat = vec2f(smoothstep(0.002, 0.012, fw) * 0.8, 0.06);
            film *= 0.5;
        }
        case 21u: { // crazed glass
            m.alb = vec3f(0.42, 0.46, 0.45);
            m.rough = 0.35;
            m.f0 = 0.06;
            film = 0.0;
        }
        case 22u: { // a radiator's core: flat tubes, folded fins between them
            let tube = smoothstep(0.30, 0.42, abs(fract(uv.y * 100.0) - 0.5)) * (1.0 - smoothstep(0.002, 0.007, fw));
            let fin = (0.5 + 0.5 * sin(uv.x * 9000.0)) * (1.0 - smoothstep(0.0001, 0.0005, fw));
            m.alb = base * (0.5 + 0.7 * tube + 0.25 * fin) * (1.0 + 0.25 * n1);
            m.f0 = 0.12;
            m.rough = 0.5;
            film *= 0.5;
        }
        default: {}
    }
    // (on a tyre it is a grey dust more than mud)
    let soil = select(mud, vec3f(0.092, 0.087, 0.08), layer == 10u || layer == 11u);
    m.alb = mix(m.alb, soil * (0.8 + 0.3 * n1), film);
    // (in step with the film: the thinnest haze must not dull the paint in blotches)
    m.rough = mix(m.rough, 0.88, min(film * 1.3, 1.0));
    m.f0 = mix(m.f0, 0.03, film);
    g_metal = mix(g_metal, vec3f(1.0), film);
    m.h *= 1.0 - film;
    o.coat.x *= 1.0 - film;
    o.coat.y = mix(o.coat.y, 0.3, min(film * 2.0, 1.0));
    o.m = m;
    return o;
}

// ------------------------------------------------------------------ fragment

// Textured PBR materials (material 63): shaders/pbr.wgsl replaces this stub where the GPU has texture arrays.
struct PbrOut { valid: bool, albedo: vec3f, n: vec3f, rough: f32, f0: f32, ao: f32, emit: vec3f, alpha: f32, cut: f32, shade: u32, ext: vec4f, layer: vec4f, sheen: vec3f, tint: vec3f };
// PBR_STUB_BEGIN
fn pbr_surface(flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, n_in: vec3f, vcol: vec3f, tint: vec3f) -> PbrOut {
    var o: PbrOut;
    o.valid = false;
    return o;
}
fn pbr_blend(flags: u32) -> bool { return false; }
fn pbr_extra(flags: u32, k: u32, uv: vec2f, dux: vec2f, duy: vec2f) -> vec4f { return vec4f(-1.0); }
fn pbr_base(flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, or_else: vec3f) -> vec3f { return or_else; }
// PBR_STUB_END

// ------------------------------------------------------------------ cloth and leather close up (human/fabric.rs)
//
// A garment's picture holds its seams, pockets and wear; the stuff itself is made here, at any closeness: the pattern
// woven or printed into it, then the threads, stitches or grain. `ext`: x the kind of stuff + 16 x the pattern,
// yz the metres one picture spans, w the pattern's colour (8 bits a channel, square roots). Every line is averaged
// over the pixel's footprint, and the threads are gone where a pixel covers one.

const STUFF_TWILL: u32 = 2u;    // suits, trousers
const STUFF_DENIM: u32 = 3u;
const STUFF_JERSEY: u32 = 4u;   // t-shirts, hoodies
const STUFF_KNIT: u32 = 5u;     // jumpers, cardigans, scarves
const STUFF_WOOL: u32 = 6u;     // felted wool, tweed
const STUFF_LEATHER: u32 = 7u;
const STUFF_SATIN: u32 = 8u;
const STUFF_CORD: u32 = 9u;     // corduroy
const STUFF_LINEN: u32 = 10u;   // coarse, uneven: linen, homespun
const STUFF_SUEDE: u32 = 11u;

// How much of a pixel `fw` wide at `x` lies in a band `duty` wide of every `period` (centred on 0).
fn cloth_band(x: f32, period: f32, duty: f32, fw: f32) -> f32 {
    let w = max(fw, period * 0.004) / period;
    let t = x / period;
    let a = t - w * 0.5 + duty * 0.5;
    let b = t + w * 0.5 + duty * 0.5;
    return clamp((floor(b) * duty + min(fract(b), duty) - floor(a) * duty - min(fract(a), duty)) / w, 0.0, 1.0);
}

// Five letters a word, as CAR_FONT counts its signs (5 bits each): NORTH, COAST, DELTA, OCEAN, ATLAS, METRO, RANCH, CEDAR.
const PRINT_WORDS: array<u32, 8> = array<u32, 8>(0x11d6016u, 0x1aca80cu, 0xad51cdu, 0x1653980u, 0x195534au, 0xc69d5u, 0x1165958u, 0x18535ccu);

// What is printed on a chest: `p` = decimetres from the middle of the front (across, up), `fw` = a pixel in them.
// `design`: 0 a word over a line, 1 a word knocked out of a box, 2 a number, 3 a small badge at the heart, 4 a sun set
// in stripes, 5 hills in a ring, 6 three bars, 7 a word below a sun.
fn chest_print(p: vec2f, design: u32, fw: f32) -> f32 {
    let what = design & 7u;
    let turn = design >> 3u;
    if (abs(p.x) > 1.6 || abs(p.y) > 1.7) { return 0.0; }
    let e = fw * 0.75 + 0.002;
    var m = 0.0;
    if (what == 0u || what == 1u || what == 2u || what == 7u) {
        // (one place where letters are drawn: the font's code is laid out in full at every call)
        let n = select(5.0, 2.0, what == 2u);
        let size = select(vec2f(0.44, 0.60), vec2f(0.86, 1.75), what == 2u);
        let at = p - vec2f(0.0, select(0.55, select(0.15, -0.95, what == 7u), what == 2u || what == 7u));
        let x = at.x / size.x + n * 0.5;
        if (x > 0.0 && x < n && abs(at.y) < size.y * 0.5) {
            let k = u32(x);
            var c = (PRINT_WORDS[turn & 7u] >> (5u * k)) & 31u;
            if (what == 2u) { c = (turn * 7u + 3u + k * (turn + 4u)) % 10u; }
            let d = car_sign(c, vec2f((fract(x) - 0.06) / 0.88, 0.5 - at.y / size.y));
            // (its strokes are heavier than a plate's)
            m = smoothstep(e, -e, d * size.y / 50.0 - 0.012);
        }
        if (what == 0u) {
            m = max(m, smoothstep(e, -e, abs(p.y - 0.12) - 0.03) * smoothstep(e, -e, abs(p.x) - 1.08));
        } else if (what == 1u) {
            m = smoothstep(e, -e, max(abs(at.x) - 1.22, abs(at.y) - 0.40)) * (1.0 - m);
        }
    }
    if (what == 4u || what == 7u) {
        let c = p - vec2f(0.0, select(0.15, 0.35, what == 7u));
        let r = select(1.05, 0.82, what == 7u);
        // (gaps that widen downwards)
        let low = clamp(0.25 - c.y / r, 0.0, 1.25);
        let gap = cloth_band(c.y, 0.2 * r, 0.55 * low, fw) * step(0.02, low);
        m = max(m, smoothstep(e, -e, length(c) - r) * (1.0 - gap));
    } else if (what == 5u) {
        let c = p - vec2f(0.0, 0.2);
        let hill = max(0.30 - abs(c.x + 0.28) * 0.95, 0.05 - abs(c.x - 0.42) * 0.8) + 0.05 * sin(c.x * 17.0);
        let inside = smoothstep(e, -e, length(c) - 0.92);
        m = max(smoothstep(e, -e, abs(length(c) - 1.05) - 0.045), inside * smoothstep(e, -e, c.y - hill) * (1.0 - cloth_band(c.y + 0.62, 0.7, 0.05, fw)));
        m = max(m, smoothstep(e, -e, length(c - vec2f(0.42, 0.48)) - 0.15));
    } else if (what == 6u) {
        // (leaning bars side by side, each shorter than the one before)
        let q = vec2f(p.x - (p.y - 0.2) * 0.35, p.y - 0.2);
        let bar = clamp(floor(q.x / 0.62 + 1.5), 0.0, 2.0);
        m = smoothstep(e, -e, max(abs(q.x - (bar - 1.0) * 0.62) - 0.20, max(-0.8 - q.y, q.y - 0.8 + bar * 0.45)));
    } else if (what == 3u) {
        let c = p - vec2f(0.95, 0.72);
        m = max(smoothstep(e, -e, abs(length(c) - 0.24) - 0.03), smoothstep(e, -e, max(abs(c.x) * 0.9 + abs(c.y), 0.0) - 0.13));
    }
    return m;
}

// Patterns that have their place on a garment: `u` = decimetres from the middle of the front (on a sleeve: from its
// outside), `v` = up the neutral body, `along` = down the sleeve (below 0: not on one). The pattern pieces lie as
// tailor.rs `on_sheet` puts them on a picture. Small parts (pockets, collars: `span` 0.1) have none.
fn cloth_placed(kind: u32, design: u32, q: vec2f, span: vec2f, fw: f32) -> f32 {
    if (span.x < 0.5) { return 0.0; }
    let d = q * 10.0;
    let w = fw * 10.0;
    if (span.x < 1.0) {
        // trousers: a stripe or two down the outside
        let u = abs(d.x - 3.3);
        return select(0.0, smoothstep(w, -w, abs(u - 0.16) - 0.07), kind == 15u);
    }
    let sleeve = d.x > 10.5;
    // (the corner that collars and hoods are cut from)
    if (sleeve && d.y < -5.35) { return 0.0; }
    let along = -d.y - 0.4;
    let u = select(d.x - 5.2, d.x - 13.3, sleeve);
    let v = 6.3 + d.y;
    switch kind {
        case 11u: { return select(chest_print(vec2f(u, v - 3.45), design, w), 0.0, sleeve) * 0.94; }
        case 12u: {                                                                   // bands round chest and sleeves
            let y = select(v - 3.55, 1.30 - along, sleeve);
            let two = select(abs(y), abs(abs(y) - 0.42), (design & 1u) == 1u);
            return smoothstep(w, -w, two - select(0.42, 0.20, (design & 1u) == 1u));
        }
        case 13u: { return select(0.0, 1.0, sleeve); }                                // sleeves of another colour
        case 14u: {                                                                   // the upper part of another colour
            let y = select(v - 3.85 - 0.10 * abs(u) * f32(design & 1u), 0.95 - along, sleeve);
            return smoothstep(-w, w, y);
        }
        case 15u: {                                                                   // stripes down the sleeves
            return select(0.0, smoothstep(w, -w, abs(abs(u) - 0.20) - 0.09), sleeve);
        }
        case 16u: {                                                                   // tipped: a line or two round the ribs
            let y = select(v - 0.0, 4.35 - along, sleeve);
            return smoothstep(w, -w, abs(abs(y) - 0.085) - 0.04);
        }
        default: { return 0.0; }
    }
}

// The share of the pattern's colour at `q` (metres across and along the stuff).
fn cloth_pattern(kind: u32, q: vec2f, fw: f32) -> f32 {
    switch kind {
        case 1u: { return cloth_band(q.x, 0.011, 0.42, fw); }                       // shirt stripes
        case 2u: {                                                                    // gingham, flannel check
            let a = cloth_band(q.x, 0.034, 0.5, fw);
            let b = cloth_band(q.y, 0.034, 0.5, fw);
            return (a + b) * 0.5;
        }
        case 3u: { return cloth_band(q.x, 0.016, 0.055, fw) * 0.75; }               // pinstripe
        case 4u: { return cloth_band(q.y, 0.026, 0.36, fw); }                       // sailor's stripes
        case 5u: {                                                                    // tartan
            let a = max(cloth_band(q.x, 0.085, 0.42, fw), 0.0) * 0.6 + cloth_band(q.x + 0.0425, 0.085, 0.05, fw) - cloth_band(q.x, 0.085, 0.05, fw) * 0.45;
            let b = max(cloth_band(q.y, 0.085, 0.42, fw), 0.0) * 0.6 + cloth_band(q.y + 0.0425, 0.085, 0.05, fw) - cloth_band(q.y, 0.085, 0.05, fw) * 0.45;
            return clamp((a + b) * 0.62, 0.0, 1.0);
        }
        case 6u: {                                                                    // herringbone
            let col = q.x / 0.011;
            let up = select(-1.0, 1.0, fract(col * 0.5) < 0.5);
            let k = 1.0 - smoothstep(0.35, 0.9, fw / 0.0032);
            return mix(0.5, cloth_band(q.y + up * q.x, 0.0032, 0.5, fw * 1.3), k) * 0.8;
        }
        case 7u: {                                                                    // dots
            let c = vec2f(q.x / 0.018, q.y / 0.0156);
            let r = floor(c.y);
            let d = length((vec2f(fract(c.x + 0.5 * fract(r * 0.5) * 2.0), fract(c.y)) - 0.5) * vec2f(0.018, 0.0156));
            return mix(smoothstep(0.0031 + fw * 0.6, 0.0031 - fw * 0.6, d), 0.1, smoothstep(0.4, 1.0, fw / 0.016));
        }
        case 8u: {                                                                    // a small flower print
            let far = smoothstep(0.35, 1.0, fw / 0.03);
            if (far >= 1.0) { return 0.27; }
            var m = 0.0;
            for (var k = 0u; k < 2u; k++) {
                let g = q / mix(0.041, 0.026, f32(k)) + vec2f(f32(k) * 7.3, f32(k) * 3.1);
                let id = vec2i(floor(g));
                let r = vec2f(hashf(id.x, id.y, 911u + k), hashf(id.x, id.y, 921u + k));
                let d = (fract(g) - 0.3 - 0.4 * r) * mix(0.041, 0.026, f32(k));
                let a = atan2(d.y, d.x) + r.x * 6.0;
                let size = mix(0.0105, 0.0055, f32(k)) * (0.75 + 0.35 * r.y);
                let edge = size * (0.72 + 0.28 * cos(a * 5.0));
                let l = length(d);
                m = max(m, smoothstep(edge + fw * 0.6, edge - fw * 0.6, l) * (1.0 - 0.7 * smoothstep(size * 0.28, size * 0.2, l)));
            }
            return mix(m, 0.27, far);
        }
        case 9u: { return max(cloth_band(q.x, 0.055, 0.03, fw), cloth_band(q.y, 0.065, 0.027, fw)) * 0.7; } // windowpane
        case 10u: {                                                                   // fair isle bands
            let row = floor(q.y / 0.055);
            let y = fract(q.y / 0.055) * 0.055;
            let zig = abs(fract(q.x / 0.022) - 0.5) * 0.022;
            let k = 1.0 - smoothstep(0.3, 1.0, fw / 0.012);
            let on = smoothstep(-fw, fw, 0.0034 - abs(y - 0.016 - zig * (1.0 - 2.0 * fract(row * 0.5)))) + cloth_band(q.y - 0.042, 0.055, 0.07, fw);
            return mix(0.3, clamp(on, 0.0, 1.0), k);
        }
        case 17u: {                                                                   // marl: two dyes spun into one yarn
            let far = smoothstep(0.35, 1.0, fw / 0.0022);
            return clamp(0.32 + (0.34 * vn(q * vec2f(260.0, 1300.0), 971u) * (1.0 - far) + 0.05 * vn(q * vec2f(110.0, 420.0), 972u) * (1.0 - smoothstep(0.35, 1.0, fw / 0.016))), 0.0, 1.0);
        }
        case 18u: {                                                                   // camouflage, as it is printed
            // (four colours, each over the last: patches with ragged edges, leaning all one way, and dark twigs across them.
            // Two large round blots of one green were a cow's coat)
            let w = q + 0.013 * vec2f(vn(q * 47.0, 973u), vn(q * 47.0 + 9.1, 974u)) + 0.005 * vec2f(vn(q * 131.0, 975u), vn(q * 131.0 + 5.3, 976u));
            let s = vec2f(w.x + 0.35 * w.y, w.y - 0.25 * w.x);
            let e = fw * 20.0 + 0.012;
            let a = vn(s * vec2f(12.0, 21.0), 973u) + 0.35 * vn(s * 39.0, 974u);
            let b = vn(s * vec2f(14.0, 24.0) + 7.7, 975u) + 0.35 * vn(s * 43.0, 976u);
            let t = abs(vn(s * vec2f(10.0, 19.0) + 3.1, 977u)) + 0.9 * max(0.0, -vn(s * vec2f(8.0, 11.0), 978u) + 0.05);
            var m = 0.34 * smoothstep(-e, e, b - 0.08);
            m = mix(m, 0.68, smoothstep(-e, e, a - 0.14));
            return mix(m, 1.0, smoothstep(-e, e, 0.085 - t));
        }
        case 19u: { return 0.0; }                                                     // quilted: relief, no second colour (cloth_close)
        default: { return 0.0; }
    }
}

// One stitch of a knitted face: two legs that lean together into a V. x across, y along, both in stitches.
fn knit_height(c: vec2f) -> f32 {
    let u = fract(c.x) - 0.5;
    let v = fract(c.y + abs(u) * 1.15);
    let leg = abs(abs(u) - 0.25) * 4.0;
    return sqrt(max(1.0 - leg * leg, 0.0)) * (0.55 + 0.45 * sin(v * 3.14159265));
}

// The height of the threads (1: their tops) at `q`, and `pitch`-relative lighter threads.
fn cloth_height(kind: u32, q: vec2f) -> f32 {
    switch kind {
        case 2u, 3u: {
            // twill: floats of the warp lying in steep diagonal ribs, the weft between them
            let p = select(0.00095, 0.00125, kind == 3u);
            let d = fract((q.x + q.y * 0.62) / p);
            let along = fract(q.y / (p * 1.9) + floor((q.x + q.y * 0.62) / p) * 0.37);
            return sqrt(max(1.0 - pow(abs(d * 2.0 - 1.0), 2.5), 0.0)) * (0.72 + 0.28 * sin(along * 3.14159265));
        }
        case 4u: { return knit_height(q / vec2f(0.00115, 0.00095)); }
        case 5u: { return knit_height(q / vec2f(0.0046, 0.0034)); }
        case 9u: {
            let d = fract(q.x / 0.0026) * 2.0 - 1.0;
            return sqrt(max(1.0 - d * d, 0.0));
        }
        case 7u, 11u: {
            // the grain of hide: cells between fine creases
            let p = q / 0.0016;
            let i = vec2i(floor(p));
            var a = 9.0;
            var b = 9.0;
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let g = i + vec2i(x, y);
                    let o = vec2f(g) + vec2f(hashf(g.x, g.y, 931u), hashf(g.x, g.y, 932u)) - p;
                    let d = dot(o, o);
                    if (d < a) { b = a; a = d; } else if (d < b) { b = d; }
                }
            }
            return smoothstep(0.0, 0.32, sqrt(b) - sqrt(a));
        }
        default: {
            // plain weave: threads over and under each other (coarse homespun has fourteen to the centimetre: at half
            // that, and deep, a sleeve was a waffle)
            let p = select(select(0.00050, 0.00070, kind == 10u), 0.00070, kind == 6u);
            let c = q / p;
            let o = fract((floor(c.x) + floor(c.y)) * 0.5) * 2.0;
            let f = fract(c) * 2.0 - 1.0;
            let warp = sqrt(max(1.0 - f.x * f.x, 0.0)) * (0.55 + 0.45 * cos(f.y * 1.5707963));
            let weft = sqrt(max(1.0 - f.y * f.y, 0.0)) * (0.55 + 0.45 * cos(f.x * 1.5707963));
            return select(max(warp * 0.7, weft), max(warp, weft * 0.7), o > 0.5);
        }
    }
}

// What this person wears instead of the model's own colours, so one body serves many people. Linear colours a street
// is full of: mostly dark and dull ones, few bright.
const DYES_TOP: array<vec3f, 16> = array<vec3f, 16>(
    vec3f(0.020, 0.021, 0.024), vec3f(0.055, 0.058, 0.064), vec3f(0.20, 0.205, 0.21), vec3f(0.62, 0.61, 0.58),
    vec3f(0.022, 0.034, 0.080), vec3f(0.075, 0.125, 0.22), vec3f(0.30, 0.40, 0.52), vec3f(0.44, 0.42, 0.37),
    vec3f(0.17, 0.024, 0.030), vec3f(0.060, 0.080, 0.042), vec3f(0.028, 0.070, 0.050), vec3f(0.16, 0.085, 0.040),
    vec3f(0.40, 0.23, 0.035), vec3f(0.34, 0.14, 0.17), vec3f(0.10, 0.050, 0.095), vec3f(0.035, 0.125, 0.14));
const DYES_LEGS: array<vec3f, 8> = array<vec3f, 8>(
    vec3f(0.018, 0.018, 0.020), vec3f(0.050, 0.052, 0.058), vec3f(0.022, 0.030, 0.060), vec3f(0.30, 0.23, 0.145),
    vec3f(0.085, 0.056, 0.036), vec3f(0.070, 0.074, 0.046), vec3f(0.15, 0.155, 0.16), vec3f(0.19, 0.15, 0.105));
// suits: jacket and trousers of one cloth
const DYES_SUIT: array<vec3f, 8> = array<vec3f, 8>(
    vec3f(0.020, 0.027, 0.055), vec3f(0.045, 0.047, 0.053), vec3f(0.018, 0.018, 0.020), vec3f(0.12, 0.125, 0.135),
    vec3f(0.030, 0.042, 0.080), vec3f(0.070, 0.073, 0.080), vec3f(0.050, 0.038, 0.030), vec3f(0.026, 0.028, 0.034));
const DYES_DENIM: array<vec3f, 5> = array<vec3f, 5>(
    vec3f(0.030, 0.045, 0.085), vec3f(0.060, 0.095, 0.17), vec3f(0.12, 0.17, 0.27), vec3f(0.020, 0.021, 0.025), vec3f(0.095, 0.10, 0.11));
// before bought dyes: undyed wool, walnut, weld, madder, woad, and what one gives over the other
const DYES_OLD: array<vec3f, 16> = array<vec3f, 16>(
    vec3f(0.33, 0.28, 0.20), vec3f(0.17, 0.13, 0.090), vec3f(0.080, 0.052, 0.032), vec3f(0.13, 0.12, 0.060),
    vec3f(0.17, 0.060, 0.038), vec3f(0.065, 0.090, 0.13), vec3f(0.20, 0.145, 0.065), vec3f(0.11, 0.105, 0.095),
    vec3f(0.030, 0.042, 0.075), vec3f(0.42, 0.39, 0.33), vec3f(0.11, 0.15, 0.19), vec3f(0.050, 0.047, 0.045),
    vec3f(0.095, 0.036, 0.032), vec3f(0.060, 0.075, 0.050), vec3f(0.24, 0.23, 0.215), vec3f(0.25, 0.115, 0.055));

const DYES_HAIR: array<f32, 4> = array<f32, 4>(0.40, 0.68, 1.0, 1.25);

// `dye`: bits 0 and 1 what may change (1 hair alone, 2 clothes too, 3 clothes of the days before bought dyes),
// the rest a number of the person's own.
fn redye(o: PbrOut, dye: u32) -> PbrOut {
    var p = o;
    let what = dye & 3u;
    let own = i32(dye >> 2u);
    let model = p.shade & 15u;
    if (model == SHADE_HAIR || (model == SHADE_SKIN && p.cut < 0.0)) {
        // lighter or darker hair of the same kind (on the scalp the skin between it keeps its colour)
        let light = DYES_HAIR[hash2(own, 7, 961u) & 3u];
        let dyed = p.albedo * mix(1.0, light, select(1.0, clamp(1.0 - 2.0 * p.ext.x, 0.0, 1.0), model == SHADE_SKIN));
        // (nothing that grows is darker than black hair: two fifths of that was a hole in the picture)
        p.albedo = max(dyed, min(p.albedo, vec3f(0.0125, 0.0112, 0.0102)));
        return p;
    }
    if (what < 2u || model != 0u || p.ext.y <= 0.0) { return p; }
    let bits = u32(p.ext.x + 0.5);
    let kind = bits & 15u;
    if (kind == STUFF_LEATHER || kind == STUFF_SUEDE) { return p; }
    // (what was of one colour stays of one colour: a suit, a shirt and its collar)
    let pat = (bits >> 4u) & 63u;
    let worn_as = select(bits >> 10u, 0u, pat >= 11u && pat <= 16u);
    // (fabric.rs `AS_IT_IS`)
    if ((worn_as & 16u) != 0u) { return p; }
    // (the skirt of a dress, fabric.rs `BELOW`: dyed with its bodice, whose picture is this much darker than white)
    let below = select(1.0, 0.92, (worn_as & 4u) != 0u);
    let c = vec3i(round(p.tint / below * 1023.0));
    var h = hash2(own, c.x + c.y * 53 + c.z * 2809, 962u + kind) >> 3u;
    // (a robe or a dress, fabric.rs `worn_as`: by the number itself, which neighbours do not share, bodies.rs `apart`)
    if ((worn_as & 8u) != 0u) { h = (h & ~15u) | (u32(own) & 15u); }
    var to = DYES_TOP[h & 15u];
    if (what == 3u) {
        to = DYES_OLD[h & 15u];
    } else if (kind == STUFF_DENIM) {
        to = DYES_DENIM[h % 5u];
    } else {
        // (fabric.rs `worn_as`: trousers, a jacket over them, or both of one cloth)
        let worn = worn_as & 3u;
        let legs = DYES_LEGS[hash2(own, 11, 963u) >> 5u & 7u];
        if (worn == 2u) {
            to = DYES_SUIT[hash2(own, 13, 963u) >> 5u & 7u];
        } else if (worn == 0u && (kind == STUFF_TWILL || kind == STUFF_CORD)) {
            to = legs;
        } else {
            // nobody goes in one brown or green from the neck to the shoes
            let d = abs(sqrt(to) - sqrt(legs));
            if (d.x + d.y + d.z < 0.24 && legs.x > 0.03) { to = DYES_TOP[(h + 6u) & 15u]; }
        }
    }
    to *= below;
    let k = to / max(p.tint, vec3f(0.004));
    p.albedo *= k;
    // (the fuzz at the edge: glb.rs `fuzz` turned round for how much of it this stuff has, then worked out for the new
    // dye. Scaled like the dye itself, a red shirt worn as a pale blue one had an edge of bright green)
    let lw = vec3f(0.2, 0.7, 0.1);
    let pile = clamp((dot(p.sheen, lw) - 0.004) / (dot(p.tint, lw) + 0.012), 0.0, 1.0);
    p.sheen = mix(vec3f(dot(to, lw)), to, 0.35) * pile + 0.004 + 0.012 * pile;
    p.tint = to;
    // (nor is the same word on every chest: another print, or none)
    if (((bits >> 4u) & 63u) == 11u) {
        p.ext.x = f32(kind + select(16u * 11u + 1024u * ((h >> 8u) & 63u), 0u, ((h >> 14u) & 3u) == 0u));
    }
    return p;
}

/// 0 for cloth that is grey, black or warm, 1 for navy, blue and denim.
fn blue_dye(c: vec3f) -> f32 {
    return smoothstep(0.25, 0.55, (c.b - max(c.r, 0.5 * (c.r + c.g))) / max(c.b, 0.002));
}

const PAT_QUILTED: u32 = 19u;
// Beyond this pixel's width on the cloth (m) its wear and crumples are left out.
const WORN_FAR: f32 = 0.012;
fn cloth_close(s: ptr<function, Surface>, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, ext: vec4f, tint: vec3f) {
    let bits = u32(ext.x + 0.5);
    let kind = bits & 15u;
    let pat = (bits >> 4u) & 63u;
    let q = vec2f(uv.x * ext.y, -uv.y * ext.z);
    let gx = vec2f(dux.x * ext.y, -dux.y * ext.z);
    let gy = vec2f(duy.x * ext.y, -duy.y * ext.z);
    let fw = max(max(length(gx), length(gy)), 1e-6);
    if (kind != STUFF_LEATHER && kind != STUFF_SATIN) {
        // (spun threads throw hardly any light off together: fibres at every angle, each in the next one's shade. With a smooth
        // wall's share the sun's gloss on a dark suit was as strong as its dye, and its sleeves had clouds of silver)
        (*s).f0 = min((*s).f0, 0.014);
    }
    var quilt = 0.0;
    if (pat == PAT_QUILTED) {
        // sewn through in rows a hand's breadth apart, full in between: dark in the furrows, puckered along the thread
        let row = q.y / 0.078;
        let t = fract(row) * 2.0 - 1.0;
        let pull = vn(q * vec2f(75.0, 9.0) + floor(row) * 3.3, 977u);
        let near = smoothstep(0.35, 1.0, abs(t));
        let seen = 1.0 - smoothstep(0.2, 0.7, fw / 0.078);
        quilt = seen * t * abs(t) * (0.45 + 0.25 * pull);
        // (the thread is a thin straight line. A broad dark furrow with a ragged edge made stripes of fur on a white jacket;
        // in pale stuff light also finds its way into the furrow)
        let pale = smoothstep(0.15, 0.6, dot(tint, vec3f(0.2, 0.7, 0.1)));
        let thread = smoothstep(0.0022 + fw, 0.0008, (1.0 - abs(t)) * 0.039) * (0.0022 / (0.0022 + fw * 0.5));
        (*s).albedo *= 1.0 - (0.55 * thread + 0.10 * near * near * (1.0 + pull)) * mix(1.0, 0.6, pale) * seen;
        (*s).ao *= 1.0 - mix(0.42, 0.22, pale) * near * near * near * seen;
    } else if (pat != 0u) {
        let c = u32(ext.w + 0.5);
        let two = vec3f(vec3u(c >> 16u, c >> 8u, c) & vec3u(255u)) / 255.0;
        // (what the garment's picture did to its first colour, it does to the second)
        let m = max(max(tint.r, tint.g), max(tint.b, 0.004));
        let shade = dot((*s).albedo, vec3f(1.0)) / max(dot(tint, vec3f(1.0)), 0.004);
        var share = 0.0;
        if (pat >= 11u && pat <= 16u) { share = cloth_placed(pat, bits >> 10u, q, ext.yz, fw); } else { share = cloth_pattern(pat, q, fw); }
        (*s).albedo = mix((*s).albedo, two * two * min(shade, 1.6), share);
    }
    // a strong dye: light that goes from thread to thread in a fold is coloured at every step, so its folds are deeper in
    // colour than those of pale cloth, and some white light always comes back from the threads' outside. Without either a
    // red shirt in the sun was one even patch, too bright to show any shape
    let top = max(max(tint.r, tint.g), max(tint.b, 0.004));
    let strong = smoothstep(0.55, 0.95, 1.0 - min(min(tint.r, tint.g), tint.b) / top) * smoothstep(0.06, 0.25, top);
    if (strong > 0.0) {
        let deep = clamp(dot((*s).albedo, vec3f(1.0)) / max(dot(tint, vec3f(1.0)), 0.004), 0.35, 1.15);
        let c = (*s).albedo * mix(1.0, 0.80 * deep * deep, strong);
        (*s).albedo = mix(c, vec3f(dot(c, vec3f(0.3, 0.6, 0.1)) + 0.012), 0.10 * strong);
    }
    // what a few metres still show: cloth that has been washed and worn. The dye is uneven over a hand's breadth, paler
    // where it is rubbed, and small crumples lie between the folds. (Hide is scuffed instead: duller.)
    // (5, 17 and 52 cycles a metre; each fades as a pixel comes to cover it)
    var worn = vec2f(0.0);
    // (to some fifteen metres: beyond, a crowd would pay for what nobody sees)
    if (fw < WORN_FAR) {
        let k = (1.0 - smoothstep(vec3f(0.2), vec3f(0.5), fw * vec3f(5.0, 17.0, 52.0))) * (1.0 - smoothstep(WORN_FAR * 0.5, WORN_FAR, fw));
        let a = vn(q * 5.0, 951u) * k.x;
        // (denim is streaked down the leg, by warp threads thicker and thinner: what tells it from blue cotton)
        let jean = kind == STUFF_DENIM;
        let fine = vn(q * select(vec2f(0.8, 1.2) * 52.0, vec2f(520.0, 21.0), jean), 955u) * select(k.z, 1.0 - smoothstep(0.0006, 0.0018, fw), jean);
        var give = 1.0; // how much the stuff crumples
        switch kind {
            case 10u: { give = 1.7; }
            case 1u, 2u, 3u: { give = 1.0; }
            case 4u: { give = 0.6; }
            case 5u, 6u: { give = 0.35; }
            default: { give = 0.45; }
        }
        // soft crumples, longer across the pull of the stuff than along it (as lines of any kind they look engraved)
        let e = 0.004;
        var c = vec3f(0.0);
        for (var j = 0u; j < 3u; j++) {
            let o = q + e * vec2f(f32(j == 1u), f32(j == 2u)) + vec2f(0.0, 0.02) * a;
            c[j] = vn(o * vec2f(0.6, 1.3) * 17.0, 953u) * k.y;
        }
        worn = (c.yz - c.x) * (0.0013 / e) * give;
        let fade = select(0.05, 0.20, jean);
        // (rubbed pale where it stands up, darker in between)
        // (white and cream stuff holds hardly any dye to be uneven: on a pale coat the same clouds were dirt)
        let dyed = 1.0 - 0.72 * smoothstep(0.30, 0.62, dot(tint, vec3f(0.2, 0.7, 0.1)));
        // (wool, suiting and satin are dyed before they are woven or hardly washed: even. The clouds of a cotton shirt
        // looked like dust on the back of a dark suit)
        let tailored = kind == STUFF_TWILL || kind == STUFF_WOOL || kind == STUFF_SATIN;
        let cloudy = select(vec2f(0.09, fade * give), vec2f(0.02, 0.012), tailored);
        (*s).albedo *= 1.0 + (a * cloudy.x + c.x * cloudy.y + fine * select(0.05, 0.13, jean)) * dyed;
        if ((kind == STUFF_TWILL || kind == STUFF_WOOL) && pat != PAT_QUILTED) {
            // (suiting is spun of lighter and darker hairs: a fine grain along the threads that still shows at two or three
            // metres, where the weave itself is long too small. Without it a grey jacket was felt)
            // (and finer from close by: there the same grain was the strokes of a dry brush)
            let close = 1.0 - smoothstep(0.0009, 0.0018, fw);
            let seen = 1.0 - smoothstep(0.0012, 0.0034, fw);
            let f = mix(1.0, 2.6, step(0.5, close));
            let grain = (vn(q * vec2f(330.0, 70.0) * f, 957u) + vn(q * vec2f(80.0, 290.0) * f, 958u)) * seen * mix(1.0, 0.7, step(0.5, close)) * abs(2.0 * close - 1.0);
            (*s).albedo *= 1.0 + mix(0.09, 0.05, smoothstep(0.2, 0.6, dot(tint, vec3f(0.2, 0.7, 0.1)))) * grain;
        } else if (kind == 1u) {
            // (a shirt's cotton: as smooth as paper without, it shone like satin)
            (*s).albedo *= 1.0 + 0.022 * (1.0 - smoothstep(0.0012, 0.0034, fw)) * (vn(q * vec2f(620.0, 90.0), 965u) + vn(q * vec2f(90.0, 620.0), 966u));
        } else if (kind == STUFF_LINEN) {
            // (spun by hand, thick and thin: long slubs across and fewer down the cloth. What a robe or a headcloth shows at
            // two or three metres; plain, both were rubber)
            let slubs = (1.0 - smoothstep(0.0010, 0.0032, fw)) * (vn(q * vec2f(42.0, 420.0), 959u) + 0.7 * vn(q * vec2f(380.0, 36.0), 960u));
            (*s).albedo *= 1.0 + mix(0.10, 0.06, smoothstep(0.2, 0.6, dot(tint, vec3f(0.2, 0.7, 0.1)))) * slubs;
        } else if (kind == 5u) {
            // (loops of thick yarn, each a little lighter or darker: they still show as a soft grain at two or three metres,
            // where their relief is long gone. Without it a scarf was a rubber tube)
            let seen = 1.0 - smoothstep(0.0016, 0.0046, fw);
            let yarn = seen * (vn(q * vec2f(210.0, 26.0), 961u) + 0.25 * vn(q * vec2f(90.0, 190.0), 962u));
            // (and its ribs, thicker and thinner, as far as five or six. Along the ribs, all of it: with as much across them the
            // back of a cardigan was a grid with dark blots in it)
            let ribs = (1.0 - smoothstep(0.0040, 0.0085, fw)) * smoothstep(0.0012, 0.0026, fw) * vn(q * vec2f(88.0, 9.0), 963u);
            // (the furrows between the ribs hold shade)
            // (three stitches to a rib, and seen from close by too: coming in only where the stitches go out, they stood beside
            // them along a line, as if sewn from two knits)
            let furrow = (1.0 - smoothstep(0.0028, 0.0052, fw)) * mix(0.55, 1.0, smoothstep(0.0008, 0.0020, fw)) * (0.5 - 0.5 * cos(q.x / 0.0138 * 6.2831853));
            (*s).albedo *= (1.0 + mix(0.13, 0.07, smoothstep(0.2, 0.6, dot(tint, vec3f(0.2, 0.7, 0.1)))) * (yarn + 1.3 * ribs)) * (1.0 - 0.16 * furrow);
            (*s).ao *= 1.0 - 0.12 * clamp(-yarn - ribs, 0.0, 1.0) - 0.15 * furrow;
        }
        if (jean) {
            // (indigo lies on the threads' outside: where it is rubbed off the cloth is not a lighter blue but greyer)
            let l = dot((*s).albedo, vec3f(0.2, 0.7, 0.1));
            let bare = clamp(l / max(dot(tint, vec3f(0.2, 0.7, 0.1)), 0.004) - 0.75, 0.0, 1.0);
            (*s).albedo = mix((*s).albedo, vec3f(l) * vec3f(0.98, 1.0, 1.06), 0.12 + 0.40 * bare);
        }
        (*s).rough = clamp((*s).rough + a * 0.05 + select(0.0, c.x * 0.08, kind == STUFF_LEATHER), 0.08, 1.0);
        (*s).ao *= 1.0 - 0.14 * give * clamp(0.1 - c.x, 0.0, 1.0);
    }
    // beyond a few metres a pixel covers many threads: their roughness is in the material already
    if (fw > WORN_FAR) { return; }
    let r1 = cross(dpy, (*s).n);
    let r2 = cross((*s).n, dpx);
    let det = dot(dpx, r1);
    if (abs(det) < 1e-16) { return; }
    // where a metre across and along the stuff points in the world
    let inv = gx.x * gy.y - gx.y * gy.x;
    if (abs(inv) < 1e-16) { return; }
    let T = normalize((dpx * gy.y - dpy * gx.y) / inv);
    let B = normalize((dpy * gx.x - dpx * gy.x) / inv);
    // --- unevenness between the folds and the threads: the hand of the cloth
    let soft = 1.0 - smoothstep(0.0009, 0.0028, fw);
    var g = worn;
    g.y -= quilt;
    if (fw > 0.0028) {
        (*s).n = normalize((*s).n - T * g.x - B * g.y);
        return;
    }
    if (kind != STUFF_LEATHER) {
        let e = 0.002;
        let c0 = vn(q * vec2f(95.0, 60.0), 941u);
        g += vec2f(vn((q + vec2f(e, 0.0)) * vec2f(95.0, 60.0), 941u) - c0, vn((q + vec2f(0.0, e)) * vec2f(95.0, 60.0), 941u) - c0) * 0.05 * soft;
        // threads thicker and thinner along their length (slubs), and the dye that took to them unevenly
        let slub = vn(q * vec2f(1300.0, 70.0), 943u) * (1.0 - smoothstep(0.0003, 0.0011, fw)) + vn(q * vec2f(60.0, 1300.0), 944u) * (1.0 - smoothstep(0.0003, 0.0011, fw));
        var amount = 0.05;
        if (kind == STUFF_LINEN) { amount = 0.13; } else if (kind == STUFF_WOOL) { amount = 0.11; } else if (kind == STUFF_DENIM) { amount = 0.10; } else if (kind == STUFF_SATIN) { amount = 0.02; }
        (*s).albedo *= 1.0 + slub * amount + c0 * 0.035 * soft;
    } else {
        let c0 = vn(q * 160.0, 945u);
        (*s).rough = clamp((*s).rough + c0 * 0.07 * soft, 0.08, 1.0);
    }
    // --- the threads themselves
    var pitch = 0.0006;
    var deep = 0.20;
    switch kind {
        case 2u: { pitch = 0.0010; deep = 0.26; }
        case 3u: { pitch = 0.0013; deep = 0.42; }
        case 4u: { pitch = 0.0011; deep = 0.26; }
        case 5u: { pitch = 0.0042; deep = 0.75; }
        case 6u: { pitch = 0.0008; deep = 0.18; }
        case 7u: { pitch = 0.0020; deep = 0.22; }
        case 8u: { pitch = 0.0006; deep = 0.06; }
        case 9u: { pitch = 0.0026; deep = 0.70; }
        case 10u: { pitch = 0.0008; deep = 0.22; }
        case 11u: { pitch = 0.0016; deep = 0.12; }
        default: {}
    }
    // (big stitches go out by degrees: on a chest that turns away they ended in a line)
    let near = 1.0 - smoothstep(0.2, select(0.52, 0.80, kind == 5u), fw / pitch);
    if (near > 0.0) {
        let e = pitch * 0.12;
        // (one loop, not three calls: the compiler lays every call out in full, and all entities pay for a bigger program)
        var hs = vec3f(0.0);
        for (var k = 0u; k < 3u; k++) {
            hs[k] = cloth_height(kind, q + e * vec2f(f32(k == 1u), f32(k == 2u)));
        }
        let h = hs.x;
        g += (hs.yz - h) * (deep * near / 0.12 * 0.35);
        // light is lost between the threads
        (*s).albedo *= 1.0 - (1.0 - h) * near * deep * 0.75;
        (*s).ao *= 1.0 - (1.0 - h) * near * deep * 0.5;
        if (kind == STUFF_DENIM) {
            // the undyed weft shows between the blue ribs
            (*s).albedo = mix((*s).albedo, vec3f(0.42, 0.43, 0.45), (1.0 - smoothstep(0.1, 0.6, h)) * 0.38 * near);
        }
    }
    (*s).n = normalize((*s).n - T * g.x - B * g.y);
}

@fragment
fn fs(i: VOut) -> @location(0) vec4f {
    return shade(i);
}

// Entities on their way out (src/ent_draw.rs: under twice entity_min_pixels across): a share of their pixels,
// growing as they shrink, is left out by a screen-space dither that moves every frame, which the TAA blends into a
// fade, so small props thin out with distance instead of popping. (After shading: derivatives stay uniform.)
@fragment
fn fs_fade(i: VOut) -> @location(0) vec4f {
    let c = shade(i);
    if (ign(i.clip.xy) < i.dissolve) {
        discard;
    }
    return c;
}

// Fallen and winter snow on streets, pavements and yards, for lit() (g_snow_set, g_snow_tint). Tyres keep their tracks
// bare and wet, throw slush beside them and leave the crown, the gutter and what lies between the lanes white; shoes
// tread pavements into patches. `up`: how level it lies.
fn street_snow(m: ptr<function, Mt>, mid: u32, uv: vec2f, px: vec2f, layer: u32, wq: vec2f, up: f32, dist: f32) {
    let open = max(snow_lying(), G.season_c.y);
    if (open <= 0.0) { return; }
    let road = max(G.snowpack.y, 0.5 * G.season_c.y);
    let fw = max(px.x, px.y);
    let see = 1.0 - smoothstep(0.08, 0.5, fw);
    var nz = 0.0;
    if (see > 0.0) { nz = (0.55 * vn(wq * 0.8, 0x3a1u) + 0.40 * vn(wq * 0.17, 0x3aau) + 0.45 * vn(wq * 3.7, 0x3a2u) + 0.35 * vn(wq * 17.0, 0x3a3u) * (1.0 - smoothstep(0.02, 0.06, fw))) * see; }
    var amount = road;
    var dirty = 0.25;
    var rolled = 0.0;
    if (mid == M_ASPHALT || mid == M_HIGHWAY) {
        let lanes = f32(layer & 15u);
        var half = f32(layer >> 4u) * 0.125;
        var lw = lane_width(half, lanes);
        if (mid == M_HIGHWAY) {
            lw = 2.7 + 0.15 * f32((layer >> 4u) & 7u);
            half = lanes * lw * 0.5;
        }
        if (lanes >= 1.0) {
            // (nobody drives a ruler's line: the tracks wander, and here and there they are only packed snow)
            let y = uv.y + (0.20 * vn(vec2f(uv.x * 0.043, 0.5), 0x3a5u) + 0.07 * vn(vec2f(uv.x * 0.31, 2.5), 0x3a6u)) * see;
            let wear = road_wear(y, half, lanes, px.y, lw);
            let lane = floor((uv.y + 0.5 * lw * lanes) / lw);
            let packed = smoothstep(0.05, 0.6, vn(vec2f(uv.x * 0.037, lane * 3.7 + 0.5), 0x3a7u) + 0.4 * vn(vec2f(uv.x * 0.21, lane * 1.7), 0x3a8u));
            rolled = wear.x;
            // what the wheels threw aside, and the row the plough left along the kerb
            let side = smoothstep(half - 0.9, half - 0.25, abs(uv.y));
            amount = road * (1.0 - (0.92 - 0.50 * packed) * rolled) * (1.0 - 0.18 * wear.z) + 0.75 * open * side;
            // (slush thrown to both sides of a wheel, and drips under the cars)
            dirty = mix(0.22 + 0.75 * smoothstep(0.0, 0.55, rolled) + 0.25 * wear.z, 0.30, side) + 0.25 * vn(vec2f(uv.x * 0.7, uv.y * 2.3), 0x3a9u) * see;
        } else {
            // (a junction: driven over every way)
            amount = road * 0.62;
            dirty = 0.45;
            rolled = 0.5;
        }
    } else if (mid != M_MARK) {
        // pavements, yards, lanes for people
        let trod = smoothstep(-0.15, 0.45, vn(wq * 0.31, 0x3a4u));
        amount = mix(road, open, 0.7) * (1.0 - 0.45 * trod);
        dirty = 0.12 + 0.25 * trod;
        rolled = 0.4 * trod;
    }
    amount = clamp(amount, 0.0, 1.0);
    let spots = smoothstep(0.34, 0.62, amount + 0.34 * nz) * smoothstep(0.0, 0.1, amount);
    g_snow_set = mix(amount, spots, see) * smoothstep(0.55, 0.85, up);
    let grey = clamp(dirty * (0.7 + 0.6 * G.snowpack.z) - 0.15 * nz, 0.0, 0.8);
    g_snow_tint = mix(vec3f(1.0), vec3f(0.30, 0.29, 0.275), grey);
    // (it fills the joints between the stones: neither their relief nor their shade is left)
    let full = g_snow_set * smoothstep(0.01, 0.05, max(G.snowpack.x, 0.05 * G.season_c.y));
    (*m).h *= 1.0 - 0.9 * full;
    (*m).g *= 1.0 - 0.9 * full;
    (*m).sun = mix((*m).sun, 1.0, full);
    (*m).ao = mix((*m).ao, 1.0, full);
    // (bare ground beside melting snow is wet)
    let damp = min(open * 1.5, 1.0) * (1.0 - g_snow_set) * (0.6 + 0.4 * rolled);
    (*m).alb *= 1.0 - 0.38 * damp;
    (*m).rough = mix((*m).rough, 0.45, damp * 0.7);
}

fn shade(i: VOut) -> vec4f {
    if ((i.flags & 255u) == M_FLAME) {
        // (without the glass pass: as much of its pixels as it covers)
        let fl = flame_light(i);
        if (fl.a < 0.1 + 0.8 * ign(i.clip.xy)) { discard; }
        return vec4f(fl.rgb / max(fl.a, 0.3), 1.0);
    }
    let e = ents[i.ent];
    var n = normalize(i.normal);
    let uv = i.uv;
    // everything that needs screen derivatives first, while control flow is still uniform
    let px = fwidth(uv);
    let fw = max(length(px), 1e-5);
    let dpx = dpdx(i.rel);
    let dpy = dpdy(i.rel);
    let dux = dpdx(uv);
    let duy = dpdy(uv);
    // the place on the ground (site metres), for what must run on from one piece of road to the next
    let wq = vec2f(dot(G.place[0], vec4f(i.rel, 1.0)), dot(G.place[1], vec4f(i.rel, 1.0)));
    let dqx = vec2f(dot(G.place[0].xyz, dpx), dot(G.place[1].xyz, dpx));
    let dqy = vec2f(dot(G.place[0].xyz, dpy), dot(G.place[1].xyz, dpy));
    g_blade_at = G.cam_pos.xz + i.rel.xz;
    let mid = i.flags & 255u;
    var layer = (i.flags >> 20u) & 255u;
    if (mid == M_ASPHALT || mid == M_HIGHWAY || mid == M_FACADE) { layer |= ((i.flags >> 16u) & 15u) << 8u; }
    // how curved the surface is (1/m), for skin: the turn of the normal over the distance between pixels. Capped at
    // an ear's 35/m: the screen derivatives are constant over a triangle, and on a long triangle whose corners'
    // normals differ (a simplified neck, the throat under the chin) they read 100/m and more, which wrapped the
    // red of skin_diffuse right round to faces turned from the sun and lit the neck orange, triangle by triangle
    let curv = min(length(fwidth(normalize(i.normal))) / max(length(fwidth(i.rel)), 1e-5), 35.0);
    let base = i.color;
    var m = mt(base, 0.0, 0.65);
    // the shading model (lighting.wgsl Surface::shade) and its parameters, from a textured material or the entity
    var shade = 0u;
    var strewn = false;
    var sh_ext = vec4f(0.0);
    var sh_layer = vec4f(0.0);
    var sh_sheen = vec3f(0.0);
    var wall = false;
    // sea rock: in the entity's own frame, metres
    let fwm = max(length(fwidth(i.rel)), 1e-4);
    let sea_rk = mid < 32u && e.params.y > 0.0;
    let cave_rk = mid < 32u && e.params.y < 0.0;
    if (cave_rk) {
        let ax = normalize(e.model[0].xyz);
        let ay = normalize(e.model[1].xyz);
        let az = normalize(e.model[2].xyz);
        let q = i.rel - e.model[3].xyz;
        m = cave_rock(vec3f(dot(q, ax), dot(q, ay), dot(q, az)), vec3f(dot(n, ax), dot(n, ay), dot(n, az)), base, fwm, e.params.z);
    }
    if (sea_rk) {
        let ax = normalize(e.model[0].xyz);
        let ay = normalize(e.model[1].xyz);
        let az = normalize(e.model[2].xyz);
        let q = i.rel - e.model[3].xyz;
        // (a fallen block's origin is its middle: the colour's alpha carries how far that is over the water)
        let ly = dot(q, ay) + e.color.a - 1.0;
        m = sea_rock(vec3f(dot(q, ax), ly, dot(q, az)), vec3f(dot(n, ax), dot(n, ay), dot(n, az)), base, fwm, e.params.y, e.params.z, e.params.w);
        // (no snow lies on the rock the spray wets: none on a block in the surf or a ledge at the water line)
        g_place_snow = G.season_c.y * smoothstep(0.5 * e.params.y, e.params.y, ly);
        g_snow_hold = smoothstep(0.5 * e.params.y, e.params.y, ly);
    }
    let indoors = (i.flags >> 31u) != 0u; // kit.rs INDOORS
    // the wall's own frame: which ways u and v run on it, a metre each (textured building materials)
    var Tw = vec3f(0.0);
    var Bw = vec3f(0.0);
    if (mid >= 32u && mid != 63u) {
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        if (abs(det) > 1e-14) {
            Tw = (r1 * dux.x + r2 * duy.x) / det;
            Bw = (r1 * dux.y + r2 * duy.y) / det;
        }
        g_dux = dux;
        g_duy = duy;
        let v = -normalize(i.rel);
        g_vt = vec3f(dot(v, Tw), dot(v, Bw), dot(v, n));
        g_st = vec3f(dot(G.sun_dir.xyz, Tw), dot(G.sun_dir.xyz, Bw), dot(G.sun_dir.xyz, n));
        // (from the colour alone, smoothly: every part of a building has the same, near and far)
        let hs = floor(vec4f(length(e.model[0].xyz), length(e.model[2].xyz), length(e.model[1].xyz), e.model[0].x / max(length(e.model[0].xyz), 1e-4)) * vec4f(50.0, 50.0, 20.0, 100.0) + 0.5);
        g_house = vec3f(hashf(i32(hs.x), i32(hs.y), 281u), hashf(i32(hs.z), i32(hs.x), 282u), hashf(i32(hs.y), i32(hs.w), 283u));
        g_age = select(0.5 + 0.5 * sin(dot(base, vec3f(61.0, 97.0, 43.0))), 0.0, indoors);
    }
    g_indoors = select(0.0, 1.0, indoors);
    g_shell = mid >= 32u && mid != 63u && !indoors;
    var room = false;
    if (indoors) {
        room = room_material(&m, mid, (i.flags >> 16u) & 15u, layer, uv, base, px);
    }
    switch select(mid, 0u, room) {
        case 33u: { m = brick(uv, base, fw, layer); wall = (layer & 3u) != 3u; }
        case 34u: { m = ashlar(uv, base, fw, (layer & 2u) == 2u); wall = (layer & 2u) == 0u; }
        case 53u: { m = rubble(uv, base, fw); wall = true; }
        case 32u: { m = plaster(uv, base, fw, (layer & 2u) == 2u); wall = true; }
        case 35u: { m = siding(uv, base, fw); wall = true; }
        case 54u: { m = timber_boards(uv, base, fw, (layer & 1u) == 1u); wall = true; }
        case 36u: { m = wood(uv, base, fw, (layer & 255u) == 1u); }
        case 47u: { m = paint(uv, base, fw, layer); }
        case 52u: { m = door(uv, base, fw, layer); }
        case 42u: { m = concrete(uv, base, fw, layer); wall = true; }
        case 48u: { m = mud(uv, base, fw, (layer & 1u) == 1u); wall = true; }
        case 37u: { m = tiles(uv, base, fw, layer); }
        case 38u: { m = slate(uv, base, fw, layer); }
        case 39u: { m = thatch(uv, base, fw); }
        case 40u: { m = metal(uv, base, fw, layer); }
        case 49u: { m = roofing(uv, base, fw); }
        case 50u: { m = green_roof(uv, base, fw); }
        case 51u: { m = solar(uv, fw, layer); }
        case 43u: { m = asphalt(uv, base, px, layer, u32(i.tint * 3.0 + 0.5), wq); }
        case 66u: { m = highway(uv, base, i.tint, px, layer, wq); }
        case 44u: { m = cobbles(uv, base, fw, layer, wq, i.tint); }
        case 45u: {
            var worn = 1.0;
            if ((layer & (64u | 128u)) != 0u) {
                // (`tint` of a way or a yard: how many metres in from its edge, up to one)
                if ((layer & 64u) != 0u) { worn = trail_worn(uv, fw, wq); } else { worn = yard_worn(i.tint, fw, wq); }
                // its edge is cut out of the sheet blade by blade, further off tuft by tuft, so the grass it runs through is the ground's own
                let tufts = 45.0 * exp2(-ceil(log2(max(fw * 45.0, 1.0))));
                if (worn < 0.5 + 0.6 * vn(wq * tufts * 0.55, 341u)) { discard; }
            }
            var fd = fw;
            if ((layer & 16u) != 0u) {
                g_dux = dqx;
                g_duy = dqy;
                fd = max(length(dqx), length(dqy));
            }
            m = dirt(uv, base, fd, layer & ~(64u | 128u), wq, i.tint);
            // (where a sand street runs down into the desert at its edge it is loose sand that slid there: smooth, dry and pale. Its
            // grain, drawn out on that slope, was the weave of a carpet)
            if ((layer & 16u) != 0u) {
                let slid = (1.0 - smoothstep(0.955, 0.992, dot(n, local_up(i.rel)))) * smoothstep(2.3, 2.7, base.r / max(base.b, 1e-3));
                if (slid > 0.0) {
                    g_land_tilt *= 1.0 - 0.9 * slid;
                    m.h *= 1.0 - 0.95 * slid;
                    m.alb = mix(m.alb, base * 1.16 * (1.0 + 0.10 * vn(wq * 0.9, 263u) + 0.06 * vn(wq * 4.0, 262u)), 0.85 * slid);
                    m.ao = mix(m.ao, 1.0, slid);
                }
            }
            if ((layer & (64u | 128u)) != 0u) {
                // the soil the lawn beside it shows where it is worn through, with dead grass trodden into its edges
                let thatch = 1.0 - smoothstep(0.35, 1.0, worn + 0.2 * vn(wq * 1.3, 344u));
                m.alb = mix(m.alb * vec3f(0.46, 0.53, 0.62), vec3f(0.070, 0.072, 0.038) * (1.0 + 0.3 * vn(wq * 7.0, 345u) * (1.0 - smoothstep(0.05, 0.2, fw))), 0.85 * thatch);
            }
        }
        case 46u: { m = paving(uv, base, px, layer, wq); }
        case 55u: { m = curb(uv, base, fw, px.y); }
        case 56u: { m = lawn_mat(uv, base, fw, wq); }
        case 57u: {
            if (layer == 8u) {
                // (the grass of the paths eats into a garden's bed: cut out as a yard's edge is, above)
                let tufts = 45.0 * exp2(-ceil(log2(max(fw * 45.0, 1.0))));
                if (base.r + 0.30 * vn(wq * 1.9, 348u) + 0.20 * vn(wq * 6.3, 349u) > 0.62 + 0.5 * vn(wq * tufts * 0.55, 341u)) { discard; }
            }
            m = crop(uv, fw, layer, base);
        }
        case 58u: { m = hedge(uv, base, max(sqrt(length(dux) * length(duy)), fw * 0.3), layer); } // (a pixel's mean width: at a slant its leaves would blur into streaks)
        // vehicles (src/vehicle/materials.rs): the colour comes sampled from the mod's textures; the layer byte is roughness
        case 59u: {
            let r = f32(layer) / 255.0;
            m = mt(base, 0.0, max(r, 0.05));
            // a glossy clear coat reflects a little more
            m.f0 = mix(0.06, 0.04, smoothstep(0.15, 0.4, r));
        }
        case 60u: {
            // car glass: dark, smooth, the sky's reflection does the rest
            m = mt(base, 0.0, 0.03);
            m.f0 = 0.06;
        }
        case 61u: {
            let r = f32(layer) / 255.0;
            m = mt(base * 0.2, 0.0, max(r, 0.08));
            m.f0 = 0.62;
            g_metal = mix(vec3f(1.0), metal_hue(base), 0.85);
        }
        case M_CAR: {
            // (at the outline of a rounded panel the normal between its corners can look away from the eye: it mirrored
            // the bright sky there, a dotted white line along the bottom of a bumper)
            let to_eye = -normalize(i.rel);
            n = normalize(n + to_eye * max(0.07 - dot(n, to_eye), 0.0));
            let c = car_surface(uv, base, fw, layer, e, clamp(-dot(n, normalize(i.rel)), 0.0, 1.0), 1.0 - i.ao);
            m = c.m;
            sh_layer = vec4f(c.coat, 0.0, 0.0);
            shade = select(0u, SHADE_COAT, c.coat.x > 0.01);
        }
        case M_MARK: {
            // (as old as the road under it: road_mix)
            let age = clamp(0.60 + 0.24 * vn(wq * 0.0071, 198u) + 0.12 * vn(wq * 0.023, 199u), 0.0, 1.0);
            let coverage = paint_coverage(uv, fw, age);
            let tone = 0.80 + 0.16 * vn(uv * 1.3, 236u);
            m = mt(mix(vec3f(0.018 + 0.075 * age), base * tone, coverage), coverage * 0.0008, mix(0.84, 0.59, coverage));
        }
        case 62u: {
            // lamp lenses and bulbs glow while their light is on: params.w is a bit mask of the light
            // functions lit (src/vehicle/lights.rs), the layer byte the lamp's function
            m = mt(base, 0.0, 0.1);
            m.f0 = 0.05;
            let lit = f32((u32(max(e.params.w, 0.0)) >> min(layer, 31u)) & 1u);
            if (layer == 2u || layer == 3u || layer == 9u) {
                // (a head or fog lamp that is off is a ball of clear glass before a dark box: it shows the street upside
                // down, the sky at its foot and the road at its top, with a bright rim where it bends the light most)
                let down = -dot(n, local_up(i.rel));
                let rim = 1.0 - clamp(-dot(n, normalize(i.rel)), 0.0, 1.0);
                let clear = 0.035 + 0.30 * smoothstep(0.22, 0.62, down) + 0.22 * smoothstep(0.45, 0.8, rim);
                // (from far off the lamp is one pixel, half chrome)
                m.alb = base * mix(clear, 0.35, max(lit, smoothstep(0.004, 0.015, fw)));
                m.rough = 0.05;
            }
            // (streets at night are lit far brighter here, against the sun, than real ones: so are the lamps, or a headlamp
            // that faces one would look like a white sticker. Head and fog lamps glare most, the red ones a little)
            let glare = select(1.2, 7.0, layer == 2u || layer == 3u || layer == 9u);
            m.emit = base * lit * 6.0 * (1.0 + after_dark() * glare);
            if (layer == 2u || layer == 3u || layer == 9u) {
                // (the lens gathers its light in the middle and lets little out at its rim: evenly bright, a lit lamp was a
                // flat white disc with a sharp edge)
                let facing = clamp(-dot(n, normalize(i.rel)), 0.0, 1.0);
                m.emit *= 0.04 + 1.1 * pow(facing, 5.0);
            }
            if (layer >= 4u && layer <= 8u) {
                // (tail lamps, indicators, reversing lamps: the lens over a faceted bowl, brightest before each bulb)
                let k = lamp_inside(uv, fw);
                m.alb = base * k.x;
                m.emit *= k.y;
                m.rough = 0.05;
            }
        }
        case 65u: {
            // lit signs, screens and lamps (src/architect/kit.rs M_GLOW): layer 0..63 brightness, +64 after dark only
            // (signs.rs DAY_SIGN: letters with LEDs in them are on all day, enough to stand out in the shade)
            let on = select(1.0, max(after_dark(), select(0.0, 0.16, (layer & 127u) == 79u)), (layer & 64u) != 0u);
            // (what is off is white or coloured acrylic, no darker than paint)
            m = mt(base * mix(0.9, 0.6, on), 0.0, 0.35);
            m.f0 = 0.04;
            var shine = f32(layer & 63u) * 0.15;
            if (layer == 62u) {
                // (kit.rs LAMPSHADE: cloth with the bulb behind it, fading towards its outline)
                let look = abs(dot(n, normalize(i.rel)));
                // (`ao`: how near the bulb. What comes through cloth is warmer than the bulb, most where it comes a long way)
                shine = 0.30 + 0.85 * look * look * i.ao;
                m.alb = base * 0.35;
                m.emit = base * mix(vec3f(1.16, 0.74, 0.40), vec3f(1.22, 0.96, 0.62), look * look * i.ao) * on * shine;
                m.rough = 0.9;
            }
            if (layer != 62u) { m.emit = base * on * shine; }
        }
        default: {}
    }
    if (wall && !indoors) {
        // (kit_building.rs SILL_STAIN: the strip under a sill carries its height in `ao`)
        let sill = select(0.0, i.ao, ((i.flags >> 16u) & 15u) == 1u);
        m = weather(m, uv, mid, sill);
    }
    if (mid >= 32u && mid < 63u && !indoors && abs(n.y) < 0.5 && ents[i.ent].params.w > 0.0) { m = splashed(m, uv, over_ground(i.rel, i.ent)); }
    // how well it holds a film of water when wet (lighting.wgsl g_film, ray-traced reflections): turf, crops, hedges
    // and thatch hardly (the water beads on the blades, soaks into the straw), porous walling and timber a little
    switch mid {
        case 39u, 50u, 56u, 57u, 58u: { g_film = 0.1; }
        case 32u, 33u, 34u, 35u, 36u, 48u, 53u, 54u: { g_film = 0.35; }
        case 45u: { g_film = 0.7; }
        default: {}
    }
    // Fallen snow: less of it on what moves (the colour's alpha: a car on the road, somebody walking), and streets have
    // their own rules.
    if (!sea_rk) { g_snow_hold = clamp(2.0 - e.color.a, 0.0, 1.0); }
    if (!indoors) {
        switch mid {
            case M_ASPHALT, M_HIGHWAY, M_COBBLE, M_DIRT, M_PAVING, M_MARK, M_CURB: { street_snow(&m, mid, uv, px, layer, wq, dot(n, local_up(i.rel)), length(i.rel)); }
            // (inside a car: its linings and seats)
            case M_CAR: { if (m.ao <= CABIN_LIGHT) { g_snow_hold = 0.0; } }
            case 59u, 61u, 62u: { if (mid != 59u || layer >= 51u) { g_snow_hold = 0.0; } }
            default: {}
        }
    }
    let dhx = dpdx(m.h) + dot(g_room_tilt, dux) + dot(g_land_tilt, dqx);
    let dhy = dpdy(m.h) + dot(g_room_tilt, duy) + dot(g_land_tilt, dqy);
    // Puddles in the low spots of level roads, cobbles, paving and dirt while the puddles are full (G.wet.y)
    var pw = 0.0;
    let dist = length(i.rel);
    if (G.wet.y > 0.01 && dist < 300.0 && (mid == M_ASPHALT || mid == M_COBBLE || mid == M_DIRT || mid == M_PAVING || mid == M_CURB || mid == M_HIGHWAY)) {
        let flat = smoothstep(0.990, 0.999, dot(n, local_up(i.rel)));
        // (a slope holds none: six noises are saved)
        if (flat > 0.0) {
            pw = puddle_cover(town_lowness(mid, uv, m.h + g_grain, layer, px, wq), flat) * (1.0 - smoothstep(150.0, 300.0, dist));
        }
    }
    var s = surface_default();
    var add = vec3f(0.0);
    if (mid < 32u) {
        s.albedo = i.color;
        s.n = n;
        s.rough = 0.65;
        if (sea_rk || cave_rk) {
            // (sea rock and cave rock: bump from its own height, as the materials below)
            let r1 = cross(dpy, n);
            let r2 = cross(n, dpx);
            let det = dot(dpx, r1);
            if (abs(det) > 1e-14) {
                let grad = (r1 * dhx + r2 * dhy) / det;
                let k = 1.0 - smoothstep(40.0, 160.0, length(i.rel));
                s.n = normalize(n - grad * k * 2.0);
            }
            s.albedo = clamp(m.alb, vec3f(0.0), vec3f(1.0));
            s.rough = m.rough;
            s.ao = m.ao * mix(1.0, i.ao, 0.85);
        }
    } else if (mid == 63u) {
        // textured PBR (glTF models, BeamNG vehicles): see pbr.wgsl
        var p = pbr_surface(i.flags, uv, dux, duy, dpx, dpy, n, i.color, e.color.rgb);
        if (e.params.z > 0.0 && p.valid) { p = redye(p, u32(e.params.z)); }
        s.n = n;
        s.albedo = i.color;
        s.rough = 0.6;
        s.ao = i.ao;
        if (p.valid) {
            // (the shade of hair on the scalp is lit as skin is, and fades out as hair does)
            let grown = (p.shade & 15u) == SHADE_HAIR || ((p.shade & 15u) == SHADE_SKIN && p.cut < 0.0);
            if (grown && G.shade.y > 0.5 && p.cut != 0.0) {
                // hair cards: cut out by a dither of their alpha that changes every frame, which TAA averages into
                // soft strands (a material that was see-through: by its alpha alone)
                // (each ribbon of strands with its own turn of it: ribbons over one another then hide what lies beneath
                // as strands do, by one's gaps and the other's, not by the thickest alone)
                let d = fract(ign(i.clip.xy) + p.layer.y);
                let t = select(mix(p.cut * 0.5, min(p.cut * 1.5, 0.98), d), max(d, 0.02), p.cut < 0.0);
                if (p.alpha < t) { discard; }
                strewn = p.alpha < 0.97;
            } else if (p.alpha < select(p.cut, 0.5, p.cut < 0.0)) { discard; }
            shade = p.shade;
            sh_ext = p.ext;
            sh_layer = p.layer;
            sh_sheen = p.sheen;
            // (a see-through material is drawn in the glass pass)
            if (G.wet.w > 0.5 && pbr_blend(i.flags)) { discard; }
            s.albedo = clamp(p.albedo, vec3f(0.0), vec3f(1.0));
            s.n = p.n;
            s.rough = p.rough;
            s.f0 = p.f0;
            s.ao = p.ao * mix(1.0, i.ao, 0.85);
            if ((p.shade & 15u) == 0u && p.layer.w > 0.0) {
                // (KHR_materials_iridescence, scene.rs gltf_shading: whole nanometres of film, and behind the point its strength)
                g_metal *= mix(vec3f(1.0), thin_film(max(-dot(p.n, normalize(i.rel)), 0.0), floor(p.layer.w)), fract(p.layer.w) / 0.99);
                s.f0 = max(s.f0, 0.12 * fract(p.layer.w));
            }
            // (someone at the wheel of a car, drivers.rs: with the light of the street on it a face hung in the dark of the
            // cabin like a mask. Right behind the windscreen there is more of it than on the seats: with theirs, faces were black)
            if (e.params.y > 0.0) { s.ao *= mix(0.55, 0.42, after_dark()); }
            add = p.emit;
            // cloth and leather of people's clothes (ext.y: the metres their picture spans)
            if ((p.shade & 15u) == 0u && p.ext.y > 0.0) {
                // (the inside of a skirt or a sleeve: the same corners the other way round, charstudio/human/mod.rs. What is
                // drawn faces the camera, so a normal that points away belongs to the outside)
                let face = cross(dpx, dpy);
                if (dot(normalize(i.normal), face) * sign(-dot(face, i.rel)) < -0.35 * length(face)) {
                    s.n = -s.n;
                    s.ao *= 0.55;
                }
                cloth_close(&s, uv, dux, duy, dpx, dpy, p.ext, p.tint);
                g_dye = blue_dye(s.albedo);
            }
        }
    } else if (mid == M_GLASS) {
        // glass: lit() gives the sky's reflection and the sun's glint; the room behind is added
        s.albedo = vec3f(0.0);
        s.rough = 0.04;
        s.f0 = 0.05;
        s.n = n;
        var coated = 0.0;
        var paper = false;
        // the window's u direction on the surface: the gradient of u
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        var T = cross(vec3f(0.0, 1.0, 0.0), n);
        if (abs(det) > 1e-14) {
            T = (r1 * dux.x + r2 * duy.x) / det;
        }
        let Tn = normalize(T + n * 1e-6);
        if (layer != 255u) {
            // every pane sits a hair out of true and bulges a little, so what it mirrors breaks from window to window
            let k = hash2(i32(floor(uv.x)), i32(floor(uv.y)), 242u);
            let tilt = vec2f(f32(k & 255u), f32((k >> 8u) & 255u)) / 255.0 - 0.5;
            // (the glass of offices is coated: it mirrors several times what a house's does, and its big panes warp more)
            coated = select(1.0 - smoothstep(0.7, 0.82, i.color.r), 0.0, i.color.b < 0.045);
            let bulge = ((fract(uv) / 0.98 - 0.5) * 0.004 + tilt * 0.006) * (1.0 + 2.6 * coated);
            s.n = normalize(n + Tn * bulge.x + cross(n, Tn) * bulge.y);
            // dust in the corners, dried drops
            let q = vec2f(fract(uv.x) * max(f32(layer) * 0.1, 0.4), fract(uv.y) * max(floor(uv.y) * 0.1, 0.4)) + tilt * 9.0;
            let film = textureSampleLevel(wall_tex_a, wall_smp, q / 2.5, S_GRIME, clamp(log2(fwm * 410.0), 0.0, 9.0));
            let rim = 1.0 - smoothstep(0.0, 0.12, min(min(fract(uv.x), 0.98 - fract(uv.x)), min(fract(uv.y), 0.98 - fract(uv.y))));
            s.albedo = vec3f(0.30, 0.29, 0.27) * (0.012 + 0.035 * film.g + 0.05 * rim * film.g + 0.03 * film.r);
            s.rough = 0.04 + 0.05 * film.g;
            let what = i32(round(i.color.b * 255.0));
            if (coated == 0.0 && (what > 0 && what < 5 || what > 5 && what < 11)) { paper = shop_glass(&s, uv, layer, fwm); }
        }
        if (coated > 0.0) {
            s.f0 = mix(0.05, 0.20, coated);
            // (the coating is a stack of thin films: silver, blue, green or bronze by the building, and it turns as one passes)
            var tint = thin_film(max(-dot(n, normalize(i.rel)), 0.0), 250.0 + 260.0 * g_house.z);
            // (never violet: no architect orders that)
            tint.g = max(tint.g, min(tint.r, tint.b));
            // (and it gives back less of the blue than of the rest, or a pane full of clear sky is a sheet of blue paint)
            g_metal = mix(vec3f(1.0), tint, 0.08 * coated) * mix(vec3f(1.0), vec3f(1.12, 1.0, 0.80), coated);
            let Tl = level_along(i.rel, n, Tn);
            let at = from_foot(i.rel, i.ent);
            g_facing = facing_houses(n, s.n, Tl, at, i.rel, fwm);
            g_facing.a *= coated;
            g_outer = true;
            add = office_room(i, n, layer, Tl, at.y, fwm) * (1.0 - s.f0) * i.color;
        } else {
            if (!paper) { add = glass_room(i, n, fw, layer, Tn); }
        }
    } else if (mid == M_FACADE) {
        // which ways u and v run on the wall
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        var T = cross(vec3f(0.0, 1.0, 0.0), n);
        var B = vec3f(0.0, 1.0, 0.0);
        if (abs(det) > 1e-14) {
            T = (r1 * dux.x + r2 * duy.x) / det;
            B = (r1 * dux.y + r2 * duy.y) / det;
        }
        g_outer = true;
        let m = facade(i, n, layer, normalize(T + n * 1e-6), normalize(B + n * 1e-6), px);
        s.albedo = clamp(m.alb, vec3f(0.0), vec3f(1.0));
        s.n = m.n;
        s.rough = m.rough;
        s.f0 = m.f0;
        s.ao = m.ao;
        s.sun_occ = m.sun;
        add = m.emit;
    } else {
        // bump: the world-space gradient of the material height from its screen derivatives
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        if (abs(det) > 1e-14) {
            let grad = (r1 * dhx + r2 * dhy) / det;
            let k = 1.0 - smoothstep(30.0, 120.0, length(i.rel));
            var filled = 1.0;
            // (rain fills the grain of asphalt: with the relief of the dry road under a lamp it looked like leather)
            if (mid == M_ASPHALT || mid == M_HIGHWAY) { filled = 1.0 - 0.6 * smoothstep(0.3, 0.9, G.wet.x * i.ao); }
            n = normalize(n - (grad * k * 1.5 + Tw * m.g.x + Bw * m.g.y) * filled);
        }
        s.albedo = clamp(m.alb, vec3f(0.0), vec3f(1.0));
        s.n = n;
        s.rough = m.rough;
        s.f0 = m.f0;
        s.ao = m.ao * select(mix(1.0, select(i.ao, 1.0, ((i.flags >> 16u) & 15u) == 1u && wall), 0.85), 1.0, mid == M_CAR);
        s.sun_occ = m.sun;
        add = m.emit;
        if (mid == M_HEDGE) {
            // leaves, as those of a crown (veg.wgsl shade): the light goes on from one to the next, so its shaded side is a
            // dim green, and what the sun sends through the outer ones glows
            // (seen through air and as a mix of leaf, twig and shadow: never a pure green)
            s.albedo = mix(dot(s.albedo, vec3f(0.25, 0.60, 0.15)) * vec3f(1.10, 1.04, 0.80), s.albedo, 0.62);
            s.foliage = 1.0;
            s.wrap = 0.25;
            s.leak = 0.22;
            s.trans = s.albedo * vec3f(0.85, 1.05, 0.45) * 0.30;
            s.ao = mix(0.25, 1.0, s.ao);
            s.f0 = 0.012;
            // where it turns away from the eye its leaves stand apart against what is behind: no smooth outline
            let turned = abs(dot(normalize(i.normal), normalize(i.rel)));
            if (layer == 0u && turned < 0.42) {
                let q = uv / 0.075;
                let tuft = 0.6 * h1(floor(q + 0.35 * vec2f(vn(q * 0.9, 285u), vn(q * 0.9, 286u))), 287u) + 0.4 * (vn(q * 0.6, 288u) * 0.5 + 0.5);
                if (turned < 0.42 * tuft) { discard; }
            }
        }
        if (pw > 0.0) {
            s.up = local_up(i.rel);
            puddle_surface(&s, pw, wpos_from_rel(0u, i.rel), body_rot(0u), i.rel, dist);
            if (mid == M_ASPHALT && dist < 40.0) {
                // here and there a car has dripped oil: its film on the water shows the rainbow's colours in bands
                let drop = smoothstep(0.62, 0.80, vn(wq * 0.55, 351u)) * smoothstep(0.35, 0.8, pw) * (1.0 - smoothstep(25.0, 40.0, dist));
                if (drop > 0.0) {
                    let nm = 240.0 + 420.0 * (vn(wq * 0.9 + 3.0, 352u) * 0.5 + 0.5) + 60.0 * vn(wq * 4.3, 353u);
                    // (oil mirrors about twice what water does)
                    s.f0 = mix(s.f0, 0.07, drop);
                    g_metal = mix(vec3f(1.0), thin_film(max(-dot(s.n, normalize(i.rel)), 0.0), nm), 0.4 * drop);
                }
            }
        }
    }
    // car paint (vehicles' material 59, glossy): a clear coat over it
    if (g_room_sheen > 0.0) {
        shade = SHADE_SHEEN;
        sh_sheen = (s.albedo * 0.5 + 0.12) * g_room_sheen;
        sh_layer = vec4f(0.0, 0.0, 0.5, 0.0);
    } else if (mid == 59u && layer < 51u && !(room && (i.flags & 0xf0000u) != 0u)) {
        shade = SHADE_COAT;
        sh_layer = vec4f(1.0, 0.04, 0.0, 0.0);
    }
    // the entity's own shading model (its data's "shading") for its plain and textured materials that have none
    let plain = (mid < 32u && !sea_rk && !cave_rk) || mid == 63u;
    let em = u32(e.shade.x + 0.5);
    if (plain && shade == 0u && em != 0u) {
        let k = e.shade.z;
        switch em {
            case 1u: {
                shade = SHADE_SKIN;
                sh_ext = vec4f(1.0, 0.37, 0.18, k);
                if (mid != 63u) { s.rough = 0.5; }
            }
            case 2u: {
                shade = SHADE_HAIR;
                sh_ext = vec4f(-0.08, 0.12, k, 0.0);
                if (mid != 63u) { s.rough = 0.45; }
            }
            case 3u: {
                shade = SHADE_SHEEN;
                sh_sheen = (s.albedo * 0.5 + 0.25) * k;
                sh_layer = vec4f(0.0, 0.0, 0.5, 0.0);
                if (mid != 63u) { s.rough = 0.85; }
            }
            case 4u: {
                shade = SHADE_COAT;
                sh_layer = vec4f(k, 0.03, 0.0, 0.0);
                if (mid != 63u) { s.rough = 0.35; }
            }
            case 5u: { // a bare metal of the entity's colour; the strength is its polish: 1 satin, 2 and more a mirror
                g_metal = metal_hue(s.albedo);
                s.f0 = clamp(lum(s.albedo), 0.2, 0.92);
                s.albedo *= 0.06;
                s.rough = clamp(0.42 - 0.17 * k, 0.05, 0.42);
            }
            case 6u: { // pearl and colour-shifting paint under a clear coat; the strength is how far the hue turns
                shade = SHADE_COAT;
                sh_layer = vec4f(1.0, 0.03, 0.0, 0.0);
                g_metal = mix(metal_hue(s.albedo), thin_film(max(-dot(s.n, normalize(i.rel)), 0.0), 420.0), clamp(0.6 * k, 0.0, 1.0));
                s.f0 = clamp(0.12 + 0.8 * lum(s.albedo), 0.12, 0.7);
                s.albedo *= 0.4;
                s.rough = 0.28;
            }
            default: {}
        }
    }
    if (mid == M_CAR || mid == 60u || mid == 62u) {
        g_street = G.world.w;
        g_bend = curv;
        // (the uv of a car's sides holds the height over the road)
        if (mid == M_CAR && uv.y > 0.0 && uv.y < 1.3) { g_high = uv.y; }
    }
    let near_by = 1.0 - smoothstep(25.0, 45.0, length(i.rel));
    if (plain && near_by > 0.0 && (shade == SHADE_COAT || (s.rough < 0.36 && any(g_metal != vec3f(1.0))))) {
        // Polished things that are no cars mirror the ground they stand on too, with their own shadow on it, and the trees
        // and houses round them: close by, for it costs as much as a car's paint. (A primitive is 1 m across about its middle: its foot is where it rests.)
        let mid_up = local_up(i.rel);
        let half_up = 0.5 * length(vec3f(dot(e.model[0].xyz, mid_up), dot(e.model[1].xyz, mid_up), dot(e.model[2].xyz, mid_up)));
        g_street = max(G.world.w * near_by, 0.01);
        g_bend = curv;
        g_lane = 0.0;
        g_stature = clamp(2.0 * half_up, 0.05, 6.0);
        g_high = clamp(dot(i.rel - e.model[3].xyz, mid_up) + half_up, 0.02, 6.0);
    }
    // (bags: what they are made of stands in shade.w, below 0; their uv are metres. src/carry/mod.rs `stuff`)
    if (mid == 59u && e.shade.w < 0.0) {
        cloth_close(&s, uv, dux, duy, dpx, dpy, vec4f(-e.shade.w, 1.0, 1.0, 0.0), i.color);
        g_dye = blue_dye(s.albedo);
    }
    if (plain || mid == 59u || mid == M_CAR) {
        s.shade = shade;
        s.sss = sh_ext;
        s.coat = vec4f(sh_layer.xyz, curv);
        s.sheen = sh_sheen;
        s.tangent = s.n;
        if ((shade & 15u) == SHADE_EYE) {
            eye_close(&s, i.flags, uv, dux, duy, dpx, dpy, normalize(i.normal), -i.rel / max(dist, 1e-4), dist);
        }
        if ((shade & 15u) == SHADE_SKIN) {
            s.f0 = 0.028 * (1.0 - 0.85 * g_hid);
            if (mid == 63u && dist < SKIN_FAR) {
                skin_close(&s, i.flags, uv, dux, duy, dpx, dpy, normalize(i.normal), sh_layer, sh_sheen, dist);
            }
            if (e.shade.w > 0.0) {
                skin_detail(&s, uv, fw, u32(e.shade.w));
            }
        }
        if ((shade & 15u) == SHADE_HAIR) {
            s.tangent = strand_dir(s.n, dpx, dpy, dux, duy, normalize(e.model[1].xyz), sh_ext.w);
            if (sh_layer.x > 0.0 && sh_layer.z < 0.03) {
                // (the hair beneath the locks lies on its picture in no direction: down the head, then)
                s.tangent = strand_dir(s.n, dpx, dpy, vec2f(0.0), vec2f(0.0), normalize(e.model[1].xyz), 0.0);
                // (and it is the shade between them: were it to shine, bare patches of it would lie on dark hair as grey felt)
                s.sss.z *= 0.08;
            } else if (sh_layer.x > 0.0 && fract(uv.x) > 0.75) {
                // (cropped hair stands up at all angles: no band of light runs over it. Nor over coils: strands.rs, columns 12 to 15)
                s.sss.z *= 0.25;
            }
            s.f0 = 0.046;
        }
        // the entity's dirt: dust and grime in patches, most on its lower part, over every layer (rain turns it
        // to mud: lit() darkens and glosses rough, porous things as they get wet)
        if (e.shade.y > 0.0 && G.shade.z > 0.5 && mid != M_CAR) {
            dirt_layer(&s, e, i.rel, fwm);
        }
    }
    if (G.wet.x > 0.02 && !indoors) {
        // (a car's chrome 3, lamp reflectors 7, dark glass 16 and lenses 17 have no coat of their own)
        if ((shade & SHADE_COAT) != 0u || mid == M_GLASS || (mid == M_CAR && (layer == 3u || layer == 7u || layer == 16u || layer == 17u))) {
            let b = rain_beads(e, i.rel, s.n, fwm);
            s.n = b.n;
            s.rough = mix(s.rough + b.rough, 0.03, b.cover);
            s.coat.y = mix(s.coat.y + b.rough, 0.03, b.cover);
        } else if (s.rough > 0.4 && mid != 63u) {
            // (not on people and other models: they walk about, and clothes soak evenly, most on the shoulders)
            g_soak = wall_runs(i.rel, normalize(i.normal), fwm);
        }
    }
    // (none on skin, hair and eyes, nor on whoever sits in a car)
    let worn_as = s.shade & 15u;
    if (worn_as == SHADE_SKIN || worn_as == SHADE_HAIR || worn_as == SHADE_EYE || (mid == 63u && e.params.y > 0.0)) { g_snow_hold = 0.0; }
    var col = lit(s, i.rel, i.clip.xy);
    col += add + i.color * e.params.x;
    // (the smoothing over the frames has to know where a picture is made of dots: postfx.wgsl `fs_taa`)
    return vec4f(apply_fog(col, i.rel), select(1.0 + 0.06 * g_dye, 1.25, strewn));
}

// An open flame on its card (M_FLAME): the light it gives, and how much of what lies behind it hides. Soot glows by its
// heat: near white in the thick of it, orange where it thins out; low down gas burns blue and is nearly clear.
fn flame_light(i: VOut) -> vec4f {
    if (((i.flags >> 20u) & 255u) == 2u) {
        // no flame but the shade in the angle between a cupboard and its wall: uv from its edge outwards
        let s = max(1.0 - length(i.uv), 0.0);
        return vec4f(0.0, 0.0, 0.0, i.color.x * s * s);
    }
    if (((i.flags >> 20u) & 255u) == 3u) {
        // the same on the floor round something square (greenery.rs `box_shade`): full under it, gone 0.6 m from its sides
        let half = i.color.yz * 4.0;
        let q = abs(i.uv) * (half + 0.6) - half;
        let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0);
        let s = 1.0 - smoothstep(-0.10, 0.6, d);
        return vec4f(0.0, 0.0, 0.0, i.color.x * s * sqrt(s));
    }
    let size = i.color.xy * i.color.xy; // metres
    let seed = i.color.z * 37.0;
    let t = fract(G.cam_pos.w / 900.0) * 900.0;
    let y = i.uv.y;
    if (((i.flags >> 20u) & 255u) == 0u) {
        // a candle's: a drop that leans and stretches a little with the air of the room
        let sway = 0.30 * vn(vec2f(t * 0.8, seed), 881u) + 0.14 * vn(vec2f(t * 3.1, seed + 7.0), 882u);
        let tall = 0.84 + 0.13 * vn(vec2f(t * 2.3, seed + 3.0), 883u);
        let v = y / tall;
        if (v >= 1.0) { return vec4f(0.0); }
        let x = i.uv.x - sway * y * y;
        let w = 0.86 * pow(smoothstep(-0.10, 0.34, v), 0.8) * pow(1.0 - v, 0.62);
        let d = 1.0 - abs(x) / max(w, 1e-3);
        if (d <= 0.0) { return vec4f(0.0); }
        let edge = smoothstep(0.0, 0.42, d);
        let warm = smoothstep(0.10, 0.42, v);
        // (dark about the wick, brightest a little over it)
        let core = edge * warm * (1.0 - 0.45 * smoothstep(0.6, 1.0, v));
        let heat = mix(vec3f(1.0, 0.36, 0.06), vec3f(1.0, 0.74, 0.34), clamp(core * 1.2, 0.0, 1.0));
        let blue = vec3f(0.05, 0.13, 0.50) * edge * (1.0 - warm) * 0.7;
        return vec4f(heat * core * 7.0 + blue, clamp(core * 0.9 + edge * 0.08, 0.0, 1.0));
    }
    // a wood fire: tongues torn from below, narrower and faster as they rise
    let p = vec2f(i.uv.x * 0.5 * size.x, y * size.y) / 0.11;
    let rise = t * (2.6 + 0.4 * sin(seed));
    let bend = vn(vec2f(p.x * 0.45 + seed, p.y * 0.35 - rise * 0.45), 884u) * 0.75 + vn(vec2f(p.x * 1.1 - seed, p.y * 0.8 - rise * 0.9), 885u) * 0.35;
    let q = vec2f(p.x + bend * (0.15 + 0.9 * y), p.y);
    let n = 0.62 * vn(vec2f(q.x * 1.05 + seed, q.y * 0.42 - rise * 0.8), 886u)
        + 0.33 * vn(vec2f(q.x * 2.3, q.y * 0.95 - rise * 1.35 + seed), 887u)
        + 0.16 * vn(vec2f(q.x * 5.1, q.y * 2.0 - rise * 2.1), 888u);
    // how high it stands over each spot of its bed: two or three tongues that come and go
    let x = i.uv.x + bend * 0.10 * y;
    let tongue = 0.62 + 0.42 * vn(vec2f(x * 2.1 + seed, t * 0.7), 889u);
    let top = tongue * pow(max(1.0 - x * x, 0.0), 0.8);
    let d = clamp((top - y) * 1.5 + n * (0.30 + 0.85 * y) - 0.05, 0.0, 1.0) * smoothstep(1.0, 0.82, y) * smoothstep(1.0, 0.9, abs(i.uv.x));
    if (d <= 0.003) { return vec4f(0.0); }
    // folds of thicker and thinner fire within
    let fold = 0.62 + 0.55 * vn(vec2f(q.x * 1.7 + 9.0, q.y * 0.6 - rise * 1.05), 890u);
    let body = smoothstep(0.0, 0.34, d);
    let heat = clamp(d * fold * (1.25 - 0.55 * y), 0.0, 1.0);
    let foot = smoothstep(0.0, 0.10, y);
    let c = mix(vec3f(1.0, 0.20, 0.022), mix(vec3f(1.0, 0.42, 0.09), vec3f(1.0, 0.70, 0.30), smoothstep(0.35, 0.85, heat)), smoothstep(0.03, 0.40, heat));
    return vec4f(c * body * (0.5 + 5.5 * heat * heat + 1.2 * heat) * foot, clamp(body * (0.15 + 0.75 * heat), 0.0, 0.92) * foot);
}

// The direction of the hair strands at a point: along the texture's v axis turned by `angle` (hair cards run root
// to tip along v), from the screen derivatives of position and uv; without usable uvs, down the entity's up axis.
fn strand_dir(n: vec3f, dpx: vec3f, dpy: vec3f, dux: vec2f, duy: vec2f, up: vec3f, angle: f32) -> vec3f {
    let r1 = cross(dpy, n);
    let r2 = cross(n, dpx);
    let det = dot(dpx, r1);
    var t = -(up - n * dot(n, up));
    if (abs(det) > 1e-14) {
        let tv = (r1 * dux.y + r2 * duy.y) / det;
        let tv_p = tv - n * dot(n, tv);
        if (dot(tv_p, tv_p) > 1e-12 * dot(tv, tv) && dot(tv, tv) > 1e-20) {
            let v = normalize(tv_p);
            t = v * cos(angle) + cross(n, v) * sin(angle);
        }
    }
    if (dot(t, t) < 1e-8) {
        t = cross(n, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), abs(n.x) > 0.9));
    }
    return normalize(t);
}

// Beyond this a generated person's skin is its picture alone (m).
const SKIN_FAR: f32 = 14.0;
// Beyond this its relief is smaller than a pixel.
const PORES_FAR: f32 = 5.0;

// How high the skin stands on the back of a hand, of what is in the picture: knuckles all of it, tendons, the low part, only as
// far as the hand is old or thin (all of it on everybody, a young hand was strung with cords).
fn hand_bones(h: vec4f, old: f32) -> vec4f { return h * mix(vec4f(0.30 + 0.45 * old), vec4f(1.0), smoothstep(vec4f(0.36), vec4f(0.72), h)); }

// Skin near the camera (generated people, charstudio): what a photograph on a mesh lacks. The colour follows what lies
// under it (blood in the cheeks, nose, ears and knuckles, thin dark lids, a shaved beard's shadow, blotches and age
// spots), oil and roughness follow the zones of the face, and pores, furrows and the lips' lines give it relief with a
// different grain in each place. The maps (tools/human/skin_maps.py) are the same for everybody and lie over the skin's
// uvs; `who` (melanin, age, weathering, redness) and `more` (beard, oil, a number of its own) are the person's
// (charstudio/human/mod.rs skin_traits). Leaves two normals: s.n, which the light under the skin sees, softened, and
// s.tangent, the surface's own, for the shine. s.coat.w becomes how curved the part is (1/m), from the maps: the screen's
// derivatives give one number a triangle.
fn skin_close(s: ptr<function, Surface>, flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, ng: vec3f, who: vec4f, more: vec3f, dist: f32) {
    let z = pbr_extra(flags, 0u, uv, dux, duy);
    if (z.x < 0.0) { return; }
    var y = pbr_extra(flags, 1u, uv, dux, duy);
    let near = 1.0 - smoothstep(SKIN_FAR * 0.6, SKIN_FAR, dist);
    // (the hands lie in the picture at a bit over half the face's size. They have no beard and no lids: in those channels
    // stand how high the skin is over knuckles and tendons, the creases of the fingers, and the nails of a light body)
    let hand = step(0.36, uv.x) * step(uv.x, 0.78) * step(0.79, uv.y);
    let relief = y.xyz * hand;
    y = vec4f(y.xyz * (1.0 - hand), y.w);
    let mel = who.x;
    let fair = 1.0 - mel;
    let lips = z.y;
    // --- colour: light crosses the skin twice, so what lies in it multiplies (Beer-Lambert)
    let own = vec2f(more.z, fract(more.z * 7.31)) * 5.0;
    let big = pbr_extra(flags, 2u, uv * 5.3 + own, dux * 5.3, duy * 5.3);
    let mid = pbr_extra(flags, 2u, uv.yx * 19.0 + own, dux.yx * 19.0, duy.yx * 19.0);
    let blotch = (big.w - 0.5) * 1.2 + (mid.w - 0.5) * 0.8;
    let worn = clamp(who.z * 0.7 + who.y * 0.5, 0.0, 1.0);
    // (what haemoglobin takes out: green and blue; and melanin: blue most)
    // (old skin is thinner but has fewer vessels: its cheeks are no longer rosy all over)
    // (and pale: patches as red as a young cheek's all over an old face were a rash)
    // (never an even patch, which is rouge: it breaks up into spots and clouds)
    let flush = clamp(0.52 + 0.8 * (mid.w - 0.5) + 0.9 * (big.w - 0.5), 0.2, 0.85);
    // (nor strongest in the middle of the cheek: two round patches are a doll's)
    let rosy = z.z * (1.0 - 0.42 * z.z);
    let blood = (rosy * flush * (0.20 + 0.21 * who.w) * (1.0 - 0.40 * who.y) + blotch * (0.17 + 0.06 * worn) * (1.0 - 0.5 * who.y) * (0.6 + z.z * (1.0 - 0.5 * who.y))) * mix(1.0, 0.45, mel) * (0.35 + 0.65 * (*s).ao);
    let brown = (mid.w - 0.5) * 0.16 * (0.6 + worn) + y.y * (0.08 + 0.14 * who.y + 0.10 * mel);
    // (knuckles and fingertips are redder than the back of the hand)
    var dye = (blood + hand * smoothstep(0.25, 0.9, z.z) * 0.16 * mix(1.0, 0.45, mel)) * vec3f(0.05, 0.62, 0.52) + brown * vec3f(0.45, 0.85, 1.15);
    // age spots and moles, few on the young
    let spots = pbr_extra(flags, 3u, uv * 6.1 + own.yx, dux * 6.1, duy * 6.1).w;
    dye += spots * (0.48 * who.y * worn) * fair * (1.0 - lips) * vec3f(0.75, 0.95, 1.1);
    dye += relief.y * 0.75 * vec3f(0.55, 0.90, 1.0);
    var a = (*s).albedo * exp(-dye * near);
    // (where there is little blood, over the bone of the brow, the chin and the bridge of the nose, skin is paler and
    // rather yellow; the photographs' own even orange goes with it)
    let calm = clamp(1.0 - z.z * (2.2 - 1.4 * who.y), 0.0, 1.0) * (1.0 - lips) * near;
    a = mix(a, vec3f(dot(a, vec3f(0.3, 0.6, 0.1))) * vec3f(1.17, 0.95, 0.72), calm * mix(0.28, 0.16, mel));
    // lips: more blood through thinner skin; on dark skin browner towards the edge
    let lum = dot(a, vec3f(0.3, 0.6, 0.1));
    // (towards one colour for everybody, blood under this skin: some of the photographs wear lipstick, and drawn towards
    // grey instead they were mauve)
    a = mix(a, mix(a * 0.80, lum * mix(vec3f(1.72, 0.76, 0.60) * 0.80, vec3f(1.52, 0.82, 0.62) * 0.74, mel), 0.70) * (1.0 + 0.5 * (mid.w - 0.5)), lips * near * 0.85);
    // the shadow of a shaved beard: dark hair seen through the skin looks blue-grey
    let stub = more.x * y.x * (0.75 + 0.5 * mid.w) * near;
    a = mix(a, vec3f(dot(a, vec3f(0.3, 0.6, 0.1))) * vec3f(0.62, 0.66, 0.72), stub * mix(0.42, 0.25, mel));

    // the photographs' lids and hollows are orange (their own soft shade, taken for colour): skin there is thin and
    // rather violet, and what light reaches a fold is no redder than the light beside it
    let fold = (1.0 - y.z) * min(max(y.y * 0.90, (1.0 - (*s).ao) * 0.65), 0.85) * (1.0 - lips) * near;
    // (between the lids the photographs hold the eye itself, a grey smear: the lids' wet edge and the red corner
    // get the flesh's own colour instead)
    // (the lower one looks up at the sun: as light as the skin it was a white line under every eye)
    let rim = smoothstep(0.80, 1.0, y.z) * near;
    a = mix(a, vec3f(1.16, 0.80, 0.72) * mix(0.27, 0.10, pow(mel, 0.7)), y.z * 0.62 * near);
    a = mix(a, vec3f(dot(a, vec3f(0.3, 0.6, 0.1))) * mix(vec3f(1.22, 0.94, 0.84), vec3f(1.28, 0.93, 0.74), mel), fold);

    // (and that shade in the photographs is there twice, for the light here casts its own: it was a brown ring round old eyes)
    a *= 1.0 + 0.45 * fold;
    // (what lies between two lips or deep in a nostril is shut in, whatever the sun does: the lower lip's rim looks up at it, and
    // beyond the lips' red it was a white line at each corner of the mouth, like a tooth in a slit)
    a *= 1.0 - 0.72 * smoothstep(0.55, 0.20, (*s).ao) * (1.0 - y.z);

    // a nail: horn over a pink bed, paler than the skin
    let nail = relief.z * near;
    a = mix(a, mix(a * 1.06, vec3f(0.56, 0.34, 0.27), 0.38 * (1.0 - 0.5 * mel)), nail);

    // --- shine: oil in the middle of the face, dry cheeks and hands, moist lips
    let oil = clamp(z.x * (0.35 + 0.9 * more.y), 0.0, 1.0);
    // (never evenly spread, or a brow in the sun shines like wax)
    let film = clamp(0.5 + 1.1 * (mid.w - 0.5) + 0.9 * (big.w - 0.5), 0.0, 1.0);
    // (one shine from brow to chin is rubber: the cheeks' sides and the jaw are dull, brow and nose carry a film)
    var rough = (*s).rough + 0.12 - 0.32 * oil * film + 0.18 * (mid.w - 0.5) + 0.05 * who.y;
    rough = mix(rough, 0.31 + 0.16 * (mid.w - 0.5), lips * 0.9);
    rough = mix(rough, 0.24, rim);
    rough = mix(rough, 0.36, nail);
    var cavity = 1.0;
    var bent = (*s).n;
    if (dist < PORES_FAR) {
        // the directions u and v grow in, scaled alike (a skewed map keeps its proportions)
        let r1 = cross(dpy, ng);
        let r2 = cross(ng, dpx);
        let T = r1 * dux.x + r2 * duy.x;
        let B = r1 * dux.y + r2 * duy.y;
        let k = inverseSqrt(max(max(dot(T, T), dot(B, B)), 1e-24)) * sign(dot(dpx, r1));
        let q = uv * mix(1.0, 1.85, hand);
        let g = mix(1.0, 1.85, hand);
        // pores under a millimetre apart, and the unevenness of a few millimetres they sit in
        // (at 46 to the picture they were gone at arm's length, where one sees them on anybody)
        let p1 = pbr_extra(flags, 2u, q * 34.0, dux * g * 34.0, duy * g * 34.0);
        let p2 = pbr_extra(flags, 2u, q.yx * 15.0 + own, dux.yx * g * 15.0, duy.yx * g * 15.0);
        // furrows; on the lips drawn out across them
        let f = mix(vec2f(38.0, 38.0) * g, vec2f(16.0, 92.0), step(0.5, lips));
        let l1 = pbr_extra(flags, 3u, uv * f, dux * f, duy * f);
        let fade = 1.0 - smoothstep(PORES_FAR * 0.6, PORES_FAR, dist);
        let skin = 1.0 - lips;
        let old = who.y;
        if (hand > 0.5) {
            // the glove of the mesh gets its bones: the slope of that height (3 mm at most), by the way u and v run
            let e = 1.5 / 1024.0;
            let h = hand_bones(vec4f(pbr_extra(flags, 1u, uv + vec2f(e, 0.0), dux, duy).x, pbr_extra(flags, 1u, uv - vec2f(e, 0.0), dux, duy).x,
                pbr_extra(flags, 1u, uv + vec2f(0.0, e), dux, duy).x, pbr_extra(flags, 1u, uv - vec2f(0.0, e), dux, duy).x), old);
            let up = (h.xz - h.yw) * (0.5 / e);
            // (the furrows between them lie in their shade, the bones stretch the skin pale)
            let dip = dot(h, vec4f(0.25)) - hand_bones(relief.xxxx, old).x;
            a *= exp(-clamp(dip * 5.5, -0.18, 0.50) * fade * vec3f(0.75, 1.0, 1.05));
            let across = dot(dpx, r1);
            let slope = (T * up.x + B * up.y) / select(across, 1e-12, abs(across) < 1e-12) * 0.0030 * (0.8 + 0.5 * old);
            // (never steeper than a knuckle is)
            bent = normalize(bent - slope * (min(1.0, 0.7 / max(length(slope), 1e-6)) * fade));
        }
        // (arms, neck and legs: finer and flatter than a face's skin, and dry)
        let limb = 1.0 - clamp(max(z.x * 12.0 - 0.4, max(hand, z.z * 3.0)), 0.0, 1.0);
        let w1 = (0.42 + 1.45 * y.w) * (1.0 - 0.7 * limb) * skin * (0.8 + 0.4 * more.y);
        let w2 = (0.20 + 0.30 * y.w + 0.12 * worn) * (1.0 - 0.75 * limb) * skin;
        let wl = mix(0.16 + 0.30 * old + 0.55 * hand + 0.35 * y.y, 1.1, lips);
        let d = (p1.xy - 0.5) * 2.0 * w1 + (p2.yx - 0.5) * 2.0 * w2 + (l1.xy - 0.5) * 2.0 * wl;
        let tilt = (T * d.x + B * d.y) * (k * fade);
        (*s).tangent = normalize(bent + tilt * 1.6);
        // (light spreads under the skin before it leaves: the diffuse light sees less of the relief)
        (*s).n = normalize(bent + tilt * 0.45);
        // pores and furrows are dark holes: no shine from their floors, a little more of the skin's own colour
        let hole = clamp(p1.z * w1 * 0.9 + l1.z * wl * 0.7, 0.0, 1.0) * fade;
        cavity *= 1.0 - 0.75 * hole;
        a *= exp(-hole * vec3f(0.36, 0.62, 0.72));
        rough += (0.05 * (p2.w - 0.5) + 0.07 * limb) * fade;
    }
    // where skin meets skin, between the lips and in the nostrils, the sun does not reach either, and the shadow map is too
    // coarse to know: a bright line ran along the lower lip into the corners of the mouth
    let shut = (1.0 - smoothstep(0.24, 0.55, (*s).ao)) * near * (1.0 - y.z);
    // (dark flesh, not a stroke of ink: deepest in the corners, and nowhere quite the same)
    a *= mix(vec3f(1.0), mix(vec3f(0.46, 0.25, 0.22), vec3f(0.30, 0.15, 0.13), clamp(0.5 + 1.6 * (mid.w - 0.5), 0.0, 1.0)), shut);
    // (the edges a millimetre wide that look up from the lower lid, under brow and lashes, and from the lower lip, under
    // the upper one)
    let ledge = smoothstep(0.30, 0.70, ng.y) * near * max(smoothstep(0.5, 0.9, y.z), smoothstep(0.10, 0.50, lips) * (1.0 - smoothstep(0.70, 0.95, (*s).ao)));
    a *= mix(vec3f(1.0), vec3f(0.38, 0.27, 0.25), ledge);
    cavity *= (1.0 - 0.85 * shut) * (1.0 - 0.7 * ledge);
    // tears stand along the edge of the lower lid: a thin wet line, seen by its shine alone
    let tears = smoothstep(0.75, 0.98, y.z) * smoothstep(0.15, 0.55, ng.y) * near;
    rough = mix(rough, 0.14, tears);
    cavity = mix(cavity, 1.0, 0.8 * tears);
    (*s).albedo = clamp(a, vec3f(0.0), vec3f(1.0));
    (*s).rough = clamp(rough, 0.12, 0.85);
    (*s).f0 = 0.028 * cavity * mix((0.62 + 0.45 * film) * (0.8 + 0.70 * oil), 1.45, lips);
    // how curved the part is: a head's 8/m, a nose's or an ear's 60
    (*s).coat.w = mix((*s).coat.w, 52.0 * z.w, near);
    // light goes further in fair skin; melanin stops it near the surface
    (*s).sss = vec4f((*s).sss.rgb * mix(vec3f(1.0), vec3f(0.55, 0.6, 0.7), mel), (*s).sss.w);
}

// A generated person's eye (charstudio/human/wear.rs eyeballs): one surface, over whose front the clear cornea
// stands. The iris is a flat disc 2.4 mm behind the cornea's top, seen where the bent ray meets it, so it lies deep and
// swells as the eye turns; the light the cornea gathers falls on the side away from the sun; the shine is the
// cornea's and the tear film's (s.tangent), sharp enough to mirror the sun and the sky. Works in iris radii.
const EYE_IRIS_R: f32 = 0.118;  // pack.rs IRIS_R
const EYE_CORNEA: f32 = 1.42;   // wear.rs CORNEA
fn eye_close(s: ptr<function, Surface>, flags: u32, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, ng: vec3f, v: vec3f, dist: f32) {
    // (pack.rs EYE_CENTRES)
    let c0 = vec2f(0.7105, 0.2965);
    let c1 = vec2f(0.2905, 0.7100);
    let c = select(c1, c0, distance(uv, c0) < distance(uv, c1));
    let p = (uv - c) / EYE_IRIS_R;
    let r = length(p);
    (*s).f0 = 0.025;
    (*s).rough = 0.10;
    // (the white is no whiter than skin: pinkish grey, yellower on the old)
    (*s).albedo *= mix(vec3f(0.80, 0.76, 0.73), vec3f(0.76, 0.68, 0.58), (*s).sss.x);
    // (and nowhere even: redder towards the corners and under the lids, with fine veins that run in from there and fade
    // before the iris)
    let far = smoothstep(1.15, 2.7, r);
    let px = max(length(dux), length(duy)) / EYE_IRIS_R;
    let wander = vn(p * 1.7, 971u);
    let vein = vn(p / max(r, 0.5) * 6.5 + wander * 0.9, 972u);
    let thread = (1.0 - smoothstep(0.0, 0.07 + px, abs(vein))) * smoothstep(-0.15, 0.25, wander) / (1.0 + 12.0 * px);
    (*s).albedo *= mix(vec3f(1.0), vec3f(0.97, 0.80, 0.76), 0.75 * far + 0.25 * clamp(wander, 0.0, 1.0)) * mix(vec3f(1.0), vec3f(0.92, 0.50, 0.46), 0.75 * thread * far);
    (*s).tangent = ng;
    let r1 = cross(dpy, ng);
    let r2 = cross(ng, dpx);
    let det = dot(dpx, r1);
    if (abs(det) < 1e-16 || r > 3.0) { return; }
    let gu = (r1 * dux.x + r2 * duy.x) / det;
    let gv = (r1 * dux.y + r2 * duy.y) / det;
    let gr = gu * p.x + gv * p.y;
    if (dot(gr, gr) < 1e-12) { return; }
    // the ball's normal leans from the way the eye looks by as much as the point lies off the middle
    let out = normalize(gr);
    // (the iris radius against the ball's: 5.85 mm to about 15)
    let si = min(r * 0.39, 0.99);
    let co = sqrt(1.0 - si * si);
    let axis = normalize(ng * co - out * si);
    let lat = normalize(ng * si + out * co);
    let cs = min(r / EYE_CORNEA, 0.98);
    let nc = axis * sqrt(1.0 - cs * cs) + lat * cs;
    // the cornea runs into the white over the limbus
    let rim = smoothstep(0.90, 1.16, r);
    (*s).tangent = normalize(mix(nc, ng, rim));
    let behind = 1.0 - smoothstep(0.92, 1.10, r);
    if (behind > 0.0 && dist < 8.0) {
        let top = sqrt(max(EYE_CORNEA * EYE_CORNEA - r * r, 0.0)) - sqrt(EYE_CORNEA * EYE_CORNEA - 1.0);
        var t = refract(-v, nc, 1.0 / 1.336);
        let down = max(-dot(t, axis), 0.25);
        let off = (t + axis * dot(-t, axis)) * ((max(top, 0.0) + 0.12) / down);
        // back into the picture: u and v run along gu and gv, laid flat on the iris
        let fu = normalize(gu - axis * dot(gu, axis));
        let fv = normalize(gv - axis * dot(gv, axis));
        var q = p + vec2f(dot(off, fu), dot(off, fv));
        let ql = length(q);
        // (past the iris' root the ray ends in the dark under the limbus)
        let root = smoothstep(0.96, 1.16, ql);
        q *= min(1.0, 1.0 / max(ql, 1e-4));
        // (until the picture is there, a plain brown iris: a white ball with no iris looks at one like a statue)
        let plain = mix(vec3f(0.004), vec3f(0.11, 0.065, 0.035), smoothstep(0.34, 0.40, ql));
        let col = pbr_base(flags, c + q * EYE_IRIS_R, dux, duy, plain) * (1.0 - 0.8 * root);
        // the iris is a shallow bowl, and the cornea throws the light on its far side
        let n_iris = normalize(axis - lat * 0.45 * r);
        (*s).albedo = mix((*s).albedo, col * 0.72, behind);
        (*s).n = normalize(mix(ng, n_iris, behind));
        (*s).coat.w = 0.0;
    }
    // (sss carries the eye's age this far; lit() reads nothing of it)
    (*s).rough = mix(0.045, 0.13, rim);
    // (the lids' and the lashes' shade: a soft dark band under the upper lid, and towards the corners)
    // (only a tint: the shade itself is in ao, and lit() lays it on)
    (*s).albedo *= mix(vec3f(0.72, 0.64, 0.61), vec3f(1.0), smoothstep(0.10, 0.75, (*s).ao));
}

// Anchor the marks in the skin atlas so they follow both skinning and facial expressions.
// Fade unresolved frequencies continuously toward their mean as a pixel covers more skin.
fn skin_detail(s: ptr<function, Surface>, uv: vec2f, fw: f32, bits: u32) {
    let controls = vec4f(vec4u(bits, bits >> 6u, bits >> 12u, bits >> 18u) & vec4u(63u)) / 63.0;
    let mottle = vn(uv * 13.0, 817u) * (1.0 - smoothstep(0.25, 1.0, fw * 13.0));
    let grain = vn(uv * 78.0, 819u) * (1.0 - smoothstep(0.25, 1.0, fw * 78.0));
    let speck = vn(uv * 330.0, 823u) * (1.0 - smoothstep(0.25, 1.0, fw * 330.0));
    let grime = controls.x * smoothstep(-0.5, 0.9, mottle + grain * 0.55 + speck * 0.35);
    (*s).albedo = mix((*s).albedo, vec3f(0.094, 0.058, 0.031), grime);
    (*s).rough = mix((*s).rough, 0.9, grime);

    let bruise = controls.w * smoothstep(0.26, 0.86, -mottle + 0.18 * grain);
    let graze = bruise * smoothstep(0.12, 0.72, grain + 0.4 * speck);
    (*s).albedo *= mix(vec3f(1.0), vec3f(0.54, 0.25, 0.48), bruise);
    (*s).albedo = mix((*s).albedo, vec3f(0.31, 0.048, 0.032), graze);

    let sweat = controls.y * clamp(0.58 + grain * 0.28 + smoothstep(0.32, 0.68, speck), 0.0, 1.0);
    (*s).albedo *= 1.0 - 0.16 * sweat;
    (*s).rough = mix((*s).rough, min((*s).rough, 0.09), sweat);
    (*s).f0 = mix((*s).f0, 0.042, sweat);

    let stain = controls.z * smoothstep(0.36, 0.61, grain - 0.28 * mottle + 0.42 * speck);
    (*s).albedo = mix((*s).albedo, vec3f(0.24, 0.008, 0.005) * (0.84 - grain * 0.4), stain);
    (*s).rough = mix((*s).rough, 0.18, stain);
    (*s).sss.w *= 1.0 - max(grime, stain);
}

// Dirt over an entity (Ent shade.y, 0..1): patches from noise in the entity's own frame (metres), gathering low
// down; dull brown, rough, and over the clear coat and the sheen, which it hides.
fn dirt_layer(s: ptr<function, Surface>, e: Ent, rel: vec3f, fwm: f32) {
    let ax = e.model[0].xyz;
    let ay = e.model[1].xyz;
    let az = e.model[2].xyz;
    let q = rel - e.model[3].xyz;
    let p = vec3f(dot(q, normalize(ax)), dot(q, normalize(ay)), dot(q, normalize(az)));
    // (how high up the model the point is, in its own units: primitives span -0.5..0.5)
    let ly = dot(q, ay) / max(dot(ay, ay), 1e-8);
    let fw = fwm * 4.0;
    let nz = fbm_aa(p.xz * 4.0 + vec2f(p.y * 2.3, -p.y * 1.7), 4u, 611u, 4.0, fw) * 0.5 + 0.5;
    let fine = vn(p.xy * 23.0 + p.z * 7.0, 613u) * 0.5 + 0.5;
    let low = clamp(0.5 - ly, 0.0, 1.5) * 0.35;
    let amount = e.shade.y;
    let mask = smoothstep(0.62, 0.8, nz * 0.75 + fine * 0.25 + low + amount * 0.85 - 0.55) * min(amount * 3.0, 1.0);
    let dirt = vec3f(0.24, 0.2, 0.16) * (0.75 + 0.4 * fine);
    (*s).albedo = mix((*s).albedo, dirt, mask);
    (*s).rough = mix((*s).rough, 0.92, mask);
    (*s).f0 = mix((*s).f0, 0.04, mask);
    (*s).coat.x *= 1.0 - mask;
    (*s).sheen *= 1.0 - mask;
}

@fragment
fn fs_shadow(i: VOut) {}

// Clear glass and see-through materials, drawn after the opaque scene (Renderer::render, the glass pass) over a copy
// of it, which binding 10 (fb_color) holds in this pass. What lies behind is seen bent by refraction (Snell's law at
// the glass, n = 1.5: thin panes shift it only where they curve or are not flat, solid glass more), dimmed and
// tinted by the glass it crosses (Beer-Lambert: the path through the pane grows at a slant), and lost to the
// reflection by Fresnel at both faces; the reflection (the sky, the sun's glint, lamps) comes from lit(). Both faces
// are drawn (a car's far windows are seen through its near ones; the nearest wins the depth test).
@fragment
fn fs_glass(i: VOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let e = ents[i.ent];
    let uv = i.uv;
    let dpx = dpdx(i.rel);
    let dpy = dpdy(i.rel);
    let dux = dpdx(uv);
    let duy = dpdy(uv);
    let mid = i.flags & 255u;
    let layer = (i.flags >> 20u) & 255u;
    var n = normalize(i.normal);
    if (!front) { n = -n; }
    let dist = length(i.rel);
    let rd = i.rel / max(dist, 1e-4);
    var s = surface_default();
    s.albedo = vec3f(0.0);
    s.n = n;
    s.rough = 0.02;
    s.f0 = 0.04;
    // per 5 mm of glass: what it lets through; the thickness; how far behind it the bent ray is followed (how
    // strongly it refracts: a pane's two faces undo each other's bending, a solid lump does not)
    var tint = vec3f(1.0);
    var thick = 0.005;
    var depth = 0.04;
    var alpha = 0.0;
    var add = vec3f(0.0);
    if (mid == 60u && (layer | 1u) == (CAR_SHADE | 1u)) { discard; }
    if (mid == M_FLAME) {
        let fl = flame_light(i);
        if (max(max(fl.r, fl.b), fl.a) < 0.01) { discard; }
        let back = textureSampleLevel(fb_color, lin_sampler, i.clip.xy / G.screen.xy, 0.0).rgb;
        return vec4f(back * (1.0 - fl.a) + fl.rgb, 1.0);
    }
    if (mid == 60u) {
        // car glass: laminated or toughened, 4-5 mm, greenish against the heat: some 77% of the light gets through
        tint = vec3f(0.71, 0.80, 0.755);
        thick = 0.0045;
        if (layer == 9u) {
            // a laminated windscreen after a knock: it holds, crazed white (src/vehicle/procedural/skin.rs CRAZED)
            let fw = max(length(vec2f(length(dux), length(duy))), 1e-5);
            let w = vnoise_d(uv * 9.0, 721u);
            let q = uv * 26.0 + w.yz * 0.12;
            let a = abs(vnoise_d(q, 722u).x);
            let b = abs(vnoise_d(q * 2.7 + 5.0, 723u).x);
            let line = max(1.0 - smoothstep(0.02, 0.05 + fw * 30.0, a), (1.0 - smoothstep(0.02, 0.06 + fw * 60.0, b)) * 0.7);
            alpha = clamp(0.16 + line * 0.6, 0.0, 0.9);
            s.albedo = vec3f(0.55, 0.6, 0.58);
            s.rough = 0.2;
        }
    } else if (mid == M_GLASS && layer == 255u) {
        // the kit's clear glass: its colour is what a pane lets through (the fountain's water: a deeper tint)
        tint = clamp(i.color, vec3f(0.05), vec3f(1.0));
        thick = 0.008;
    } else if (mid == 63u && pbr_blend(i.flags)) {
        // a glTF material with alphaMode BLEND: a surface of its own colour over what lies behind, by its alpha
        let p = pbr_surface(i.flags, uv, dux, duy, dpx, dpy, n, i.color, e.color.rgb);
        alpha = clamp(p.alpha, 0.0, 1.0);
        s.albedo = clamp(p.albedo, vec3f(0.0), vec3f(1.0));
        s.n = select(p.n, -p.n, dot(p.n, rd) > 0.0);
        s.rough = p.rough;
        s.f0 = p.f0;
        s.ao = p.ao * i.ao;
        add = p.emit;
        // Plain blended materials can specify a short optical path (scene.rs, cornea).
        depth = select(0.25, p.ext.x, p.shade == 0u && p.ext.x > 0.0);
        thick = 0.0;
    } else {
        discard;
    }
    // rain on it: each drop a lens that shows what lies behind bent aside
    if (G.wet.x > 0.02 && (mid == 60u || mid == M_GLASS)) {
        let b = rain_beads(e, i.rel, s.n, max(length(vec2f(length(dpx), length(dpy))), 1e-4));
        s.n = b.n;
        s.rough = mix(s.rough + b.rough, 0.03, b.cover);
        depth = mix(depth, 0.3, b.cover);
    }
    n = s.n;
    let nov = clamp(-dot(rd, n), 1e-3, 1.0);
    // Fresnel (Schlick) at the near face and again at the far one
    let F = s.f0 + (1.0 - s.f0) * pow(1.0 - nov, 5.0);
    // Snell: the ray inside the glass, and how long its path through the pane is
    var tr = refract(rd, n, 1.0 / 1.5);
    if (dot(tr, tr) < 1e-6) { tr = rd; }
    let cos_t = max(-dot(tr, n), 0.05);
    let through = pow(tint, vec3f(thick / cos_t / 0.005));
    // the scene behind, looked up where the bent ray lands (or straight behind, if that would leave the screen)
    let px = i.clip.xy / G.screen.xy;
    let pc = P.view_proj * vec4f(i.rel + (tr - rd) * depth, 1.0);
    var suv = pc.xy / max(pc.w, 1e-4) * vec2f(0.5, -0.5) + 0.5;
    if (pc.w <= 1e-4 || any(suv < vec2f(0.0)) || any(suv > vec2f(1.0))) { suv = px; }
    var behind = textureSampleLevel(fb_color, lin_sampler, suv, 0.0).rgb;
    if (mid == 60u) {
        g_street = G.world.w;
        // What is seen right through a car has crossed a second pane, which this pass drew under this one and lost
        // (last frame's distances tell: nothing inside a car is that far behind its glass).
        if (front && G.light.w > 0.5) {
            let far = textureLoad(fb_depth, vec2i(suv * vec2f(textureDimensions(fb_depth))), 0).x - dist;
            behind *= mix(vec3f(1.0), tint * 0.86, smoothstep(2.0, 3.0, far));
        }
    }
    // the reflection (lit of a black surface), and for a coloured one its own light, by its alpha
    var s0 = s;
    s0.albedo = vec3f(0.0);
    g_snow_hold = clamp(2.0 - e.color.a, 0.0, 1.0);
    var front_col = lit(s0, i.rel, i.clip.xy);
    // (snow on it: nothing is seen through that)
    let snowed = g_snowy;
    // (a pane mirrors with both its faces)
    if (mid == M_GLASS) { front_col *= 1.0 + (1.0 - F) * (1.0 - F); }
    if (alpha > 0.0) {
        front_col += (lit(s, i.rel, i.clip.xy) - front_col + add) * alpha;
    }
    // (a pane has two faces, and the far one mirrors as well, by what gets there and back)
    if (mid == 60u || mid == M_GLASS) { front_col *= 1.0 + (1.0 - F) * (1.0 - F) * (1.0 - alpha); }
    let keep = (1.0 - F) * (1.0 - F) * (1.0 - alpha) * (1.0 - snowed);
    let t = through * keep;
    // (what lies behind already carries the fog in front of the glass; the glass's own light is fogged here, and
    // only by the share of the air's light the glass hides)
    let air = apply_fog(vec3f(0.0), i.rel);
    let col = behind * t + apply_fog(front_col, i.rel) - air * dot(t, vec3f(1.0 / 3.0));
    return vec4f(max(col, vec3f(0.0)), 1.0);
}
