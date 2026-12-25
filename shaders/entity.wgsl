// Scene entities (primitives and imported glTF meshes), and the building kit's procedural materials
// (src/architect/kit.rs): brick, stone, plaster, timber, tiles, slate, thatch, glass with rooms behind it,
// asphalt with markings, cobbles, paving... Texture coordinates of kit meshes are metres.

struct PassU { view_proj: mat4x4f, params: vec4u };
// model[0].w: how far into its dissolve band the instance is (src/ent_draw.rs: 0 solid, towards 1 gone; an affine
// transform never uses the matrix's w row)
struct Ent { model: mat4x4f, color: vec4f, params: vec4f, shade: vec4f }; // params.x emissive; y, z, w: sea rock's splash height, sea-bird lime and place temperature (sea_rock); for sea rock color.a - 1 is how far the origin stands over the water; y below 0: cave rock, z its wetness (cave_rock)
// shade (engine.rs entity_shade, from the entity's data): x the shading model of its plain materials (0 standard,
// 1 skin, 2 hair, 3 cloth, 4 clear coat), y its dirt 0..1, z the model's strength (1 = as it comes),
// w four 6-bit skin controls from charstudio::pack_detail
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
const M_FACADE: u32 = 67u; // a tower's wall, windows and all (src/architect/kit_towers.rs)
const M_HIGHWAY: u32 = 66u; // paved highway (src/architect/highways/draw.rs)

fn is_decal(m: u32) -> bool {
    return m == M_ASPHALT || m == M_COBBLE || m == M_DIRT || m == M_PAVING || m == M_CURB || m == M_GRASS || m == M_CROP || m == M_MARK || m == M_HIGHWAY;
}

// Clear glass (src/vehicle/materials.rs car glass, and kit glass with no room behind it: bus shelters, lantern glass,
// a fountain's water): see-through, drawn in the glass pass (fs_glass) when it is on (G.wet.w). Building windows
// keep their rooms (glass_room) and are drawn here.
fn clear_glass(m: u32, layer: u32) -> bool {
    return m == 60u || (m == M_GLASS && layer == 255u);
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
    if (!clear_glass(m, (v.flags >> 20u) & 255u) && m != 63u) {
        o.clip = CLIP_NOWHERE;
    }
    return o;
}

fn vs_ent(v: VIn, ii: u32) -> VOut {
    let e = ents[ii];
    // model matrix translation is camera-relative (set on the CPU)
    var wp = (e.model * vec4f(v.pos, 1.0)).xyz;
    let m = v.flags & 255u;
    // Keep clip.w and the interpolated position intact in the camera pass. Moving the vertices
    // along their view rays changes perspective interpolation and makes road grain swim.
    var depth_scale = 1.0;
    // (bit 7 of a glowing part's layer: a light set in the ground, which must stay above the paving round it)
    let ground_light = m == 65u && ((v.flags >> 20u) & 128u) != 0u;
    if (is_decal(m) || ground_light) {
        if (P.params.y == 0u) {
            // Reverse-Z bias equivalent to 0.3 m + 0.6% of distance. Cap the near-road
            // bias at a common fraction: a crossing spans several narrower road triangles,
            // and otherwise its distant corners can leave its middle under the asphalt.
            let street = m == M_ASPHALT || m == M_PAVING || m == M_CURB || m == M_MARK || m == M_HIGHWAY;
            let d = max(length(wp), select(1.0, 6.0, street));
            depth_scale = 1.0 - (0.3 / d + 0.006) * select(1.0, 1.35, ground_light);
        } else {
            wp -= normalize(G.sun_dir.xyz) * 0.15;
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

// what a material gives back
struct Mt {
    alb: vec3f,
    h: f32,       // height for bump (metres-ish)
    rough: f32,
    f0: f32,
    ao: f32,
    emit: vec3f,
};

fn mt(alb: vec3f, h: f32, rough: f32) -> Mt {
    var m: Mt;
    m.alb = alb;
    m.h = h;
    m.rough = rough;
    m.f0 = 0.04;
    m.ao = 1.0;
    m.emit = vec3f(0.0);
    return m;
}

// ------------------------------------------------------------------ walls

// weathering of a wall: rising damp at the foot, rain streaks under ledges, a general dirty mottle
fn weather(c: vec3f, uv: vec2f, fw: f32, seed: u32) -> vec3f {
    let y = uv.y;
    let n = vn(uv * vec2f(1.3, 0.9), seed + 31u);
    let damp = (1.0 - smoothstep(0.1, 0.75 + 0.35 * n, y)) * step(-2.0, y);
    var o = mix(c, sat(c, 0.7) * vec3f(0.62, 0.6, 0.55), damp * 0.55);
    // streaks run down: stretched noise, stronger under openings
    let st = vn(vec2f(uv.x * 6.0, uv.y * 0.35), seed + 33u) * 0.5 + 0.5;
    let st2 = vn(vec2f(uv.x * 1.1, uv.y * 0.2), seed + 34u) * 0.5 + 0.5;
    o *= 1.0 - 0.16 * smoothstep(0.55, 0.95, st * st2 * 1.6) * (1.0 - smoothstep(0.5, 2.0, fw * 20.0));
    // large soft discolouration
    o *= 0.93 + 0.1 * vn(uv * 0.35, seed + 35u);
    return o;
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

fn brick(uv_in: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    var uv = uv_in;
    var bw = 0.225;
    var bh = 0.075;
    if ((layer & 3u) == 3u) {
        // soldier course over an opening: bricks on end
        bw = 0.075;
        bh = 0.225;
    }
    let row = floor(uv.y / bh);
    let off = select(0.0, bw * 0.5, (i32(row) & 1) == 1);
    let cu = (uv.x + off) / bw;
    let cell = vec2f(floor(cu), row);
    let f = vec2f(fract(cu) * bw, fract(uv.y / bh) * bh);
    let d = min(min(f.x, bw - f.x), min(f.y, bh - f.y));
    let m = joint(d, 0.006, fw);
    let r = h1(cell, 11u);
    let r2 = h1(cell, 12u);
    var b = base;
    if ((layer & 1u) == 1u && (layer & 3u) != 3u) {
        b = vec3f(lum(base)) * vec3f(0.95, 0.96, 1.0);
    }
    // each brick its own firing: lighter, darker, a few burnt headers
    b *= 0.78 + 0.42 * r;
    b = mix(b, b * vec3f(0.72, 0.6, 0.55), step(0.9, r2) * 0.8);
    b = mix(b, b * vec3f(1.08, 1.0, 0.85), step(r2, 0.12) * 0.6);
    let grain = fbm_aa(uv * 22.0, 3u, 13u, 22.0, fw);
    b *= 1.0 + 0.12 * grain;
    let mortar = vec3f(0.56, 0.54, 0.5) * (0.9 + 0.15 * vn(uv * 9.0, 14u));
    var o = mt(mix(mortar, b, m), m * 0.012 + grain * 0.0015, mix(0.95, 0.82, m));
    o.ao = mix(0.6, 1.0, m);
    return o;
}

// rows of dressed stone blocks with varying course height and length
fn ashlar(uv: vec2f, base: vec3f, fw: f32, smooth_: bool) -> Mt {
    if (smooth_) {
        let n = fbm_aa(uv * 6.0, 4u, 21u, 6.0, fw);
        var o = mt(base * (0.92 + 0.12 * n), n * 0.002, 0.75);
        return o;
    }
    // course: height from a hash of the course index
    let ch = 0.38;
    let row = floor(uv.y / ch);
    let rh = h1(vec2f(row, 3.0), 22u);
    let len = mix(0.55, 1.15, rh);
    let off = h1(vec2f(row, 7.0), 23u) * len;
    let cu = (uv.x + off) / len;
    let cell = vec2f(floor(cu), row);
    let f = vec2f(fract(cu) * len, fract(uv.y / ch) * ch);
    let d = min(min(f.x, len - f.x), min(f.y, ch - f.y));
    let m = joint(d, 0.008, fw);
    let r = h1(cell, 24u);
    var b = base * (0.84 + 0.3 * r);
    b = mix(b, b * vec3f(1.05, 1.0, 0.9), h1(cell, 25u) * 0.5);
    let n = fbm_aa(uv * 5.0 + cell * 3.1, 5u, 26u, 5.0, fw);
    b *= 1.0 + 0.16 * n;
    // weathered, slightly pillowed faces
    let pillow = smoothstep(0.0, 0.05, d) * 0.006;
    var o = mt(mix(base * 0.62, b, m), pillow + n * 0.004, mix(0.95, 0.8, m));
    o.ao = mix(0.55, 1.0, m);
    return o;
}

// random rubble: irregular stones in mortar (cellular pattern)
fn rubble(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let p = uv * vec2f(2.4, 3.6);
    let i = floor(p);
    let f = p - i;
    var d1 = 9.0;
    var d2 = 9.0;
    var id = vec2f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = vec2f(f32(x), f32(y));
            let o = vec2f(h1(i + c, 41u), h1(i + c, 42u)) * 0.8 + 0.1;
            let d = length((c + o - f) * vec2f(1.0, 0.8));
            if (d < d1) {
                d2 = d1;
                d1 = d;
                id = i + c;
            } else if (d < d2) {
                d2 = d;
            }
        }
    }
    let edge = (d2 - d1) * 0.3;
    let m = joint(edge, 0.03, fw * 3.0);
    let r = h1(id, 43u);
    var b = base * (0.7 + 0.5 * r);
    b = mix(b, b * vec3f(1.1, 0.98, 0.85), h1(id, 44u) * 0.6);
    let n = fbm_aa(uv * 7.0, 4u, 45u, 7.0, fw);
    b *= 1.0 + 0.18 * n;
    var o = mt(mix(vec3f(0.5, 0.48, 0.44) * 0.8, b, m), m * 0.03 * (1.0 - d1 * 0.5) + n * 0.004, 0.9);
    o.ao = mix(0.45, 1.0, m);
    return o;
}

fn plaster(uv: vec2f, base: vec3f, fw: f32, rough_wall: bool) -> Mt {
    let n1 = fbm_aa(uv * 0.8, 3u, 51u, 0.8, fw);
    let n2 = fbm_aa(uv * 9.0, 4u, 52u, 9.0, fw);
    var b = base * (0.95 + 0.07 * n1);
    // sun-faded and patched areas
    b = mix(b, b * vec3f(0.92, 0.9, 0.86), smoothstep(0.35, 0.8, vn(uv * 0.45, 53u)) * 0.5);
    var h = n2 * 0.0025;
    if (rough_wall) {
        h += fbm_aa(uv * 3.0, 3u, 54u, 3.0, fw) * 0.006;
        b *= 0.97 + 0.06 * n2;
    }
    // here and there the render has fallen away and shows stone under it
    let bare = smoothstep(0.62, 0.66, vn(uv * vec2f(0.7, 1.1) + 7.0, 55u) * 0.5 + 0.5 + 0.15 * n2) * select(0.0, 1.0, rough_wall);
    b = mix(b, vec3f(0.5, 0.46, 0.4) * (0.9 + 0.2 * n2), bare);
    return mt(b, h - bare * 0.004, 0.92);
}

fn siding(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let bh = 0.17;
    let f = fract(uv.y / bh);
    let row = floor(uv.y / bh);
    // each board thicker at its foot; a shadow line where it laps over the one below
    let lap = smoothstep(0.0, max(0.06, fw / bh), f);
    let h = (1.0 - f) * 0.012;
    let r = h1(vec2f(row, floor((uv.x + row * 1.7) / 3.6)), 61u);
    var b = base * (0.95 + 0.08 * r);
    let n = fbm_aa(uv * vec2f(4.0, 30.0), 3u, 62u, 30.0, fw);
    b *= 1.0 + 0.04 * n;
    var o = mt(b * mix(0.55, 1.0, lap), h, 0.55);
    o.ao = mix(0.55, 1.0, lap);
    return o;
}

fn timber_boards(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let bw = 0.2;
    let cu = uv.x / bw;
    let cell = floor(cu);
    let f = fract(cu) * bw;
    let d = min(f, bw - f);
    let m = joint(d, 0.008, fw);
    let r = h1(vec2f(cell, 1.0), 71u);
    var b = base * (0.8 + 0.35 * r);
    let grain = fbm_aa(vec2f(uv.x * 40.0 + cell * 13.0, uv.y * 2.0), 4u, 72u, 40.0, fw);
    b *= 1.0 + 0.18 * grain;
    // silvered weathering towards the foot
    b = mix(b, vec3f(lum(b)) * vec3f(0.9, 0.9, 0.92), 0.25);
    var o = mt(b * mix(0.3, 1.0, m), m * 0.01 + grain * 0.002, 0.85);
    o.ao = mix(0.4, 1.0, m);
    return o;
}

fn wood(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let g = fbm_aa(vec2f(uv.x * 3.0, uv.y * 45.0), 4u, 81u, 45.0, fw) + fbm_aa(vec2f(uv.x * 45.0, uv.y * 3.0), 3u, 82u, 45.0, fw) * 0.5;
    var b = base * (0.9 + 0.2 * g);
    return mt(b, g * 0.002, 0.8);
}

/// 0 by day, 1 when street lamps and rooms are lit. (The moon stands in for the sun at night, so this asks how dark
/// the night is and not how strong the sun's light is.)
fn after_dark() -> f32 {
    return smoothstep(0.02, 0.35, G.style.y);
}

fn paint(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    var b = base * (0.97 + 0.05 * fbm_aa(uv * 8.0, 3u, 91u, 8.0, fw));
    var h = 0.0;
    var ao = 1.0;
    if ((layer & 1u) == 1u) {
        // louvred shutter: slats
        let f = fract(uv.y / 0.07);
        h = f * 0.01;
        ao = mix(0.55, 1.0, smoothstep(0.0, 0.25, f));
    }
    var o = mt(b, h, 0.45);
    o.ao = ao;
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
    let x = uv.x;
    let y = uv.y;
    let cols = select(2.0, 4.0, w > 1.3);
    let pw = (w - 0.12 * (cols + 1.0)) / cols;
    let cx = (x - 0.12) / (pw + 0.12);
    let fx = fract(cx) * (pw + 0.12);
    let rowsy = array<f32, 4>(0.15, 0.85, 1.05, 1.95);
    var inpanel = 0.0;
    if (cx >= 0.0 && cx < cols && fx < pw) {
        if ((y > 0.15 && y < 0.85) || (y > 1.05 && y < hgt - 0.15)) {
            let dx = min(fx, pw - fx);
            let dy = min(min(abs(y - 0.15), abs(y - 0.85)), min(abs(y - 1.05), abs(y - (hgt - 0.15))));
            inpanel = smoothstep(0.0, 0.03, min(dx, dy));
        }
    }
    let g = fbm_aa(vec2f(uv.x * 4.0, uv.y * 40.0), 3u, 101u, 40.0, fw);
    var b = base * (0.95 + 0.1 * g);
    var o = mt(b, -inpanel * 0.012 + g * 0.001, 0.45);
    // a brass knob
    let kd = length(vec2f(x - (w - 0.11), y - 1.0));
    if (kd < 0.035) {
        o.alb = vec3f(0.6, 0.45, 0.2);
        o.rough = 0.3;
        o.f0 = 0.6;
        o.h = 0.02;
    }
    return o;
}

fn concrete(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let n = fbm_aa(uv * 2.0, 5u, 111u, 2.0, fw);
    var b = base * (0.92 + 0.12 * n);
    var h = fbm_aa(uv * 20.0, 3u, 112u, 20.0, fw) * 0.0015;
    var ao = 1.0;
    if ((layer & 1u) == 1u) {
        // block work 0.4 x 0.2
        let row = floor(uv.y / 0.2);
        let off = select(0.0, 0.2, (i32(row) & 1) == 1);
        let f = vec2f(fract((uv.x + off) / 0.4) * 0.4, fract(uv.y / 0.2) * 0.2);
        let d = min(min(f.x, 0.4 - f.x), min(f.y, 0.2 - f.y));
        let m = joint(d, 0.006, fw);
        b *= mix(0.75, 1.0, m) * (0.95 + 0.08 * h1(vec2f(floor((uv.x + off) / 0.4), row), 113u));
        ao = mix(0.6, 1.0, m);
        h += m * 0.006;
    } else {
        // formwork panel lines and tie holes
        let f = vec2f(fract(uv.x / 1.2) * 1.2, fract(uv.y / 0.6) * 0.6);
        let d = min(min(f.x, 1.2 - f.x), min(f.y, 0.6 - f.y));
        b *= mix(0.9, 1.0, joint(d, 0.004, fw));
    }
    var o = mt(b, h, 0.85);
    o.ao = ao;
    return o;
}

fn mud(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 1.5, 5u, 121u, 1.5, fw);
    let fine = fbm_aa(uv * 18.0, 3u, 122u, 18.0, fw);
    var b = base * (0.9 + 0.14 * n) * (1.0 + 0.06 * fine);
    // straw flecks
    let s = smoothstep(0.82, 0.9, vn(uv * vec2f(60.0, 9.0), 123u)) * (1.0 - smoothstep(0.003, 0.01, fw));
    b = mix(b, vec3f(0.7, 0.6, 0.38), s * 0.5);
    return mt(b, n * 0.01 + fine * 0.002, 0.95);
}

// ------------------------------------------------------------------ roofs

fn tiles(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    if ((layer & 8u) != 0u) {
        // ridge tiles: half round, along the ridge
        let n = fbm_aa(uv * 5.0, 3u, 131u, 5.0, fw);
        return mt(base * (0.85 + 0.15 * n) * mix(0.75, 1.0, smoothstep(0.0, 0.08, fract(uv.x / 0.42) * 0.42)), n * 0.003, 0.75);
    }
    let tw = 0.21;
    let course = 0.28;
    let row = floor(uv.y / course);
    let off = select(0.0, tw * 0.5, (i32(row) & 1) == 1);
    let cu = (uv.x + off) / tw;
    let cell = vec2f(floor(cu), row);
    let fu = fract(cu);
    let fv = fract(uv.y / course);
    // barrel profile across, each course overlapping the one below: thickest at its lower edge
    let barrel = sqrt(max(sin(fu * 3.14159), 0.0));
    let lap = smoothstep(0.0, max(0.08, fw / course * 1.5), fv);
    let r = h1(cell, 132u);
    var b = base * (0.75 + 0.45 * r);
    b = mix(b, b * vec3f(0.8, 0.72, 0.65), step(0.85, h1(cell, 133u)));
    let n = fbm_aa(uv * 9.0, 3u, 134u, 9.0, fw);
    b *= 1.0 + 0.1 * n;
    // lichen and moss in patches
    let li = smoothstep(0.62, 0.9, vn(uv * 2.3, 135u) * 0.5 + 0.5 + 0.25 * n) * smoothstep(0.3, 0.7, vn(uv * 0.3, 136u) * 0.5 + 0.5);
    // lichen relative to the tile's own tone, so dark glazed tiles do not turn green
    b = mix(b, b * vec3f(1.1, 1.12, 0.72) + vec3f(0.012, 0.012, 0.004), li * 0.35);
    let bar = mix(1.0, barrel, 1.0 - smoothstep(0.02, 0.06, fw));
    var o = mt(b * mix(0.45, 1.0, lap) * mix(0.7, 1.0, bar), bar * 0.025 + (1.0 - fv) * 0.02, 0.8);
    o.ao = mix(0.5, 1.0, lap) * mix(0.75, 1.0, bar);
    return o;
}

fn slate(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    if ((layer & 8u) != 0u) {
        let n = fbm_aa(uv * 5.0, 3u, 141u, 5.0, fw);
        return mt(base * 0.8 * (0.9 + 0.15 * n), 0.0, 0.6);
    }
    let shingle = (layer & 1u) == 1u;
    let sw = select(0.3, 0.33, shingle);
    let course = select(0.2, 0.143, shingle);
    let row = floor(uv.y / course);
    let off = select(0.0, sw * 0.5, (i32(row) & 1) == 1) + h1(vec2f(row, 0.0), 142u) * select(0.05, 0.0, shingle);
    let cu = (uv.x + off) / sw;
    let cell = vec2f(floor(cu), row);
    let f = vec2f(fract(cu) * sw, fract(uv.y / course) * course);
    let dx = min(f.x, sw - f.x);
    let side = joint(dx, select(0.003, 0.005, shingle), fw);
    let lap = smoothstep(0.0, max(0.012, fw * 1.5), f.y);
    let r = h1(cell, 143u);
    var b = base * (0.8 + 0.35 * r);
    if (!shingle) {
        b = mix(b, b * vec3f(0.88, 0.92, 1.1), h1(cell, 144u) * 0.6);
    }
    let n = fbm_aa(uv * select(12.0, 40.0, shingle), 3u, 145u, 40.0, fw);
    b *= 1.0 + select(0.08, 0.2, shingle) * n;
    let li = smoothstep(0.65, 0.9, vn(uv * 2.0, 146u) * 0.5 + 0.5) * smoothstep(0.3, 0.7, vn(uv * 0.25, 147u) * 0.5 + 0.5) * select(0.3, 0.1, shingle);
    b = mix(b, vec3f(0.42, 0.42, 0.3), li);
    var o = mt(b * mix(0.45, 1.0, lap) * mix(0.6, 1.0, side), (1.0 - f.y / course) * 0.008 + n * 0.0015, select(0.6, 0.9, shingle));
    o.ao = mix(0.45, 1.0, lap * side);
    return o;
}

fn thatch(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    // reed / straw laid in courses running down the slope: fine strands, soft lumpy courses, weathered grey
    // on top of the golden straw, moss in the hollows
    let warp = vn(uv * vec2f(0.6, 0.3), 154u) * 0.6;
    let strands = fbm_aa(vec2f(uv.x * 70.0 + warp * 8.0, uv.y * 4.0), 4u, 151u, 70.0, fw);
    let fine = fbm_aa(vec2f(uv.x * 160.0, uv.y * 9.0), 2u, 155u, 160.0, fw);
    let clump = fbm_aa(vec2f(uv.x * 2.5, uv.y * 1.6), 4u, 152u, 2.5, fw);
    let fv = fract(uv.y / 0.42 + warp * 0.3);
    let course = smoothstep(0.0, 0.35, fv) * 0.25 + 0.75;
    let golden = vec3f(0.55, 0.45, 0.28);
    let grey = vec3f(0.38, 0.35, 0.3);
    let age = smoothstep(-0.5, 0.6, clump + vn(uv * 0.25, 153u) * 0.8);
    var b = mix(golden, grey, age * 0.8) * mix(vec3f(1.0), base * 1.6, 0.25);
    b *= (0.8 + 0.3 * strands) * (0.92 + 0.12 * fine);
    b = mix(b, vec3f(0.24, 0.27, 0.16), smoothstep(0.35, 0.8, -clump) * 0.4);
    var o = mt(b * course, strands * 0.012 + fine * 0.004 + clump * 0.05 + fv * 0.015, 0.97);
    o.ao = (0.8 + 0.2 * course) * (0.8 + 0.2 * strands);
    return o;
}

fn metal(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    var h = 0.0;
    var ao = 1.0;
    let smooth_ = (layer & 2u) != 0u; // cladding panels and trim of tall buildings: no seams
    if ((layer & 1u) == 1u) {
        let s = sin(uv.x / 0.076 * 6.2832);
        h = s * 0.009 * (1.0 - smoothstep(0.02, 0.05, fw));
        ao = 0.8 + 0.2 * (s * 0.5 + 0.5);
    } else if (!smooth_) {
        let f = fract(uv.x / 0.5) * 0.5;
        let d = min(f, 0.5 - f);
        h = (1.0 - smoothstep(0.0, 0.02, d)) * 0.02;
    }
    let n = fbm_aa(uv * 3.0, 4u, 161u, 3.0, fw);
    var b = base * (0.9 + 0.12 * n);
    if (smooth_) {
        // sheets of 1.5 by 3 m, none quite like the next, with dark joints between them
        let c = uv / vec2f(1.5, 3.0);
        let e = (0.5 - abs(fract(c) - 0.5)) * vec2f(1.5, 3.0);
        let wide = max(fw, 0.012);
        let joint = (1.0 - smoothstep(0.0, wide * 1.5, min(e.x, e.y))) * min(0.03 / wide, 1.0);
        b *= (1.0 - 0.6 * joint) * (1.0 + 0.14 * (hashf(i32(floor(c.x)), i32(floor(c.y)), 163u) - 0.5) * (1.0 - smoothstep(0.5, 2.0, fw)));
    }
    // rust runs down corrugated iron; coated sheets and panels only gather a little grime
    let run = smoothstep(0.6, 0.9, vn(uv * vec2f(4.0, 0.7), 162u) * 0.5 + 0.5);
    if ((layer & 1u) == 1u) {
        b = mix(b, vec3f(0.35, 0.2, 0.12), run * 0.3);
    } else {
        b *= 1.0 - 0.1 * run;
    }
    var o = mt(b, h, select(0.45, 0.6, smooth_));
    o.f0 = select(0.35, 0.16, smooth_);
    o.ao = ao;
    return o;
}

fn roofing(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 1.0, 4u, 171u, 1.0, fw);
    let g = fbm_aa(uv * 40.0, 2u, 172u, 40.0, fw);
    var b = base * (0.85 + 0.15 * n) * (0.9 + 0.2 * g);
    // ponding stains
    b *= 1.0 - 0.15 * smoothstep(0.5, 0.8, vn(uv * 0.2, 173u) * 0.5 + 0.5);
    return mt(b, g * 0.002, 0.95);
}

fn green_roof(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 2.0, 5u, 181u, 2.0, fw);
    var b = mix(vec3f(0.2, 0.3, 0.1), vec3f(0.45, 0.42, 0.18), smoothstep(-0.4, 0.6, n));
    b = mix(b, vec3f(0.5, 0.25, 0.25), smoothstep(0.7, 0.9, vn(uv * 3.0, 182u)) * 0.5);
    return mt(b, n * 0.02, 0.95);
}

fn solar(uv: vec2f, fw: f32) -> Mt {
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
    var keep = clamp(0.96 - age * (0.28 + 0.22 * worn), 0.4, 1.0);
    if (fw < 0.08) {
        let scuff = smoothstep(0.38, 0.88, vn(uv * 14.0, 231u) + worn * 0.32);
        keep *= 1.0 - scuff * age * 0.63 * (1.0 - smoothstep(0.022, 0.08, fw));
    }
    if (fw < 0.017) {
        let chip = smoothstep(0.35, 0.73, vn(uv * 73.0, 230u) + worn * 0.24);
        keep *= 1.0 - chip * age * (1.0 - smoothstep(0.004, 0.017, fw));
    }
    return keep;
}

// Tracks and gutters also determine where a wet road collects water.
fn road_wear(y: f32, half: f32, lanes: f32, across: f32) -> vec3f {
    if (lanes < 1.0 || half < 0.8) { return vec3f(0.0); }
    let lw = half * 2.0 / lanes;
    let center = abs(fract((y + half) / lw) - 0.5) * lw;
    let fade = 1.0 - smoothstep(0.26, 1.2, across);
    let track = 1.0 - smoothstep(0.07, 0.49, abs(center - min(0.79, lw * 0.24)));
    let gutter = smoothstep(half - 0.68, half - 0.04, abs(y));
    return vec3f(track, gutter, 1.0 - smoothstep(0.08, 0.42, center)) * fade;
}

// Kit UVs are continuous metres along and across the road, even across mesh boundaries.
// The two components of px matter separately at grazing angles, especially for lane paint.
// The mix itself, without covers and paint. `use_wear`: 0 new .. 1 broken up, or below 0 for a town's street, which is a bit
// of everything. `age_out`: how old it is here.
fn road_mix(uv: vec2f, base: vec3f, px: vec2f, lanes: f32, half: f32, use_wear: f32, age_out: ptr<function, f32>) -> Mt {
    let x = uv.x;
    let y = uv.y;
    let fw = max(px.x, px.y);
    let wear = road_wear(y, half, lanes, px.y);
    let track = wear.x;
    let gutter = wear.y;
    let near = 1.0 - smoothstep(0.003, 0.015, fw);
    let mid_fade = 1.0 - smoothstep(0.045, 0.16, fw);

    // A varying age and occasional new overlays, sometimes on just one carriageway.
    let stretch = vec2f(floor(x / 53.0), 3.0);
    let town = use_wear < 0.0;
    let repaved = h1(stretch, 197u) > select(0.985 - 0.16 * use_wear, 0.74, town) && (half < 2.4 || y > 0.0 || h1(stretch, 205u) < 0.5);
    let drift = vn(uv * 0.038, 199u);
    var age = clamp(0.57 + 0.31 * vn(vec2f(x * 0.011, 0.3), 198u) + 0.16 * drift, 0.0, 1.0);
    if (!town) { age = clamp(0.04 + use_wear * 0.95 + 0.1 * vn(vec2f(x * 0.011, 0.3), 198u) + 0.09 * drift, 0.0, 1.0); }
    if (repaved) { age = 0.09 + 0.15 * h1(stretch, 200u); }
    var seam = 0.0;
    let repairs = 1.0 - smoothstep(0.5, 1.8, fw);
    if (repairs > 0.0 && !repaved) {
        // Leave a margin inside each cell, including the filtered edge of the saw cut.
        let q = uv / vec2f(9.0, 3.5) + vec2f(0.0, 0.5);
        let cell = floor(q);
        if (h1(cell, 193u) > select(1.0 - 0.24 * use_wear, 0.83, town)) {
            let f = fract(q) * vec2f(9.0, 3.5);
            let lo = vec2f(0.7 + 2.4 * h1(cell, 211u), 0.38 + 0.65 * h1(cell, 212u));
            let hi = min(lo + vec2f(1.3 + 3.9 * h1(cell, 213u), 0.85 + 1.6 * h1(cell, 214u)), vec2f(8.4, 3.12));
            let edge = min(f - lo, hi - f);
            let pd = min(edge.x, edge.y) + 0.014 * vn(uv * 6.8, 216u) * mid_fade;
            let aa = clamp(fw * 0.5, 0.003, 0.36);
            age = mix(age, age * 0.42 * h1(cell, 215u), repairs * smoothstep(-aa, aa, pd));
            seam = line_aa(pd, 0.043, fw) * mid_fade;
        }
    }

    // Fresh binder gives way to warmer exposed stone. Centre the high frequencies
    // around their filtered mean, so a camera pullback doesn't change the tone.
    let tint = clamp(base / 0.034, vec3f(0.65), vec3f(1.35));
    var b = mix(vec3f(0.031, 0.032, 0.034), vec3f(0.124, 0.118, 0.104), age) * tint;
    let stain = vn(uv * 0.32, 191u);
    b *= 1.0 + 0.09 * drift + 0.13 * stain;
    if (fw < 0.45) {
        b *= 1.0 + 0.18 * fbm_aa(uv * 1.15, 3u, 206u, 1.15, fw);
    }
    var rough = mix(0.74, 0.9, age) + 0.035 * stain;
    var h = -track * 0.003;
    if (fw < 0.09) {
        // Clumps of coarse mix are still visible after the individual stones disappear.
        let mix_noise = fbm_aa(uv * 8.4, 3u, 212u, 8.4, fw);
        b *= 1.0 + 0.19 * mix_noise;
        rough += 0.042 * mix_noise;
        h += 0.00053 * mix_noise;
    }
    if (near > 0.0) {
        let c = road_cells(rot2(uv) * 43.0, 192u);
        let sand = vn(uv * 225.0, 207u) * (1.0 - smoothstep(0.002, 0.007, fw));
        let edge = min(c.z, 0.37 + 0.32 * fract(c.y * 17.0) - c.x) + 0.12 * sand;
        let stone = smoothstep(0.0, 0.22, edge);
        let grain = stone * (c.y * 1.38 - 0.26) - 0.2;
        b *= 1.0 + near * ((0.47 + 0.6 * age) * grain + 0.37 * sand);
        h += near * (0.00062 * grain + 0.00035 * sand);
        rough -= grain * 0.11 * near;
    }

    // Tyres darken and polish the mix. Oil collects between them, dirt at the kerb.
    let streak = vn(uv * vec2f(0.24, 2.1), 208u) * (1.0 - smoothstep(0.14, 0.55, fw));
    let drip = wear.z * smoothstep(-0.24, 0.72, streak + stain * 0.35);
    let polish = track * (0.55 + 0.43 * age + 0.19 * streak);
    b *= 1.0 - 0.24 * polish - 0.17 * drip;
    rough -= 0.16 * polish + 0.1 * drip;
    let grime = gutter * (0.68 + 0.23 * stain + 0.09 * streak);
    b *= mix(vec3f(1.0), vec3f(0.72, 0.58, 0.43), grime);
    rough = mix(rough, 0.96, grime);
    if (gutter * near > 0.0) {
        let grit = smoothstep(0.54, 0.92, vn(uv * 76.0, 210u));
        b = mix(b, vec3f(0.13, 0.105, 0.074), grit * gutter * near * 0.62);
    }

    if (mid_fade > 0.0 && !repaved) {
        let warp = vec2f(vn(uv * 0.63, 217u), vn(uv * 1.37, 218u)) * 0.38;
        let sn = vn(uv * vec2f(0.22, 0.54) + warp, 219u);
        let snake = line_aa(sn * 1.6, 0.036, fw) * smoothstep(0.12, 0.6, drift) * smoothstep(0.26, 0.5, age);
        let tar = max(seam, snake * mid_fade);
        b = mix(b, vec3f(0.017, 0.016, 0.018), tar);
        rough = mix(rough, 0.41, tar);
        h += tar * 0.0012;

        // Irregular transverse fractures, and crazing in old wheel paths.
        let old = smoothstep(0.48, 0.83, age);
        if (old > 0.0) {
            let tc = x / 13.0 + 0.21 * vn(uv * vec2f(0.05, 0.25), 221u);
            let cd = (fract(tc + 0.5) - 0.5) * 13.0 + warp.y * 0.32;
            let cross_crack = line_aa(cd, 0.011, fw) * smoothstep(-0.4, 0.31, stain);
            let crazing = track * smoothstep(-0.12, 0.44, stain) * (1.0 - smoothstep(0.018, 0.055, fw));
            var gator = 0.0;
            if (crazing > 0.0) {
                let cell = road_cells(uv * 3.2 + warp, 224u);
                gator = line_aa(cell.z / 6.4, 0.008, fw) * crazing;
            }
            let crack = max(cross_crack, gator) * old * mid_fade;
            b *= 1.0 - 0.78 * crack;
            h -= crack * 0.002;
        }
    }

    *age_out = age;
    return mt(b, h, rough);
}

fn asphalt(uv: vec2f, base: vec3f, px: vec2f, layer: u32, yellow: bool) -> Mt {
    let x = uv.x;
    let y = uv.y;
    let fw = max(px.x, px.y);
    let lanes = f32(layer & 15u);
    let half = f32(layer >> 4u) * 0.125;
    var age = 0.0;
    let mx = road_mix(uv, base, px, lanes, half, -1.0, &age);
    var b = mx.alb;
    var h = mx.h;
    var rough = mx.rough;
    let near = 1.0 - smoothstep(0.003, 0.015, fw);

    // Flush iron covers. Keep the relief fine enough that a puddle can cover a lid.
    var f0 = 0.04;
    let lid_fade = 1.0 - smoothstep(0.14, 0.55, fw);
    if (lanes > 0.0 && half > 2.0 && lid_fade > 0.0) {
        let cell = vec2f(floor(x / 43.0), 9.0);
        if (h1(cell, 226u) > 0.45) {
            let lane = floor(h1(cell, 227u) * lanes);
            let center = vec2f(cell.x * 43.0 + 8.0 + 27.0 * h1(cell, 228u), -half + (lane + 0.5) * half * 2.0 / lanes);
            let r = length(uv - center);
            if (r < 0.68) {
                let lid = line_aa(r, 0.60, fw) * lid_fade;
                let rim = line_aa(r - 0.334, 0.065, fw) * lid_fade;
                let q = (uv - center) / 0.035;
                let grid = step(0.5, fract(q.x + q.y)) * step(0.5, fract(q.x - q.y)) * near;
                let iron = vec3f(0.052, 0.046, 0.04) * (1.0 + 0.52 * grid + 0.24 * vn(q, 229u) * near);
                b = mix(b, iron, lid);
                b = mix(b, vec3f(0.024), rim);
                rough = mix(rough, 0.54 - 0.12 * grid, lid);
                h += lid * grid * 0.001 - rim * 0.0015;
                f0 = mix(f0, 0.21, lid);
            }
        }
    }

    if (lanes >= 2.0 && half > 2.4) {
        let edge = line_aa(abs(y) - (half - 0.35), 0.12, px.y);
        let lw = half * 2.0 / lanes;
        // Only the closest divider can contribute. Average the dash cycle in the distance.
        let index = clamp(round((y + half) / lw), 1.0, lanes - 1.0);
        let offset = y + half - index * lw;
        let center = index == floor(lanes * 0.5);
        let dash = line_aa((fract((x - 1.5) / 12.0 + 0.5) - 0.5) * 12.0, 3.0, px.x);
        let cycle = mix(dash, 0.25, smoothstep(4.0, 12.0, px.x));
        var stripe = line_aa(offset, 0.12, px.y) * select(cycle, 1.0, center && lanes >= 4.0);
        var col = vec3f(0.78, 0.78, 0.74);
        if (yellow && center) {
            stripe = line_aa(offset - 0.1, 0.1, px.y) + line_aa(offset + 0.1, 0.1, px.y);
            if (stripe > edge) { col = vec3f(0.8, 0.58, 0.1); }
        }
        let mark = max(edge, stripe) * (1.0 - smoothstep(0.65, 2.4, px.y));
        if (mark > 0.0) {
            let coverage = mark * paint_coverage(uv, fw, age);
            b = mix(b, col, coverage);
            rough = mix(rough, 0.59, coverage);
            h += 0.00055 * coverage;
        }
    }
    var out = mt(b, h, clamp(rough, 0.3, 0.98));
    out.f0 = f0;
    return out;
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
    let track = road_wear(uv.y, half, lanes, px.y);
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
fn highway(uv: vec2f, info: vec3f, lines: f32, px: vec2f, layer: u32) -> Mt {
    let y = uv.y;
    let fw = max(px.x, px.y);
    let lanes = f32(layer & 15u);
    let lw = 2.7 + 0.15 * f32((layer >> 4u) & 7u);
    let rim = info.r * 16.0;
    let half = select(lanes * lw * 0.5, abs(y) + rim, lanes < 0.5);
    let wear = info.g;
    let bad = smoothstep(0.45, 1.0, wear);
    var age = wear;
    var m = mt(vec3f(0.0), 0.0, 0.8);
    if ((layer & 128u) != 0u) {
        m = road_slabs(uv, px, max(lw, 2.7), half, max(lanes, 1.0), wear);
    } else {
        m = road_mix(uv, vec3f(0.034), px, max(lanes, select(0.0, 2.0, lanes < 0.5)), half, wear, &age);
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
            let coverage = mark * paint_coverage(uv, fw, clamp(age * 1.1, 0.0, 1.0)) * (1.0 - bad * (0.45 + 0.4 * vn(uv * vec2f(0.4, 1.7), 291u)));
            m.alb = mix(m.alb, select(vec3f(0.78, 0.78, 0.74), vec3f(0.8, 0.55, 0.08), gold), coverage);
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
        let quiet = 1.0 - road_wear(y, half, max(lanes, 2.0), 0.0).x;
        let weed = smoothstep(0.5, 0.75, vn(uv * vec2f(1.1, 1.6), 299u) + 0.35 * vn(uv * 7.0, 300u) + 0.25 * bad - 0.12) * smoothstep(0.6, 1.0, wear) * quiet;
        m.alb = mix(m.alb, vec3f(0.075, 0.1, 0.035) * (0.8 + 0.4 * vn(uv * 21.0, 301u)), weed * see * 0.8);
        m.rough = mix(m.rough, 0.92, weed);
    }
    // the edge crumbles into the verge, more on old roads
    let ragged = rim + 0.14 * vn(uv * 1.3, 302u) + 0.08 * vn(uv * 5.7, 303u) * see;
    let lost = 1.0 - smoothstep(0.02, 0.12 + fw, ragged - 0.03 - 0.5 * bad - 0.12 * wear);
    let soil = mix(vec3f(0.17, 0.145, 0.11), vec3f(0.09, 0.11, 0.04), smoothstep(0.1, 0.6, vn(uv * 0.8, 304u) + 0.2));
    m.alb = mix(m.alb, soil * (0.85 + 0.3 * vn(uv * 9.0, 305u) * see), lost);
    m.rough = mix(m.rough, 0.95, lost);
    m.h -= 0.02 * lost * see;
    return m;
}

// fields: u along the rows, v across them (metres). layer = crop. info.r = nearness to the field edge
// (1 on the boundary, fading over the first grid cell), info.g = the field's own random number.
fn crop(uv_in: vec2f, fw: f32, layer: u32, info: vec3f) -> Mt {
    let seed = info.g;
    let uv = uv_in + vec2f(seed * 517.0, seed * 311.0);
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
        let hl = smoothstep(0.5, 0.95, info.r + (hn - 0.5) * 0.35);
        let head = mix(vec3f(0.065, 0.085, 0.03), vec3f(0.11, 0.085, 0.055), smoothstep(0.35, 0.75, hn));
        o.alb = mix(o.alb, head, hl);
        o.h *= 1.0 - hl;
    }
    return o;
}

fn crop_rows(uv: vec2f, fw: f32, layer: u32) -> Mt {
    let n = fbm_aa(uv * 0.08, 4u, 261u, 0.08, fw);
    let n2 = fbm_aa(uv * 0.9, 3u, 262u, 0.9, fw);
    let soil = vec3f(0.13, 0.095, 0.065) * (0.8 + 0.35 * n2);
    let detail = 1.0 - smoothstep(0.08, 0.3, fw);
    switch layer {
        case 0u, 7u: {
            // ripe cereal (0) or stubble with windrows (7): golden, rows faint, tramlines every 12 m
            let stalk = fbm_aa(vec2f(uv.x * 9.0, uv.y * 60.0), 3u, 263u, 60.0, fw);
            var b = vec3f(0.3, 0.2, 0.065) * (0.8 + 0.25 * n) * (0.9 + 0.2 * stalk);
            if (layer == 7u) {
                b = mix(b, vec3f(0.3, 0.25, 0.15), 0.5);
                let row = smoothstep(0.6, 0.95, abs(fract(uv.y / 6.0) * 2.0 - 1.0));
                b = mix(b, vec3f(0.24, 0.18, 0.08), row * 0.6);
            }
            let tram = 1.0 - smoothstep(0.12, 0.25, min(abs(fract(uv.y / 12.0) * 12.0 - 5.0), abs(fract(uv.y / 12.0) * 12.0 - 6.9)));
            b = mix(b, soil * 1.2, tram * 0.7);
            return mt(b, stalk * 0.03 * detail - tram * 0.05, 0.9);
        }
        case 1u: {
            // young cereal: green rows over soil
            let r = abs(fract(uv.y / 0.17) * 2.0 - 1.0);
            let cover = mix(0.55, 0.95, smoothstep(-0.4, 0.5, n));
            let leaf = smoothstep(1.0 - cover, 1.0 - cover + 0.3, 1.0 - r) * detail + cover * (1.0 - detail);
            let g = vec3f(0.06, 0.11, 0.025) * (0.8 + 0.4 * n2);
            return mt(mix(soil, g, leaf), leaf * 0.03, 0.85);
        }
        case 2u: {
            // vegetables: clumps in rows 0.75 m apart
            let ry = fract(uv.y / 0.75) - 0.5;
            let rx = fract(uv.x / 0.4) - 0.5;
            let clump = 1.0 - smoothstep(0.18, 0.32, length(vec2f(rx * 0.4 / 0.75, ry)) + 0.05 * n2);
            let g = mix(vec3f(0.04, 0.09, 0.03), vec3f(0.09, 0.13, 0.05), h1(vec2f(floor(uv.x / 0.4), floor(uv.y / 0.75)), 264u));
            let c = mix(0.3, clump, detail);
            var o = mt(mix(soil, g, c), c * 0.12, 0.85);
            o.ao = mix(0.7, 1.0, c);
            return o;
        }
        case 3u: {
            // ploughed: furrows
            let f = abs(fract(uv.y / 0.32) * 2.0 - 1.0);
            let clod = fbm_aa(uv * 6.0, 3u, 265u, 6.0, fw);
            var b = soil * (0.75 + 0.3 * f) * (0.9 + 0.2 * clod);
            var o = mt(b, (f * 0.07 + clod * 0.02) * detail, 0.95);
            o.ao = mix(0.75, 1.0, f);
            return o;
        }
        case 5u: {
            // paddy: still water with rows of rice
            let r = abs(fract(uv.y / 0.3) * 2.0 - 1.0);
            let plant = smoothstep(0.6, 0.9, r) * smoothstep(-0.2, 0.4, n + 0.2);
            var o = mt(mix(vec3f(0.03, 0.04, 0.035), vec3f(0.08, 0.14, 0.035), plant), plant * 0.04, mix(0.08, 0.8, plant));
            o.f0 = mix(0.06, 0.04, plant);
            return o;
        }
        case 6u: {
            // vineyard / orchard rows: dark green rows 2.2 m apart, grassy alleys
            let r = abs(fract(uv.y / 2.2) * 2.0 - 1.0);
            let row = smoothstep(0.55, 0.8, r + 0.1 * n2);
            let g = vec3f(0.035, 0.065, 0.02) * (0.8 + 0.3 * fbm_aa(uv * 3.0, 3u, 266u, 3.0, fw));
            let alley = mix(vec3f(0.09, 0.1, 0.045), soil, 0.4);
            var o = mt(mix(alley, g, row), row * 0.4 * detail, 0.9);
            o.ao = mix(0.75, 1.0, row);
            return o;
        }
        default: {
            // pasture
            let g = mix(vec3f(0.06, 0.1, 0.03), vec3f(0.11, 0.12, 0.045), smoothstep(-0.5, 0.6, n)) * (0.9 + 0.2 * n2);
            return mt(g, n2 * 0.01, 0.92);
        }
    }
}

fn hedge(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 6.0, 4u, 271u, 6.0, fw);
    let big = fbm_aa(uv * 0.8, 3u, 272u, 0.8, fw);
    let leaf = smoothstep(-0.3, 0.5, n);
    var b = base * (0.6 + 0.6 * leaf) * (0.9 + 0.2 * big);
    b = mix(b, b * vec3f(1.2, 1.1, 0.7), smoothstep(0.4, 0.8, big) * 0.4);
    var o = mt(b, n * 0.06 + big * 0.08, 0.85);
    o.ao = 0.55 + 0.45 * leaf;
    return o;
}

fn cobbles(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    // setts in rows across the street
    let sl = 0.12;
    let sw = 0.2;
    let row = floor(uv.x / sl);
    let off = h1(vec2f(row, 0.0), 201u) * sw;
    let cv = (uv.y + off) / sw;
    let cell = vec2f(row, floor(cv));
    let f = vec2f(fract(uv.x / sl) * sl, fract(cv) * sw);
    let d = min(min(f.x, sl - f.x), min(f.y, sw - f.y));
    let m = joint(d, 0.012, fw);
    let dome = smoothstep(0.0, 0.05, d);
    let r = h1(cell, 202u);
    var b = base * (0.7 + 0.5 * r);
    b = mix(b, b * vec3f(1.1, 0.98, 0.85), h1(cell, 203u) * 0.6);
    let n = fbm_aa(uv * 12.0, 3u, 204u, 12.0, fw);
    b *= 1.0 + 0.15 * n;
    let dirt = vec3f(0.24, 0.21, 0.17);
    var o = mt(mix(dirt, b, m), dome * 0.02 + n * 0.002, mix(0.95, 0.65, m));
    o.ao = mix(0.5, 1.0, m);
    return o;
}

fn dirt(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    let n = fbm_aa(uv * 0.7, 5u, 211u, 0.7, fw);
    let fine = fbm_aa(uv * 14.0, 3u, 212u, 14.0, fw);
    var b = base * (0.85 + 0.2 * n) * (0.95 + 0.12 * fine);
    var h = n * 0.02 + fine * 0.004;
    if ((layer & 1u) == 1u) {
        // gravel: small stones
        let s = smoothstep(0.35, 0.6, vn(uv * 35.0, 213u)) * (1.0 - smoothstep(0.004, 0.012, fw));
        b = mix(b, b * (0.7 + 0.6 * vn(uv * 35.0 + 3.0, 214u)), s);
        h += s * 0.006;
    }
    if ((layer & 2u) == 2u) {
        // the verge: dirt giving way to grass
        // (a bank below a town pavement is kept grass)
        let kept = (layer & 4u) == 4u;
        let g = max(smoothstep(-0.2, 0.5, n + fine * 0.3), select(0.0, 1.2, kept));
        b = mix(b, select(vec3f(0.16, 0.2, 0.08), vec3f(0.09, 0.15, 0.04) * (1.0 + 0.35 * n), kept) * (0.9 + 0.3 * fine), g * 0.7);
    } else {
        // ruts where wheels run
        let rut = 1.0 - smoothstep(0.2, 0.45, abs(abs(uv.y) - 0.8));
        b *= 1.0 - 0.12 * rut;
        h -= rut * 0.03;
        // grass on the crown of a lane
        let crown = (1.0 - smoothstep(0.2, 0.45, abs(uv.y))) * smoothstep(-0.1, 0.4, n);
        b = mix(b, vec3f(0.17, 0.2, 0.09), crown * 0.4 * select(0.0, 1.0, (layer & 1u) == 0u));
    }
    return mt(b, h, 0.95);
}

fn paving(uv: vec2f, base: vec3f, fw: f32, layer: u32) -> Mt {
    var sw = 0.9;
    var sh = 0.6;
    var off = 0.0;
    var row = 0.0;
    var cell = vec2f(0.0);
    var f = vec2f(0.0);
    let walk = (layer & 1u) == 1u;
    let bay = (layer & 2u) == 2u;
    if (bay) {
        // aprons and quays: concrete cast in six-metre bays
        sw = 6.0;
        sh = 6.0;
        cell = floor(uv / 6.0);
        f = fract(uv / 6.0) * 6.0;
    } else if (walk) {
        // sidewalk: square concrete slabs
        sw = 0.9;
        sh = 0.9;
        cell = floor(uv / vec2f(sw, sh));
        f = fract(uv / vec2f(sw, sh)) * vec2f(sw, sh);
    } else {
        // flagstones in courses of random length
        row = floor(uv.y / sh);
        let len = mix(0.5, 1.1, h1(vec2f(row, 1.0), 221u));
        off = h1(vec2f(row, 2.0), 222u) * len;
        sw = len;
        let cu = (uv.x + off) / sw;
        cell = vec2f(floor(cu), row);
        f = vec2f(fract(cu) * sw, fract(uv.y / sh) * sh);
    }
    let d = min(min(f.x, sw - f.x), min(f.y, sh - f.y));
    let m = joint(d, select(0.006, 0.014, bay), fw);
    let near = 1.0 - smoothstep(0.002, 0.009, fw);
    // each slab its own pour or quarry bed: tone, a little hue, and its own age
    let slab = 1.0 - smoothstep(sw * 0.2, sw * 0.78, fw);
    let r = mix(0.5, h1(cell, 223u), slab * select(1.0, 0.55, bay));
    let r2 = mix(0.5, h1(cell, 232u), slab);
    var b = base * (0.84 + 0.26 * r) * mix(vec3f(1.0), vec3f(1.04, 1.0, 0.94), r2);
    let n = fbm_aa(uv * 5.0, 4u, 224u, 5.0, fw);
    b *= 1.0 + 0.12 * n;
    // broad grime and stains that read from far away
    b *= 0.92 + 0.12 * fbm_aa(uv * 0.15, 3u, 233u, 0.15, fw);
    b *= 1.0 - 0.18 * smoothstep(0.55, 0.85, vn(uv * 0.5, 225u) * 0.5 + 0.5);
    // dirt gathers along the joints and slab edges
    let edge = 1.0 - smoothstep(0.0, 0.05, d);
    b *= 1.0 - 0.12 * edge * (1.0 - smoothstep(0.03, 0.14, fw));
    var h = m * 0.004 + n * 0.0015;
    var rough = mix(0.95, 0.82, m);
    if (near > 0.0) {
        // concrete: sand and small stones in the broom finish; flags: the grain of the stone
        let c = road_cells(uv * 120.0, 234u);
        let grain = (1.0 - smoothstep(0.25, 0.45, c.x)) * near;
        b *= 1.0 + (c.y - 0.5) * 0.25 * grain;
        h += grain * 0.0003;
        // chewing gum flattened into dark spots, mostly on busy walks
        if (walk) {
            let g = road_cells(uv * 6.0, 235u);
            let gum = (1.0 - smoothstep(0.04, 0.06, g.x)) * step(0.55, g.y) * near;
            b = mix(b, vec3f(0.11, 0.105, 0.1) * (0.8 + 0.6 * g.y), gum * 0.8);
            rough = mix(rough, 0.6, gum);
        }
    }
    // the odd cracked slab: a meandering crack corner to corner
    if (r2 > 0.86) {
        let q = f / vec2f(sw, sh) - 0.5;
        let cd = (q.x * 0.8 - q.y + 0.15 * vn(f * 6.0, 236u)) * min(sw, sh);
        let ck = line_aa(cd, 0.006, fw) * (1.0 - smoothstep(0.03, 0.12, fw));
        b *= 1.0 - 0.55 * ck;
        h -= ck * 0.003;
    }
    // moss and weeds in the joints, mostly away from the busiest line
    let weed = (1.0 - m) * smoothstep(0.2, 0.7, vn(uv * 0.7, 237u)) * 0.7;
    let joint_col = mix(b * 0.55, vec3f(0.07, 0.09, 0.035), weed);
    var o = mt(mix(joint_col, b, m), h, rough);
    o.ao = mix(0.6, 1.0, m);
    return o;
}

fn curb(uv: vec2f, base: vec3f, fw: f32) -> Mt {
    let n = fbm_aa(uv * 30.0, 2u, 231u, 30.0, fw);
    let f = fract(uv.x);
    let d = min(f, 1.0 - f);
    let m = joint(d, 0.004, fw);
    let k = floor(uv.x);
    // each kerb stone its own tone; road grime splashed up the lower part, tyre scuffs here and there
    var b = base * (0.86 + 0.22 * h1(vec2f(k, 0.0), 238u)) * (0.9 + 0.2 * n);
    b *= 0.9 + 0.15 * fbm_aa(uv * 0.4, 3u, 239u, 0.4, fw);
    let splash = (1.0 - smoothstep(0.01, 0.14, uv.y)) * (0.33 + 0.15 * n);
    b *= 1.0 - splash;
    let scuff = smoothstep(0.6, 0.9, vn(vec2f(uv.x * 0.7, 0.5), 240u)) * smoothstep(0.4, 0.8, vn(uv * vec2f(4.0, 30.0), 241u));
    b = mix(b, vec3f(0.05, 0.05, 0.05), scuff * 0.45 * (1.0 - smoothstep(0.012, 0.045, fw)));
    if (fw < 0.009) {
        let c = road_cells(uv * 90.0, 242u);
        b *= 1.0 + (c.y - 0.5) * 0.3 * (1.0 - smoothstep(0.25, 0.45, c.x)) * (1.0 - smoothstep(0.002, 0.009, fw));
    }
    return mt(b * mix(0.6, 1.0, m), n * 0.001 + m * 0.002, 0.78 + splash * 0.3);
}

// How low a spot of a town surface lies, 0 a crest .. 1 the deepest hollow (puddle_cover fills them in that order):
// broad dips a few metres across that no road is laid without, then each surface's own: the gutters along the kerbs
// and the wheel ruts of a road, the joints between setts and slabs, the ruts of a dirt track. `h`: the material's
// relief (Mt.h), `layer` its packed dimensions.
fn town_lowness(mid: u32, uv: vec2f, h: f32, layer: u32, across: f32) -> f32 {
    let dip = (vn(uv * 0.31, 261u) * 0.65 + vn(uv * 0.93, 262u) * 0.35) * 0.5 + 0.5;
    switch mid {
        case 43u: {
            let wear = road_wear(uv.y, f32(layer >> 4u) * 0.125, f32(layer & 15u), across);
            return dip * 0.8 + wear.y * 0.3 + wear.x * 0.09 - h * 20.0;
        }
        case 66u: {
            let lanes = f32(layer & 15u);
            let wear = road_wear(uv.y, lanes * (2.7 + 0.15 * f32((layer >> 4u) & 7u)) * 0.5, lanes, across);
            return dip * 0.8 + wear.x * 0.09 - h * 20.0;
        }
        case 44u: { return dip * 0.72 + (1.0 - clamp(h / 0.02, 0.0, 1.0)) * 0.3; }
        case 46u: { return dip * 0.8 + (1.0 - clamp(h / 0.004, 0.0, 1.0)) * 0.22; }
        case 45u: { return dip * 0.6 + clamp(0.5 - h * 15.0, 0.0, 1.0) * 0.45; }
        default: { return dip * 0.7; }
    }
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
    let T = normalize(Tin - n * dot(Tin, n));
    var Bu = normalize(cross(T, n));
    if (Bu.y < 0.0) {
        Bu = -Bu;
    }
    let Tu = normalize(cross(Bu, n));
    let rd = normalize(i.rel);
    var d = vec3f(dot(rd, Tu), dot(rd, Bu), -dot(rd, n));
    let shop = i.color.b < 0.01;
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
    let rid = hash2(i32(id), i32(hu), 251u);
    let r0 = f32(rid & 255u) / 255.0;
    let r1 = f32((rid >> 8u) & 255u) / 255.0;
    let r2 = f32((rid >> 16u) & 255u) / 255.0;
    // walls: a soft colour per room; floor: boards; ceiling: white
    var c = mix(vec3f(0.75, 0.7, 0.62), vec3f(0.6, 0.66, 0.7), r1) * (0.85 + 0.15 * r2);
    var lightk = 1.0;
    if (t == abs(ty) && d.y < 0.0) {
        c = vec3f(0.35, 0.24, 0.15) * (0.8 + 0.2 * fract(p.x * 5.0 + floor(p.z * 1.5) * 0.37));
        lightk = 0.8;
    } else if (t == abs(ty)) {
        c = vec3f(0.85, 0.84, 0.8);
        lightk = 0.9;
    } else if (t == tz) {
        // furniture against the back wall
        if (p.y < 0.85 && abs(p.x - (r0 - 0.5) * rw * 0.5) < 0.8) {
            c = vec3f(0.18, 0.13, 0.1);
        }
        if (shop && fract(p.y / 0.45) < 0.12) {
            c = vec3f(0.3, 0.3, 0.32);
        }
    }
    // daylight from the window, falling off into the room; after dark some rooms have the lamps on
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let amb = sky_ambient(n) * 0.35 * (1.0 - smoothstep(0.0, rdp, p.z) * 0.7);
    var inner = c * amb * lightk;
    let night = max(1.0 - smoothstep(0.0, 0.25, day), after_dark());
    let lit_room = select(step(0.55, r0), 1.0, shop);
    let lamp = vec3f(1.0, 0.72, 0.42) * select(1.4, 2.5, shop) * lit_room * select(night, 0.15 + night, shop);
    inner += c * lamp * (0.6 + 0.4 * smoothstep(rh, 0.0, p.y));
    // curtains or a blind on some windows
    var cover = 0.0;
    let ccol = mix(vec3f(0.78, 0.74, 0.66), vec3f(0.55, 0.3, 0.25), step(0.8, r1));
    if (r2 > 0.45 && !shop) {
        let cw = 0.12 + 0.12 * r1;
        cover = max(step(fx, cw), step(1.0 - cw, fx));
        cover = max(cover, step(1.0 - (r0 * 0.35), fy) * step(0.7, r2));
    }
    inner = mix(inner, ccol * (amb * 1.3 + lamp * 0.6), cover);
    let dirt = fbm_aa(vec2f(fx * ww, fy * wh) * 3.0, 3u, 252u, 3.0, fw) * 0.5 + 0.5;
    inner *= 1.0 - 0.15 * dirt;
    return inner * i.color * (1.0 - F);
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

// The room behind a window: `o` where the ray enters (metres: across, over the floor), `d` its way (across, up, in).
fn tower_room(cell: vec2f, o: vec2f, d_in: vec3f, w: f32, h: f32, homes: bool, amb: vec3f, fw: f32, night: f32) -> vec3f {
    let d = vec3f(d_in.xy, max(d_in.z, 0.02));
    let deep = select(9.0, 5.5, homes);
    let r = hash2(i32(cell.x), i32(cell.y), 271u);
    let r0 = f32(r & 255u) / 255.0;
    let r1 = f32((r >> 8u) & 255u) / 255.0;
    let r2 = f32((r >> 16u) & 255u) / 255.0;
    // offices: whole stretches of a floor share their lights; homes: each its own
    let zone = select(vec2f(floor(cell.x / 6.0), cell.y), cell, homes);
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
            let g = part_every(p.x, 0.9, 1.5, 3.0, fw * 3.0) * part_every(p.z, 0.8, 2.0, 2.6, fw * 3.0);
            glow = select(g * 5.0, 0.0, homes);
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
    let drop = select(0.0, h * (0.12 + 0.7 * r0), r2 > select(0.62, 0.8, homes));
    var cover = part_in(o.y, h - drop, h, max(fw, 0.01));
    if (homes && r1 > 0.45) {
        cover = max(cover, 1.0 - part_in(o.x, w * (0.1 + 0.16 * r0), w * (0.92 - 0.14 * r2), max(fw, 0.01)));
    }
    let cloth = select(vec3f(0.72, 0.71, 0.68), mix(vec3f(0.8, 0.77, 0.7), vec3f(0.42, 0.4, 0.44), step(0.7, r0)), homes) * (0.93 + 0.07 * part_every(select(o.y, o.x, homes), 0.0, 0.03, 0.06, fw));
    return mix(o_c, cloth * (amb * 1.1 + lamp * 0.35), cover);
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
    let rd = i.rel / max(dist, 1e-4);
    let T = normalize(T_in - n * dot(T_in, n));
    let B = normalize(B_in - n * dot(B_in, n) - T * dot(B_in, T));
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
    switch under {
        case 0u: { pcol = vec3f(0.02, 0.028, 0.034); prough = 0.12; pf0 = 0.07; }
        case 1u: { pcol = vec3f(0.018, 0.018, 0.02); prough = 0.25; pf0 = 0.05; }
        case 2u: { pcol = vec3f(0.2, 0.21, 0.22); prough = 0.4; pf0 = 0.08; }
        case 3u: { pcol = vec3f(0.62, 0.62, 0.6); prough = 0.35; pf0 = 0.05; }
        case 4u: { pcol = vec3f(0.13, 0.085, 0.05); prough = 0.38; pf0 = 0.14; }
        case 5u: { pcol = vec3f(0.06, 0.12, 0.19); prough = 0.25; pf0 = 0.06; }
        case 6u: { pcol = vec3f(0.07, 0.14, 0.11); prough = 0.25; pf0 = 0.06; }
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
    let bar_w = select(0.05, 0.022, pat == 6u);
    if (subs > 1.0 || pat == 1u || pat == 7u) { bars = part_every(g.x + bar_w * 0.5, 0.0, bar_w, pane_w, f.x); }
    if (pat == 3u || pat == 11u || pat == 8u) { bars = max(bars, part_every(g.y - 0.62 * fh, 0.0, 0.05, fh, f.y)); }
    if (homes || pat == 5u) { bars = max(bars, part_every(g.y - 1.05, 0.0, 0.04, fh, f.y)); }
    if (pat == 7u) { bars = max(bars, part_every(g.x, 0.0, 0.04, 1.5, f.x)); }

    // ---- the glass
    var tr = vec3f(0.62, 0.66, 0.65);
    var gf0 = 0.07;
    var galb = vec3f(0.004);
    switch kind {
        case 1u: { tr = vec3f(0.24, 0.38, 0.5); gf0 = 0.17; galb = vec3f(0.004, 0.012, 0.024); }
        case 2u: { tr = vec3f(0.27, 0.42, 0.36); gf0 = 0.12; galb = vec3f(0.004, 0.018, 0.013); }
        case 3u: { tr = vec3f(0.36, 0.24, 0.14); gf0 = 0.12; galb = vec3f(0.026, 0.014, 0.006); }
        case 4u: { tr = vec3f(0.2, 0.22, 0.24); gf0 = 0.4; galb = vec3f(0.012); }
        case 5u: { tr = vec3f(0.09, 0.095, 0.1); gf0 = 0.07; galb = vec3f(0.002); }
        case 6u: { tr = vec3f(0.3, 0.2, 0.07); gf0 = 0.26; galb = vec3f(0.14, 0.085, 0.022); }
        case 7u: { tr = vec3f(0.78, 0.82, 0.81); gf0 = 0.05; }
        default: {}
    }
    let F = gf0 + (1.0 - gf0) * pow(1.0 - vd.z, 5.0);
    let day = clamp(G.sun_dir.w * max(G.sun_dir.y + 0.1, 0.0) * 3.0, 0.0, 1.0);
    let night = max(1.0 - smoothstep(0.0, 0.25, day), after_dark());
    let amb = sky_ambient(n) * 0.35;
    // far away the rooms are their average: dim by day, some lit by night
    let lit_mean = select(vec3f(0.92, 0.86, 0.74) * 0.46, vec3f(1.0, 0.74, 0.46) * 0.42, homes);
    var inner = vec3f(0.5) * amb * 0.42 + lit_mean * mix(select(0.05, 0.0, homes), 0.42, night);
    let rfade = 1.0 - smoothstep(0.3, 0.8, max(f.x / room_w, f.y / fh));
    if (rfade > 0.0 && i.ao >= 0.5) {
        let rc = vec2f(floor(g.x / room_w), floor_n);
        let r = tower_room(rc, vec2f(g.x - rc.x * room_w, fy), vd, room_w, fh, homes, amb, fm, night);
        inner = mix(inner, r, rfade);
    }
    var glass = 1.0 - max(panel, bars * (1.0 - panel));
    if (pat == 9u) { glass = 0.0; }
    if (i.ao < 0.5) { inner = vec3f(0.0); gf0 = 0.0; galb = vec3f(0.004); tr = vec3f(0.0); }
    // each pane sits a hair out of true, so what it mirrors breaks at its edges; old ones bulge a little too
    var nn = n;
    let still = each * (1.0 - smoothstep(500.0, 1500.0, dist) * 0.5);
    let tilt = select(0.007, 0.0035, pat == 6u);
    let bulge = (vec2f(fract(g.x / pane_w), fract(g.y / fh)) - 0.5) * 0.006;
    nn = normalize(n + (T * ((h1_ - 0.5) * tilt + bulge.x) + B * ((h2_ - 0.5) * tilt + bulge.y)) * still * glass * open);

    // ---- the solid parts: stone or metal in its joints, streaked by the rain
    var solid = wall;
    let grain = fbm_aa(q * 1.3, 3u, 275u, 1.3, fm) * 0.5;
    let streak = vn(vec2f(q.x * 2.2, q.y * 0.07), 276u);
    let rough_stone = smoothstep(0.5, 0.75, stone);
    solid *= 1.0 + (grain * 0.12 + streak * 0.07) * rough_stone + (h1(vec2f(floor(q.x / cw + 0.5), floor(q.y / fh)), 277u) - 0.5) * 0.06 * each;
    let jt = part_every(q.y, 0.0, 0.015, select(fh, 0.6, rough_stone > 0.5), f.y);
    let ju = select(part_every(q.x - ax * 0.5, 0.0, 0.015, cw, f.x), part_every(q.x + 0.45 * floor(q.y / 0.6 + 0.01), 0.0, 0.015, 0.9, f.x), rough_stone > 0.5 && pat != 11u && pat != 2u);
    solid *= 1.0 - 0.4 * max(jt, ju) * select(1.0, 0.7, rough_stone > 0.5);

    // ---- put together: solid front | reveal | panel, bars or glass at the back
    let back_glass = glass * seen;
    let bars_c = select(wall * 0.55, vec3f(0.05, 0.05, 0.055), pat == 3u || pat == 11u || pat == 2u || pat == 8u || homes);
    var back = mix(mix(bars_c, pcol, clamp(panel, 0.0, 1.0)), galb, glass);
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
    o.n = nn;
    o.emit = inner * tr * (1.0 - F) * gl;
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
            // plain weave: threads over and under each other
            let p = select(select(0.00075, 0.0014, kind == 10u), 0.0011, kind == 6u);
            let c = q / p;
            let o = fract((floor(c.x) + floor(c.y)) * 0.5) * 2.0;
            let f = fract(c) * 2.0 - 1.0;
            let warp = sqrt(max(1.0 - f.x * f.x, 0.0)) * (0.55 + 0.45 * cos(f.y * 1.5707963));
            let weft = sqrt(max(1.0 - f.y * f.y, 0.0)) * (0.55 + 0.45 * cos(f.x * 1.5707963));
            return select(max(warp * 0.7, weft), max(warp, weft * 0.7), o > 0.5);
        }
    }
}

fn cloth_close(s: ptr<function, Surface>, uv: vec2f, dux: vec2f, duy: vec2f, dpx: vec3f, dpy: vec3f, ext: vec4f, tint: vec3f) {
    let bits = u32(ext.x + 0.5);
    let kind = bits & 15u;
    let pat = bits >> 4u;
    let q = vec2f(uv.x * ext.y, -uv.y * ext.z);
    let gx = vec2f(dux.x * ext.y, -dux.y * ext.z);
    let gy = vec2f(duy.x * ext.y, -duy.y * ext.z);
    let fw = max(max(length(gx), length(gy)), 1e-6);
    if (pat != 0u) {
        let c = u32(ext.w + 0.5);
        let two = vec3f(vec3u(c >> 16u, c >> 8u, c) & vec3u(255u)) / 255.0;
        // (what the garment's picture did to its first colour, it does to the second)
        let m = max(max(tint.r, tint.g), max(tint.b, 0.004));
        let shade = dot((*s).albedo, vec3f(1.0)) / max(dot(tint, vec3f(1.0)), 0.004);
        (*s).albedo = mix((*s).albedo, two * two * min(shade, 1.6), cloth_pattern(pat, q, fw));
    }
    // beyond a few metres a pixel covers many threads: their roughness is in the material already
    if (fw > 0.0028) { return; }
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
    var g = vec2f(0.0);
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
    var pitch = 0.0009;
    var deep = 0.30;
    switch kind {
        case 2u: { pitch = 0.0010; deep = 0.26; }
        case 3u: { pitch = 0.0013; deep = 0.42; }
        case 4u: { pitch = 0.0011; deep = 0.26; }
        case 5u: { pitch = 0.0042; deep = 0.75; }
        case 6u: { pitch = 0.0013; deep = 0.30; }
        case 7u: { pitch = 0.0020; deep = 0.22; }
        case 8u: { pitch = 0.0006; deep = 0.06; }
        case 9u: { pitch = 0.0026; deep = 0.70; }
        case 10u: { pitch = 0.0015; deep = 0.45; }
        case 11u: { pitch = 0.0016; deep = 0.12; }
        default: {}
    }
    let near = 1.0 - smoothstep(0.2, 0.52, fw / pitch);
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

fn shade(i: VOut) -> vec4f {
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
    }
    switch mid {
        case 33u: { m = brick(uv, base, fw, layer); wall = (layer & 3u) != 3u; }
        case 34u: { m = ashlar(uv, base, fw, (layer & 2u) == 2u); wall = (layer & 2u) == 0u; }
        case 53u: { m = rubble(uv, base, fw); wall = true; }
        case 32u: { m = plaster(uv, base, fw, false); wall = true; }
        case 35u: { m = siding(uv, base, fw); wall = true; }
        case 54u: { m = timber_boards(uv, base, fw); wall = true; }
        case 36u: { m = wood(uv, base, fw); }
        case 47u: { m = paint(uv, base, fw, layer); }
        case 52u: { m = door(uv, base, fw, layer); }
        case 42u: { m = concrete(uv, base, fw, layer); wall = true; }
        case 48u: { m = mud(uv, base, fw); wall = true; }
        case 37u: { m = tiles(uv, base, fw, layer); }
        case 38u: { m = slate(uv, base, fw, layer); }
        case 39u: { m = thatch(uv, base, fw); }
        case 40u: { m = metal(uv, base, fw, layer); }
        case 49u: { m = roofing(uv, base, fw); }
        case 50u: { m = green_roof(uv, base, fw); }
        case 51u: { m = solar(uv, fw); }
        case 43u: { m = asphalt(uv, base, px, layer, i.tint > 0.5); }
        case 66u: { m = highway(uv, base, i.tint, px, layer); }
        case 44u: { m = cobbles(uv, base, fw); }
        case 45u: { m = dirt(uv, base, fw, layer); }
        case 46u: { m = paving(uv, base, fw, layer); }
        case 55u: { m = curb(uv, base, fw); }
        case 56u: { m = green_roof(uv, base * 0.7, fw); }
        case 57u: { m = crop(uv, fw, layer, base); }
        case 58u: { m = hedge(uv, base, fw); }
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
            m = mt(base * 0.35, 0.0, max(r, 0.08));
            m.f0 = 0.55;
        }
        case M_MARK: {
            let age = 0.57 + 0.26 * vn(uv * 0.065, 199u);
            let coverage = paint_coverage(uv, fw, age);
            m = mt(mix(vec3f(0.065), base, coverage), coverage * 0.00055, mix(0.84, 0.59, coverage));
        }
        case 62u: {
            // lamp lenses and bulbs glow while their light is on: params.w is a bit mask of the light
            // functions lit (src/vehicle/lights.rs), the layer byte the lamp's function
            m = mt(base, 0.0, 0.1);
            m.f0 = 0.05;
            let lit = f32((u32(max(e.params.w, 0.0)) >> min(layer, 31u)) & 1u);
            m.emit = base * lit * 6.0;
        }
        case 65u: {
            // lit signs, screens and lamps (src/architect/kit.rs M_GLOW): layer 0..63 brightness, +64 after dark only
            m = mt(base * 0.6, 0.0, 0.35);
            m.f0 = 0.04;
            let on = select(1.0, after_dark(), (layer & 64u) != 0u);
            m.emit = base * on * f32(layer & 63u) * 0.15;
        }
        default: {}
    }
    let indoors = (i.flags >> 31u) != 0u; // kit.rs INDOORS
    g_indoors = select(0.0, 1.0, indoors);
    if (wall && !indoors) {
        m.alb = weather(m.alb, uv, fw, mid);
    }
    // how well it holds a film of water when wet (lighting.wgsl g_film, ray-traced reflections): turf, crops, hedges
    // and thatch hardly (the water beads on the blades, soaks into the straw), porous walling and timber a little
    switch mid {
        case 39u, 50u, 56u, 57u, 58u: { g_film = 0.1; }
        case 32u, 33u, 34u, 35u, 36u, 48u, 53u, 54u: { g_film = 0.35; }
        case 45u: { g_film = 0.7; }
        default: {}
    }
    let dhx = dpdx(m.h);
    let dhy = dpdy(m.h);
    // Puddles in the low spots of level roads, cobbles, paving and dirt while the puddles are full (G.wet.y)
    var pw = 0.0;
    let dist = length(i.rel);
    if (G.wet.y > 0.01 && dist < 300.0 && (mid == M_ASPHALT || mid == M_COBBLE || mid == M_DIRT || mid == M_PAVING || mid == M_CURB || mid == M_HIGHWAY)) {
        let flat = smoothstep(0.990, 0.999, dot(n, local_up(i.rel)));
        pw = puddle_cover(town_lowness(mid, uv, m.h, layer, px.y), flat) * (1.0 - smoothstep(150.0, 300.0, dist));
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
        let p = pbr_surface(i.flags, uv, dux, duy, dpx, dpy, n, i.color, e.color.rgb);
        s.n = n;
        s.albedo = i.color;
        s.rough = 0.6;
        s.ao = i.ao;
        if (p.valid) {
            if ((p.shade & 15u) == SHADE_HAIR && G.shade.y > 0.5 && p.cut != 0.0) {
                // hair cards: cut out by a dither of their alpha that changes every frame, which TAA averages into
                // soft strands (a material that was see-through: by its alpha alone)
                // (each ribbon of strands with its own turn of it: ribbons over one another then hide what lies beneath
                // as strands do, by one's gaps and the other's, not by the thickest alone)
                let d = fract(ign(i.clip.xy) + p.layer.y);
                let t = select(mix(p.cut * 0.5, min(p.cut * 1.5, 0.98), d), max(d, 0.02), p.cut < 0.0);
                if (p.alpha < t) { discard; }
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
            add = p.emit;
            // cloth and leather of people's clothes (ext.y: the metres their picture spans)
            if ((p.shade & 15u) == 0u && p.ext.y > 0.0) {
                cloth_close(&s, uv, dux, duy, dpx, dpy, p.ext, p.tint);
            }
        }
    } else if (mid == M_GLASS) {
        // glass: lit() gives the sky's reflection and the sun's glint; the room behind is added
        s.albedo = vec3f(0.0);
        s.rough = 0.04;
        s.f0 = 0.05;
        s.n = n;
        if (i.tint < 0.5 && layer != 255u) {
            // old panes are not quite flat
            let w = vnoise_d(vec2f(uv.x * 7.0, fract(uv.y) * 3.0), 241u);
            s.n = normalize(n + (normalize(dpx) * w.y + normalize(dpy) * w.z) * 0.01);
        }
        // the window's u direction on the surface: the gradient of u
        let r1 = cross(dpy, n);
        let r2 = cross(n, dpx);
        let det = dot(dpx, r1);
        var T = cross(vec3f(0.0, 1.0, 0.0), n);
        if (abs(det) > 1e-14) {
            T = (r1 * dux.x + r2 * duy.x) / det;
        }
        add = glass_room(i, n, fw, layer, normalize(T + n * 1e-6));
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
            n = normalize(n - grad * k * 1.5);
        }
        s.albedo = clamp(m.alb, vec3f(0.0), vec3f(1.0));
        s.n = n;
        s.rough = m.rough;
        s.f0 = m.f0;
        s.ao = m.ao * mix(1.0, i.ao, 0.85);
        add = m.emit;
        if (pw > 0.0) {
            s.up = local_up(i.rel);
            puddle_surface(&s, pw, wpos_from_rel(0u, i.rel), body_rot(0u), dist);
        }
    }
    // car paint (vehicles' material 59, glossy): a clear coat over it
    if (mid == 59u && layer < 51u) {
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
            default: {}
        }
    }
    if (plain || mid == 59u) {
        s.shade = shade;
        s.sss = sh_ext;
        s.coat = vec4f(sh_layer.xyz, curv);
        s.sheen = sh_sheen;
        s.tangent = s.n;
        if ((shade & 15u) == SHADE_EYE) {
            eye_close(&s, i.flags, uv, dux, duy, dpx, dpy, normalize(i.normal), -i.rel / max(dist, 1e-4), dist);
        }
        if ((shade & 15u) == SHADE_SKIN) {
            s.f0 = 0.028;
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
                s.sss.z *= 0.35;
            }
            s.f0 = 0.046;
        }
        // the entity's dirt: dust and grime in patches, most on its lower part, over every layer (rain turns it
        // to mud: lit() darkens and glosses rough, porous things as they get wet)
        if (e.shade.y > 0.0 && G.shade.z > 0.5) {
            dirt_layer(&s, e, i.rel, fwm);
        }
    }
    var col = lit(s, i.rel, i.clip.xy);
    col += add + i.color * e.params.x;
    return vec4f(apply_fog(col, i.rel), 1.0);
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
    let y = pbr_extra(flags, 1u, uv, dux, duy);
    let near = 1.0 - smoothstep(SKIN_FAR * 0.6, SKIN_FAR, dist);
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
    let blood = (z.z * (0.12 + 0.32 * who.w) + blotch * (0.07 + 0.14 * worn) * (0.5 + z.z)) * mix(1.0, 0.45, mel) * (0.35 + 0.65 * (*s).ao);
    let brown = blotch * 0.05 * (0.5 + worn) + y.y * (0.08 + 0.14 * who.y + 0.10 * mel);
    var dye = blood * vec3f(0.05, 0.62, 0.52) + brown * vec3f(0.45, 0.85, 1.15);
    // age spots and moles, few on the young
    let spots = pbr_extra(flags, 3u, uv * 6.1 + own.yx, dux * 6.1, duy * 6.1).w;
    dye += spots * (0.75 * who.y * worn) * fair * (1.0 - lips) * vec3f(0.55, 0.95, 1.2);
    var a = (*s).albedo * exp(-dye * near);
    // lips: more blood through thinner skin; on dark skin browner towards the edge
    let lum = dot(a, vec3f(0.3, 0.6, 0.1));
    a = mix(a, mix(a, vec3f(lum), 0.45) * mix(vec3f(0.86, 0.66, 0.66), vec3f(0.74, 0.60, 0.60), mel) * (1.0 + 0.5 * (mid.w - 0.5)), lips * near * 0.85);
    // the shadow of a shaved beard: dark hair seen through the skin looks blue-grey
    let stub = more.x * y.x * (0.75 + 0.5 * mid.w) * near;
    a = mix(a, vec3f(dot(a, vec3f(0.3, 0.6, 0.1))) * vec3f(0.62, 0.66, 0.72), stub * mix(0.42, 0.25, mel));

    // the photographs' lids and hollows are orange (their own soft shade, taken for colour): skin there is thin and
    // rather violet, and what light reaches a fold is no redder than the light beside it
    let fold = (1.0 - y.z) * max(y.y * 0.55, (1.0 - (*s).ao) * 0.5) * (1.0 - lips) * near;
    // (between the lids the photographs hold the eye itself, a grey smear: the lids' wet edge and the red corner
    // get the flesh's own colour instead)
    a = mix(a, vec3f(1.30, 0.86, 0.76) * mix(0.40, 0.10, pow(mel, 0.7)), y.z * 0.85 * near);
    a = mix(a, vec3f(dot(a, vec3f(0.3, 0.6, 0.1))) * mix(vec3f(1.22, 0.94, 0.84), vec3f(1.28, 0.93, 0.74), mel), fold);

    // --- shine: oil in the middle of the face, dry cheeks and hands, moist lips
    let oil = clamp(z.x * (0.35 + 0.9 * more.y), 0.0, 1.0);
    var rough = (*s).rough + 0.05 - 0.13 * oil + 0.10 * (mid.w - 0.5) + 0.05 * who.y;
    rough = mix(rough, 0.36 + 0.14 * (mid.w - 0.5), lips * 0.8);
    rough = mix(rough, 0.24, y.z * smoothstep(0.75, 1.0, y.z));
    var cavity = 1.0;
    let bent = (*s).n;
    if (dist < PORES_FAR) {
        // the directions u and v grow in, scaled alike (a skewed map keeps its proportions)
        let r1 = cross(dpy, ng);
        let r2 = cross(ng, dpx);
        let T = r1 * dux.x + r2 * duy.x;
        let B = r1 * dux.y + r2 * duy.y;
        let k = inverseSqrt(max(max(dot(T, T), dot(B, B)), 1e-24)) * sign(dot(dpx, r1));
        // (the hands lie in the picture at a bit over half the face's size)
        let hand = step(0.36, uv.x) * step(uv.x, 0.78) * step(0.79, uv.y);
        let q = uv * mix(1.0, 1.85, hand);
        let g = mix(1.0, 1.85, hand);
        // pores under a millimetre apart, and the unevenness of a few millimetres they sit in
        let p1 = pbr_extra(flags, 2u, q * 46.0, dux * g * 46.0, duy * g * 46.0);
        let p2 = pbr_extra(flags, 2u, q.yx * 15.0 + own, dux.yx * g * 15.0, duy.yx * g * 15.0);
        // furrows; on the lips drawn out across them
        let f = mix(vec2f(38.0, 38.0) * g, vec2f(16.0, 92.0), step(0.5, lips));
        let l1 = pbr_extra(flags, 3u, uv * f, dux * f, duy * f);
        let fade = 1.0 - smoothstep(PORES_FAR * 0.6, PORES_FAR, dist);
        let skin = 1.0 - lips;
        let old = who.y;
        // (arms, neck and legs: finer and flatter than a face's skin, and dry)
        let limb = 1.0 - clamp(max(z.x * 12.0 - 0.4, max(hand, z.z * 3.0)), 0.0, 1.0);
        let w1 = (0.16 + 1.05 * y.w) * (1.0 - 0.7 * limb) * skin * (0.8 + 0.4 * more.y);
        let w2 = (0.24 + 0.38 * y.w + 0.26 * worn) * (1.0 - 0.75 * limb) * skin;
        let wl = mix(0.16 + 0.35 * old + 0.55 * hand + 0.35 * y.y, 1.5, lips);
        let d = (p1.xy - 0.5) * 2.0 * w1 + (p2.yx - 0.5) * 2.0 * w2 + (l1.xy - 0.5) * 2.0 * wl;
        let tilt = (T * d.x + B * d.y) * (k * fade);
        (*s).tangent = normalize(bent + tilt);
        // (light spreads under the skin before it leaves: the diffuse light sees less of the relief)
        (*s).n = normalize(bent + tilt * 0.45);
        // pores and furrows are dark holes: no shine from their floors, a little more of the skin's own colour
        let hole = clamp(p1.z * w1 * 0.9 + l1.z * wl * 0.7, 0.0, 1.0) * fade;
        cavity = 1.0 - 0.75 * hole;
        a *= exp(-hole * vec3f(0.16, 0.30, 0.34));
        rough += (0.05 * (p2.w - 0.5) + 0.07 * limb) * fade;
    }
    (*s).albedo = clamp(a, vec3f(0.0), vec3f(1.0));
    (*s).rough = clamp(rough, 0.12, 0.85);
    (*s).f0 = 0.028 * cavity * mix(1.0, 1.25, lips);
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
        let col = pbr_base(flags, c + q * EYE_IRIS_R, dux, duy, (*s).albedo) * (1.0 - 0.8 * root);
        // the iris is a shallow bowl, and the cornea throws the light on its far side
        let n_iris = normalize(axis - lat * 0.45 * r);
        (*s).albedo = mix((*s).albedo, col * 0.72, behind);
        (*s).n = normalize(mix(ng, n_iris, behind));
        (*s).coat.w = 0.0;
    }
    // (sss carries the eye's age this far; lit() reads nothing of it)
    (*s).rough = mix(0.045, 0.13, rim);
    // (the lids' and the lashes' shade: a soft dark band under the upper lid, and towards the corners)
    (*s).albedo *= mix(vec3f(0.42, 0.36, 0.34), vec3f(1.0), smoothstep(0.12, 0.72, (*s).ao));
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
    if (mid == 60u) {
        // car glass: laminated or toughened, 4-5 mm, faintly green
        tint = vec3f(0.86, 0.92, 0.89);
        thick = 0.0045;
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
    let behind = textureSampleLevel(fb_color, lin_sampler, suv, 0.0).rgb;
    // the reflection (lit of a black surface), and for a coloured one its own light, by its alpha
    var s0 = s;
    s0.albedo = vec3f(0.0);
    var front_col = lit(s0, i.rel, i.clip.xy);
    if (alpha > 0.0) {
        front_col += (lit(s, i.rel, i.clip.xy) - front_col + add) * alpha;
    }
    let keep = (1.0 - F) * (1.0 - F) * (1.0 - alpha);
    let t = through * keep;
    // (what lies behind already carries the fog in front of the glass; the glass's own light is fogged here, and
    // only by the share of the air's light the glass hides)
    let air = apply_fog(vec3f(0.0), i.rel);
    let col = behind * t + apply_fog(front_col, i.rel) - air * dot(t, vec3f(1.0 / 3.0));
    return vec4f(max(col, vec3f(0.0)), 1.0);
}
