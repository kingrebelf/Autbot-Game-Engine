// RT_NO_REFLECTIONS: bark, rocks, animals and grass keep the sky in their reflection (lighting.wgsl RT_REFLECT)
// Vegetation, deadwood and rocks: GPU-instanced via the culled visible lists.
//
// Layout of this file:
//   vs                 instance transform, wind, impostor billboarding, LOD cross-fade
//   veg_material()     ALL surface appearance: albedo, normal, roughness,
//                      translucency, AO, alpha (textures from src/vegtex.rs)
//   shade()            lighting only; consumes a VegMaterial
//   fs / fs_shadow     alpha handling + the two calls above

struct PassU { view_proj: mat4x4f, params: vec4u }; // params.x view index, y is_shadow, z sky occlusion map
struct Instance { pos: vec3f, packed: u32 };
// thin: x pixels, y min keep, z 1/reference pixel angle, w LOD jitter
// season (treegen::season_traits): x 0 evergreen, 1 deciduous, 0.5 a herb that withers; y autumn hue (0 yellow,
// 0.4 orange, 0.7 red, 1 russet, 2 straw); z how far single trees stray from it; w share of dead leaves held
// through winter (herbs: share of the plants that die back)
struct Arch { lod_d: vec4f, bound: vec4f, thin: vec4f, season: vec4f };

@group(1) @binding(0) var<uniform> P: PassU;
@group(2) @binding(0) var<storage, read> instances: array<Instance>;
@group(2) @binding(1) var<storage, read> visible: array<u32>;
@group(2) @binding(2) var<storage, read> archs: array<Arch>;
// Per-tile transform: instances are stored in their streaming tile's local
// frame (+Y = local up on the planet); columns of the tile -> render rotation
// in xyz, camera-relative tile origin in w.
struct TileXf { r0: vec4f, r1: vec4f, r2: vec4f };
@group(2) @binding(3) var<storage, read> tile_xf: array<TileXf>;
// Per-tile climate (engine.rs tile_climate): a.x dryness at the tile origin (0 humid .. 1 desert),
// a.yz its change per metre along the tile's x and z; b.rgb the hue loose stones take from the
// country they lie in, as an offset from white; a.w, b.w the weights of the region's four rocks (rock_pick).
// c: for the winter snow of each plant's own place, the temperature at local height 0 and its change per metre
// up (a plant at local height y has c.x + c.y * y), 1 + the moisture, the sine of the latitude; c.z is 0 where
// there is no climate (the plants take the camera's snow, G.season_c.y).
// All zero where there is no climate: nothing changes.
// d: the highest water level in the tile (local y) and 1 where there is water (0: none), for the shed leaves.
struct TileAux { a: vec4f, b: vec4f, c: vec4f, d: vec4f };
@group(2) @binding(4) var<storage, read> tile_aux: array<TileAux>;
const TILE_CAP: u32 = 1024u;

// Procedural texture arrays (A = albedo + height/alpha, B = normal.xy + 2 params).
@group(3) @binding(0) var surf_a: texture_2d_array<f32>;
@group(3) @binding(1) var surf_b: texture_2d_array<f32>;
@group(3) @binding(2) var leaf_a: texture_2d_array<f32>;
@group(3) @binding(3) var leaf_b: texture_2d_array<f32>;
@group(3) @binding(4) var imp_a: texture_2d_array<f32>;
@group(3) @binding(5) var imp_b: texture_2d_array<f32>;
@group(3) @binding(6) var veg_samp: sampler;
// impostor depth in front of the card plane: r = 0.5 + depth / (2 * card half-width) (src/impostor.rs)
@group(3) @binding(7) var imp_c: texture_2d_array<f32>;

const MAT_BARK: u32 = 0u;
const MAT_LEAF: u32 = 1u;
const MAT_IMPOSTOR: u32 = 2u;
const MAT_IMPOSTOR_TOP: u32 = 3u;
const MAT_TRIPLANAR: u32 = 4u;
const MAT_CAP: u32 = 5u;
const SURF_MOSS: i32 = 9;
const SURF_BEDROCK: i32 = 10;
const SURF_LITTER: i32 = 11;
// (the two impostor LODs are the same card and cap; they change over a short band,
// or every tree between 430 and 600 m would be drawn twice)
const LOD_BAND_FAR: f32 = 0.92;
const LOD_BAND: f32 = 0.72; // cross-fade starts at this fraction of a LOD distance (see cull.wgsl)

struct VIn {
    @location(0) pos: vec3f,
    @location(1) normal: vec4f,  // snorm8x4
    @location(2) color: vec4f,   // unorm8x4
    @location(3) uv: vec2f,
    @location(4) flags: u32,
};

struct VOut {
    // invariant: the depth pre-pass and the depth-equal colour pass must get identical positions
    @invariant @builtin(position) clip: vec4f,
    @location(0) rel: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) mat: u32,     // bits 0-7 material, 8-15 texture layer, 16 relief already in the mesh
    @location(5) ao: f32,
    @location(6) fade: f32,
    @location(7) @interpolate(flat) seed: u32,
    @location(8) opos: vec3f,                     // object-space position (metres)
    @location(9) onormal: vec3f,                  // object-space normal
    @location(10) @interpolate(flat) imp: vec4f,  // impostor: frame a, frame b, blend, view elevation
    @location(11) @interpolate(flat) dither: vec2f, // keep fragment when noise is inside [x, y)
    @location(12) @interpolate(flat) basis: vec3f,  // impostor: horizontal view dir; top cap: rotated +X
    // impostor: half-width of the card in metres, plus 4096 x (sixteenths of its foliage the tree has
    // shed to drought, 0 in humid country): read with imp_half() and imp_dry(); y: the winter snow lying at the
    // plant's own place, 0..1 (winter_snow, as the terrain under it has it), below 0 the camera's
    // (in here: the stage has no room for another output)
    @location(13) @interpolate(flat) imp_r: vec2f,
    // seasons, all zero in summer and on evergreens: x how far the leaves have turned (0 green, 1 full autumn
    // colour, 2 dead brown), y the autumn hue, z spring freshness, w impostors: share of the leaves fallen
    @location(14) @interpolate(flat) sea: vec4f,
};

const LITTER_MIP: f32 = 0.2; // shed leaves on the ground sample their texture this much finer (veg_alpha)
const LEAF_BARE: u32 = 12u; // vegtex LEAF_DEADTWIG: the bare twigs a spray card shows when its leaves are down

// Seasons on a leaf. `sea` as in VOut; `k` shifts this leaf's own progress (the outside of a crown turns first).
fn season_leaf(c: vec3f, sea: vec4f, k: f32) -> vec3f {
    // new leaves: thin, pale, yellow-green
    let o = mix(c, c * vec3f(1.50, 1.46, 0.72), sea.z * 0.9);
    if (sea.x <= 0.0) { return o; }
    let p = sea.x + k;
    // the leaf's own light and dark survive (veins, shaded leaves, the tree's own tone)
    let l = clamp(dot(c, vec3f(0.25, 0.60, 0.15)) / 0.066, 0.45, 1.6);
    let h = sea.y;
    var peak = mix(vec3f(0.235, 0.165, 0.024), vec3f(0.220, 0.104, 0.024), smoothstep(0.0, 0.4, h));
    peak = mix(peak, vec3f(0.160, 0.046, 0.022), smoothstep(0.4, 0.72, h));
    peak = mix(peak, vec3f(0.150, 0.072, 0.024), smoothstep(0.72, 1.0, h));
    peak = mix(peak, vec3f(0.200, 0.172, 0.088), step(1.5, h));
    // the green goes first and leaves a dull yellow; the reds and browns come after; dead leaves end brown
    var a = mix(vec3f(0.150, 0.140, 0.030), peak, smoothstep(0.40, 1.0, p));
    a = mix(a, vec3f(0.082, 0.052, 0.028), smoothstep(1.25, 2.0, p) * select(1.0, 0.5, h > 1.5));
    return mix(o, a * l, smoothstep(0.0, 0.62, p));
}

// Impostors: which parts of a crown have lost their leaves (0..1, compared with sea.w), fixed on the card.
fn imp_patch(i: VOut) -> f32 {
    // (never quite 0 or 1: nothing is bare before the fall starts, and all of it is once the fall is over)
    return 0.02 + 0.96 * smoothstep(0.12, 0.88, vnoise_d(i.uv * 15.0 + vec2f(f32(i.seed % 89u), f32(i.seed % 53u)), 57u).x * 0.5 + 0.5);
}
// share of the pixels of a bare patch that still show something: the haze of twigs
const IMP_TWIGS: f32 = 0.17;

fn imp_dry(r: f32) -> f32 { return floor(r / 4096.0) / 15.0; }
fn imp_half(r: f32) -> f32 { return r - 4096.0 * floor(r / 4096.0); }

const FLAG_NEAR: u32 = 0x20000000u; // bit 29: leaf-by-leaf foliage, only for trees close to the camera
const FLAG_FAR: u32 = 0x40000000u;  // bit 30: the card that stands in for it further off
const NEAR_TIER: vec2f = vec2f(10.0, 22.0); // metres from the trunk over which the two cross-fade
const TREE_LOD0: f32 = 0.84; // must match cull.wgsl
const NEEDLE_FRINGE: vec2f = vec2f(0.20, 0.60); // needle sprays far off: alpha where the fringe starts, and where it is solid
const LEAF_FRINGE: vec2f = vec2f(0.18, 0.78); // the same for sprays of broad leaves
const BARE_HAZE: vec3f = vec3f(0.05, 0.32, 0.78); // bare sprays far off: alpha range of the twigs, densest coverage
const SHED_GONE: f32 = 0.25; // share of the bare spray cards that are not drawn at all (the rest show their twigs)
const FLAG_LIES: u32 = 0x10000000u; // vertex flag bit 28: mesh lies on the ground and follows its normal

// Shortest rotation taking +Y to the unit vector g (g.y > 0), applied to v.
fn tilt_rot(g: vec3f, v: vec3f) -> vec3f {
    let k = 1.0 / (1.0 + g.y);
    return vec3f(
        v.x * (1.0 - g.x * g.x * k) + v.y * g.x - v.z * g.x * g.z * k,
        -v.x * g.x + v.y * g.y - v.z * g.z,
        -v.x * g.x * g.z * k + v.y * g.z + v.z * (1.0 - g.z * g.z * k));
}

fn wind_offset(world: vec3f, weight: f32, phase: f32) -> vec3f {
    let t = G.cam_pos.w;
    let s = G.fog.w;
    // gust fronts as travelling waves (the grass uses noise, see wind_gust; this runs for every tree vertex in
    // six passes, so it is two sines): wavy bands across the wind, moving downwind at 9 m/s
    let wd = vec2f(0.9439, 0.3304);
    let ga = dot(world.xz, wd) - t * 9.0;
    let gc = dot(world.xz, vec2f(-wd.y, wd.x));
    let gv = smoothstep(-0.3, 0.8, 0.7 * sin(ga * 0.05 + 1.7 * sin(gc * 0.017 + 0.8)) + 0.4 * sin(ga * 0.021 + gc * 0.031 + 2.0));
    let gust = 0.3 + 1.0 * gv;
    let sway = sin(t * 1.3 + phase) * 0.6 + sin(t * 2.7 + phase * 1.7) * 0.25;
    let flutter = sin(t * 7.0 + phase * 5.0 + world.y * 2.0 + world.x * 3.0) * 0.08;
    let dir = normalize(vec3f(1.0, 0.0, 0.35));
    // a gust also leans the crown downwind while it lasts, and makes the leaves flutter harder
    let fl = flutter * (0.6 + 0.9 * gv);
    return (dir * (sway * gust + 0.55 * gv) + vec3f(0.0, fl, 0.0) + dir.zxy * fl) * weight * s;
}

// ------------------------------------------------------------------ animals
// Small animals (fauna.rs): one archetype whose mesh holds every kind. The instance says which it is (the bits
// a plant uses for its ground tilt), each vertex says whose it is and which moving part (the layer byte:
// species << 5 | recolour << 4 | part). Everything they do is worked out here from the time and the animal's
// own seed: nothing is simulated. A vertex of another kind collapses.
const MAT_FAUNA: u32 = 7u;
// pat: a coat pattern finer than the mesh, drawn per pixel (veg_shaded): x the height on the rig, y how much of
// it applies here, z which pattern (0 none, 1 a gazelle's flank, 2 a bison's wool: y how long and curly)
struct FaunaPose { p: vec3f, n: vec3f, color: vec3f, fade: f32, glow: f32, pat: vec3f };
fn fa_rx(v: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(v.x, v.y * c - v.z * s, v.y * s + v.z * c); }
fn fa_ry(v: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(v.x * c - v.z * s, v.y, v.x * s + v.z * c); }
fn fa_rz(v: vec3f, a: f32) -> vec3f { let c = cos(a); let s = sin(a); return vec3f(v.x * c - v.y * s, v.x * s + v.y * c, v.z); }
// the yaw that turns the model's forward (+Z) to the direction d (x, z)
fn fa_head(d: vec2f) -> f32 { return atan2(-d.x, d.y + 1e-6); }
// the unit heading (x, z) of a yaw, the inverse of fa_head
fn fa_dir(a: f32) -> vec2f { return vec2f(-sin(a), cos(a)); }
// which way is away from the camera, flat (x, z)
fn fa_away(ipos: vec3f, cam: vec3f) -> vec2f { return normalize(ipos.xz - cam.xz + vec2f(1e-3, 0.0)); }
fn wrap_pi(a: f32) -> f32 { return a - 6.2831853 * floor((a + 3.14159265) / 6.2831853); }
fn fa_rot2(v: vec2f, a: f32) -> vec2f { let c = cos(a); let s = sin(a); return vec2f(v.x * c - v.y * s, v.x * s + v.y * c); }
// Which way an animal runs from the camera: of four fixed directions of its own (s: its seed, or its herd's), the
// one that points most away. Circling it does not swing it round after you: it holds its line, and only where two
// of the directions meet does it change course, sideways to you, never back towards you.
fn fa_flee(ipos: vec3f, cam: vec3f, s: u32) -> vec2f {
    let aw = fa_away(ipos, cam);
    let a0 = rand_u(s * 13u + 5u) * 1.5707963;
    var acc = vec2f(0.0);
    for (var k = 0u; k < 4u; k++) {
        let dk = fa_dir(a0 + f32(k) * 1.5707963);
        let w = max(dot(aw, dk), 0.0);
        let w2 = w * w;
        acc += dk * (w2 * w2) * (w2 * w2);
    }
    return normalize(acc + aw * 1e-3);
}
// A bison's shag: how far a vertex of the forehand stands out along its normal (each by its own amount, so the
// outline is ragged rather than smooth). q: the vertex on the rig.
// A point of a bison's head in the head's own frame (fauna.rs, bison): down the face from the poll, and out of the
// forehead (negative: the throat side).
fn gz_bison_head(q: vec3f) -> vec2f {
    let d = q - vec3f(0.0, 0.98, 1.0);
    return vec2f(dot(d, vec3f(0.0, -0.933, 0.359)), dot(d, vec3f(0.0, 0.359, 0.933)));
}
fn gz_bison_wool(q: vec3f, part: u32) -> f32 {
    let h = rand_u(u32(i32(floor(q.x * 300.0)) + 4096) * 73u + u32(i32(floor(q.y * 300.0)) + 4096) * 151u + u32(i32(floor(q.z * 300.0)) + 4096) * 997u + part * 7919u);
    var amt = 0.0;
    // (on the trunk only the hump and the top of the shoulders are shaggy: lower down the coat lies flat, or the
    // shadowed side shows the lifts as facets)
    if (part == 12u) { amt = mix(0.012, 0.085, smoothstep(-0.25, 0.15, q.z)) * mix(0.25, 1.0, smoothstep(0.78, 1.05, q.y)) * mix(1.0, 0.25, smoothstep(0.78, 0.90, q.z)); }
    else if (part == 3u) { amt = 0.012 * smoothstep(0.76, 0.66, q.y); }
    else if (part == 11u) { amt = 0.08; }
    // (the neck: shaggy behind, but its open end, buried in the back of the head, must not stand out round it)
    else if (part == 1u) { amt = 0.02 + 0.08 * smoothstep(0.92, 0.74, q.z); }
    // (the head: a shaggy mop over the poll and the forehead that runs on into the wool of the hump; the face smooth)
    else if (part == 2u) { let ht = gz_bison_head(q).x; amt = 0.045 * smoothstep(0.0, 0.08, ht) * smoothstep(0.28, 0.14, ht) * smoothstep(-0.04, 0.05, gz_bison_head(q).y); }
    else if (part == 4u || part == 5u) { amt = 0.055 * smoothstep(0.36, 0.46, q.y); }
    else if (part == 6u || part == 7u) { amt = 0.012 * smoothstep(0.40, 0.6, q.y); }
    return amt * (h * h * 1.3 - 0.15);
}
// A horn of the bison build moved onto another path: the point's place along the bison's horn (its control points,
// near enough to the spline it was built on) and its offset from that line, carried to the same place on the new
// path (x on the animal's right; k thickens the horn, more at the root by kr)
fn gz_horn(q: vec3f, n0: vec3f, n1: vec3f, n2: vec3f, n3: vec3f, n4: vec3f, k: f32, kr: f32) -> vec3f {
    let sx = select(-1.0, 1.0, q.x >= 0.0);
    let v = vec3f(abs(q.x), q.y, q.z);
    var b = array<vec3f, 5>(vec3f(0.12, 0.925, 1.02), vec3f(0.19, 0.935, 1.02), vec3f(0.235, 0.975, 1.03), vec3f(0.25, 1.04, 1.045), vec3f(0.23, 1.10, 1.065));
    var n = array<vec3f, 5>(n0, n1, n2, n3, n4);
    var best = 1e9;
    var at = 0.0;
    var off = vec3f(0.0);
    for (var i = 0; i < 4; i++) {
        let e = b[i + 1] - b[i];
        let t = clamp(dot(v - b[i], e) / dot(e, e), 0.0, 1.0);
        let c = b[i] + e * t;
        let dd = length(v - c);
        if (dd < best) { best = dd; at = f32(i) + t; off = v - c; }
    }
    let i = min(u32(at), 3u);
    let c = mix(n[i], n[i + 1u], at - f32(i));
    let r = c + off * k * (1.0 + kr * (1.0 - at / 4.0));
    return vec3f(r.x * sx, r.y, r.z);
}
// The deer rig drawn as another animal (q: a point of the rig at scale 1, part: which moving part; 1 for the neck
// and the pivots of the head). Three builds (fauna.rs: the deer's, the bison's, the hunter's), each stretched into
// the kinds drawn with it. kind: 0 deer, 1 antelope, 2 bison, 3 elk, 4 small deer, 5 zebra, 6 wildebeest, 7 wild
// ass, 8 musk-ox, 9 caribou, 10 mountain goat, 11 wolf, 12 big cat.
fn gz_rig(kind: u32) -> u32 {
    if (kind == 2u || kind == 6u || kind == 8u) { return 2u; }
    if (kind >= 11u) { return 3u; }
    return 1u;
}
// How much a point of the deer's neck is on its crest (0..1): where a horse's mane stands
fn gz_mane(q: vec3f) -> f32 {
    let a = vec3f(0.0, 0.86, 0.34);
    let e = vec3f(0.0, 0.397, 0.335);
    let t = clamp(dot(q - a, e) / dot(e, e), 0.0, 1.0);
    let d = q - (a + e * t);
    return smoothstep(0.55, 0.9, dot(d, vec3f(0.0, 0.645, -0.764)) / max(length(d), 1e-4)) * smoothstep(0.0, 0.15, t) * smoothstep(1.05, 0.8, t);
}
// (a point drawn toward a line through a and b, or pushed from it: k < 1 thinner, > 1 thicker)
fn gz_about(q: vec3f, a: vec3f, b: vec3f, k: f32) -> vec3f {
    let c = a + (b - a) * clamp(dot(q - a, b - a) / dot(b - a, b - a), 0.0, 1.0);
    return c + (q - c) * k;
}
// (a point of a head scaled about its origin o: along its axis ax by ka, across it by kc)
fn gz_head(q: vec3f, o: vec3f, ax: vec3f, ka: f32, kc: f32) -> vec3f {
    let d = q - o;
    let al = dot(d, ax);
    return o + ax * al * ka + (d - ax * al) * kc;
}
// (legs: shortened below the body by k, everything above lowered to meet them; lo: where the body starts)
fn gz_legs(y: f32, lo: f32, k: f32) -> f32 {
    return select(y - lo * (1.0 - k), y * k, y < lo);
}
fn gz_shape(q: vec3f, kind: u32, part: u32) -> vec3f {
    var r = q;
    let leg = part >= 4u && part <= 7u;
    let rig = gz_rig(kind);
    if (rig == 1u) {
        let lz = select(0.36, -0.40, part >= 6u);
        let lx = sign(q.x) * 0.10;
        if (kind == 1u) {
            if (leg) {
                r.x = lx + (q.x - lx) * 0.72;
                r.z = lz + (q.z - lz) * 0.8;
            } else if (part == 0u || part == 3u) {
                r.y = 0.85 + (q.y - 0.85) * 0.88;
            } else if (part == 1u) {
                // (a slender neck: drawn in toward its own line)
                r = gz_about(q, vec3f(0.0, 0.86, 0.34), vec3f(0.0, 1.257, 0.675), 0.78);
            } else if (part == 2u && q.z > 0.76) {
                // (the long fine muzzle)
                r.z = 0.76 + (q.z - 0.76) * 1.15;
                r.y = r.y - (q.z - 0.76) * 0.06;
            }
            // (and the head, horns and all, a size larger than a deer's for the body)
            if (part == 2u || part == 10u) { r = vec3f(0.0, 1.29, 0.66) + (r - vec3f(0.0, 1.29, 0.66)) * 1.1; }
            r.x *= 0.82;
            r.y = select(r.y + 0.03, r.y * 1.066, r.y < 0.45);
        } else if (kind == 5u || kind == 7u) {
            // the horse build: a round deep barrel, sturdy straight legs, a thick arched neck, a long deep head, a long tail
            if (leg) { r.x = lx + (q.x - lx) * 1.35; r.z = lz + (q.z - lz) * 1.2; }
            else if (part == 0u) { r.x *= 1.25; r.y = select(r.y, 0.85 + (q.y - 0.85) * 1.3, q.y < 0.85); }
            else if (part == 1u) {
                r = gz_about(q, vec3f(0.0, 0.86, 0.34), vec3f(0.0, 1.257, 0.675), 1.32);
                r.y += 0.04 * smoothstep(0.95, 1.2, q.y);
                // (the upright mane: the crest of the neck drawn up into a ridge)
                r += vec3f(0.0, 0.645, -0.764) * gz_mane(q) * 0.075;
            } else if (part == 2u) {
                // an equine head: long and deep, flat in the cheek, the muzzle blunt instead of a deer's point
                let o = vec3f(0.0, 1.305, 0.63);
                let ax = vec3f(0.0, -0.293, 0.956);
                let up = vec3f(0.0, 0.956, 0.293);
                let d = q - o;
                let al = dot(d, ax);
                let blunt = 1.0 + 0.8 * smoothstep(0.10, 0.24, al);
                r = o + ax * al * 1.7 + up * dot(d, up) * 1.5 * blunt + vec3f(d.x * 1.05 * blunt, 0.0, 0.0);
                // (the ears: long and upright on an ass, shorter on a zebra)
                if (q.y > 1.33) { r.y += (q.y - 1.33) * select(0.3, 1.0, kind == 7u); }
            }
            else if (part == 3u) { r = vec3f(0.0, 0.95, -0.56) + (q - vec3f(0.0, 0.95, -0.56)) * vec3f(1.6, 3.2, 1.3); }
        } else if (kind == 3u || kind == 9u) {
            // elk and caribou: big deer, broad in the barrel, the elk's neck thick with its mane; wide antlers
            if (part == 0u) { r.x *= 1.12; }
            if (part == 1u) { r = gz_about(q, vec3f(0.0, 0.86, 0.34), vec3f(0.0, 1.257, 0.675), select(1.12, 1.2, kind == 3u)); }
            if (part == 2u && kind == 9u) { r = gz_head(q, vec3f(0.0, 1.305, 0.63), vec3f(0.0, -0.293, 0.956), 1.08, 1.12); }
            if (leg && kind == 9u) { r.x = lx + (q.x - lx) * 1.2; }
            if (kind == 9u) { r.y = gz_legs(r.y, 0.45, 0.92); }
            if (part == 8u) {
                // (the antler grows about its root on the skull)
                let root = vec3f(sign(q.x) * 0.035, 1.345, 0.685);
                r = root + (q - root) * select(vec3f(1.7, 1.55, 1.5), vec3f(1.35, 1.5, 1.7), kind == 9u);
            }
        } else if (kind == 4u) {
            // small deer of the forest: low in the leg, rounded, the head a size larger, spike antlers
            r.y = gz_legs(q.y, 0.47, 0.78);
            if (part == 2u) { r = vec3f(0.0, 1.305, 0.63) + (q - vec3f(0.0, 1.305, 0.63)) * 1.12; r.y -= 0.103; }
            if (part == 8u) { let root = vec3f(sign(q.x) * 0.035, 1.345, 0.685); r = root + (q - root) * vec3f(0.35, 0.5, 0.35); r.y -= 0.103; }
            if (part == 0u) { r.x *= 1.08; }
        } else if (kind == 10u) {
            // mountain goat: stocky and short in the leg, a deep chest, a thick neck, short horns, a beard
            if (part == 0u) { r.x *= 1.28; r.y = select(r.y, 0.85 + (q.y - 0.85) * 1.15, q.y < 0.85); }
            if (leg) { r.x = lx + (q.x - lx) * 1.3; }
            if (part == 1u) { r = gz_about(q, vec3f(0.0, 0.86, 0.34), vec3f(0.0, 1.257, 0.675), 1.25); }
            if (part == 10u) { let root = vec3f(sign(q.x) * 0.026, 1.335, 0.715); r = root + (q - root) * vec3f(0.5, 0.55, 0.75); }
            if (part == 2u) { r = gz_head(q, vec3f(0.0, 1.305, 0.63), vec3f(0.0, -0.293, 0.956), 1.08, 1.1); }
            r.y = gz_legs(r.y, 0.47, 0.80);
        }
    } else if (rig == 2u) {
        if (kind == 2u && part == 2u) {
            // (a bison's face is short for its great head: the muzzle tucked in under the mop)
            let o = vec3f(0.0, 0.98, 1.0);
            let ax = vec3f(0.0, -0.933, 0.359);
            let d = q - o;
            let al = dot(d, ax);
            r = o + ax * select(al, 0.26 + (al - 0.26) * 0.72, al > 0.26) + (d - ax * al);
        }
        if (kind == 2u && part == 11u) { r = vec3f(0.0, 0.50, 1.05) + (q - vec3f(0.0, 0.50, 1.05)) * vec3f(1.25, 1.35, 1.2); }
        if (kind == 6u) {
            // wildebeest: the bison's build drawn slim, the hump let down, on long thin legs; a long narrow face, and
            // horns like a cow's: out to the sides, down, then up and in
            if (part == 12u) {
                // (deep in the chest and high at the withers, the back sloping down to slim, light hindquarters)
                if (q.y > 1.12) { r.y = 1.12 + (q.y - 1.12) * 0.62; }
                // (kept round at the very rump: the hindquarters lower and lighter, not drawn out to a point)
                let rear = smoothstep(0.15, -0.55, q.z) * (1.0 - 0.6 * smoothstep(-0.7, -0.95, q.z));
                r.y -= 0.08 * rear * smoothstep(0.75, 1.15, q.y);
                r.y += 0.05 * rear * smoothstep(0.85, 0.6, q.y);
                r.y -= 0.06 * smoothstep(-0.1, 0.4, q.z) * smoothstep(0.85, 0.55, q.y);
                r.x *= 1.0 - 0.12 * rear;
                // (the mane runs on over the withers)
                r.y += 0.03 * smoothstep(0.06, 0.0, abs(q.x)) * smoothstep(1.2, 1.3, q.y) * smoothstep(0.3, 0.6, q.z);
            }
            if (part == 1u) {
                // (the mane: black, upright, along the crest of the neck)
                let a = vec3f(0.0, 0.93, 0.60);
                let e = vec3f(0.0, -0.06, 0.35);
                let c = a + e * clamp(dot(q - a, e) / dot(e, e), 0.0, 1.0);
                let dd = q - c;
                r += vec3f(0.0, 0.045, -0.01) * smoothstep(0.75, 0.97, dd.y / max(length(dd), 1e-4));
            }
            // (the beard hangs from the throat, under the long face)
            if (part == 11u) { r = vec3f(0.0, 0.62, 0.86) + (q - vec3f(0.0, 0.47, 1.05)) * vec3f(0.8, 1.0, 1.7); }
            if (leg) {
                let lx = sign(q.x) * select(0.17, 0.15, part >= 6u);
                let lz = select(0.52, -0.62, part >= 6u);
                r.x = lx + (q.x - lx) * 0.5;
                r.z = lz + (q.z - lz) * 0.62;
            }
            if (part == 2u) {
                let o = vec3f(0.0, 0.98, 1.0);
                let ax = vec3f(0.0, -0.933, 0.359);
                let d = q - o;
                let al = dot(d, ax);
                r = o + ax * (al * select(1.0, 1.15, al > 0.0)) + (d - ax * al) * vec3f(0.8 + 0.25 * smoothstep(0.3, 0.55, al), 0.95, 0.95);
            }
            if (part == 9u) { r = gz_horn(q, vec3f(0.10, 0.93, 1.02), vec3f(0.21, 0.90, 1.02), vec3f(0.29, 0.93, 1.03), vec3f(0.31, 1.01, 1.04), vec3f(0.26, 1.07, 1.03), 0.8, 0.3); }
            r.x *= 0.74;
            r.y = select(r.y + 0.14, r.y * 1.3, r.y < 0.47);
        } else if (kind == 8u) {
            // musk-ox: low and broad, the shoulders humped, a long shaggy skirt hanging to the knees; the horns meet
            // in a broad pale boss on the forehead, sweep down along the cheeks and hook out and up at the tips
            if (part == 12u && q.y > 1.1) { r.y = 1.1 + (q.y - 1.1) * 0.8; }
            if (part == 9u) { r = gz_horn(q, vec3f(0.03, 0.985, 1.035), vec3f(0.14, 0.965, 1.05), vec3f(0.215, 0.86, 1.08), vec3f(0.235, 0.76, 1.12), vec3f(0.29, 0.79, 1.20), 1.0, 1.6); }
            r.y = gz_legs(r.y, 0.48, 0.72);
            if (part == 12u && r.y < 0.62) { r.y = 0.62 - (0.62 - r.y) * 1.65; r.x *= 1.0 + 0.6 * (0.62 - r.y); }
        }
    } else {
        if (kind == 12u) {
            // big cat: long, low and heavy: a deep chest tucked up at the loin, a thick neck, a broad round head with
            // a short broad muzzle and small round ears, heavy forelegs on big paws, a long thin tail
            let fore = part == 4u || part == 5u;
            if (leg) {
                let lx = sign(q.x) * select(0.09, 0.085, fore);
                let lz = select(-0.40, 0.33, fore);
                let k = select(1.6, 1.8, fore) * (1.0 + 0.35 * smoothstep(0.12, 0.0, q.y));
                r.x = lx + (q.x - lx) * k;
                r.z = lz * 1.15 + (q.z - lz) * select(1.25, 1.5, fore);
            } else if (part == 0u) {
                r.z *= 1.15;
                // (round in section, not boxy: fullest at mid height; the chest filled out in front into the neck)
                r.x *= 1.3 * (1.0 - 0.18 * smoothstep(0.66, 0.82, q.y)) * (1.0 + 0.55 * smoothstep(0.36, 0.56, q.z) * smoothstep(0.5, 0.7, q.y));
                if (q.y < 0.62) { r.y -= (0.62 - q.y) * 0.55 * smoothstep(-0.15, 0.2, q.z); }
                // (the shoulder blades stand a little above the back)
                r.y += 0.035 * smoothstep(0.12, 0.40, q.z) * smoothstep(0.70, 0.80, q.y);
            } else if (part == 1u) {
                // (the neck thick where it leaves the shoulders and slimming to the head, lofting smoothly into both)
                let a = vec3f(0.0, 0.74, 0.40);
                let e = vec3f(0.0, 0.248, 0.186);
                let tt = clamp(dot(q - a, e) / dot(e, e), 0.0, 1.0);
                r = gz_about(q, a, a + e, mix(1.4, 1.1, smoothstep(0.0, 1.0, tt)));
                // (carried forward and low, the head no higher than the shoulders: not reared up like a horse's)
                r = gz_cat_neck(r, a);
                r.z += 0.06;
            } else if (part == 2u) {
                let o = vec3f(0.0, 0.93, 0.55);
                let ax = vec3f(0.0, -0.24, 0.97);
                let d = q - o;
                let al = dot(d, ax);
                // (the muzzle cut short and kept broad)
                let m = smoothstep(0.09, 0.14, al);
                let al2 = select(al, 0.11 + (al - 0.11) * 0.4, al > 0.11);
                r = o + ax * al2 * 0.95 + (d - ax * al) * vec3f(1.35, 1.2, 1.2) * (1.0 + 0.5 * m);
                // (the skull round, not a box: drawn towards a ball behind the muzzle)
                let sc = o + ax * 0.055 + vec3f(0.0, 0.012, 0.0);
                let dv = r - sc;
                r = sc + dv / max(length(dv), 1e-4) * mix(length(dv), 0.102, 0.6 * smoothstep(0.15, 0.07, al));
                // (the ears: small and round, set wide)
                if (q.y > 0.985) { let e = vec3f(sign(q.x) * 0.075, 0.985, 0.57); r = e + vec3f(sign(q.x) * 0.02, -0.01, 0.0) + (r - e) * vec3f(0.55, 0.42, 0.55); }
                r = gz_cat_neck(r, vec3f(0.0, 0.74, 0.40));
                r.z += 0.06;
            } else if (part == 3u) {
                // (the tail: thin, as long again, hanging and then lifting at the tip)
                let a = vec3f(0.0, 0.73, -0.53);
                let e = vec3f(0.0, -0.42, -0.28);
                let t = clamp(dot(q - a, e) / dot(e, e), 0.0, 1.0);
                let c = a + e * t;
                r = a + e * t * 1.55 + (q - c) * 0.38 + vec3f(0.0, 0.12 * t * t * t, -0.06 * t * t * t);
            }
            r.y = gz_legs(r.y, 0.42, 0.86);
        }
    }
    return r;
}
// The normal `n` of the mesh at `q` carried through gz_shape (`c` = gz_shape(q)): the inverse transpose of its
// Jacobian, from forward differences, times n.
fn gz_shape_normal(q: vec3f, n: vec3f, c: vec3f, kind: u32, part: u32) -> vec3f {
    let e = 0.004;
    let jx = gz_shape(q + vec3f(e, 0.0, 0.0), kind, part) - c;
    let jy = gz_shape(q + vec3f(0.0, e, 0.0), kind, part) - c;
    let jz = gz_shape(q + vec3f(0.0, 0.0, e), kind, part) - c;
    let m = cross(jy, jz) * n.x + cross(jz, jx) * n.y + cross(jx, jy) * n.z;
    let det = dot(jx, cross(jy, jz));
    if (dot(m, m) < 1e-20 || abs(det) < 1e-14) { return n; }
    return normalize(m * sign(det));
}
// A big cat's neck and head pitched forward and down about the root of the neck (a, rest pose).
fn gz_cat_neck(p: vec3f, a: vec3f) -> vec3f {
    let d = p - a;
    let c = 0.966;
    let s = 0.259;
    return a + vec3f(d.x, d.y * c - d.z * s, d.y * s + d.z * c);
}
// How wary each kind is of the player: (starts to flee, fully fled, metres it runs)
fn gz_wary(kind: u32) -> vec3f {
    if (kind == 1u) { return vec3f(28.0, 12.0, 40.0); }
    if (kind == 2u || kind == 8u) { return vec3f(14.0, 6.0, 10.0); }
    if (kind >= 11u) { return vec3f(55.0, 25.0, 60.0); }
    if (kind == 5u || kind == 6u || kind == 7u) { return vec3f(26.0, 12.0, 35.0); }
    if (kind == 10u) { return vec3f(20.0, 8.0, 25.0); }
    return vec3f(22.0, 10.0, 30.0);
}
// How long an animal that fled the player stays off before it starts back (s)
fn gz_hold(sid: u32) -> f32 { return 30.0 + 40.0 * rand_u(sid * 113u + 17u); }

// How each kind runs from the player: x how hard it gets going (m/s²), y its top speed (m/s), z how hard it pulls up
fn gz_speed(kind: u32) -> vec3f {
    if (kind == 1u) { return vec3f(7.0, 14.0, 4.0); }
    if (kind == 2u || kind == 8u) { return vec3f(2.0, 4.5, 1.5); }
    if (kind >= 11u) { return vec3f(6.0, 12.0, 3.0); }
    if (kind == 5u || kind == 6u || kind == 7u) { return vec3f(5.0, 11.0, 3.0); }
    if (kind == 10u) { return vec3f(4.0, 6.0, 3.0); }
    return vec3f(6.0, 11.0, 3.5);
}
// A run of l metres from a stand, tau seconds in: how far it has got and how fast it goes (k: gz_speed). It gathers
// speed, holds it (if the run is long enough to reach it) and pulls up at the end.
fn gz_run_at(tau: f32, l: f32, k: vec3f) -> vec2f {
    if (l <= 1e-3 || tau <= 0.0) { return vec2f(0.0); }
    let vp = min(k.y, sqrt(2.0 * l * k.x * k.z / (k.x + k.z)));
    let t1 = vp / k.x;
    let d1 = 0.5 * vp * t1;
    let t3 = vp / k.z;
    let d3 = 0.5 * vp * t3;
    let t2 = max(l - d1 - d3, 0.0) / vp;
    if (tau < t1) { return vec2f(0.5 * k.x * tau * tau, k.x * tau); }
    if (tau < t1 + t2) { return vec2f(d1 + vp * (tau - t1), vp); }
    let u = min(tau - t1 - t2, t3);
    return vec2f(min(l - d3 + vp * u - 0.5 * k.z * u * u, l), max(vp - k.z * u, 0.0));
}
fn gz_run_time(l: f32, k: vec3f) -> f32 {
    if (l <= 1e-3) { return 0.0; }
    let vp = min(k.y, sqrt(2.0 * l * k.x * k.z / (k.x + k.z)));
    return vp / k.x + vp / k.z + max(l - 0.5 * vp * vp / k.x - 0.5 * vp * vp / k.z, 0.0) / vp;
}
// One flight from the player, times in seconds from now (negative: past): te when it was startled, trs when it broke
// into its run (after a moment frozen, watching), from s0 metres out along dir, tend when it pulled up, tout when
// the player went off again (1e9: still about), back 1 if it was startled again on its way back.
struct Flight { on: bool, te: f32, trs: f32, tend: f32, tout: f32, s0: f32, back: f32, dir: vec2f };
// How far out along its line an animal is at time t, and how fast it goes (negative: coming back): w its walk back
fn gz_flight_at(t: f32, f: Flight, run_d: f32, k: vec3f, hold: f32, w: f32) -> vec2f {
    if (!f.on) { return vec2f(0.0); }
    if (t < f.trs) { return vec2f(f.s0, 0.0); }
    if (t < f.tend) { return vec2f(f.s0, 0.0) + gz_run_at(t - f.trs, run_d - f.s0, k); }
    let calm = max(f.tout, f.tend) + hold;
    if (t < calm) { return vec2f(run_d, 0.0); }
    let s = run_d - w * (t - calm);
    if (s <= 0.0) { return vec2f(0.0); }
    return vec2f(s, -w * smoothstep(0.0, 1.0, t - calm));
}
// The player comes within reach at time te, from pe: a new flight, unless it is still off from the last one.
fn gz_startle(f0: Flight, te: f32, pe: vec2f, h: vec2f, run_d: f32, k: vec3f, hold: f32, w: f32, react: f32, hc: u32, jit: f32) -> Flight {
    var f = f0;
    if (f.on && te < max(f.tout, f.tend) + hold) { f.tout = 1e9; return f; }
    let s = gz_flight_at(te, f, run_d, k, hold, w).x;
    // (a fresh flight takes the line of its herd away from the player; one startled on the way back keeps its line)
    if (s < 0.05) { f.dir = fa_rot2(fa_flee(vec3f(h.x, 0.0, h.y), vec3f(pe.x, 0.0, pe.y), hc), jit); }
    f.back = select(0.0, 1.0, s >= 0.05);
    f.on = true;
    f.te = te;
    f.trs = te + react;
    f.s0 = s;
    f.tend = f.trs + gz_run_time(run_d - s, k);
    f.tout = 1e9;
    return f;
}
// A large animal's flight from the player, worked out afresh each frame from the renderer's record of where the
// player has walked and when (G.scare: oldest first, the player's place now last), taken as straight steps between
// those places: when the player came within gz_wary's reach of the animal's own place it was startled, and when
// they went off again (a wider reach) its wait to come back began. So it runs at its own pace, however fast the
// player came on, and stays where it ran to however the player moves about. Returns (in `face`) x, y the way it
// faces, z how much that rules its heading (0: its own), w how alarmed it still is; (in `run`) x, y its line, z how
// far out along it, w its speed (negative coming back).
struct FlightPose { face: vec4f, run: vec4f };
fn gz_flight(ipos: vec3f, cam_l: vec3f, trot: mat3x3f, kind: u32, sid: u32) -> FlightPose {
    var o: FlightPose;
    o.face = vec4f(0.0);
    o.run = vec4f(0.0);
    let wr = gz_wary(kind);
    let k = gz_speed(kind);
    let run_d = wr.z;
    let r_in = wr.x;
    let r_out = wr.x * 1.5 + 10.0;
    let hold = gz_hold(sid);
    let w = 0.8;
    let slow = kind == 2u || kind == 8u;
    let react = select(0.25 + 0.6 * rand_u(sid * 131u + 5u), 0.8 + 1.2 * rand_u(sid * 131u + 5u), slow);
    let hc = u32(i32(floor(ipos.x / 64.0)) + 4096) * 71u + u32(i32(floor(ipos.z / 64.0)) + 4096) * 6151u;
    let jit = (rand_u(sid * 67u + 3u) - 0.5) * 0.7;
    let h = ipos.xz;
    // (well away from everywhere the player has been: nothing to work out)
    let ball = G.scare[SCARE_N - 1u];
    if (ball.w < 0.0 || length(ipos - (cam_l + transpose(trot) * ball.xyz)) > ball.w + r_out + 60.0) { return o; }
    var f = Flight(false, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, vec2f(0.0, 1.0));
    var inside = false;
    var have = false;
    var pa = vec2f(0.0);
    var ta = 0.0;
    let back_rot = transpose(trot);
    for (var i = 0u; i < SCARE_N - 1u; i++) {
        let sc = G.scare[i];
        if (sc.w > 1e5) { break; }
        let pb = (cam_l + back_rot * sc.xyz).xz;
        let tb = -sc.w;
        if (!have) {
            have = true;
            if (length(pb - h) < r_in) { f = gz_startle(f, tb, pb, h, run_d, k, hold, w, react, hc, jit); inside = true; }
        } else {
            let e = pb - pa;
            let q = pa - h;
            let a = dot(e, e);
            if (a > 1e-6) {
                let b = dot(e, q);
                let c = dot(q, q);
                var s_at = 0.0;
                if (!inside) {
                    let dsc = b * b - a * (c - r_in * r_in);
                    if (dsc >= 0.0) {
                        let s1 = (-b - sqrt(dsc)) / a;
                        if (s1 >= 0.0 && s1 <= 1.0) {
                            f = gz_startle(f, mix(ta, tb, s1), pa + e * s1, h, run_d, k, hold, w, react, hc, jit);
                            inside = true;
                            s_at = s1;
                        }
                    }
                }
                if (inside) {
                    // (where the step leaves the wider reach; already outside it, where the step starts)
                    let dsc = b * b - a * (c - r_out * r_out);
                    let s2 = select(s_at, max((-b + sqrt(max(dsc, 0.0))) / a, s_at), dsc >= 0.0);
                    if (s2 <= 1.0) { f.tout = mix(ta, tb, s2); inside = false; }
                }
            }
        }
        pa = pb;
        ta = tb;
    }
    if (!f.on) { return o; }
    let sv = gz_flight_at(0.0, f, run_d, k, hold, w);
    let calm = max(f.tout, f.tend) + hold;
    // (it wheels round as it breaks into its run; startled on its way back it first stands facing home; it turns
    // for home once its wait is over, and once home goes back to its own heading)
    let wheel = smoothstep(f.trs - 0.15, f.trs + 0.35, 0.0);
    let turn = max(f.back * (1.0 - wheel), smoothstep(calm - 0.5, calm + 1.5, 0.0));
    let home = calm + run_d / w;
    let settle = 1.0 - smoothstep(home, home + 2.0, 0.0);
    let face = fa_rot2(f.dir, 3.1415927 * turn);
    let alarm = smoothstep(f.te - 0.2, f.te + 0.1, 0.0) * (1.0 - smoothstep(f.tend + 5.0, f.tend + 25.0, 0.0));
    o.face = vec4f(face, max(wheel, f.back) * settle, alarm);
    o.run = vec4f(f.dir, sv.x, sv.y);
    return o;
}
// A hunt, shared by the hunters and the herd they stalk (bits: fauna.rs hunt_bits): x where in its cycle (0..1),
// y 1 if this time it ends in a chase, z the cycle's length (s). Lying up, a slow stalk to half way, then (if it
// is a chase) a dash through the herd's place, and a walk back.
fn gz_hunt(bits: u32, t: f32) -> vec3f {
    let P = 150.0 + 90.0 * rand_u(bits * 31u + 7u);
    let q = t / P + rand_u(bits * 37u + 3u);
    let k = floor(q);
    let chase = step(rand_u(bits * 41u + u32(i32(k) & 0xffff) * 977u), 0.6);
    return vec3f(fract(q), chase, P);
}
// Whether a hunt's chase ends in a kill, one chase in five: x this cycle, y the cycle before (the carcass of the
// last one fades from the herd's place as the next begins). The prey is the herd's straggler (fauna.rs prey).
fn gz_kill(bits: u32, t: f32, chase: f32) -> vec2f {
    let P = 150.0 + 90.0 * rand_u(bits * 31u + 7u);
    let k = i32(floor(t / P + rand_u(bits * 37u + 3u)));
    let k0 = u32(k & 0xffff);
    let k1 = u32((k - 1) & 0xffff);
    let chase1 = step(rand_u(bits * 41u + k1 * 977u), 0.6);
    return vec2f(chase * step(rand_u(bits * 59u + k0 * 613u), 0.2), chase1 * step(rand_u(bits * 59u + k1 * 613u), 0.2));
}
// where the hunters are along their line at u: 0 their lying-up place, 1 the middle of the herd (after a kill they
// stay at the carcass, a little past the middle, until near the end of the cycle)
fn gz_stalk(u: f32, chase: f32, kill: f32) -> f32 {
    return (0.5 * smoothstep(0.22, 0.58, u) + chase * 0.8 * smoothstep(0.60, 0.645, u)) * (1.0 - smoothstep(mix(0.72, 0.89, kill), mix(0.97, 0.995, kill), u));
}
// how long the hunters feed at a kill at u (0..1)
fn gz_feed(u: f32, kill: f32) -> f32 { return kill * smoothstep(0.65, 0.69, u) * (1.0 - smoothstep(0.86, 0.89, u)); }
// how far the hunted herd has bolted at u (0..1 of its flight); after a kill it keeps off until the hunters leave
fn gz_bolt(u: f32, chase: f32, kill: f32) -> f32 {
    return chase * smoothstep(0.598, 0.65, u) * (1.0 - smoothstep(mix(0.74, 0.90, kill), mix(0.98, 1.0, kill), u));
}
// how far the ground climbs along an animal's way in its hunt, m (fauna.rs hunted: the yaw bits, which a large
// animal does not use): a hunter's from where it lies up to the middle of the herd, one of the herd's over its flight
fn gz_rise(packed: u32) -> f32 { return (f32((packed >> 6u) & 63u) - 32.0) * 0.25; }
// where the hunters lie up from the middle of their herd (fauna.rs hunt_bits), tile frame
fn gz_hunt_off(bits: u32) -> vec2f {
    let a = f32(bits >> 2u) / 32.0 * 6.2831853;
    return vec2f(cos(a), sin(a)) * (40.0 + 20.0 * f32(bits & 3u));
}
// the k-th random place of an animal: x, z in -1..1, y in 0..1
fn fa_pt(sid: u32, k: u32) -> vec3f {
    let h = sid * 2654435761u + k * 40503u;
    return vec3f(rand_u(h) * 2.0 - 1.0, rand_u(h + 1u), rand_u(h + 2u) * 2.0 - 1.0);
}

// lp: the vertex at the animal's size, before it is turned. ang: the instance's heading. d: metres to the camera.
// sun_h: sine of the sun's height here. maxd: the archetype's draw distance. fade 0 = not drawn.
fn fauna_pose(lp: vec3f, nn: vec3f, col: vec3f, uv: vec2f, code: u32, packed: u32, ipos: vec3f, sid: u32, scale: f32, ang: f32, d: f32, sun_h: f32, maxd: f32, cam: vec3f, fl: vec4f, wnd: vec4f, gp: vec2f, fv: vec4f, pl: vec4f) -> FaunaPose {
    var o: FaunaPose;
    o.p = lp; o.n = nn; o.color = col; o.fade = 0.0; o.glow = 0.0; o.pat = vec3f(0.0);
    let sp = code >> 5u;
    if (sp != ((packed >> 12u) & 7u)) { return o; }
    // (a falling leaf or a mote is drawn from part 15 of the butterfly's or firefly's mesh, and nothing else)
    let tiny = fauna_tiny(packed);
    if (tiny != ((code & 15u) == 15u)) { return o; }
    let far = select(fauna_far(sp, maxd), tiny_far(sp, maxd), tiny);
    if (d >= far) { return o; }
    let part = code & 15u;
    let tinted = (code & 16u) != 0u;
    let t = G.cam_pos.w;
    let r1 = rand_u(sid * 61u + 7u);
    let r2 = rand_u(sid * 67u + 3u);
    let r3 = rand_u(sid * 71u + 9u);
    let ph = r1 * 6.2831853;
    let rain = G.style.w;
    // (the place's own season and its winter snow: pl, fauna_vs)
    let snow = max(snow_lying(), pl.y);
    let sw = pl.x;
    // deep autumn to the end of winter
    let winter = smoothstep(2.3, 2.7, sw) * (1.0 - smoothstep(3.6, 3.95, sw));
    // the dry season of the tropics (fewer insects, the herds drawn to the water) and how cold the place is (where
    // it is cold the water freezes in winter and its birds leave, and the large animals wear their winter coats)
    let dry = smoothstep(0.1, 0.7, pl.z);
    let cold = pl.w;
    let day = smoothstep(-0.03, 0.10, sun_h);
    var here = 1.0;   // how many of them are about, 0..1: each animal has its own threshold
    var ys = 1.0;     // its size (a large animal's young are smaller)
    var p = lp;
    var n = nn;
    var a = ang;
    var off = vec3f(0.0);
    var c = col;
    var gone = 0.0;   // 0..1: fled out of sight
    var glow = 0.0;   // light of its own (a firefly's lantern), times the colour
    let lum = dot(col, vec3f(0.3, 0.5, 0.2));
    // the wind here: downwind in the tile's frame, times its strength, and the gust at this spot (0..1)
    let wdir = wnd.xyz;
    let wind_s = G.fog.w * (0.4 + 0.8 * wnd.w);
    if (tiny && sp == 0u) {
        // a falling leaf: lets go of the crown a few metres up, tumbles and swings from side to side on the way
        // down, carried downwind (further in a gust), lands and is gone (leaf_cycle in common.wgsl says when)
        // (the instance stands at the trunk and carries the tree's leaves: uv.x says which this one is)
        let sl = sid * 16u + u32(uv.x + 0.5) + 1u;
        let q1 = rand_u(sl * 61u + 7u);
        let q2 = rand_u(sl * 67u + 3u);
        let q3 = rand_u(sl * 71u + 9u);
        let lph = q1 * 6.2831853;
        let lc = leaf_cycle(sl, gp);
        here = lc.x;
        let f = lc.y;
        let ff = clamp(f / 0.85, 0.0, 1.0);
        let dur = 0.85 * lc.z;
        let hgt = 2.5 + 6.5 * q2;
        let tf = ff * dur;
        let drift = min(wind_s * 0.45 * tf, 3.2);
        // (where under the crown it lets go)
        let ra = rand_u(sl * 89u + 1u) * 6.2831853;
        let rd = 4.0 * sqrt(rand_u(sl * 91u + 5u));
        off = wdir * drift + vec3f(rd * cos(ra) + 0.30 * sin(tf * 2.1 + lph), hgt * (1.0 - ff) + 0.03, rd * sin(ra) + 0.30 * cos(tf * 1.6 + lph * 2.0));
        let tum = t * (2.2 + 2.5 * q3) + lph;
        let sz = smoothstep(0.0, 0.03, f) * (1.0 - smoothstep(0.80, 0.86, f)) * (1.3 + 0.8 * q1) * step(0.5, here);
        p = fa_rx(lp, tum) * sz;
        n = fa_rx(nn, tum);
        a = a + lph + 0.8 * sin(tf * 0.9 + lph);
        // its tree's autumn colour (bits 16-23: the hue of season_leaf), as the crown above shows it; the first to
        // fall in summer are yellowed green, and late in autumn more of them are brown
        let h = f32((packed >> 16u) & 255u) / 255.0;
        var pk = mix(vec3f(0.235, 0.165, 0.024), vec3f(0.220, 0.104, 0.024), smoothstep(0.0, 0.4, h));
        pk = mix(pk, vec3f(0.160, 0.046, 0.022), smoothstep(0.4, 0.72, h));
        pk = mix(pk, vec3f(0.150, 0.072, 0.024), smoothstep(0.72, 1.0, h));
        let brown = step(q3, 0.15 + 0.6 * smoothstep(2.1, 2.7, G.season.x));
        pk = mix(pk, vec3f(0.082, 0.052, 0.028), brown);
        let lin = mix(mix(vec3f(0.060, 0.090, 0.018), vec3f(0.150, 0.140, 0.030), q2), pk, smoothstep(1.45, 1.9, G.season.x));
        c = pow(lin * (0.85 + 0.3 * col.r), vec3f(1.0 / 2.2));
        o.pat = vec3f(0.0, 0.0, 40.0);
    } else if (tiny) {
        // a mote: pollen, seed fluff or dust, drifting downwind over a few metres and wandering on the way;
        // it is seen where the sun catches it (veg_shaded), so in a shaft of light under trees most of all
        here = mote_rate(wnd.w, sun_h);
        let s1 = t * (0.12 + 0.10 * r2) + ph;
        let u = fract(t * (0.10 + 0.22 * wind_s) / 5.0 + r1);
        off = wdir * (u - 0.5) * 5.0 + vec3f(0.7 * sin(s1) + 0.25 * sin(2.3 * s1 + ph), 0.25 + 1.9 * r3 + 0.25 * sin(1.3 * s1 + 2.0 * ph), 0.7 * cos(1.2 * s1 + ph) + 0.25 * sin(1.9 * s1));
        // (never smaller than about two pixels across, or it would fall between them; it fades in and out at the
        // ends of its drift)
        p = lp * smoothstep(0.0, 0.12, u) * (1.0 - smoothstep(0.88, 1.0, u)) * max(1.0, d * 0.0013 / 0.0025);
        c = vec3f(0.92, 0.88, 0.76);
        o.pat = vec3f(0.0, 0.0, 50.0);
    } else if (sp == 0u) {
        // butterfly: wanders over a few metres of meadow, never straight, wings beating about nine times a second
        here = day * (1.0 - smoothstep(0.05, 0.30, rain)) * (1.0 - winter) * (1.0 - smoothstep(0.02, 0.2, snow)) * (1.0 - 0.7 * dry);
        let w = 0.32 + 0.22 * r2;
        let s1 = t * w + ph;
        let R = 1.2 + 1.3 * r3;
        off = vec3f(R * (sin(s1) + 0.45 * sin(2.3 * s1 + 1.7 * ph)), 0.0, R * (cos(1.31 * s1 + ph) + 0.45 * sin(1.9 * s1 + 0.6)));
        let vel = vec2f(cos(s1) + 1.035 * cos(2.3 * s1 + 1.7 * ph), -1.31 * sin(1.31 * s1 + ph) + 0.855 * cos(1.9 * s1 + 0.6));
        a = fa_head(vel);
        let f = t * (50.0 + 16.0 * r2) + ph * 5.0;
        off.y = 0.85 + 0.35 * sin(0.9 * s1 + 2.0 * ph) + 0.06 * sin(t * 6.1 + ph * 3.0) + 0.035 * sin(t * 9.7 + ph) + 0.012 * cos(f);
        if (part != 0u) {
            let th = mix(-0.30, 1.25, 0.5 + 0.5 * sin(f));
            let sg = sign(lp.x);
            p = vec3f(lp.x * cos(th), lp.y + abs(lp.x) * sin(th), lp.z);
            n = vec3f(-sg * sin(th), cos(th), 0.0);
        }
        if (tinted) {
            // whites, yellows, orange with dark tips, small blues, browns
            let k = rand_u(sid * 79u + 11u);
            var base = vec3f(0.82, 0.82, 0.74);
            var edge = vec3f(0.30, 0.30, 0.28);
            if (k > 0.30) { base = vec3f(0.80, 0.66, 0.10); edge = vec3f(0.22, 0.16, 0.04); }
            if (k > 0.52) { base = vec3f(0.78, 0.33, 0.05); edge = vec3f(0.04, 0.03, 0.02); }
            if (k > 0.72) { base = vec3f(0.22, 0.38, 0.78); edge = vec3f(0.05, 0.06, 0.12); }
            if (k > 0.86) { base = vec3f(0.34, 0.21, 0.11); edge = vec3f(0.10, 0.06, 0.03); }
            c = mix(edge, base, smoothstep(0.25, 0.60, col.r));
        }
    } else if (sp == 1u) {
        // dragonfly: hangs in the air, darts a few metres, hangs again
        here = day * (1.0 - smoothstep(0.05, 0.30, rain)) * (1.0 - winter) * (1.0 - smoothstep(0.02, 0.2, snow)) * (1.0 - 0.7 * dry);
        let q = t / (1.4 + r2) + ph;
        let k = u32(floor(q));
        let f = fract(q);
        let ext = vec3f(2.4, 0.6, 2.4);
        let pa = fa_pt(sid, k) * ext;
        let pb = fa_pt(sid, k + 1u) * ext;
        let pc = fa_pt(sid, k + 2u) * ext;
        off = mix(pb, pc, smoothstep(0.62, 1.0, f)) + vec3f(0.0, 0.30 + 0.02 * sin(t * 11.0 + ph), 0.0);
        a = fa_head(mix(normalize(pb.xz - pa.xz + vec2f(1e-4, 0.0)), normalize(pc.xz - pb.xz + vec2f(1e-4, 0.0)), smoothstep(0.50, 0.70, f)));
        if (part != 0u) {
            // (far faster than the frame rate: what one sees is a flicker)
            let th = 0.45 * sin(t * 230.0 + uv.x * 2.0 + ph);
            let sg = sign(lp.x);
            p = vec3f(lp.x * cos(th), lp.y + abs(lp.x) * sin(th), lp.z);
            n = vec3f(-sg * sin(th), cos(th), 0.0);
        }
        if (tinted) {
            let k2 = rand_u(sid * 79u + 11u);
            if (k2 > 0.45) { c = vec3f(0.58, 0.08, 0.05); }
            if (k2 > 0.75) { c = vec3f(0.16, 0.40, 0.10); }
        }
    } else if (sp == 2u) {
        // firefly: drifts slowly a metre or two above the grass at dusk and at night in summer, and flashes:
        // a short glow every few seconds, each to its own rhythm
        let dusk = 1.0 - smoothstep(-0.03, 0.05, sun_h);
        let summer = smoothstep(0.55, 0.85, sw) * (1.0 - smoothstep(1.75, 2.1, sw));
        here = dusk * summer * (1.0 - smoothstep(0.05, 0.3, rain)) * (1.0 - smoothstep(0.02, 0.2, snow)) * (1.0 - 0.8 * dry);
        let s1 = t * (0.10 + 0.08 * r2) + ph;
        off = vec3f(1.6 * sin(s1) + 0.5 * sin(2.7 * s1 + ph), 0.5 + 1.1 * r3 + 0.35 * sin(0.8 * s1 + 2.0 * ph), 1.6 * cos(1.3 * s1 + ph) + 0.5 * sin(2.1 * s1));
        a = fa_head(vec2f(cos(s1), -1.3 * sin(1.3 * s1 + ph)));
        let x = fract(t / (2.2 + 3.0 * r2) + ph);
        let flash = smoothstep(0.0, 0.05, x) * (1.0 - smoothstep(0.18, 0.42, x));
        if (part == 1u) {
            glow = 60.0 * flash + 0.3;
            // (the lantern swells with the flash, as a light seen at night does, and is never drawn smaller than
            // about a pixel and a half across, or a distant one would flicker in and out between the pixels)
            let piv = vec3f(0.0, -0.002, -0.006) * scale;
            p = piv + (p - piv) * (0.5 + 1.1 * flash) * max(1.0, d * 0.0013 / 0.008);
        }
    } else if (sp == 7u) {
        // small fish: a shoal hangs in the shallows, then darts together to a new spot a metre or two off;
        // each fish keeps its own place in it. From the player they dart away.
        // (under the ice where the winter is cold)
        here = 1.0 - winter * mix(0.7, 1.0, cold);
        let sh = u32(i32(floor(ipos.x / 6.0)) + 4096) * 73u + u32(i32(floor(ipos.z / 6.0)) + 4096) * 9176u;
        let q = t / (2.5 + 2.0 * rand_u(sh)) + rand_u(sh + 1u) * 9.0 + r1 * 0.12;
        let k = u32(floor(q));
        let f = fract(q);
        let pa = fa_pt(sh, k).xz * 1.4;
        let pb = fa_pt(sh, k + 1u).xz * 1.4;
        let pc = fa_pt(sh, k + 2u).xz * 1.4;
        let m = smoothstep(0.0, 0.18, f);
        off = vec3f(mix(pa.x, pb.x, m), 0.04 * sin(t * 0.7 + ph), mix(pa.y, pb.y, m));
        let hd = mix(normalize(pb - pa + vec2f(1e-4, 0.0)), normalize(pc - pb + vec2f(1e-4, 0.0)), smoothstep(0.75, 1.0, f));
        a = fa_head(hd) + 0.15 * sin(t * 0.9 + ph * 3.0);
        let fl = smoothstep(5.0, 2.0, d);
        let aw = fa_rot2(fa_flee(ipos, cam, sh), (r2 - 0.5) * 0.5);
        off += vec3f(aw.x, -0.1, aw.y) * 3.5 * fl;
        a = fa_head(mix(fa_dir(a), aw, smoothstep(0.0, 0.2, fl)));
        let dart = (1.0 - smoothstep(0.0, 0.18, abs(f - 0.09) * 2.0)) + fl;
        if (part == 1u) {
            let piv = vec3f(0.0, 0.0, uv.y) * scale;
            let wag = (0.25 + 0.45 * min(dart, 1.0)) * sin(t * (6.0 + 20.0 * min(dart, 1.0)) + ph * 5.0);
            p = fa_ry(p - piv, wag) + piv;
            n = fa_ry(n, wag);
        }
        if (tinted) {
            // (from above one sees the dark back: the silver flank only from the side)
            let k2 = rand_u(sh * 7u + 3u);
            c = col * select(vec3f(1.0), vec3f(1.05, 1.0, 0.82), k2 > 0.5);
        }
    } else if (sp == 3u) {
        // ground bird: a few hops to a new spot, then it pecks or looks about
        here = smoothstep(-0.08, 0.03, sun_h) * (1.0 - 0.7 * smoothstep(0.1, 0.5, rain)) * (1.0 - smoothstep(0.25, 0.6, snow));
        let q = t * (0.20 + 0.12 * r2) + ph;
        let k = u32(floor(q));
        let f = fract(q);
        let pa = fa_pt(sid, k).xz * 0.45;
        let pb = fa_pt(sid, k + 1u).xz * 0.45;
        let pc = fa_pt(sid, k + 2u).xz * 0.45;
        let m = smoothstep(0.0, 0.22, f);
        off = vec3f(mix(pa.x, pb.x, m), 0.03 * scale * abs(sin(m * 9.42478)), mix(pa.y, pb.y, m));
        let pecks = rand_u(sid * 83u + k) < 0.65;
        let stay = smoothstep(0.25, 0.35, f) * (1.0 - smoothstep(0.78, 0.88, f));
        // (it turns to the next hop before it makes it, not in one frame)
        let hd = mix(normalize(pb - pa + vec2f(1e-4, 0.0)), normalize(pc - pb + vec2f(1e-4, 0.0)), smoothstep(0.86, 1.0, f));
        a = fa_head(hd) + select(0.7 * sin(t * 1.9 + ph) * stay, 0.0, pecks);
        // the player: from a few metres off the bird flies up and away, and is gone by the time one is there
        let fl = smoothstep(6.5, 2.8, d);
        let aw = fa_flee(ipos, cam, sid);
        if (fl > 0.0) {
            let side = vec2f(-aw.y, aw.x) * (r2 - 0.5) * 6.0;
            off += vec3f((aw * 13.0 + side).x * fl, smoothstep(0.0, 0.12, fl) * (0.4 + 4.5 * fl) + 0.06 * sin(t * 9.0 + ph) * fl, (aw * 13.0 + side).y * fl);
            a = fa_head(mix(fa_dir(a), aw, smoothstep(0.0, 0.1, fl)));
            gone = smoothstep(0.72, 1.0, fl);
        }
        let wing = smoothstep(0.0, 0.08, fl);
        if (part == 1u && pecks) {
            let x = clamp((f - 0.30) / 0.62, 0.0, 1.0);
            let s = sin(x * 9.42478);
            let piv = vec3f(0.0, uv.x, uv.y) * scale;
            let pk = 0.95 * s * s * (1.0 - wing);
            p = fa_rx(p - piv, pk) + piv;
            n = fa_rx(n, pk);
        }
        if (part >= 2u) {
            // folded into the body on the ground; spread and beating about fifteen times a second in the air
            let root = vec3f(sign(lp.x) * 0.02, 0.095, 0.0) * scale;
            let th = sign(lp.x) * (0.25 + 0.85 * sin(t * 95.0 + ph * 7.0));
            p = root + fa_rz((p - root) * wing, th);
            n = fa_rz(n, th);
        }
        if (tinted) {
            // a flock is of one kind: sparrow-brown as built, dove grey, or dark as a starling
            let fk = rand_u(u32(i32(floor(ipos.x / 24.0)) + 4096) * 73u + u32(i32(floor(ipos.z / 24.0)) + 4096) * 9176u);
            if (fk > 0.45) { c = mix(col, vec3f(lum) * vec3f(1.05, 1.12, 1.25), 0.85); }
            if (fk > 0.72) { c = col * vec3f(0.30, 0.32, 0.38); }
        }
    } else if (sp == 4u) {
        // duck: rides the water head to wind, drifts, turns its head, now and then dips it
        // (gone from cold country in winter, where the water freezes)
        here = (1.0 - smoothstep(0.35, 0.8, snow)) * (1.0 - winter * mix(0.6, 1.0, cold));
        off = vec3f(1.3 * sin(t * 0.06 + ph), 0.012 * sin(t * 1.4 + ph * 4.0), 1.3 * sin(t * 0.045 + ph * 2.3));
        a = 1.9075 + (r2 - 0.5) * 0.9 + 0.3 * sin(t * 0.13 + ph * 3.0);
        // the player: ducks paddle off from a dozen metres, and about a third take wing and leave
        let fl = smoothstep(13.0, 5.0, d);
        let aw = fa_flee(ipos, cam, sid);
        let flush = rand_u(sid * 97u + 1u) < 0.35;
        let wary = smoothstep(0.0, 0.15, fl);
        var up = 0.0;
        if (fl > 0.0) {
            a = fa_head(mix(fa_dir(a), aw, wary));
            if (flush) {
                up = smoothstep(0.15, 1.0, fl);
                off += vec3f(aw.x * (3.0 * fl + 16.0 * up), 6.0 * up * up + 0.25 * smoothstep(0.15, 0.3, fl), aw.y * (3.0 * fl + 16.0 * up));
                gone = smoothstep(0.75, 1.0, fl);
            } else {
                off += vec3f(aw.x * 9.0 * fl, 0.0, aw.y * 9.0 * fl);
            }
        }
        if (part == 1u) {
            let piv = vec3f(0.0, uv.x, uv.y) * scale;
            let dab = smoothstep(0.86, 0.95, sin(t * 0.21 + ph * 5.0)) * (1.0 - wary);
            let turn = 0.7 * sin(t * 0.37 + ph * 7.0) * (1.0 - dab) * (1.0 - wary);
            p = fa_rx(fa_ry(p - piv, turn), dab * 1.2) + piv;
            n = fa_rx(fa_ry(n, turn), dab * 1.2);
        }
        if (part >= 2u) {
            let wing = select(0.0, smoothstep(0.1, 0.2, fl), flush);
            let root = vec3f(sign(lp.x) * 0.07, 0.10, 0.0) * scale;
            let th = sign(lp.x) * (0.2 + 0.9 * sin(t * 50.0 + ph * 7.0));
            p = root + fa_rz((p - root) * wing, th);
            n = fa_rz(n, th);
        }
        let roll = 0.045 * sin(t * 1.15 + ph * 2.0) * (1.0 - step(0.01, up));
        p = fa_rz(p, roll);
        n = fa_rz(n, roll);
        // half of them are hens: buff brown, every feather dark-centred (a mottle per vertex), a darker crown and
        // back, no collar
        if (tinted && rand_u(sid * 89u + 5u) < 0.5) {
            let q = lp / scale;
            // (a per-vertex mottle: too coarse to read as feathers, it only breaks up the flat brown)
            let mot = rand_u(u32(i32(floor(q.x * 70.0)) + 512) * 73u + u32(i32(floor(q.y * 70.0)) + 512) * 151u + u32(i32(floor(q.z * 70.0)) + 512) * 997u);
            c = mix(vec3f(0.40, 0.34, 0.27), vec3f(0.24, 0.195, 0.145), smoothstep(0.02, 0.11, q.y)) * (0.80 + 0.35 * mot);
            c = mix(c, vec3f(0.17, 0.13, 0.09), smoothstep(0.200, 0.215, q.y) * step(q.z, 0.215));
            if (q.z > 0.215 && q.y < 0.185) { c = vec3f(0.50, 0.36, 0.16); } // the bill: dull orange, dark saddle
        }
    } else if (sp == 5u) {
        // heron: stands and waits; only the neck moves
        here = (1.0 - smoothstep(0.15, 0.5, snow)) * (1.0 - winter * mix(0.8, 1.0, cold));
        if (part == 1u) {
            let piv = vec3f(0.0, uv.x, uv.y) * scale;
            let turn = 0.5 * sin(t * 0.19 + ph);
            let nod = 0.08 + 0.10 * sin(t * 0.31 + ph * 2.0);
            p = fa_rx(fa_ry(p - piv, turn), nod) + piv;
            n = fa_rx(fa_ry(n, turn), nod);
        }
        // a third are egrets
        if (tinted && rand_u(sid * 89u + 5u) < 0.35) { c = mix(col, vec3f(0.88, 0.88, 0.85), 0.9); }
    } else {
        // the large animals, all on the deer rig, drawn with one of three builds (gz_rig): grazers graze with the
        // head down for a while, then look up; every so often they take a few slow steps to fresh grass; the tail
        // flicks. Hunters stand and look about, and stalk and chase the herd they lie up by (gz_hunt).
        let kind = (packed >> 15u) & 15u;
        let rig = gz_rig(kind);
        let bison = rig == 2u;
        let hunter = rig == 3u;
        let q0 = lp / scale;
        // what only some wear: antlers on four stags in ten (most caribou, of either sex), horns on the bison build,
        // most gazelles and every mountain goat, a beard on the bison build
        let horned = rand_u(sid * 97u + 1u);
        let antlered = (kind == 0u && horned < 0.4) || ((kind == 3u || kind == 4u) && horned < 0.5) || (kind == 9u && horned < 0.85);
        // Spring: some herds have young at heel (fauna.rs `young` puts each at an adult's side and marks it in its
        // position's y). It comes in with the births in spring, small, and grows through the summer and the autumn;
        // from late winter until the next spring's births it is not about
        let young = !hunter && (bitcast<u32>(ipos.y) & 1u) == 1u;
        if (young) {
            here = smoothstep(0.15, 0.45, sw) * (1.0 - smoothstep(3.45, 3.85, sw));
            ys = mix(0.45, 0.9, smoothstep(0.3, 3.2, sw));
        }
        // the dry season of the tropics: the savanna's herds draw in to the water. Herds away from it leave, those
        // by it stay, and more come in to it (fauna.rs marks which a herd is in its position's z: 0 away, 1 by the
        // water, 2 come in for the dry season only)
        if (kind == 1u || kind == 5u || kind == 6u) {
            let wf = bitcast<u32>(ipos.z) & 3u;
            if (wf == 0u) { here *= 1.0 - 0.75 * dry; } else if (wf == 2u) { here *= dry; }
        }
        if ((part == 8u && (!antlered || young)) || ((part == 9u || part == 11u) && !bison) || (part == 10u && (!((kind == 1u && horned < 0.85) || kind == 10u) || young))) { return o; }
        // (whose build a piece is rides in the pivot's height: + 10 the deer's, + 20 the bison's, + 30 the hunter's)
        let km = floor(uv.x / 10.0);
        let uvp = vec2f(uv.x - km * 10.0, uv.y);
        if (km != f32(rig)) { return o; }
        p = gz_shape(q0, kind, part) * scale;
        // (a big cat is the hunters' mesh drawn much broader and rounder: its normals bent the same way, or the light
        // falls on it as on the slim wolf's and every face of the mesh shows)
        if (kind == 12u && !(part == 2u && q0.y > 0.97)) { n = gz_shape_normal(q0, nn, p / scale, kind, part); }
        if (bison) {
            var wool = gz_bison_wool(q0, part) * select(1.0, select(2.0, 0.0, kind == 6u), kind != 2u);
            if (kind == 8u && (part == 12u || part == 1u)) {
                // (a musk-ox is shaggy all over, the guard hair longest in the skirt)
                let h = rand_u(u32(i32(floor(q0.x * 300.0)) + 4096) * 73u + u32(i32(floor(q0.y * 300.0)) + 4096) * 151u + u32(i32(floor(q0.z * 300.0)) + 4096) * 997u + 31u);
                wool = 0.015 + (0.035 + 0.05 * smoothstep(0.8, 0.55, q0.y)) * (h * h * 1.3 - 0.1);
            }
            p += nn * wool * scale;
        }
        if (kind == 10u && (part == 0u || part == 1u || (part >= 4u && q0.y > 0.35))) {
            // (a mountain goat's shaggy white coat: long under the belly, in the pantaloons and the beard)
            let h = rand_u(u32(i32(floor(q0.x * 300.0)) + 4096) * 73u + u32(i32(floor(q0.y * 300.0)) + 4096) * 151u + u32(i32(floor(q0.z * 300.0)) + 4096) * 997u);
            p += nn * scale * (0.012 + 0.03 * smoothstep(0.8, 0.62, q0.y)) * (h * 1.2 + 0.2);
        }
        // (the winter coat of the deer, elk, caribou, bison, musk-oxen and wolves of cold country: thicker, and
        // greyer and paler below)
        let wcoat = winter * cold * select(0.0, 1.0, kind == 0u || kind == 2u || kind == 3u || kind == 8u || kind == 9u || kind == 11u);
        if (wcoat > 0.0 && (part == 0u || part == 1u || part == 12u)) { p += nn * scale * 0.03 * wcoat * smoothstep(0.3, 0.6, q0.y); }
        var graze = smoothstep(-0.15, 0.15, sin(t * 0.09 + ph) + (r2 - 0.5) * 1.2);
        if (bison) { graze = max(graze, 0.35); }
        if (hunter) { graze = 0.0; }
        // the walk: a new spot a metre or two off every 15 to 30 s, reached in a few unhurried steps
        let wq = t / (15.0 + 15.0 * r2) + ph;
        let wk = u32(floor(wq));
        let wf = fract(wq);
        let wa = fa_pt(sid, wk).xz * 1.6;
        let wb = fa_pt(sid, wk + 1u).xz * 1.6;
        let wc = fa_pt(sid, wk + 2u).xz * 1.6;
        let wm = smoothstep(0.0, 0.24, wf);
        off = vec3f(mix(wa.x, wb.x, wm), 0.0, mix(wa.y, wb.y, wm));
        var walk = smoothstep(0.0, 0.03, wf) * (1.0 - smoothstep(0.20, 0.25, wf));
        a = fa_head(mix(normalize(wb - wa + vec2f(1e-4, 0.0)), normalize(wc - wb + vec2f(1e-4, 0.0)), smoothstep(0.80, 1.0, wf)));
        // the player: heads come up and turn to watch; nearer, the animal is startled. It freezes for a moment with its
        // head up, wheels round and runs (a deer with its white tail raised), gathering speed over a few strides,
        // slows and stops a fair way off; antelope keep a wider distance in the open; bison only trot off a little;
        // hunters keep well clear. How far it has got, how fast it is going and which way it faces come from
        // fl/fv (fauna_vs gz_flight: worked out from where the player has walked and when), so the flight runs at
        // the animal's own pace however fast the player comes on. It stays off while the player is about, then
        // turns and comes back at a walk.
        let aw = fa_away(ipos, cam);
        let wr = gz_wary(kind);
        var al = max(smoothstep(wr.x + 18.0, wr.x + 4.0, d), fl.w);
        let spd = abs(fv.w);
        let out = clamp(fv.z / wr.z, 0.0, 1.0);
        var fled = fl.z;
        var run = smoothstep(0.3, 0.6, spd / gz_speed(kind).y) * smoothstep(1.5, 3.0, spd);
        var face = fl.xy;
        var flee = fv.xy * fv.z;
        walk = max(walk * (1.0 - fled), smoothstep(0.1, 0.5, spd) * (1.0 - run));
        let jit = (r2 - 0.5) * 0.7;
        var hunting = 0.0;
        var feed = 0.0;
        var lie = 0.0;
        // (the herd's straggler, which a chase that ends in a kill runs down: fauna.rs prey marks it in its position)
        let prey = !hunter && (bitcast<u32>(ipos.x) & 1u) == 1u;
        let hb = (packed >> 19u) & 127u;
        if (hb != 0u) {
            // a hunt: the hunters creep up and (if it comes to it) dash in; their herd looks up, then bolts away from
            // them, and drifts back once they have gone back to where they lie up
            let hu = gz_hunt(hb, t);
            let kl = gz_kill(hb, t, hu.y);
            let ho = gz_hunt_off(hb);
            let hd = normalize(ho);
            let dt_u = 0.25 / hu.z;
            var hm = vec2f(0.0);
            var hv = 0.0;
            if (hunter) {
                let s0 = gz_stalk(hu.x, hu.y, kl.x);
                hm = -ho * s0;
                off.y += gz_rise(packed) * s0;
                hv = length(ho) * (s0 - gz_stalk(hu.x - dt_u, hu.y, kl.x)) / 0.25;
                // (creeping, the body low and the head forward; facing the herd at rest; crouched over a kill)
                feed = gz_feed(hu.x, kl.x);
                hunting = max(smoothstep(0.2, 0.25, hu.x) * (1.0 - smoothstep(0.58, 0.6, hu.x)), feed);
                face = mix(face, select(hd, -hd, hv >= 0.0), step(0.02, abs(hv)) * (1.0 - fled));
                if (abs(hv) < 0.02) { a = mix(a, fa_head(-hd), 0.8 * (1.0 - fled)); }
            } else if (prey && kl.x > 0.5) {
                // the straggler, run down: it bolts the way the herd does but the hunters reach it a little past the
                // herd's middle, where it goes down and lies until they leave, then fades (and is back in the herd,
                // fading in, as the next cycle starts)
                let fr = 0.3 * length(ho);
                let v0 = smoothstep(0.598, 0.645, hu.x);
                hm = -hd * fr * v0;
                off.y += gz_rise(packed) * (fr / 45.0) * v0;
                hv = fr * (v0 - smoothstep(0.598, 0.645, hu.x - dt_u)) / 0.25;
                al = max(al, smoothstep(0.50, 0.58, hu.x));
                face = mix(face, -hd, step(0.02, abs(hv)) * (1.0 - fled));
                lie = smoothstep(0.638, 0.668, hu.x);
                gone = max(gone, smoothstep(0.86, 0.90, hu.x));
            } else {
                let hj = fa_rot2(-hd, jit * 0.8);
                let b0 = gz_bolt(hu.x, hu.y, kl.x);
                hm = hj * 45.0 * b0;
                off.y += gz_rise(packed) * b0;
                hv = 45.0 * (b0 - gz_bolt(hu.x - dt_u, hu.y, kl.x)) / 0.25;
                al = max(al, smoothstep(0.50, 0.58, hu.x) * (1.0 - smoothstep(mix(0.78, 0.92, kl.x), mix(0.86, 0.98, kl.x), hu.x)));
                face = mix(face, select(-hj, hj, hv >= 0.0), step(0.02, abs(hv)) * (1.0 - fled));
            }
            off += vec3f(hm.x, 0.0, hm.y);
            let hr = smoothstep(2.0, 3.5, abs(hv));
            run = max(run, hr);
            walk = max(walk, smoothstep(0.1, 0.4, abs(hv)) * (1.0 - hr));
            fled = max(fled, step(0.1, abs(hv)));
        }
        // (deer, small deer and hunters slip out of sight into cover; the herds of the open stay in view)
        if (kind == 0u || kind == 3u || kind == 4u || hunter) { gone = max(gone, smoothstep(0.7, 1.0, out)); }
        if (prey && hb != 0u) {
            let hu0 = gz_hunt(hb, t);
            gone = max(gone, gz_kill(hb, t, hu0.y).y * (1.0 - smoothstep(0.0, 0.04, hu0.x)));
        }
        // (off where it ran to, once over its fright, it puts its head down again)
        let settled = step(0.999, out) * (1.0 - smoothstep(0.0, 0.3, spd)) * (1.0 - fl.w);
        graze *= 1.0 - max(al, fled * (1.0 - settled));
        a = fa_head(normalize(mix(fa_dir(a), face, fled) + face * 1e-3));
        off += vec3f(flee.x, 0.0, flee.y);
        // the gaits: a walk (each leg in turn) and a bound (forelegs together, hind legs together, the body rocking)
        let gp = t * select(select(2.1, 1.5, bison), 2.4, hunter) + ph;
        let wp = t * select(0.95, 1.2, hunter) + ph;
        let step_ = walk * (1.0 - run);
        off.y += select(select(0.30, 0.10, bison), 0.12, hunter) * scale * run * abs(sin(gp * 3.14159));
        // (a hunter on the stalk goes low)
        off.y -= 0.10 * scale * hunting;
        var look = wrap_pi(fa_head(-aw) - a);
        look = clamp(look, -1.3, 1.3) * al * (1.0 - run);
        if (part == 1u || part == 2u || (part >= 8u && part <= 11u)) {
            if (part != 1u) {
                // the head hinges at the poll, so the muzzle points at the grass and not back between the legs
                var poll = gz_shape(vec3f(0.0, 1.26, 0.69), kind, 1u);
                if (bison) { poll = gz_shape(vec3f(0.0, 0.90, 1.00), kind, 1u); }
                if (hunter) { poll = gz_shape(vec3f(0.0, 0.93, 0.56), kind, 1u); }
                poll *= scale;
                // (a bison carries its great head with the face near upright)
                let pd = select(-1.30 * graze, -0.6 * graze - select(0.0, 0.22, kind == 2u), bison);
                p = fa_rx(p - poll, pd) + poll;
                n = fa_rx(n, pd);
            }
            let piv = gz_shape(vec3f(0.0, uvp.x, uvp.y), kind, 1u) * scale;
            let turn = (1.0 - graze) * 0.6 * sin(t * 0.23 + ph * 3.0) * (1.0 - al) + look;
            var down = 2.25 * graze + (1.0 - graze) * 0.10 * sin(t * 0.4 + ph) * (1.0 - al) - 0.25 * run - 0.3 * step_ * (1.0 - graze);
            // (a deer carries its neck leaning forward, the head out in front of the chest, not stacked over it)
            if (rig == 1u && kind != 1u && kind != 5u && kind != 7u) { down += (0.30 + 0.2 * step_) * (1.0 - graze); }
            // (a bison carries its head low already: it only has to drop it to the grass, or lift it a little)
            if (bison) { down = 0.9 * graze + (1.0 - graze) * (0.06 * sin(t * 0.4 + ph) * (1.0 - al) - 0.18 * al) - 0.15 * run; }
            // (a hunter carries its head level, lower on the stalk)
            if (hunter) { down = 0.10 * sin(t * 0.3 + ph) * (1.0 - al) + 0.35 * hunting + 0.1 * run + 0.55 * feed; }
            // (a big cat walks with its head low, nodding at each step)
            if (kind == 12u) { down += step_ * (0.10 + 0.07 * sin(wp * 12.566371)); }
            // (a deer's neck bends rather than hinges: its foot, deep in the shoulders, keeps the chest's line and the
            // turn grows up the neck, so the foot never swings out of the chest in a hard edge; grazing it swings
            // down whole. The bison's short neck hinges.)
            var bend = 1.0;
            if (part == 1u && rig == 1u) { bend = smoothstep(0.04, 0.42, dot(q0 - vec3f(0.0, 0.86, 0.34), vec3f(0.0, 0.764, 0.645))); }
            let dn_a = down * mix(bend, 1.0, graze);
            let tn_a = turn * bend;
            p = fa_ry(fa_rx(p - piv, dn_a), tn_a) + piv;
            n = fa_ry(fa_rx(n, dn_a), tn_a);
        } else if (part == 3u) {
            let piv = gz_shape(vec3f(0.0, uvp.x, uvp.y), kind, 3u) * scale;
            let fk = sin(t * 8.0 + ph) * smoothstep(0.6, 0.9, sin(t * 0.6 + ph * 2.0)) * (1.0 - al) * select(1.0, 0.25, hunter);
            p.x += (piv.y - p.y) * 0.8 * fk;
            // (raised when alarmed: the white flag of a deer; a hunter's tail streams out behind at a run)
            var flag = select(-1.9 * max(run, 0.5 * al), 0.0, bison || kind == 5u || kind == 7u);
            if (hunter) { flag = -1.0 * run - 0.3 * hunting; }
            p = fa_rx(p - piv, flag) + piv;
            n = fa_rx(n, flag);
        } else if (part >= 4u && part <= 7u) {
            let hind = part >= 6u;
            let right = (part & 1u) == 1u;
            let bound = sin((gp + select(0.0, 0.5, hind) + select(0.0, 0.09, right)) * 6.2831853);
            // (walk: left hind, left fore, right hind, right fore, a quarter apart)
            let walk_ph = select(0.25, 0.0, hind) + select(0.0, 0.5, right);
            // (a big cat walks loose and long-striding, the paws lifted high)
            let cat_w = select(1.0, 1.35, kind == 12u);
            let sw = run * select(0.75, 0.45, bison) * bound + step_ * 0.32 * cat_w * sin((wp + walk_ph) * 6.2831853);
            // the knee (fore) or hock (hind) folds as the leg comes forward: the hoof back and up, or forward
            let fold = run * max(0.0, cos((gp + select(0.0, 0.5, hind) + select(0.0, 0.09, right)) * 6.2831853)) + step_ * 0.6 * cat_w * cat_w * max(0.0, cos((wp + walk_ph) * 6.2831853)) + 0.35 * hunting;
            var kn = select(vec2f(0.38, 0.0), vec2f(0.44, -0.10), hind);
            var lz = select(0.36, -0.40, hind);
            if (bison) { kn = select(vec2f(0.34, 0.0), vec2f(0.36, -0.10), hind); lz = select(0.52, -0.62, hind); }
            if (hunter) { kn = select(vec2f(0.30, 0.0), vec2f(0.27, -0.08), hind); lz = select(0.33, -0.40, hind); }
            let kz = lz + kn.y;
            let kp = gz_shape(vec3f(q0.x, kn.x, kz), kind, part) * scale;
            let kw = smoothstep(kn.x + 0.03, kn.x - 0.03, q0.y);
            let ka = select(1.1, -0.9, hind) * fold * kw;
            p = fa_rx(p - kp, ka) + kp;
            n = fa_rx(n, ka);
            let piv = gz_shape(vec3f(0.0, uvp.x, uvp.y), kind, part) * scale;
            p = fa_rx(p - piv, sw) + piv;
            n = fa_rx(n, sw);
        }
        // (a big cat's spine flexes as it walks: shoulders and hips swing to opposite sides)
        if (kind == 12u) {
            let fx = 0.07 * step_ * sin(wp * 6.2831853) * clamp(q0.z * 2.2, -1.0, 1.0);
            p = fa_ry(p, fx);
            n = fa_ry(n, fx);
        }
        // the body rocks over the bound
        let rock = select(0.14, 0.05, bison) * run * sin(gp * 6.2831853);
        let hip = vec3f(0.0, select(0.8, 0.6, hunter), 0.0) * scale;
        p = fa_rx(p - hip, rock) + hip;
        n = fa_rx(n, rock);
        if (lie > 0.0) {
            // (the prey, down: rolled onto its side, the legs out)
            let hc = vec3f(0.0, 0.75 * scale, 0.0);
            p = fa_rz(p - hc, 1.45 * lie) + hc - vec3f(0.0, 0.55 * scale * lie, 0.0);
            n = fa_rz(n, 1.45 * lie);
        }
        if (tinted) {
            // the coat (the mesh colour is the pattern: r pale underside, g white, b dark)
            var coat = vec3f(0.31, 0.22, 0.155);
            var pale = vec3f(0.58, 0.52, 0.44);
            var white = vec3f(0.84, 0.82, 0.78);
            var dark = vec3f(0.09, 0.07, 0.06);
            // (patterns too fine for the mesh are drawn per pixel, and fade out with distance before they shimmer)
            let pf = 1.0 - smoothstep(22.0, 45.0, d);
            if (kind == 1u) {
                // gazelle: a sandy fawn back, a white belly and the dark band along the flank between them
                coat = vec3f(0.50, 0.38, 0.26);
                pale = vec3f(0.87, 0.85, 0.81);
                c = mix(coat, pale, smoothstep(0.40, 0.55, col.r));
                if (part == 0u) { o.pat = vec3f(0.0, smoothstep(-0.5, -0.35, q0.z) * (1.0 - smoothstep(0.42, 0.55, q0.z)), 1.0); }
                c = mix(mix(c, white, col.g), dark, col.b);
            } else if (bison) {
                if (kind == 2u) {
                    // bison: brown hindquarters, the woolly forehand, neck, chaps and head near black, a warmer crest
                    // of wool along the hump
                    c = mix(vec3f(0.24, 0.165, 0.105), vec3f(0.125, 0.09, 0.065), smoothstep(-0.35, 0.10, q0.z));
                    c = mix(c, vec3f(0.22, 0.15, 0.09), smoothstep(1.22, 1.38, q0.y) * select(0.0, 1.0, part == 12u));
                    if (part == 1u || part == 4u || part == 5u || part == 11u) { c = vec3f(0.16, 0.115, 0.08); }
                    if (part == 6u || part == 7u) { c = vec3f(0.17, 0.12, 0.08); }
                    // (the head a dark brown, not black: its eyes, nostrils and horn roots have to show against it)
                    if (part == 2u) { c = vec3f(0.19, 0.135, 0.095); }
                } else if (kind == 6u) {
                    // wildebeest: slate grey, darker over the forehand where its faint bands are, the face, mane,
                    // beard, tail and legs near black
                    c = mix(vec3f(0.36, 0.35, 0.33), vec3f(0.25, 0.24, 0.23), smoothstep(-0.3, 0.3, q0.z));
                    if (part == 1u || part == 2u || part == 11u || part == 3u) { c = vec3f(0.09, 0.085, 0.08); }
                    if (part >= 4u && part <= 7u) { c = mix(c, vec3f(0.12, 0.11, 0.10), smoothstep(0.55, 0.35, q0.y)); }
                    // (the bands, drawn per pixel: dark enough to read at 30 m, kept a little further than finer coats)
                    if (part == 12u) { o.pat = vec3f(12.0 + 0.9 * (1.0 - smoothstep(32.0, 65.0, d)), 0.40, 3.0); }
                    if (part == 12u) { c = mix(c, vec3f(0.09, 0.085, 0.08), smoothstep(1.22, 1.3, q0.y) * smoothstep(0.3, 0.6, q0.z) * smoothstep(0.08, 0.02, abs(q0.x))); }
                } else {
                    // musk-ox: dark brown wool to the knees, browner at the ends of the skirt, a pale saddle, pale socks,
                    // the pale boss of the horns
                    c = mix(vec3f(0.11, 0.08, 0.055), vec3f(0.22, 0.15, 0.09), smoothstep(0.75, 0.5, q0.y) * select(0.0, 1.0, part == 12u));
                    if (part == 12u) { c = mix(c, vec3f(0.42, 0.35, 0.26), smoothstep(1.02, 1.12, q0.y) * smoothstep(-0.55, -0.25, q0.z) * smoothstep(0.35, 0.05, q0.z)); }
                    if (part >= 4u && part <= 7u) { c = mix(c, vec3f(0.62, 0.57, 0.48), smoothstep(0.22, 0.12, q0.y)); }
                }
                // the tail darkens into its tuft
                if (part == 3u) { c = mix(c, vec3f(0.07, 0.05, 0.038), smoothstep(0.82, 0.70, q0.y)); }
                // (the wool, drawn per pixel: long and curly over the forehand, short on the hindquarters)
                if (kind != 6u) {
                    var wl = select(0.35, 1.0, part == 1u || part == 2u || part == 3u || part == 11u || ((part == 4u || part == 5u) && q0.y > 0.40));
                    if (part == 12u) { wl = select(mix(0.3, 1.0, smoothstep(-0.3, 0.1, q0.z)), 1.0, kind == 8u); }
                    if (part != 9u) { o.pat = vec3f(0.0, wl * (1.0 - col.b), 2.0); }
                }
                // (the muzzle: black, bare and wet)
                c = mix(c, vec3f(0.06, 0.055, 0.05), col.b);
            } else if (hunter) {
                if (kind == 11u) {
                    // wolf: grizzled grey-brown, pale below and on the legs, a darker saddle, the tail's dark tip
                    coat = vec3f(0.40, 0.37, 0.33);
                    pale = vec3f(0.76, 0.72, 0.64);
                    dark = vec3f(0.13, 0.12, 0.11);
                } else {
                    // big cat: tawny, pale beneath, the tail's tuft and the backs of the ears dark
                    coat = vec3f(0.58, 0.45, 0.29);
                    pale = vec3f(0.84, 0.78, 0.65);
                    dark = vec3f(0.10, 0.07, 0.05);
                }
                // (a big cat's face and legs are tawny like the rest: only the belly, the throat and the chin are pale)
                let pc = select(col.r, col.r * select(0.35, 0.5, part == 1u), kind == 12u && part != 0u);
                c = mix(mix(mix(coat, pale, pc), white, col.g), dark, col.b);
            } else {
                if (kind == 3u) { coat = vec3f(0.38, 0.25, 0.15); pale = vec3f(0.30, 0.22, 0.15); white = vec3f(0.74, 0.64, 0.48); }
                if (kind == 4u) { coat = vec3f(0.44, 0.25, 0.13); pale = vec3f(0.60, 0.46, 0.34); white = vec3f(0.62, 0.52, 0.42); }
                if (kind == 5u) { coat = vec3f(0.86, 0.85, 0.80); pale = coat; white = coat; dark = vec3f(0.05, 0.045, 0.04); }
                if (kind == 7u) { coat = vec3f(0.33, 0.30, 0.26); pale = vec3f(0.74, 0.71, 0.65); white = pale; dark = vec3f(0.14, 0.12, 0.10); }
                if (kind == 9u) { coat = vec3f(0.38, 0.33, 0.27); pale = vec3f(0.80, 0.77, 0.70); dark = vec3f(0.17, 0.13, 0.10); }
                if (kind == 10u) { coat = vec3f(0.90, 0.88, 0.82); pale = coat; white = coat; dark = vec3f(0.10, 0.09, 0.08); }
                // (the pale underside of a wild ass or a caribou is sharp-edged: only where the mesh is palest)
                let pr = select(col.r, smoothstep(0.45, 0.6, col.r), kind == 7u || kind == 9u);
                c = mix(mix(mix(coat, pale, pr), white, col.g), dark, col.b);
                // (the elk's dark neck and mane; the caribou's pale neck and its dark legs)
                if (kind == 3u && (part == 1u || part == 2u)) { c = mix(c, vec3f(0.17, 0.12, 0.085), 0.8 * (1.0 - col.b)); }
                if (kind == 9u && part == 1u) { c = pale; }
                if (kind == 9u && part >= 4u && part <= 7u) { c = mix(c, dark, smoothstep(0.6, 0.4, q0.y)); }
                // (the wild ass's dark line down the back)
                if (kind == 7u && part == 0u) { c = mix(c, vec3f(0.15, 0.12, 0.10), smoothstep(0.05, 0.025, abs(q0.x)) * smoothstep(0.95, 1.02, q0.y)); }
                // (its mane dark, the muzzle and the eye pale)
                if (kind == 7u && part == 1u) { c = mix(c, vec3f(0.15, 0.12, 0.10), smoothstep(0.2, 0.6, gz_mane(q0))); }
                if (kind == 7u && part == 2u) { c = mix(c, pale, smoothstep(0.17, 0.23, dot(q0 - vec3f(0.0, 1.305, 0.63), vec3f(0.0, -0.293, 0.956))) * (1.0 - col.b)); }
                // (a zebra's stripes, a mountain goat's long hair: per pixel)
                if (kind == 5u && part != 8u && part != 10u) { o.pat = vec3f(f32(part) + 0.9 * pf, 1.0, 3.0); }
            }
            if (part < 8u || part == 12u) {
                let g = dot(c, vec3f(0.3, 0.5, 0.2));
                c = mix(c, vec3f(g) * vec3f(1.30, 1.27, 1.20) + 0.04, 0.45 * wcoat);
            }
            if (part == 8u) {
                // antler: brown bone, paler to the tips (a caribou's pale all over)
                c = mix(vec3f(0.33, 0.27, 0.20), vec3f(0.80, 0.75, 0.66), smoothstep(1.50, 1.70, q0.y));
                if (kind == 9u) { c = mix(vec3f(0.55, 0.50, 0.42), vec3f(0.82, 0.78, 0.70), smoothstep(1.45, 1.65, q0.y)); }
            } else if (part == 9u) {
                // a horn of the bison build: grey-brown and rough at the root, black and smooth to the tip
                c = mix(vec3f(0.25, 0.225, 0.19), vec3f(0.035, 0.032, 0.03), smoothstep(0.03, 0.15, length(vec2f(abs(q0.x) - 0.12, q0.y - 0.925))));
                if (kind == 8u) { c = mix(vec3f(0.55, 0.50, 0.42), vec3f(0.12, 0.10, 0.08), smoothstep(0.08, 0.2, length(vec2f(abs(q0.x) - 0.12, q0.y - 0.925)))); }
            } else if (part == 10u) {
                // a gazelle's horn: dark, the rings (col.r) catching the light, the tip smooth (a goat's black)
                c = vec3f(0.10, 0.085, 0.065) * (0.75 + 0.6 * col.r);
                if (kind == 10u) { c = vec3f(0.05, 0.045, 0.04); }
            }
            // the face (eyes, nostrils, a gazelle's markings) is finer than the head's facets: drawn per pixel from the
            // point on the head at rest (pat.z: 10 gazelle, 20 bison, 30 deer; pat.y how much of the markings show)
            if (part == 2u && kind == 1u) { o.pat = vec3f(0.0, pf, 10.0); }
            else if (part == 2u && kind == 2u) { o.pat = vec3f(0.0, 1.0, 20.0); }
            else if (part == 2u && rig == 1u && kind != 5u) { o.pat = vec3f(0.0, 1.0, 30.0); }
        }
    }
    o.p = fa_ry(p, a) * ys + off;
    o.n = fa_ry(n, a);
    o.color = c;
    o.glow = glow;
    o.fade = clamp((here * 1.2 - r3) * 6.0, 0.0, 1.0) * (1.0 - smoothstep(far * 0.8, far, d)) * (1.0 - gone);
    return o;
}

fn fauna_vs(v: VIn, ipos: vec3f, packed: u32, sid: u32, arch: Arch, trot: mat3x3f, cam_l: vec3f, d: f32, scale: f32, ang: f32, is_shadow: bool, ax: TileAux) -> VOut {
    var o: VOut;
    o.clip = vec4f(0.0, 0.0, 2.0, 1.0);
    o.rel = vec3f(0.0);
    o.normal = vec3f(0.0, 1.0, 0.0);
    o.color = vec3f(0.0);
    o.uv = vec2f(0.0);
    o.mat = MAT_FAUNA | (64u << 8u); // (a layer no plain-colour special case uses)
    o.ao = 1.0;
    o.fade = 0.0;
    o.seed = sid;
    o.opos = vec3f(0.0);
    o.onormal = vec3f(0.0, 1.0, 0.0);
    o.imp = vec4f(0.0);
    o.dither = vec2f(-1.0, 2.0);
    o.basis = vec3f(1.0, 0.0, 0.0);
    o.imp_r = vec2f(0.0, -1.0);
    o.sea = vec4f(0.0);
    // (fireflies cast no shadow; a shoal's shadow on the bed is much of what shows it in clear water)
    if (is_shadow && ((packed >> 12u) & 7u) == 2u) { return o; }
    let sun_h = dot(G.sun_true.xyz, trot * vec3f(0.0, 1.0, 0.0));
    // (leaves and motes ride the wind: which way it blows in the tile's frame, and the gust where they are)
    var wnd = vec4f(0.0);
    var gp = vec2f(0.0);
    if (fauna_tiny(packed)) {
        gp = G.cam_pos.xz + (trot * (ipos - cam_l)).xz;
        wnd = vec4f(normalize(transpose(trot) * vec3f(0.9439, 0.0, 0.3304)), wind_gust(gp, G.cam_pos.w));
    }
    // (a large animal's flight from the player: gz_flight)
    var fp: FlightPose;
    fp.face = vec4f(0.0);
    fp.run = vec4f(0.0);
    if (((packed >> 12u) & 7u) == 6u) { fp = gz_flight(ipos, cam_l, trot, (packed >> 15u) & 15u, sid); }
    // the season of the animal's own place, as the plants round it have it (veg vs: AX): x its phase (0 spring ..
    // 3 winter), y the winter's snow lying there, z the tropical dry season there, w how cold the place is (0 warm
    // .. 1 the cold of boreal country and colder); the camera's where the tile has no climate
    var pl = vec4f(G.season.x, G.season_c.y, G.season_c.x, 1.0 - smoothstep(0.30, 0.45, G.season_c.w));
    if (ax.c.z > 0.0) {
        let tp = ax.c.x + ax.c.y * ipos.y;
        season_set(ax.c.w, tp);
        pl = vec4f(g_sea.x, winter_snow(g_sea_winter, tp, ax.c.z - 1.0), g_sea_dry * tropical_dry_share(ax.c.z - 1.0), 1.0 - smoothstep(0.30, 0.45, tp));
    }
    let f = fauna_pose(v.pos * scale, v.normal.xyz, v.color.rgb, v.uv, (v.flags >> 20u) & 0xffu, packed, ipos, sid, scale, ang, d, sun_h, arch.lod_d.w, cam_l, fp.face, wnd, gp, fp.run, pl);
    if (f.fade <= 0.0) { return o; }
    let rel = trot * (ipos + f.p - cam_l);
    o.clip = P.view_proj * vec4f(rel, 1.0);
    o.rel = rel;
    o.normal = trot * f.n;
    // (the colours are written as one sees them; albedo here is linear)
    o.color = pow(f.color, vec3f(2.2)) * (0.88 + 0.22 * rand_u(sid * 3u + 1u));
    o.fade = f.fade;
    o.imp.x = f.glow; // (fauna: emitted light, see veg_shaded)
    o.imp.y = f.pat.x;
    o.imp.z = f.pat.y;
    o.imp.w = f.pat.z;
    // (an animal's coat patterns are drawn on its body at rest, so they move with it: the rig's own coordinates)
    o.opos = v.pos;
    if (is_shadow) { o.opos = trot * f.p; }
    o.onormal = v.normal.xyz;
    if (!is_shadow && !fauna_tiny(packed)) {
        // the two LODs cross-fade as those of plants do (the culler emits both inside the band; a leaf or a mote
        // has only the one mesh)
        let dc = length(ipos - cam_l + vec3f(0.0, arch.bound.x * scale, 0.0));
        let ds = veg_lod_ds(dc, scale, sid, arch.thin.zw);
        let x = smoothstep(arch.lod_d.x * LOD_BAND, arch.lod_d.x, ds);
        if (((v.flags >> 16u) & 0xfu) == 0u) { o.dither.x = select(x, -1.0, x <= 0.0); } else { o.dither.y = select(x, 2.0, x >= 1.0); }
    }
    return o;
}

// The rock a loose stone is a piece of: 0 granite, 1 limestone, 2 sandstone, 3 basalt, drawn by the stone's own seed
// from the weights of the region's rocks (engine.rs tile_climate: two to a float in 8-bit steps, TileAux a.w and b.w),
// so where two rocks meet the stones are a mixture; 4 where the tile has no record.
fn rock_pick(a: f32, b: f32, sid: u32) -> u32 {
    let w = rock_weights(a, b);
    let sum = w.x + w.y + w.z + w.w;
    if (sum < 0.01) { return 4u; }
    var r = rand_u(sid * 29u + 13u) * sum;
    if (r < w.x) { return 0u; }
    r -= w.x;
    if (r < w.y) { return 1u; }
    r -= w.y;
    if (r < w.z) { return 2u; }
    return 3u;
}

// The tone of a stone of rock weights w, as engine.rs tile_climate makes it (ROCK_* and STONE_TONE there; the red of
// sandstone taken halfway): a stone of one rock is coloured by that rock's share of the tile's blended tint.
fn stone_rk(w: vec4f) -> vec3f {
    let rk = vec3f(1.20, 1.12, 1.12) * w.x + vec3f(1.42, 1.37, 1.22) * w.y + vec3f(1.32, 0.79, 0.48) * w.z + vec3f(0.17, 0.18, 0.21) * w.w;
    let lum = max(dot(rk, vec3f(0.3, 0.6, 0.1)), 0.05);
    return rk / lum * (1.0 + (lum - 1.0) * 0.6);
}
fn rock_weights(a: f32, b: f32) -> vec4f {
    return vec4f(a - 256.0 * floor(a / 256.0), floor(a / 256.0), b - 256.0 * floor(b / 256.0), floor(b / 256.0)) / 255.0;
}

// A loose stone in the habit of its rock: the jointed boulder meshes (litter.rs block) pulled most of the way
// towards granite's rounded woolsack, limestone's squared block, sandstone's flat slab or basalt's broken
// hexagonal column lying on a face, keeping a little of their own lumps. c, r: the mesh's centre height and bounding
// radius (Arch.bound); each stone has its own proportions, and the shapes keep inside the bound (the culler's).
struct RockShape { p: vec3f, n: vec3f };
fn rock_shape(q: vec3f, n: vec3f, kind: u32, c: f32, r: f32, sid: u32) -> RockShape {
    var o: RockShape;
    o.p = q;
    o.n = n;
    if (kind > 3u) { return o; }
    let j = vec3f(rand_u(sid * 31u + 1u), rand_u(sid * 37u + 2u), rand_u(sid * 41u + 3u));
    let d = q - vec3f(0.0, c, 0.0);
    let l = length(d);
    if (l < 1e-5) { return o; }
    let u = d / l;
    var rr: f32;
    var nt: vec3f;
    var half_h: f32;
    var k = 0.8;
    if (kind == 3u) {
        // basalt: a length of column, six-sided, one face down, broken off square at the ends
        let a = r * (0.36 + 0.08 * j.y);
        let hl = r * (0.75 + 0.15 * j.x);
        rr = hl / max(abs(u.x), 1e-4);
        nt = vec3f(sign(u.x), 0.0, 0.0);
        for (var f = 0u; f < 3u; f++) {
            let th = 1.5707963 + f32(f) * 1.0471976;
            let m = vec2f(cos(th), sin(th));
            let dd = dot(u.zy, m);
            let t = a / max(abs(dd), 1e-4);
            if (t < rr) { rr = t; nt = vec3f(0.0, m.y, m.x) * sign(dd); }
        }
        half_h = a;
        k = 0.85;
    } else {
        // the others: superellipsoids, rounder (granite) or squarer (limestone, the sandstone slab)
        var e = r * vec3f(0.80 + 0.18 * j.x, 0.60 + 0.12 * j.y, 0.68 + 0.15 * j.z);
        var pw = 2.2;
        if (kind == 1u) { e = r * vec3f(0.74 + 0.16 * j.x, 0.50 + 0.12 * j.y, 0.60 + 0.15 * j.z); pw = 5.0; }
        if (kind == 2u) { e = r * vec3f(0.86 + 0.14 * j.x, 0.40 + 0.08 * j.y, 0.72 + 0.18 * j.z); pw = 4.0; k = 0.85; }
        let a = pow(abs(u) / e + vec3f(1e-6), vec3f(pw));
        rr = 1.0 / pow(a.x + a.y + a.z, 1.0 / pw);
        let pt = u * rr;
        nt = normalize(sign(pt) * pow(abs(pt) / e + vec3f(1e-6), vec3f(pw - 1.0)) / e);
        half_h = e.y;
    }
    // (its top kept where the stone's was, some 0.46 r above the centre: stones are set into the ground by up to
    // half their height, and a flatter one lowered to the old foot sank out of sight with only its shadow left; a
    // flatter stone reaches less deep instead, and every stone still shows as much above the ground as before)
    let lift = k * (0.46 * r - half_h);
    o.p = vec3f(0.0, c + lift, 0.0) + u * mix(l, rr, k);
    o.n = normalize(mix(n, nt, k));
    return o;
}

@vertex
fn vs(v: VIn, @builtin(instance_index) ii: u32) -> VOut {
    let id = visible[ii];
    let inst = instances[id];
    let sid = veg_seed(inst.pos, inst.packed); // the plant's own seed (see common.wgsl), not its slot
    // packed: arch 0-5, yaw 6-11, ground tilt 12-18 / 19-25, scale 26-31 (see forest.rs)
    let arch = archs[inst.packed & 0x3fu];
    // Work in the tile's local frame (+Y = up at the tile): the camera and the sun
    // are brought into it, the result is rotated to the render frame at the end.
    let T = tile_xf[id / TILE_CAP];
    let trot = mat3x3f(T.r0.xyz, T.r1.xyz, T.r2.xyz);
    let cam_l = -(vec3f(T.r0.w, T.r1.w, T.r2.w) * trot);
    let d = length(inst.pos - cam_l);
    let base_scale = 0.25 * exp2(f32(inst.packed >> 26u) / 15.75);
    // far thinning: the surviving instances are drawn larger (see veg_thin in common.wgsl)
    let scale = base_scale * max(veg_thin(d, arch.bound.y * base_scale, arch.thin.xy, sid), 1.0);
    let ang = f32((inst.packed >> 6u) & 0x3fu) / 64.0 * 6.2831853;
    // ground normal (x, z) / y at the instance, in the tile frame
    let tilt = (vec2f(f32((inst.packed >> 12u) & 0x7fu), f32((inst.packed >> 19u) & 0x7fu)) - 64.0) * 0.02;
    let cs = cos(ang);
    let sn = sin(ang);
    let mat = v.flags & 0xffu;
    let lod = (v.flags >> 16u) & 0xfu;
    var layer = (v.flags >> 20u) & 0xffu;
    let is_shadow = P.params.y == 1u;
    if (mat == MAT_FAUNA) { return fauna_vs(v, inst.pos, inst.packed, sid, arch, trot, cam_l, d, base_scale, ang, is_shadow, tile_aux[id / TILE_CAP]); }
    // No two trees have the same build: each is a little broader or slimmer, taller or squatter than its
    // archetype, and the small ones (young, suppressed or grown in the open at a wood's edge) are stockier,
    // with a crown wide for their height instead of a scaled-down forest pole. A property of the instance
    // alone: every LOD, the impostor and the shadow get the same shape (the culler allows for it).
    var build = vec3f(1.0);
    if (arch.bound.z >= 3.0) {
        let wide = (0.96 + 0.22 * rand_u(sid * 13u + 9u)) * mix(1.20, 1.0, smoothstep(0.55, 1.0, base_scale));
        build = vec3f(wide, 0.92 + 0.16 * rand_u(sid * 17u + 4u), wide);
    }
    // (loose stones and boulders: the habit of the region's rock)
    var vp = v.pos;
    var vn = v.normal.xyz;
    let ai = inst.packed & 0x3fu;
    var stone_k = 4u;
    if (mat == MAT_TRIPLANAR && (ai == 19u || ai == 20u || ai == 59u || ai == 60u)) {
        let ax = tile_aux[id / TILE_CAP];
        stone_k = rock_pick(ax.a.w, ax.b.w, sid);
        let rs = rock_shape(vp, vn, stone_k, arch.bound.x, arch.bound.y, sid);
        vp = rs.p;
        vn = rs.n;
    }
    let lp = vp * scale * build;
    var rp = vec3f(lp.x * cs - lp.z * sn, lp.y, lp.x * sn + lp.z * cs);
    var n = vec3f(vn.x * cs - vn.z * sn, vn.y, vn.x * sn + vn.z * cs);
    if (mat != MAT_IMPOSTOR && mat != MAT_IMPOSTOR_TOP && (tilt.x != 0.0 || tilt.y != 0.0)) {
        if ((v.flags & FLAG_LIES) != 0u) {
            // Lying props (logs, rocks, twigs): rotate rigidly so local +Y becomes the ground normal.
            let g = normalize(vec3f(tilt.x, 1.0, tilt.y));
            rp = tilt_rot(g, rp);
            n = tilt_rot(g, n);
        } else {
            // Upright plants grow against gravity; only their foot is sheared onto the slope,
            // so the root flare neither hangs in the air downhill nor is buried uphill.
            rp.y -= dot(tilt, rp.xz) * (1.0 - smoothstep(0.15, 1.8, lp.y));
        }
    }
    var o: VOut;
    o.imp = vec4f(0.0);
    o.imp_r = vec2f(abs(lp.x), -1.0);
    o.basis = vec3f(cs, 0.0, sn);
    if (mat == MAT_IMPOSTOR) {
        // Billboard around the trunk axis, facing the camera (or the sun when casting shadows).
        var to_cam = cam_l - inst.pos;
        if (is_shadow) { to_cam = G.sun_dir.xyz * trot; }
        let hc = normalize(to_cam.xz + vec2f(1e-5, 0.0));
        let right = vec3f(hc.y, 0.0, -hc.x);
        let elev = to_cam.y / max(length(to_cam), 1e-3);
        let tilt = clamp(elev, 0.0, 0.8) * 0.55;
        var up = normalize(vec3f(0.0, 1.0, 0.0) - vec3f(hc.x, 0.0, hc.y) * tilt);
        var y = lp.y;
        if (is_shadow) {
            // The shadow of an upright card is as long as the tree is tall, but a crown has depth as well: the
            // shadow of an ellipsoid of half-height a and radius r is longer by sqrt(1 + (r / a)^2 tan^2 e) than
            // that of its upright section. The card is stretched by that about the middle of the crown, so its
            // shadow has the outline of the mesh's. (crown centre and r / a: impostor_mesh in treegen.rs)
            up = vec3f(0.0, 1.0, 0.0);
            let cy = v.normal.x * 64.0 * scale * build.y;
            let ra = v.normal.z * 4.0 * build.x / build.y;
            let te = elev / max(sqrt(1.0 - elev * elev), 0.25);
            y = cy + (lp.y - cy) * min(sqrt(1.0 + ra * ra * te * te), 3.0);
        }
        rp = right * lp.x + up * y;
        // Moved towards the sun, along its rays, the card casts the same shadow on the ground, but more of the
        // tree's own crown lies behind it: the mesh it shades keeps a lit shell, not a lit half.
        if (is_shadow && P.params.z == 0u) { rp += normalize(to_cam) * (0.25 * abs(lp.x)); }
        n = normalize(vec3f(hc.x, 0.6, hc.y));
        // atlas frame from the view azimuth in object space
        let co = vec2f(hc.x * cs + hc.y * sn, -hc.x * sn + hc.y * cs);
        let f = fract(atan2(co.y, co.x) / 6.2831853 + 1.0) * 8.0;
        let f0 = floor(f);
        o.imp = vec4f(f0 % 8.0, (f0 + 1.0) % 8.0, f - f0, elev);
        o.basis = vec3f(hc.x, 0.0, hc.y);
    } else if (mat == MAT_IMPOSTOR_TOP) {
        let to_cam = cam_l - inst.pos;
        o.imp = vec4f(0.0, 0.0, 0.0, to_cam.y / max(length(to_cam), 1e-3));
    }
    // the cap is for looking down on a tree; the stretched card alone has the shadow's outline
    // (the sky occlusion map does look down)
    var no_cap = mat == MAT_IMPOSTOR_TOP && is_shadow && P.params.z == 0u;
    // camera: the cap is invisible from low down and the card from straight above (the fades in
    // veg_material); neither is rasterised where it would only be discarded
    if (!is_shadow && mat == MAT_IMPOSTOR_TOP && abs(o.imp.w) <= 0.30) { no_cap = true; }
    if (!is_shadow && mat == MAT_IMPOSTOR && abs(o.imp.w) >= 0.97) { no_cap = true; }
    // the leaves a deciduous tree has shed (treegen.rs litter_carpet): flat leaf cards at its foot that never sway.
    // The wind that brought them down has carried some on: the carpet lies a little downwind (wind_offset's way).
    let litter_v = mat == MAT_LEAF && v.pos.y < 0.12 && arch.season.x > 0.75 && arch.bound.z >= 3.0;
    if (litter_v) {
        let lr = length(lp.xz);
        let dw = normalize(vec2f(1.0, 0.35)) * (0.6 + 0.25 * lr);
        // (at its own height whatever the tree's size, and the 0.1 m the trees are sunk by (forest.rs) above the foot)
        rp = vec3f(rp.x + dw.x, 0.0, rp.z + dw.y);
        rp.y = v.pos.y + 0.1 - dot(tilt, rp.xz);
    }
    let phase = f32(sid % 97u) * 0.37;
    let world = inst.pos + rp + wind_offset(inst.pos + rp, v.color.a * (0.25 + 0.2 * scale), phase);
    let rel = trot * (world - cam_l);
    o.clip = P.view_proj * vec4f(rel, 1.0);
    if (no_cap) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
    o.rel = rel;
    o.normal = trot * n;
    // Per-instance variation: brightness for everything, a little hue drift for foliage.
    let r1 = rand_u(sid * 3u + 1u);
    let r2 = rand_u(sid * 7u + 5u);
    var tint = vec3f(0.86 + 0.26 * r1);
    // (layer 3 of the plain-colour material is the foliage of the low-poly art style: treegen_lowpoly.rs)
    if (mat == MAT_LEAF || mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP || (mat == MAT_CAP && layer == 3u)) {
        // every tree has its own green, stands drift together (soil, age, water), and now and then a
        // tree is already turning: a forest seen from a hill is never one colour
        let stand = fbm(inst.pos.xz * 0.011, 2u, 91u);
        // whole hillsides differ (soil, water, exposure), and each kind of tree has its own green
        let block = sin(inst.pos.x * 0.0043 + 1.3) * sin(inst.pos.z * 0.0052 + 0.7) * 0.7 + sin((inst.pos.x - inst.pos.z) * 0.0021 + 2.1) * 0.4; // (cheap: this runs for every leaf vertex)
        let kind = rand_u((inst.packed & 0x3fu) * 29u + 7u) - 0.5;
        let turn = smoothstep(0.90, 1.0, rand_u(sid * 11u + 3u)) * 0.5;
        let warm = (r2 - 0.5) * 0.34 + stand * 0.20 + block * 0.34 + kind * 0.30 + turn;
        tint = vec3f(0.68 + 0.54 * r1);
        tint *= vec3f(1.0 + 0.62 * warm, 1.0 + 0.16 * warm, 1.0 - 0.50 * warm) * (0.92 + 0.14 * stand) * (0.90 + 0.26 * block) * (1.0 + 0.24 * kind);
        // now and then a crown is dead or dying: grey-brown among the green, seen from afar
        // (the same at every distance and in every LOD: a tree must not change as one flies past it)
        if (arch.bound.z >= 3.0 && rand_u(sid * 19u + 2u) > 0.988) {
            tint = vec3f(1.85, 0.80, 1.15); // (times the leaf's green: a dry straw brown)
        }
    }
    // Dry country (savanna, dry forest, shrubland, desert): crowns are olive and yellowed, each tree
    // as far gone as its own roots let it be, and the worst off have shed most of their leaves.
    // (only bodies with a climate have the record: elsewhere it is not even read)
    // (a is zero on bodies without a climate; b, the colour of the local rock, is set everywhere)
    let AX = tile_aux[id / TILE_CAP];
    if (AX.a.x + abs(AX.a.y) + abs(AX.a.z) > 0.0) {
        let dryk = smoothstep(0.05, 0.45, clamp(AX.a.x + AX.a.y * inst.pos.x + AX.a.z * inst.pos.z, 0.0, 1.0));
        let own = rand_u(sid * 23u + 9u);
        // (sagebrush keeps its silver leaves through any drought)
        if ((mat == MAT_LEAF && (inst.packed & 0x3fu) != 62u) || mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP || (mat == MAT_CAP && layer == 3u)) {
            let d = dryk * (0.45 + 0.55 * own);
            let lum = dot(tint, vec3f(0.3, 0.55, 0.15));
            tint = mix(tint, mix(tint, vec3f(lum), 0.35) * vec3f(2.05, 0.94, 0.42), d);
            if (arch.bound.z >= 3.0) {
                let shed = dryk * (0.06 + 0.80 * own * own);
                o.imp_r.x += 4096.0 * floor(shed * 15.0 + 0.5);
                // a shed spray is not drawn (every vertex of a card has the card's own colour: one draw for all four)
                let ch = fract(dot(v.color.rgb, vec3f(12.9898, 78.233, 37.719)) * 43.7585 + f32(sid % 64u) * 0.137);
                if (mat == MAT_LEAF && ch < shed) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
            }
        }
    }
    o.color = v.color.rgb;
    // The winter snow of the plant's own place: in tall mountains the woods above the snow line are white and the
    // ones in the valley below it are not, as the ground under them (terrain.wgsl g_place_snow)
    // and its season too: a cold valley is further into the autumn than a warm lowland in the same view, as the
    // far canopy (terrain.wgsl) and the impostors, which take theirs here as well
    var ps = G.season;
    if (AX.c.z > 0.0) {
        let tp = AX.c.x + AX.c.y * inst.pos.y;
        season_set(AX.c.w, tp);
        o.imp_r.y = winter_snow(g_sea_winter, tp, AX.c.z - 1.0);
        // (the tropical dry season as the engine adds it to the camera's, engine.rs)
        let td = g_sea_dry * tropical_dry_share(AX.c.z - 1.0);
        ps = vec4f(g_sea.x, g_sea.y, max(g_sea.z, 0.85 * td), min(g_sea.w, 1.0 - 0.25 * td));
    }
    // Seasons (ps.x, the place's: 0 spring, 1 summer, 2 autumn, 3 winter). Nothing here runs in summer or for evergreens.
    o.sea = vec4f(0.0);
    var bare = false;
    if (litter_v) {
        // How much of the autumn's leaf fall lies here (litter_amount, common.wgsl, on this tree's own calendar as
        // the shed below): each leaf shows once that passes its own number, so the carpet thickens leaf by leaf and
        // thins out again in spring; with distance it thins the same way, gone well before the tree turns into
        // a card (the terrain's autumn tint carries it on: terrain.wgsl). In its tree's autumn hue, browning with age.
        let ch = fract(dot(v.color.rgb, vec3f(12.9898, 78.233, 37.719)) * 43.7585 + f32(sid % 64u) * 0.137);
        let off = (rand_u(sid * 31u + 17u) - 0.5) * 0.5;
        var amt = 0.0;
        if (ps.x != 1.0) { amt = litter_amount(ps.x + off * 0.6) * (1.0 - smoothstep(0.30 * arch.lod_d.y, 0.55 * arch.lod_d.y, d)); }
        // (none in the water: of a tree on a shore only the leaves above the tile's water level stay, forest.rs)
        let wet = AX.d.y > 0.5 && world.y < AX.d.x + 0.08;
        if (is_shadow || ch >= amt || wet) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        let age = select(ps.x, ps.x + 4.0, ps.x < 1.0);
        o.sea = vec4f(clamp(1.0 + 0.8 * smoothstep(2.7, 3.7, age + ch * 0.4) + 0.25 * fract(ch * 5.3), 1.0, 2.0), clamp(arch.season.y + (rand_u(sid * 43u + 11u) - 0.5) * 2.0 * arch.season.z, 0.0, 1.0), 0.0, -1.0);
    } else if (ps.x != 1.0 && arch.season.x > 0.0 && (mat == MAT_LEAF || mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP || (mat == MAT_CAP && layer == 3u))) {
        let sw = ps.x;
        // one number per spray card or leaf (every vertex of a card has the card's own colour)
        let ch = fract(dot(v.color.rgb, vec3f(12.9898, 78.233, 37.719)) * 43.7585 + f32(sid % 64u) * 0.137);
        if (arch.season.x > 0.75) {
            // each tree keeps its own calendar, a stand shares part of it, and now and then one is weeks late
            let off = (rand_u(sid * 31u + 17u) - 0.5) * 0.5 + 0.07 * sin(inst.pos.x * 0.013 + 1.1) * sin(inst.pos.z * 0.017 + 0.4) - 0.15 * step(0.93, rand_u(sid * 37u + 5u));
            // (the turning is spread wider than the fall, and the yellow species turn before the russet ones:
            // in mid autumn some crowns are still green and the first are already brown)
            let ta = sw + clamp(off * 1.3 + (0.45 - arch.season.y) * 0.27, -0.45, 0.35);
            let tl = select(sw, sw + 4.0, sw < 1.0) + off * 0.6;
            var shed = 0.0;
            if (sw < 1.0 || tl > 3.5) {
                // late winter to early summer: the buds break, the crown fills, the new green darkens
                shed = 1.0 - smoothstep(3.45, 4.15, tl);
                o.sea.z = 1.0 - smoothstep(4.2, 4.95, tl);
            } else {
                // summer to winter: the leaves turn, brown and fall; some trees hold a share of them dead
                // (full colour comes quickly; the browning of what still hangs takes the rest of the autumn)
                let u = (ta - 1.5) / 0.6;
                o.sea.x = clamp(select(u, 1.0 + (u - 1.0) * 0.667, u > 1.0) + (fract(ch * 7.13) - 0.5) * 0.5, 0.0, 2.2);
                shed = smoothstep(1.95, 2.85, sw + max(off, -0.25) * 0.6); // (by midwinter the latest tree is bare)
                // (the dead leaves a tree holds are single leaves, seen from close by: on spray cards and impostors
                // a few held patches are brown plates in an empty crown)
                // (and the last sprays go early: a few big cards left in a crown are plates too)
                if (mat == MAT_LEAF) {
                    if (layer >= 13u && layer <= 17u) { shed = min(shed, 1.0 - arch.season.w); } else { shed = min(shed * (1.0 + 0.7 * shed), 1.0); }
                }
            }
            o.sea.y = clamp(arch.season.y + (rand_u(sid * 43u + 11u) - 0.5) * 2.0 * arch.season.z, 0.0, 1.0);
            o.sea.w = select(shed, 0.0, mat == MAT_LEAF); // (impostors; on a spray card w marks a bare one, below)
            if (mat == MAT_LEAF && ch < shed) {
                // single leaves (the near tier, bushes) are gone and leave their twig; a spray card shows its bare twigs
                if ((layer >= 13u && layer <= 17u) || ch < shed * SHED_GONE) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
                bare = true;
            }
            // low-poly art style: a crown is a few solid lumps whose vertices differ in colour, so the whole
            // crown goes at once, each tree at its own moment
            if (mat == MAT_CAP && 0.15 + 0.7 * rand_u(sid * 47u + 1u) < shed) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        } else {
            // herbs: wither to straw with the grass, a share of the plants dies back early, the rest is gone by
            // late winter; then the new growth comes up green
            let rh = rand_u(sid * 41u + 3u);
            var gone = false;
            if (sw > 3.7 || sw < 1.0) {
                o.sea = vec4f(0.0, 0.0, ps.y, 0.0);
                gone = sw > 3.7 && rh > smoothstep(3.7, 4.0, sw);
            } else {
                o.sea = vec4f(1.9 * ps.z, arch.season.y, 0.0, 0.0);
                gone = rh < max(arch.season.w * smoothstep(0.1, 0.6, ps.z), smoothstep(3.3, 3.7, sw));
            }
            if (gone) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        }
    }
    if (bare) {
        layer = LEAF_BARE;
        o.sea = vec4f(0.0, 0.0, 0.0, 1.0); // (w marks the bare spray for veg_alpha)
        o.color = vec3f(0.80 + 0.2 * r1);
    } else if (mat == MAT_LEAF) {
        // card-to-card tint differences are what one sees of single sprays close by; from afar they turn
        // every card into a separate plate, so they fade out. The tree's own tint stays: the impostor has it too.
        let lum_c = dot(v.color.rgb, vec3f(0.333));
        o.color = mix(o.color, o.color * (0.88 / max(lum_c, 0.05)), smoothstep(14.0, 45.0, length(rel)) * 0.75);
    }
    if (mat == MAT_BARK || mat == MAT_TRIPLANAR) { o.color.r *= tint.r; } else if (!bare) { o.color *= tint; }
    if (mat == MAT_TRIPLANAR) {
        // stones of dry country: no moss, and the colour of the rock and dust around them
        // (basis is free on everything but impostors: it carries the hue to veg_material)
        o.color.g *= 1.0 - smoothstep(0.25, 0.5, AX.a.x);
        o.basis = vec3f(1.0) + AX.b.rgb;
        // (a stone of one rock where two meet: its own rock's colour, not the blend; black basalt among pale limestone)
        if (stone_k < 4u) {
            var own = vec4f(0.0);
            own[stone_k] = 1.0;
            o.basis *= stone_rk(own) / max(stone_rk(rock_weights(AX.a.w, AX.b.w)), vec3f(0.05));
        }
    }
    // (layer 4 of the plain-colour material: the stones of the low-poly art style)
    if (mat == MAT_CAP && layer == 4u) { o.color *= max(vec3f(1.0) + AX.b.rgb * 1.3, vec3f(0.10)); }
    o.uv = v.uv;
    o.mat = mat | (layer << 8u) | ((v.flags >> 31u) << 16u); // bit 16: mesh already displaced by its relief
    o.ao = f32((v.flags >> 8u) & 0xffu) / 255.0;
    o.seed = sid;
    o.opos = lp;
    // shadow passes: offset from the plant's foot instead, for a dither that stays put on the ground
    if (is_shadow) { o.opos = trot * (world - inst.pos); }
    o.onormal = vn;
    // Far trees dissolve into the terrain canopy layer.
    // (not the stones' hue: turned with the tile's frame it came out as any colour, neon green in the tundra)
    if (mat != MAT_TRIPLANAR) { o.basis = trot * o.basis; }
    // sagebrush (archetype 62, ARCH_SAGEBRUSH in treegen.rs): its leaves are felted with silver hairs.
    // (a leaf does not use the basis: a length above 1 marks it for veg_material)
    if (mat == MAT_LEAF && (inst.packed & 0x3fu) == 62u) { o.basis = vec3f(0.0, 2.0, 0.0); }
    o.fade = 1.0 - smoothstep(arch.lod_d.w * 0.85, arch.lod_d.w, d);
    // a thinned-out tree that comes back as the camera approaches fades in
    o.fade = min(o.fade, veg_thin_fade(d, arch.bound.y * base_scale, arch.thin.xy, sid));
    // LOD cross-fade: inside the band before each switch distance the culler
    // emits the instance in both LODs; complementary dither ranges blend them.
    o.dither = vec2f(-1.0, 2.0);
    if (!is_shadow) {
        // must match the culler's LOD choice exactly (veg_lod_ds in common.wgsl)
        let dc = length(inst.pos - cam_l + vec3f(0.0, arch.bound.x * base_scale, 0.0));
        let ds = veg_lod_ds(dc, base_scale, sid, arch.thin.zw);
        let nl = u32(arch.bound.z);
        var t_in = 0.0;
        let d0 = arch.lod_d.x * select(1.0, TREE_LOD0, arch.bound.z >= 3.0);
        if (lod == 1u) { t_in = d0; } else if (lod == 2u) { t_in = arch.lod_d.y; } else if (lod == 3u) { t_in = arch.lod_d.z; }
        var t_out = d0;
        if (lod == 1u) { t_out = arch.lod_d.y; } else if (lod >= 2u) { t_out = arch.lod_d.z; }
        if (lod > 0u) {
            o.dither.y = smoothstep(t_in * select(LOD_BAND, LOD_BAND_FAR, lod == 3u), t_in, ds);
            if (o.dither.y >= 1.0) { o.dither.y = 2.0; }
        }
        if (lod + 1u < nl) {
            o.dither.x = smoothstep(t_out * select(LOD_BAND, LOD_BAND_FAR, lod == 2u), t_out, ds);
            if (o.dither.x <= 0.0) { o.dither.x = -1.0; }
        }
    }
    if (is_shadow && arch.bound.z >= 4.0) {
        // mesh shadow near the camera, card shadow beyond, both over a band (veg_shadow_card in common.wgsl;
        // the culler emits the pair)
        let dc = length(inst.pos - cam_l + vec3f(0.0, arch.bound.x * base_scale, 0.0));
        let ts = veg_shadow_card(dc, sid);
        let ds = veg_lod_ds(dc, base_scale, sid, arch.thin.zw);
        if (lod == 1u && ts > 0.0) { o.dither.x = ts; }
        if (lod == 2u && ts < 1.0 && ds <= arch.lod_d.y) { o.dither.y = ts; }
    }
    // Near tier: single leaves for the tree one stands next to, cards beyond; the same noise decides
    // for both, so every pixel shows exactly one of them while they change over.
    if ((v.flags & (FLAG_NEAR | FLAG_FAR)) != 0u) {
        var f = smoothstep(NEAR_TIER.x, NEAR_TIER.y, length((inst.pos - cam_l).xz));
        if (is_shadow) { f = 1.0; }
        if ((v.flags & FLAG_NEAR) != 0u) {
            if (f >= 1.0) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); } // nothing to draw: collapse the triangle
            o.dither.x = max(o.dither.x, f);
        } else {
            if (f <= 0.0) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
            o.dither.y = min(o.dither.y, f);
        }
    }
    // Bushes and saplings have no impostor: far off they are a few dark pixels each, specks on a meadow.
    // They drop out one by one between 180 and 330 m instead.
    if (arch.bound.z < 3.0 && arch.bound.y < 3.5 && !is_shadow) {
        let gone = smoothstep(180.0, 330.0, length(inst.pos - cam_l));
        let rg = rand_u(sid * 11u + 5u);
        if (rg < gone) { o.clip = vec4f(0.0, 0.0, 2.0, 1.0); }
        // each fades out over the last stretch before it goes
        // (with gone = 0 this still thins the tenth of them with the lowest rg, close by as well: unnoticed on
        // sprays of leaves, a ghost on the solid lumps of the low-poly art style, which therefore skips it there)
        if (gone > 0.0 || !(G.style.x > 1.5 && G.style.x < 2.5)) { o.fade = min(o.fade, smoothstep(gone, gone + 0.10, rg)); }
    }
    return o;
}

// ------------------------------------------------------------------ relief
// The relief rule. A material that wants real depth up close provides:
//   - a height map in the alpha of its first texture (1 = highest point, 0 = deepest),
//   - a normal map made from that same height map (vegtex::finish_surface does both),
//   - its depth in metres (vegtex::SURF_RELIEF_M; the same numbers here).
// relief_trace() then finds where the view ray really meets the surface, how deep that point lies and
// how much of the sun the relief around it hides. Nothing here is noise: the result is a function of
// the view ray only, so it holds still under TAA and moves correctly with the camera.
fn relief_depth(layer: i32) -> f32 {
    var d = array<f32, 18>(0.030, 0.008, 0.006, 0.018, 0.028, 0.015, 0.006, 0.0, 0.04, 0.0, 0.0, 0.0, 0.016, 0.0, 0.0, 0.014, 0.018, 0.009);
    return d[clamp(layer, 0, 17)];
}

struct Relief {
    uv: vec2f,   // where the ray meets the height field
    h: f32,      // height there, 1 = top of the relief
    sun: f32,    // 1 = the sun reaches the point, 0 = a ridge stands in the way
};

// How far a texture coordinate moves when the shaded point moves by `lat` (metres, render frame) along
// the surface; duv1/duv2 are that coordinate's screen derivatives. Lets several projections of one
// surface (triplanar rock) follow a single relief trace.
fn relief_uv(duv1: vec2f, duv2: vec2f, dp1: vec3f, dp2: vec3f, n: vec3f, lat: vec3f) -> vec2f {
    let r1 = cross(dp2, n);
    let r2 = cross(n, dp1);
    let det = dot(dp1, r1);
    if (abs(det) < 1e-14) { return vec2f(0.0); }
    return vec2f(dot(r1 * duv1.x + r2 * duv2.x, lat), dot(r1 * duv1.y + r2 * duv2.y, lat)) / det;
}

// n: surface normal, view: towards the eye, depth: metres (already faded by distance).
fn relief_trace(layer: i32, uv: vec2f, duv1: vec2f, duv2: vec2f, dp1: vec3f, dp2: vec3f, n: vec3f, view: vec3f, depth: f32) -> Relief {
    var o = Relief(uv, 1.0, 1.0);
    // gradients of u and v across the surface, per metre
    let r1 = cross(dp2, n);
    let r2 = cross(n, dp1);
    let det = dot(dp1, r1);
    if (abs(det) < 1e-14) { return o; }
    let gu = (r1 * duv1.x + r2 * duv2.x) / det;
    let gv = (r1 * duv1.y + r2 * duv2.y) / det;
    // a thin stem cannot carry the trunk's furrows: never deeper than a few percent of one repeat
    let d = min(depth, 0.045 / max(max(length(gu), length(gv)), 1e-3));
    let ndv = max(dot(n, view), 0.0);
    let vt = view - n * dot(n, view);
    // texture distance the ray covers on its way to the floor; limited at grazing angles, where the
    // relief settles towards the outline instead of smearing
    let span = -vec2f(dot(gu, vt), dot(gv, vt)) * (d / max(ndv, 0.28));
    // steps by angle and by how many centimetres are left after the distance fade
    let steps = max(ceil(mix(9.0, 26.0, 1.0 - ndv) * clamp(d / 0.012, 0.35, 1.0)), 4.0);
    let inv = 1.0 / steps;
    var t0 = 0.0;
    var gap0 = 1.0 - textureSampleGrad(surf_a, veg_samp, uv, layer, duv1, duv2).a;
    var hit = 1.0;
    for (var s = 1.0; s <= steps; s += 1.0) {
        let t = s * inv;
        let gap = (1.0 - t) - textureSampleGrad(surf_a, veg_samp, uv + span * t, layer, duv1, duv2).a;
        if (gap <= 0.0) {
            hit = mix(t0, t, gap0 / max(gap0 - gap, 1e-4));
            break;
        }
        t0 = t;
        gap0 = gap;
    }
    o.uv = uv + span * hit;
    o.h = 1.0 - hit;
    // towards the sun from the point found: does the relief rise above the ray?
    let ndl = dot(n, G.sun_dir.xyz);
    if (ndl > 0.02 && hit > 0.02) {
        let lt = G.sun_dir.xyz - n * ndl;
        let sspan = vec2f(dot(gu, lt), dot(gv, lt)) * (d * hit / max(ndl, 0.22));
        var over = 0.0;
        for (var s = 1.0; s <= 6.0; s += 1.0) {
            let t = (s - 0.5) / 6.0;
            let h = textureSampleGrad(surf_a, veg_samp, o.uv + sspan * t, layer, duv1, duv2).a;
            over = max(over, (h - (o.h + hit * t)) * (1.3 - t));
        }
        o.sun = 1.0 - smoothstep(0.0, 0.10, over);
    }
    return o;
}

// ------------------------------------------------------------------ material

struct VegMaterial {
    albedo: vec3f,
    normal: vec3f,       // world space, facing the viewer for two-sided surfaces
    roughness: f32,
    translucency: f32,   // 0 = opaque wood/stone, 1 = thin leaf
    ao: f32,
    alpha: f32,          // coverage before alpha-to-coverage sharpening
    foliage: f32,        // 1 for leaves, needles, fronds and impostors of them
    depth: vec3f,        // impostors: from the card to the real crown surface (render frame, metres)
    canopy: f32,         // impostors near the tree draw limit: 1 = shaded as a piece of the terrain's canopy layer
    sun: f32,            // 1 = lit, 0 = in the shadow of the surface's own relief
};

// Tangent frame from screen-space derivatives (no vertex tangents needed).
fn perturb(n: vec3f, dp1: vec3f, dp2: vec3f, duv1: vec2f, duv2: vec2f, tn: vec3f) -> vec3f {
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-12));
    return normalize(t * inv * tn.x + b * inv * tn.y + n * tn.z);
}

fn unpack_normal(b: vec4f, strength: f32) -> vec3f {
    let xy = (b.xy * 2.0 - 1.0) * strength;
    return vec3f(xy, sqrt(max(1.0 - dot(xy, xy), 0.05)));
}

// Impostor atlas: eight 0.25 x 0.375 side tiles, one 0.25 x 0.25 top tile below.
fn imp_uv(frame: f32, uv: vec2f) -> vec2f {
    let cuv = clamp(vec2f(uv.x, uv.y), vec2f(0.012), vec2f(0.988));
    return (vec2f(frame % 4.0, floor(frame / 4.0)) + cuv) * vec2f(0.25, 0.375);
}

// needle foliage (the list of vegtex.rs, is_needle): pine, spruce, spruce shoot, fir, larch
fn is_needle(layer: i32) -> bool {
    return layer == 4 || layer == 5 || (layer >= 18 && layer <= 20);
}

fn veg_material(i: VOut, front: bool, dp1: vec3f, dp2: vec3f, duv1: vec2f, duv2: vec2f, do1: vec3f, do2: vec3f) -> VegMaterial {
    let mat = i.mat & 0xffu;
    let layer = i32((i.mat >> 8u) & 0xffu);
    let dist = length(i.rel);
    let view = -i.rel / max(dist, 1e-3);
    var m: VegMaterial;
    m.albedo = i.color;
    m.normal = normalize(i.normal);
    m.roughness = 0.8;
    m.translucency = 0.0;
    m.ao = i.ao;
    m.alpha = 1.0;
    m.foliage = 0.0;
    m.depth = vec3f(0.0);
    m.canopy = 0.0;
    m.sun = 1.0;
    var ng = normalize(cross(dp1, dp2));
    if (dot(ng, view) < 0.0) { ng = -ng; }

    if (mat == MAT_BARK) {
        // Relief: within a few metres the bark is traced as a height field (see relief_trace). It fades out
        // by 15 m and on young, thin wood, so far trees and twigs pay nothing.
        var uvb = i.uv;
        // Smooth bark (birch, beech) shows its scars and blotches as a stamp repeated up the trunk.
        // Each repeat of the texture is turned round the stem by its own amount (and cross-faded over
        // the join, below), so no two stretches of trunk (and no two trees) show the same marks.
        let row = floor(i.uv.y);
        var o0 = 0.0;
        if (layer == 1 || layer == 2) {
            o0 = rand_u(u32(i32(row) + 4096) * 7u + i.seed * 13u);
            uvb.x += o0;
        }
        var relief_h = 1.0;
        // where the mesh itself already carries the broad relief (the fine near-trunk mesh), only the rest is traced
        let residual = select(1.0, 0.4, (i.mat & 0x10000u) != 0u);
        let relief_m = relief_depth(layer) * residual * (1.0 - smoothstep(8.0, 15.0, dist)) * (1.0 - max(i.color.b * 2.0 - 1.0, 0.0));
        let relief_on = clamp(relief_m / 0.002, 0.0, 1.0);
        if (relief_m > 0.001) {
            let rl = relief_trace(layer, uvb, duv1, duv2, dp1, dp2, m.normal, view, relief_m);
            uvb = rl.uv;
            relief_h = rl.h;
            m.sun = mix(1.0, rl.sun, relief_on);
        }
        var a = textureSampleGrad(surf_a, veg_samp, uvb, layer, duv1, duv2);
        var b = textureSampleGrad(surf_b, veg_samp, uvb, layer, duv1, duv2);
        if (layer == 1 || layer == 2) {
            let f = i.uv.y - row;
            if (f < 0.14) {
                let o1 = rand_u(u32(i32(row) + 4095) * 7u + i.seed * 13u);
                let uv1 = vec2f(uvb.x + o1 - o0, uvb.y);
                let w = smoothstep(0.0, 0.14, f);
                a = mix(textureSampleGrad(surf_a, veg_samp, uv1, layer, duv1, duv2), a, w);
                b = mix(textureSampleGrad(surf_b, veg_samp, uv1, layer, duv1, duv2), b, w);
            }
        }
        m.albedo = a.rgb * i.color.r * 1.5; // 1 / BARK_TINT (treegen.rs)
        // tone that does not tile: broad lighter and darker reaches of bark, different on every tree,
        // paler and drier up the stem
        let tone_n = fbm(vec2f(i.opos.y * 0.9 + i.opos.x * 0.8 + f32(i.seed % 31u), i.opos.z * 0.8), 2u, 81u);
        let tree_n = rand_u(i.seed * 3u + 11u);
        let wn = m.normal;
        // vertex colour blue: below a half it marks the rain track under a fork, above it young, thin wood
        let young = max(i.color.b * 2.0 - 1.0, 0.0);
        let rain_v = select(0.0, i.color.b / 0.49, i.color.b < 0.497);
        // a stem is not one tone: dark and damp at the foot, bleached on the side the sun reaches,
        // duller to the north, paler and drier up towards the crown
        m.albedo *= (0.84 + 0.34 * (tone_n * 0.5 + 0.5)) * (0.90 + 0.20 * tree_n) * mix(0.80, 1.08, smoothstep(0.2, 7.0, i.opos.y + tone_n * 1.5)) * (1.0 - 0.07 * wn.z + 0.04 * wn.x);
        m.albedo = mix(m.albedo, m.albedo * vec3f(1.07, 1.0, 0.90), (tree_n - 0.5) * 0.8 + tone_n * 0.25);
        // young bark has not yet split as deep as the trunk's
        var tn = unpack_normal(b, 1.0 - 0.45 * young);
        m.roughness = b.z;
        // the floor of a furrow sees a slit of sky
        var cavity = b.w * (1.0 - 0.55 * relief_on * pow(1.0 - relief_h, 1.5));
        // Moss and algae: near the ground, on the north side (+Z) and on top of leaning wood.
        let patch_n = fbm(i.opos.xz * 2.3 + vec2f(i.opos.y * 1.7, f32(i.seed % 13u)), 3u, 77u) * 0.5 + 0.5;
        let patch2 = fbm(i.opos.xz * 9.0 + vec2f(i.opos.y * 6.0, 3.0), 2u, 79u) * 0.5 + 0.5;
        let low = 1.0 - smoothstep(0.05, 1.5, i.opos.y + (patch_n - 0.5) * 1.4);
        let north = 0.12 + 0.88 * smoothstep(-0.2, 0.8, wn.z);
        let top = smoothstep(0.45, 0.9, wn.y);
        var moss = i.color.g * clamp(low * north + top * 0.9, 0.0, 1.0);
        moss = smoothstep(0.58, 0.80, moss * 0.62 + patch_n * 0.28 + patch2 * 0.22 + (0.5 - a.a) * 0.3);
        // green algae film reaches higher than the moss cushions
        let algae = i.color.g * (0.25 + 0.75 * north) * (1.0 - smoothstep(0.3, 6.0, i.opos.y + (patch_n - 0.5) * 3.0)) * (0.35 + 0.65 * patch2);
        m.albedo = mix(m.albedo, mix(m.albedo * vec3f(0.60, 0.95, 0.40), vec3f(0.070, 0.105, 0.040), 0.45), smoothstep(0.12, 0.62, algae) * select(0.62, 0.26, layer == 4 || layer == 5));
        // crustose lichen: sharp-edged pale grey-green crusts, flat and matt, more of them on the shaded side
        // (noise taken on the two upright planes and blended by facing, so the blotches are round on every side)
        let cz = smoothstep(0.3, 0.7, wn.z * wn.z / max(wn.x * wn.x + wn.z * wn.z, 1e-4));
        let sd = f32(i.seed % 17u);
        let crust_n = mix(fbm(i.opos.zy * 15.0 + sd, 2u, 85u), fbm(i.opos.xy * 15.0 + sd, 2u, 87u), cz) * 0.5 + 0.5;
        // small, soft-edged, mostly on the weather side (-X); smooth barks only: on furrowed bark they read as paint
        let weather = smoothstep(-0.3, 0.8, -wn.x);
        let crust = smoothstep(0.70, 0.80, crust_n * 0.72 + patch_n * 0.16 + (a.a - 0.5) * 0.14 + 0.10 * weather) * (1.0 - young) * select(0.0, 1.0, layer == 1 || layer == 2);
        m.albedo = mix(m.albedo, mix(m.albedo * 1.25, vec3f(0.185, 0.205, 0.160), 0.6) * (0.8 + 0.4 * patch2), crust * 0.30);
        m.roughness = mix(m.roughness, 0.96, crust);
        tn = normalize(vec3f(tn.xy * (1.0 - 0.5 * crust), tn.z));
        // rain track below a fork: dark, damp, a little green at its edges, broken into runnels
        if (rain_v > 0.02) {
            let run = fbm(vec2f(i.uv.x * 7.0, i.uv.y * 0.35 + f32(i.seed % 7u)), 2u, 83u);
            let wet = smoothstep(0.30, 0.85, rain_v * (0.70 + 0.9 * run));
            m.albedo = mix(m.albedo, m.albedo * vec3f(0.60, 0.63, 0.56), wet);
            m.albedo = mix(m.albedo, m.albedo * vec3f(0.70, 0.98, 0.50), wet * (1.0 - wet) * 1.2 * i.color.g);
            m.roughness = mix(m.roughness, 0.55, wet * 0.6);
        }
        if (moss > 0.01) {
            // the cushion stands proud of the bark: its rim turns the normal outward and shades the bark beside it
            let mdx = dpdx(moss);
            let mdy = dpdy(moss);
            let r1 = cross(dp2, wn);
            let r2 = cross(wn, dp1);
            let det = dot(dp1, r1);
            let grad = sign(det) * (mdx * r1 + mdy * r2) * 0.014;
            m.normal = normalize(abs(det) * wn - grad);
            m.albedo *= 1.0 - 0.45 * moss * (1.0 - moss) * 4.0;
            let muv = i.uv * 1.7;
            let ma = textureSampleGrad(surf_a, veg_samp, muv, SURF_MOSS, duv1 * 1.7, duv2 * 1.7);
            let mb = textureSampleGrad(surf_b, veg_samp, muv, SURF_MOSS, duv1 * 1.7, duv2 * 1.7);
            m.albedo = mix(m.albedo, mix(vec3f(dot(ma.rgb, vec3f(0.3, 0.6, 0.1))), ma.rgb, 0.7) * 0.6, moss);
            tn = normalize(mix(tn, unpack_normal(mb, 1.0), moss));
            m.roughness = mix(m.roughness, 0.95, moss);
            cavity = mix(cavity, mb.w, moss);
        }
        // damp, dirty foot of the trunk
        m.albedo *= mix(0.62, 1.0, smoothstep(-0.05, 0.45, i.opos.y)) ;
        m.normal = perturb(m.normal, dp1, dp2, duv1, duv2, tn);
        // a stem stands under its own crown: most of the sky is hidden from it
        m.ao = i.ao * cavity * 0.62;
    } else if (mat == MAT_LEAF) {
        // (a shed leaf on the ground: a finer mip than its size on screen asks for, see veg_alpha)
        let lg = select(1.0, LITTER_MIP, i.sea.w < -0.5);
        let a = textureSampleGrad(leaf_a, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg);
        let b = textureSampleGrad(leaf_b, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg);
        let plate = smoothstep(14.0, 45.0, dist);
        m.albedo = a.rgb * i.color;
        if (i.sea.x + i.sea.z > 0.0) { m.albedo = season_leaf(m.albedo, i.sea, (i.ao - 0.5) * 0.5); }
        if (i.basis.y > 1.5) {
            // sagebrush: silvery grey-green, hardly any of the leaf green left
            let sl = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
            m.albedo = mix(m.albedo, vec3f(sl), 0.70) * vec3f(1.62, 1.70, 1.52);
        }
        // the inside of a crown is dark: leaves there see little sky and less sun
        m.albedo *= mix(0.80, 1.0, smoothstep(0.25, 0.85, i.ao));
        // Cut-out threshold relaxes with distance so thin leaves keep their coverage in the mips.
        // (needle sprays keep a firmer threshold or they fatten into solid blobs)
        let needle = is_needle(layer);
        // the mips keep the coverage of the full image (vegtex.rs), so the cut stays near one half
        let thr = mix(0.5, select(0.42, 0.46, needle), smoothstep(12.0, 90.0, dist));
        m.alpha = a.a - thr;
        let tn = unpack_normal(b, 1.0);
        let card_n = perturb(ng, dp1, dp2, duv1, duv2, vec3f(tn.xy * select(-1.0, 1.0, front), tn.z));
        // Blend the true leaf normal with the smooth crown normal: detail up close, calm shading far away.
        var crown = m.normal;
        if (dot(crown, view) < -0.25) { crown = normalize(crown + view * 0.6); }
        let near = 1.0 - smoothstep(2.5, 9.0, dist);
        m.normal = normalize(mix(card_n, crown, mix(0.45, 0.85, smoothstep(8.0, 60.0, dist)) * (1.0 - 0.3 * near)));
        m.translucency = b.z * select(1.0, 0.25, needle);
        // the blade thins towards its margin: a bright rim when the sun is behind it
        m.translucency = min(m.translucency + (1.0 - smoothstep(0.5, 0.85, a.a)) * 0.45 * near, 1.0);
        m.foliage = 1.0;
        // waxy upper cuticle: a sheen that comes and goes with the angle, broken up by the veins
        m.roughness = mix(0.62, 0.58 + 0.06 * b.z, near * select(1.0, 0.3, needle));
        if (i.sea.w < -0.5) {
            // a shed leaf lies dry and matte on the ground: no waxy sheen (it showed the sky, a grey cast at a
            // grazing look), no sun through it, and it sits in the litter's own shade
            m.roughness = 0.92;
            m.translucency *= 0.2;
            m.albedo *= 0.85;
        }
        // the face turned towards the ground is the leaf's underside, whichever way the card was wound
        if (ng.y < -0.05 && !needle) {
            // paler, matte underside
            let l = dot(m.albedo, vec3f(0.3, 0.6, 0.1));
            m.albedo = mix(m.albedo, vec3f(l * 1.1, l * 1.2, l * 0.85), 0.4 * (1.0 - plate)) * mix(0.85, 1.0, plate);
            m.roughness = 0.85;
        }
        if (i.sea.w > 0.5) {
            // a bare spray seen as a haze (veg_alpha): the colour of twigs, and no light through it
            let hz = smoothstep(14.0, 48.0, dist);
            m.albedo = mix(m.albedo, vec3f(0.094, 0.082, 0.070) * i.color, hz);
            m.translucency *= 1.0 - hz;
        }
    } else if (mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP) {
        var a: vec4f;
        var b: vec4f;
        var right = vec3f(i.basis.z, 0.0, -i.basis.x);
        var up = vec3f(0.0, 1.0, 0.0);
        var fwd = i.basis;
        if (mat == MAT_IMPOSTOR) {
            let u0 = imp_uv(i.imp.x, i.uv);
            let u1 = imp_uv(i.imp.y, i.uv);
            let g1 = duv1 * vec2f(0.25, 0.375);
            let g2 = duv2 * vec2f(0.25, 0.375);
            a = mix(textureSampleGrad(imp_a, veg_samp, u0, layer, g1, g2), textureSampleGrad(imp_a, veg_samp, u1, layer, g1, g2), i.imp.z);
            b = mix(textureSampleGrad(imp_b, veg_samp, u0, layer, g1, g2), textureSampleGrad(imp_b, veg_samp, u1, layer, g1, g2), i.imp.z);
            let dz = mix(textureSampleGrad(imp_c, veg_samp, u0, layer, g1, g2).r, textureSampleGrad(imp_c, veg_samp, u1, layer, g1, g2).r, i.imp.z);
            m.depth = fwd * ((dz - 0.5) * 2.0 * imp_half(i.imp_r.x));
            // seen from above the upright card thins out and the cap takes over
            m.alpha = 1.0 - smoothstep(0.82, 0.97, abs(i.imp.w));
        } else {
            let cuv = clamp(i.uv, vec2f(0.012), vec2f(0.988));
            let u0 = vec2f(cuv.x * 0.25, 0.75 + cuv.y * 0.25);
            a = textureSampleGrad(imp_a, veg_samp, u0, layer, duv1 * 0.25, duv2 * 0.25);
            b = textureSampleGrad(imp_b, veg_samp, u0, layer, duv1 * 0.25, duv2 * 0.25);
            m.depth = vec3f(0.0, (textureSampleGrad(imp_c, veg_samp, u0, layer, duv1 * 0.25, duv2 * 0.25).r - 0.5) * 2.0 * imp_half(i.imp_r.x), 0.0);
            right = i.basis;                               // rotated +X
            up = vec3f(-i.basis.z, 0.0, i.basis.x);        // rotated +Z
            fwd = vec3f(0.0, 1.0, 0.0);
            m.alpha = smoothstep(0.30, 0.62, abs(i.imp.w));
        }
        let tn = unpack_normal(b, 1.0);
        m.normal = normalize(right * tn.x + up * tn.y + fwd * tn.z);
        m.albedo = a.rgb * i.color;
        if (i.sea.x + i.sea.z + i.sea.w > 0.0) {
            // the leaves of the baked crown (the wood has no translucency) take the season's colour; where they
            // have fallen the texel stands for the twigs behind them
            let fol = smoothstep(0.05, 0.4, b.z);
            let pn = imp_patch(i);
            m.albedo = mix(m.albedo, season_leaf(m.albedo, i.sea, (i.uv.y - 0.5) * 0.4 + (pn - 0.5) * 0.3), fol);
            if (pn < i.sea.w) {
                let lw = clamp(dot(a.rgb, vec3f(0.25, 0.60, 0.15)) / 0.066, 0.6, 1.4);
                m.albedo = mix(m.albedo, vec3f(0.100, 0.086, 0.074) * lw * (0.8 + 0.4 * rand_u(i.seed * 3u + 11u)), fol);
                b.z *= 1.0 - fol;
            }
        }
        // In a canopy only the tops of the crowns see the sun and the sky: their flanks are shaded by
        // the neighbours and the gaps between crowns are dark pits. From the side that is the height up
        // the card, from above the baked height of the crown surface.
        var crown_h = i.uv.y;
        if (mat == MAT_IMPOSTOR_TOP) { crown_h = clamp(m.depth.y / max(imp_half(i.imp_r.x), 0.01) * 0.5 + 0.62, 0.0, 1.0); }
        let pit = smoothstep(0.30, 0.92, crown_h);
        m.albedo *= mix(0.60, 1.0, pit);
        // The mesh this card stands for shades itself: only the leaves on the sunward shell of the crown are
        // in the sun, the rest of the crown lies in its own shadow. A card cannot cast that shadow on itself,
        // so it is worked out from where the texel sits in the crown.
        var rad = right * (i.uv.x * 2.0 - 1.0) + up * (i.uv.y * 2.0 - 1.0) + vec3f(0.0, 0.7, 0.0);
        if (mat == MAT_IMPOSTOR) {
            rad = right * (i.uv.x * 2.0 - 1.0) + vec3f(0.0, 1.3, 0.0) * (i.uv.y * 2.0 - 1.15) + fwd * (dot(m.depth, fwd) / max(imp_half(i.imp_r.x), 0.01) + 0.25);
        }
        let own_shade = smoothstep(-0.50, 0.45, dot(normalize(rad), G.sun_dir.xyz));
        m.albedo *= mix(0.58, 0.95, own_shade);
        m.alpha *= smoothstep(0.16, 0.66, a.a);
        m.alpha -= 0.5;
        m.translucency = b.z;
        m.foliage = smoothstep(0.05, 0.4, b.z);
        m.ao = b.w * mix(0.55, 1.0, pit);
        m.roughness = 0.6;
        // Towards the draw limit the trees hand over to the canopy layer of the terrain (terrain.wgsl), which
        // is one lit surface with crowns drawn on it. Over the last third of the way a tree takes on that
        // surface's colour and lighting, so where the two meet there is no step in tone, only the trees'
        // relief giving out.
        m.canopy = smoothstep(0.60, 0.86, dist / max(G.lod.w, 1.0));
        if (m.canopy > 0.0) {
            m.normal = normalize(mix(m.normal, local_up(i.rel), m.canopy * 0.85));
            m.ao = mix(m.ao, 0.5, m.canopy);
            m.roughness = mix(m.roughness, 0.97, m.canopy);
            m.translucency *= 1.0 - m.canopy;
            m.depth *= 1.0 - m.canopy;
        }
    } else if (mat == MAT_TRIPLANAR) {
        // Rocks: three planar projections in object space, blended by the normal.
        var on = normalize(i.onormal);
        let s = 0.42;
        var px = i.opos.zy * s;
        var py = i.opos.xz * s;
        var pz = i.opos.xy * s;
        var gx1 = do1.zy * s; var gx2 = do2.zy * s;
        var gy1 = do1.xz * s; var gy2 = do2.xz * s;
        var gz1 = do1.xy * s; var gz2 = do2.xy * s;
        let bedrock = layer == SURF_BEDROCK;
        if (bedrock) {
            // (ground agent) outcrops are the terrain's own rock: same world-anchored side
            // projections, tile and dip as the rock layer in terrain.wgsl, so beds run through
            let tf = 15.3;
            let wpp = (i.rel + (G.cam_pos.xyz - floor(G.cam_pos.xyz / tf) * tf)) / tf;
            let wq = vec3f(wpp.x, wpp.y + wpp.x * 0.17 - wpp.z * 0.11, wpp.z);
            let e1 = dp1 / tf; let e2 = dp2 / tf;
            let f1 = vec3f(e1.x, e1.y + e1.x * 0.17 - e1.z * 0.11, e1.z);
            let f2 = vec3f(e2.x, e2.y + e2.x * 0.17 - e2.z * 0.11, e2.z);
            on = m.normal;
            px = wq.zy + vec2f(0.37, 0.61); py = wq.xz * 3.0; pz = wq.xy + vec2f(0.37, 0.61);
            gx1 = f1.zy; gx2 = f2.zy; gy1 = f1.xz * 3.0; gy2 = f2.xz * 3.0; gz1 = f1.xy; gz2 = f2.xy;
        }
        // Relief, by the same rule as bark and the terrain's rock: the height map is traced on the
        // projection that faces the surface most squarely, and the point found under the surface is
        // then looked up in all three projections, so they stay registered with each other.
        var rock_h = 1.0;
        let rock_m = relief_depth(layer) * (1.0 - smoothstep(8.0, 15.0, dist));
        if (rock_m > 0.001) {
            let wa = abs(on);
            var ru = pz; var rg1 = gz1; var rg2 = gz2;
            if (wa.x >= wa.y && wa.x >= wa.z) { ru = px; rg1 = gx1; rg2 = gx2; } else if (wa.y >= wa.z) { ru = py; rg1 = gy1; rg2 = gy2; }
            let rl = relief_trace(layer, ru, rg1, rg2, dp1, dp2, m.normal, view, rock_m);
            let ndv_r = dot(m.normal, view);
            let lat = -(view - m.normal * ndv_r) * (rock_m * (1.0 - rl.h) / max(ndv_r, 0.28));
            px += relief_uv(gx1, gx2, dp1, dp2, m.normal, lat);
            py += relief_uv(gy1, gy2, dp1, dp2, m.normal, lat);
            pz += relief_uv(gz1, gz2, dp1, dp2, m.normal, lat);
            rock_h = rl.h;
            m.sun = rl.sun;
        }
        var w = pow(abs(on), vec3f(4.0));
        w /= (w.x + w.y + w.z);
        let a0 = textureSampleGrad(surf_a, veg_samp, px, layer, gx1, gx2) * w.x + textureSampleGrad(surf_a, veg_samp, py, layer, gy1, gy2) * w.y + textureSampleGrad(surf_a, veg_samp, pz, layer, gz1, gz2) * w.z;
        let bx = textureSampleGrad(surf_b, veg_samp, px, layer, gx1, gx2);
        let by = textureSampleGrad(surf_b, veg_samp, py, layer, gy1, gy2);
        let bz = textureSampleGrad(surf_b, veg_samp, pz, layer, gz1, gz2);
        var b = bx * w.x + by * w.y + bz * w.z;
        var a = a0;
        if (bedrock) {
            // (ground agent) the terrain's near tile (1.7 m) carries the close grain: without it
            // a 3 m outcrop shows a blurred corner of the 15 m tile and reads as putty
            let s9 = vec2f(0.37, 0.61);
            let an = textureSampleGrad(surf_a, veg_samp, (px - s9) * 9.0, layer, gx1 * 9.0, gx2 * 9.0) * w.x + textureSampleGrad(surf_a, veg_samp, py * 3.0, layer, gy1 * 3.0, gy2 * 3.0) * w.y + textureSampleGrad(surf_a, veg_samp, (pz - s9) * 9.0, layer, gz1 * 9.0, gz2 * 9.0) * w.z;
            // same mix as ground_layer() in terrain.wgsl: near grain tinted by the far tile's colour
            let nw = 1.0 - smoothstep(18.0, 70.0, length(i.rel));
            let far_avg = textureSampleLevel(surf_a, veg_samp, px, layer, 5.0) * w.x + textureSampleLevel(surf_a, veg_samp, py, layer, 5.0) * w.y + textureSampleLevel(surf_a, veg_samp, pz, layer, 5.0) * w.z;
            let near_avg = textureSampleLevel(surf_a, veg_samp, vec2f(0.5), layer, 9.0);
            let tinted = vec4f(an.rgb * clamp(far_avg.rgb / max(near_avg.rgb, vec3f(0.01)), vec3f(0.6), vec3f(1.6)), an.a);
            a = mix(a, tinted, nw);
        }
        // (ground agent) rock tone: per-vertex tone, a broad object-space drift so the 2.4 m tile
        // never reads as a pattern, darker rain-streaked sides and paler bleached tops
        let drift = fbm(i.opos.xz * 0.8 + i.opos.yy * 0.6 + vec2f(f32(i.seed % 13u)), 3u, 77u);
        let streak = fbm(vec2f(i.opos.x * 2.6 + i.opos.z * 1.9, i.opos.y * 0.35), 3u, 76u) * (1.0 - abs(on.y));
        m.albedo = a.rgb * select(i.basis, vec3f(1.0), bedrock || layer == SURF_LITTER) * i.color.r * select(0.36, 0.76, bedrock) * (1.0 + 0.22 * drift) * (1.0 - 0.28 * smoothstep(0.0, 0.5, streak)) * mix(0.9, select(1.02, 1.1, bedrock), smoothstep(0.2, 0.9, on.y)); // (ground agent) loose stone: weathered grey, not chalk
        // (ground agent) bedrock carries the terrain rock's own tone (its mean weathering factor), nothing per object
        if (bedrock) {
            // the same world-anchored weathering fields as the rock layer in terrain.wgsl (var1, var2, patch_n there)
            let wp = wpos_from_rel(0u, i.rel);
            let var1 = fbm3(wp, 5, 8u, 2u, 21u) * 0.5 + 0.5;
            let var2 = fbm3(wp, 5, 5u, 2u, 22u) * 0.5 + 0.5;
            let patch_w = fbm3(wp, 3, 6u, 2u, 23u) * 0.5 + 0.5;
            let wth = clamp(patch_w * 1.3 - var1 * 0.3, 0.0, 1.0);
            // strongly coloured beds of the far tile would paint a whole slab face one hue: keep them faint
            let grey = vec3f(dot(a.rgb, vec3f(0.3, 0.6, 0.1)));
            m.albedo = mix(a.rgb, grey * vec3f(1.02, 1.0, 0.96), 0.55) * mix(vec3f(0.80, 0.86, 0.80), vec3f(1.08, 1.05, 1.0), var2) * mix(0.58, 1.05, smoothstep(0.16, 0.66, wth)) * 0.9;
        }
        if (!bedrock && layer != SURF_LITTER) {
            // (ground agent) crisp crystal grain within a few metres: the 2.4 m tile alone goes soft at arm's length
            // crystals a few millimetres across, each its own tone (pale feldspar, grey quartz, dark
            // mica flecks), anchored in the world: sharp however close the camera comes
            let dw = 1.0 - smoothstep(2.0, 6.0, length(i.rel));
            if (dw > 0.0) {
                let wpr = wpos_from_rel(0u, i.rel);
                let c1 = cellular3(wpr, 230, 0u, 91u);
                let c2 = cellular3(wpr, 64, 0u, 92u);
                let grain = mix(0.78, 1.20, c1.y) * mix(0.90, 1.10, c2.y) * (1.0 - 0.45 * step(c1.y, 0.11)) * (1.0 - 0.18 * smoothstep(0.35, 0.55, c1.x));
                m.albedo *= mix(1.0, grain, dw);
            }
        }
        // (ground agent) heaps of drifted leaves wear the forest floor's own litter texture
        if (layer == SURF_LITTER) { m.albedo = a.rgb * i.color.r; }
        m.roughness = b.z;
        // whiteout-style detail: add the tangent-plane bumps of the dominant projections
        let nx = perturb(m.normal, dp1, dp2, gx1, gx2, unpack_normal(bx, 1.0));
        let ny = perturb(m.normal, dp1, dp2, gy1, gy2, unpack_normal(by, 1.0));
        let nz = perturb(m.normal, dp1, dp2, gz1, gz2, unpack_normal(bz, 1.0));
        let geo = m.normal;
        m.normal = normalize(nx * w.x + ny * w.y + nz * w.z);
        // moss cushions on the upward faces, thicker on the north side
        let patch_n = fbm(i.opos.xz * 1.9 + vec2f(f32(i.seed % 17u)), 3u, 78u) * 0.5 + 0.5;
        var moss = i.color.g * smoothstep(0.35, 0.8, geo.y + 0.25 * geo.z) ;
        if (layer == SURF_LITTER) { moss = 0.0; } // (ground agent)
        moss = smoothstep(0.62, 0.86, moss * 0.42 + patch_n * 0.62 + (0.5 - a.a) * 0.5); // (ground agent) patchy, in the hollows of the grain
        if (moss > 0.01) {
            let ma = textureSampleGrad(surf_a, veg_samp, py * 2.0, SURF_MOSS, gy1 * 2.0, gy2 * 2.0);
            let mb = textureSampleGrad(surf_b, veg_samp, py * 2.0, SURF_MOSS, gy1 * 2.0, gy2 * 2.0);
            m.albedo = mix(m.albedo, mix(vec3f(dot(ma.rgb, vec3f(0.3, 0.6, 0.1))), ma.rgb, 0.7) * 0.6, moss);
            m.normal = normalize(mix(m.normal, perturb(geo, dp1, dp2, gy1 * 2.0, gy2 * 2.0, unpack_normal(mb, 1.0)), moss));
            m.roughness = mix(m.roughness, 0.95, moss);
        }
        if (!bedrock && layer != SURF_LITTER) { m.albedo *= mix(0.6, 1.0, smoothstep(0.0, 0.3, i.opos.y)); } // (ground agent) outcrops are buried: no dark foot
        m.ao = i.ao * mix(b.w, 1.0, moss * 0.5) * (1.0 - 0.5 * pow(1.0 - rock_h, 1.5));
    } else {
        // MAT_CAP and anything else: plain vertex colour
        m.roughness = 0.72; // (ground agent) dead leaves, cones and mushroom caps are matt
        if (layer == 3 && i.sea.x + i.sea.z > 0.0) { m.albedo = season_leaf(m.albedo, i.sea, 0.0); }
        if (layer == 1) {
            // torn-up soil of a root plate: crumbs, grit and fine root hairs instead of smooth clay
            // two oblique projections, neither aligned with an axis: one alone smears into stripes along
            // its own direction, and axis-aligned ones add up to a visible lattice
            let q1 = vec2f(dot(i.opos, vec3f(0.80, 0.36, -0.48)), dot(i.opos, vec3f(0.27, 0.62, 0.74)));
            let q2 = vec2f(dot(i.opos, vec3f(-0.41, 0.71, 0.57)), dot(i.opos, vec3f(0.69, -0.33, 0.64)));
            let wq = vec2f(fbm(q2 * 5.0, 2u, 94u), fbm(q1 * 5.0 + vec2f(7.0, 3.0), 2u, 93u)) * 0.12;
            let g1 = (fbm((q1 + wq) * 11.0, 4u, 95u) + fbm((q2 - wq) * 13.0 + vec2f(17.0, 5.0), 4u, 97u)) * 0.75;
            let g2 = (fbm((q1 - wq) * 47.0, 3u, 96u) + fbm((q2 + wq) * 53.0 + vec2f(9.0, 23.0), 3u, 99u)) * 0.75;
            m.albedo *= (0.55 + 0.55 * (g1 * 0.5 + 0.5)) * (0.70 + 0.60 * (g2 * 0.5 + 0.5));
            m.albedo = mix(m.albedo, vec3f(0.19, 0.15, 0.10), smoothstep(0.35, 0.6, g2) * 0.35);
            m.ao = i.ao * (0.55 + 0.45 * smoothstep(-0.4, 0.3, g1));
            m.roughness = 0.95;
        }
    }
    return m;
}

// ------------------------------------------------------------------ lighting

struct FOut { @location(0) color: vec4f };

fn shade(m: VegMaterial, i: VOut) -> vec3f {
    // Material -> shared lighting model (shaders/lighting.wgsl).
    let foliage = m.foliage > 0.5;
    var alb = m.albedo;
    if (foliage) {
        // far foliage is seen through air and as a mix of leaf, twig and shadow: never a pure green
        let lum_f = dot(alb, vec3f(0.25, 0.60, 0.15));
        alb = mix(vec3f(lum_f) * vec3f(1.0, 1.04, 0.92), alb, mix(0.92, 0.70, smoothstep(25.0, 260.0, length(i.rel))));
    }
    if (m.canopy > 0.0) {
        // the canopy layer's leaf colour (terrain.wgsl, leaf_b), with the tree's own tone drift
        let lum_c = dot(m.albedo, vec3f(0.25, 0.60, 0.15));
        alb = mix(alb, vec3f(0.040, 0.092, 0.024) * clamp(lum_c / 0.035, 0.72, 1.28), m.canopy);
    }
    // a gust running over a wood or a stand of tall grass (the same field as the ground's, terrain.wgsl gust_far):
    // the leaves and blades it bends turn up their paler undersides, so the wave crossing a meadow or a hillside
    // shows from afar (close by it shows by moving: wind_offset)
    let dr = length(i.rel);
    if (foliage && dr > 8.0 && G.fog.w > 0.05) {
        let gf = wind_gust_far(G.cam_pos.xz + i.rel.xz, G.cam_pos.w) * min(G.fog.w, 1.5) * smoothstep(8.0, 30.0, dr);
        alb = mix(alb, alb * vec3f(1.40, 1.36, 1.16), gf);
    }
    let height01 = clamp(i.ao, 0.0, 1.0);
    var s = surface_default();
    s.albedo = alb;
    s.n = m.normal;
    s.rough = m.roughness;
    s.ao = mix(0.35, 1.0, m.ao);
    s.sun_occ = m.sun;
    // (snow on leaves and needles by the one rule for every distance: tree_snow in lighting.wgsl)
    s.foliage = m.foliage;
    if (foliage) {
        // A crown seen from afar is a rough volume: leaves shadow each other's highlights, so the
        // gloss of single leaves must fade with distance or far crowns turn white under the sky.
        let far = smoothstep(6.0, 70.0, length(i.rel));
        s.rough = mix(m.roughness, 0.97, far);
        s.f0 = mix(select(0.028, 0.015, m.roughness > 0.8), 0.006, far);
        s.wrap = 0.35 * (1.0 - m.canopy);
        s.leak = 0.22 * (1.0 - m.canopy);
        // (a turned leaf has lost its chlorophyll: the light that comes through it is warm, not green)
        s.trans = alb * mix(vec3f(0.85, 1.05, 0.45), vec3f(1.12, 0.84, 0.40), clamp(i.sea.x, 0.0, 1.0)) * (0.35 + 0.65 * m.translucency) * (1.0 - m.canopy);
        // leaves deep in the crown or near the ground see little open sky
        s.sky_vis = mix(mix(0.42, 1.0, height01 * height01), 1.0, m.canopy);
    } else {
        // bark is dark and deeply rough: at the usual 4 % the sky's mirror image outweighs its own colour and
        // shaded trunks turn blue
        s.f0 = select(0.03, 0.008, (i.mat & 0xffu) == MAT_BARK);
        // trunks stand under the canopy, in light that has come through leaves: not the blue of the open sky
        if ((i.mat & 0xffu) == MAT_BARK) { s.albedo *= mix(vec3f(1.10, 1.0, 0.78), vec3f(1.04, 1.0, 0.92), height01); }
        s.sky_vis = select(1.0, mix(0.22, 1.0, height01 * height01), (i.mat & 0xffu) == MAT_BARK);
        // the crown over a trunk is not the only one: neighbours close the sky as well, which the map of the
        // canopy knows (lit() reads it for ground that faces up only; a trunk or a boulder stands on that ground)
        let mb = i.mat & 0xffu;
        if (mb == MAT_BARK || mb == MAT_TRIPLANAR) {
            s.sky_vis = min(s.sky_vis, mix(0.12, 1.0, sky_visibility(i.rel + m.normal * 0.8, s.up, i.clip.xy, s.sky_vis)));
        }
        // (ground agent) litter, cones and mushrooms lie on the floor under whatever stands above them
        // (not the solids of the low-poly art style, layers 2 and 3: those are whole trees and stones)
        if ((i.mat & 0xffu) == MAT_CAP && ((i.mat >> 8u) & 0xffu) < 2u) { s.sky_vis = 0.4; }
        // an animal's coat: plain diffuse falling to nothing at the edge of the sunlit side, where its own shadow
        // begins (light wrapped past that edge is cut off by the shadow map in a hard line, and a round neck reads
        // as two flat planes); instead the hair takes in more of the sky and of the light bounced off the ground,
        // so a dark animal's shadowed side is a deep, rounded brown, not a black cut-out
        if ((i.mat & 0xffu) == MAT_FAUNA) {
            s.ao = s.ao * 1.45;
            // a falling leaf lets the sun through; a mote scatters it forward and is barely there in the shade
            if (i.imp.w > 45.0) { s.trans = alb * 5.0; s.ao = 0.15; } else if (i.imp.w > 35.0) { s.trans = alb * 0.7; }
        }
    }
    // Impostors are lit where the crown surface really is, not on the flat card: the shadow lookup then
    // puts the sunward half of the crown in light and the far half in its own shade.
    g_place_snow = i.imp_r.y;
    var col = lit(s, i.rel + m.depth, i.clip.xy);
    return apply_fog(col, i.rel);
}

// Coverage of a fragment (1 or 0). The one place that decides which pixels
// vegetation covers: used by the colour pass and by the depth pre-pass, which
// must agree. Hard cut-out; temporal anti-aliasing resolves the edges, and the
// LOD cross-fade and distance fade are dithers.
fn veg_alpha(i: VOut) -> f32 {
    let duv1 = dpdx(i.uv);
    let duv2 = dpdy(i.uv);
    let mat = i.mat & 0xffu;
    let layer = i32((i.mat >> 8u) & 0xffu);
    var a = 1.0;
    if (mat == MAT_LEAF) {
        let needle = is_needle(layer);
        let thr = mix(0.5, select(0.42, 0.46, needle), smoothstep(12.0, 90.0, length(i.rel)));
        // (the single-leaf layers are drawn only near by, and their small mips have lost the leaf: a shed leaf
        // on the ground (sea.w -1, litter_v) a few metres off takes a finer one, or nothing of it is left)
        let lg = select(1.0, LITTER_MIP, i.sea.w < -0.5);
        let ta = textureSampleGrad(leaf_a, veg_samp, i.uv, layer, duv1 * lg, duv2 * lg).a;
        a = ta - thr;
        // from afar the outline of a card is feathered, so a spray never ends in the clean edge of a plate
        a += (ign(i.clip.xy + vec2f(5.0, 83.0)) - 0.5) * 0.14 * smoothstep(10.0, 40.0, length(i.rel));
        if (needle) {
            // Needle sprays further off: the needles are finer than a pixel, and a hard cut-out turns every
            // spray into a tongue-shaped plate with a clean edge. The fringe of a spray is drawn as what it is,
            // a thinning brush of needles: dense at the shoot, a haze at the tips.
            let far = smoothstep(9.0, 30.0, length(i.rel));
            if (far > ign(i.clip.xy + vec2f(47.0, 19.0))) {
                a = select(-1.0, 1.0, smoothstep(NEEDLE_FRINGE.x, NEEDLE_FRINGE.y, ta) > ign(i.clip.xy + vec2f(23.0, 41.0)));
            }
        }
        if (layer <= 3 || layer == 6) {
            // Broadleaf sprays further off: single leaves are finer than a few pixels, and the hard cut-out fills the
            // gaps between them until a spray is one leaf half a metre across. As for the needles, the rim of the
            // spray is drawn as the scatter of leaves it is, and its middle as full as the texture is.
            let far = smoothstep(11.0, 34.0, length(i.rel));
            if (far > ign(i.clip.xy + vec2f(47.0, 19.0))) {
                a = select(-1.0, 1.0, smoothstep(LEAF_FRINGE.x, LEAF_FRINGE.y, ta) > ign(i.clip.xy + vec2f(23.0, 41.0)));
            }
        }
        if (i.sea.w > 0.5) {
            // a bare spray further off: its twigs are finer than a pixel, and a hard cut-out either loses them
            // or fills the card. They are a haze as dense as the twigs are, and the crown keeps its shape.
            let far = smoothstep(14.0, 48.0, length(i.rel));
            if (far > ign(i.clip.xy + vec2f(47.0, 19.0))) {
                a = select(-1.0, 1.0, smoothstep(BARE_HAZE.x, BARE_HAZE.y, ta) * BARE_HAZE.z > ign(i.clip.xy + vec2f(23.0, 41.0)));
            }
        }
        // Up close the cut-out edge would be a staircase of whole pixels. The alpha channel is a distance
        // field (10 texels across, vegtex.rs), so the edge's true coverage is known: dither by it and let
        // temporal anti-aliasing resolve a clean, sharp outline.
        let w = max(length(duv1), length(duv2)) * 102.4;
        if (w < 0.45 && a > -0.5 * w) {
            a = select(-1.0, 1.0, clamp(a / max(w, 1e-4) + 0.5, 0.0, 1.0) > ign(i.clip.xy + vec2f(71.0, 29.0)));
        }
    } else if (mat == MAT_CAP && layer == 3) {
        // low-poly crowns: a lump the camera is about to enter thins out instead of filling the screen
        let r = length(i.rel);
        if (r < 3.0 && smoothstep(0.8, 3.0, r) <= ign(i.clip.xy + vec2f(31.0, 7.0))) { a = -1.0; }
    } else if (mat == MAT_IMPOSTOR) {
        let g1 = duv1 * vec2f(0.25, 0.375);
        let g2 = duv2 * vec2f(0.25, 0.375);
        let ta = mix(textureSampleGrad(imp_a, veg_samp, imp_uv(i.imp.x, i.uv), layer, g1, g2).a, textureSampleGrad(imp_a, veg_samp, imp_uv(i.imp.y, i.uv), layer, g1, g2).a, i.imp.z);
        a = (1.0 - smoothstep(0.82, 0.97, abs(i.imp.w))) * smoothstep(0.16 + 0.5 * imp_dry(i.imp_r.x), 0.66 + 0.5 * imp_dry(i.imp_r.x), ta) - 0.5;
        if (i.sea.w > 0.0 && a > 0.0 && imp_patch(i) < i.sea.w) {
            // leaves down: what is left of this part of the crown is a thin haze of twigs (the wood stays)
            let bz = mix(textureSampleGrad(imp_b, veg_samp, imp_uv(i.imp.x, i.uv), layer, g1, g2).z, textureSampleGrad(imp_b, veg_samp, imp_uv(i.imp.y, i.uv), layer, g1, g2).z, i.imp.z);
            if (smoothstep(0.05, 0.4, bz) * (1.0 - IMP_TWIGS) > ign(i.clip.xy + vec2f(11.0, 57.0))) { a = -1.0; }
        }
    } else if (mat == MAT_IMPOSTOR_TOP) {
        let cuv = clamp(i.uv, vec2f(0.012), vec2f(0.988));
        let ta = textureSampleGrad(imp_a, veg_samp, vec2f(cuv.x * 0.25, 0.75 + cuv.y * 0.25), layer, duv1 * 0.25, duv2 * 0.25).a;
        a = smoothstep(0.30, 0.62, abs(i.imp.w)) * smoothstep(0.16 + 0.5 * imp_dry(i.imp_r.x), 0.66 + 0.5 * imp_dry(i.imp_r.x), ta) - 0.5;
        if (i.sea.w > 0.0 && a > 0.0 && imp_patch(i) < i.sea.w) {
            let bz = textureSampleGrad(imp_b, veg_samp, vec2f(cuv.x * 0.25, 0.75 + cuv.y * 0.25), layer, duv1 * 0.25, duv2 * 0.25).z;
            if (smoothstep(0.05, 0.4, bz) * (1.0 - IMP_TWIGS) > ign(i.clip.xy + vec2f(11.0, 57.0))) { a = -1.0; }
        }
    }
    if (a <= 0.0) { return 0.0; }
    // The same noise for both LODs of a pair (their ranges are complementary). It changes every frame,
    // so temporal anti-aliasing resolves the cross-fade to a blend instead of a fixed stipple.
    let noise = ign(i.clip.xy + vec2f(17.0, 43.0));
    if (noise < i.dither.x || noise >= i.dither.y) { return 0.0; }
    if (i.fade < 0.999 && i.fade <= ign(i.clip.xy)) { return 0.0; }
    return 1.0;
}

// Screen derivatives of what a fragment's material is looked up by.
struct VegGrad { p1: vec3f, p2: vec3f, uv1: vec2f, uv2: vec2f, o1: vec3f, o2: vec3f };
fn veg_grad(i: VOut) -> VegGrad { return VegGrad(dpdx(i.rel), dpdy(i.rel), dpdx(i.uv), dpdy(i.uv), dpdx(i.opos), dpdy(i.opos)); }

fn veg_shaded(i: VOut, front: bool, g: VegGrad) -> vec3f {
    var m = veg_material(i, front, g.p1, g.p2, g.uv1, g.uv2, g.o1, g.o2);
    let fauna = (i.mat & 0xffu) == MAT_FAUNA;
    if (fauna && i.imp.w > 5.0 && i.imp.w < 35.0) {
        // a grazer's face (the point on its head at rest, and whose head it is)
        let hk = round(i.imp.w / 10.0);
        let q = i.opos;
        let ax = abs(q.x);
        if (hk == 2.0) {
            // bison, in its head's own frame (t down the face from the poll, u out of the forehead; fauna.rs)
            let h = gz_bison_head(q);
            let wq = i.opos * 32.0;
            let wa = vnoise_d(wq.zy, 11u);
            let wb = vnoise_d(wq.xz + vec2f(7.3, 1.9), 12u);
            // long curly wool over the poll and the broad forehead, short on the face, none on the muzzle
            let wl = mix(0.30, 1.0, smoothstep(0.34, 0.16, h.x)) * smoothstep(0.50, 0.44, h.x);
            // (the mop darker and deeper than the face, in curls)
            let mop = smoothstep(0.30, 0.14, h.x) * smoothstep(-0.03, 0.05, h.y);
            m.albedo *= mix(1.0, 0.62, mop) * (1.0 + wl * (0.9 * (wa.x + wb.x) * 0.5 - 0.18));
            m.normal = normalize(m.normal + wl * 0.22 * vec3f(wb.y, wa.z + wb.z, wa.y));
            // the eye: in a darker socket under a paler brow of short hair, with a wet glint high in it
            let sd = step(ax, 0.09) * 9.0;
            let de = length(h - vec2f(0.205, 0.030)) + sd;
            m.albedo *= 1.0 - 0.55 * smoothstep(0.040, 0.020, de);
            let brow = smoothstep(0.016, 0.0, abs(length(h - vec2f(0.212, 0.012)) - 0.040)) * step(0.040, h.y) * step(de, 0.06);
            m.albedo = mix(m.albedo, vec3f(0.075, 0.052, 0.034), brow * 0.8);
            let eye = smoothstep(0.019, 0.015, de);
            m.albedo = mix(m.albedo, vec3f(0.004, 0.003, 0.002), eye);
            let gl = length(h - vec2f(0.199, 0.037)) + sd;
            m.albedo = mix(m.albedo, vec3f(0.16, 0.155, 0.15), smoothstep(0.0055, 0.0035, gl));
            // nostrils: two commas on the front of the muzzle
            let dn = length(vec2f((ax - 0.036) / 0.012, (h.x - 0.548) / 0.016)) + step(h.y, 0.0) * 9.0;
            let nos = smoothstep(1.0, 0.7, dn);
            m.albedo = mix(m.albedo, vec3f(0.0015), nos);
            m.roughness = mix(m.roughness, 0.18, max(eye, 0.55 * smoothstep(0.44, 0.50, h.x)));
        } else {
            // deer and gazelle, in the head's own frame (t down the face from the back of the skull, u out of the
            // forehead, metres; fauna.rs)
            let d0 = q - vec3f(0.0, 1.305, 0.63);
            let h = vec2f(dot(d0, vec3f(0.0, -0.293, 0.956)), dot(d0, vec3f(0.0, 0.956, 0.293)));
            let wdt = mix(0.060, 0.030, smoothstep(0.10, 0.24, h.x));
            let side = smoothstep(0.50, 0.75, ax / wdt);
            let ear = smoothstep(1.325, 1.345, q.y) * smoothstep(0.045, 0.06, ax);
            let de = length(h - vec2f(0.131, 0.036)) + step(ax, 0.030) * 9.0;
            var c = pow(i.color, vec3f(1.0 / 2.2));
            if (hk == 1.0) {
                let c_in = c;
                // Thomson's gazelle: a rufous blaze down the face, a thin pale ring round the eye and the white stripe
                // from it to the muzzle over the dark one below, a white chin, the dark nose
                let sa = vec2f(0.148, 0.026);
                let sb = vec2f(0.292, -0.018);
                let ts = clamp(dot(h - sa, sb - sa) / dot(sb - sa, sb - sa), 0.0, 1.0);
                let ds = length(h - mix(sa, sb, ts));
                let hw = h - vec2f(0.0, 0.013);
                let tw = clamp(dot(hw - sa, sb - sa) / dot(sb - sa, sb - sa), 0.0, 1.0);
                let dw = length(hw - mix(sa, sb, tw));
                c = mix(c, vec3f(0.42, 0.26, 0.15), smoothstep(0.024, 0.014, ax) * smoothstep(0.015, 0.035, h.y) * smoothstep(0.04, 0.08, h.x) * (1.0 - ear));
                c = mix(c, vec3f(0.84, 0.81, 0.75), smoothstep(-0.036, -0.044, h.y) * smoothstep(0.16, 0.20, h.x));
                c = mix(c, vec3f(0.82, 0.79, 0.72), side * smoothstep(0.0055, 0.0040, dw) * (1.0 - ear));
                c = mix(c, vec3f(0.14, 0.08, 0.045), side * smoothstep(0.0085, 0.0060, ds) * (1.0 - ear));
                c = mix(c, mix(c, vec3f(0.82, 0.79, 0.72), 0.65), smoothstep(0.0125, 0.0108, de));
                // ears: fawn, dark at the tip
                c = mix(c, mix(vec3f(0.50, 0.38, 0.26), vec3f(0.30, 0.22, 0.15), smoothstep(1.40, 1.44, q.y)), ear);
                // (fading with distance before they turn into a sharp toy-like mask)
                c = mix(c_in, c, 0.35 + 0.65 * i.imp.z);
            } else {
                // deer: the pale band behind the dark nose, a little pale round the eye, the ears' dark rims
                c = mix(c, vec3f(0.62, 0.57, 0.50), smoothstep(0.255, 0.265, h.x) * smoothstep(0.292, 0.282, h.x));
                c = mix(c, mix(c, vec3f(0.55, 0.47, 0.38), 0.6), smoothstep(0.0135, 0.0115, de));
                c = mix(c, vec3f(0.18, 0.13, 0.10), ear * smoothstep(1.40, 1.44, q.y));
            }
            let nose = smoothstep(0.296, 0.304, h.x) * smoothstep(-0.014, -0.004, h.y) * (1.0 - ear);
            c = mix(c, vec3f(0.05, 0.04, 0.035), nose);
            let eye = smoothstep(0.0090, 0.0075, de);
            c = mix(c, vec3f(0.03, 0.022, 0.016), eye);
            m.albedo = pow(c, vec3f(2.2));
            m.roughness = mix(m.roughness, 0.15, max(eye, nose * 0.6));
        }
    } else if (fauna && i.imp.w > 2.5 && i.imp.w < 3.5) {
        // a zebra's stripes (and the faint bands on a wildebeest's forehand): across the body and up the neck, rings
        // on the legs, bending over the haunch, each a little wavy; on the rig at rest (fauna.rs), and fading to the
        // grey they average to before they are finer than a pixel (imp.y: the part, its fraction / 0.9 how sharp
        // they still are; imp.z: how strong)
        let q = i.opos;
        let pt = u32(floor(i.imp.y + 0.01));
        let sharp = clamp(fract(i.imp.y + 0.01) / 0.9, 0.0, 1.0);
        var u = q.z * 9.0 + q.y * 1.2;
        if (pt == 0u && q.z < -0.28) { u = -0.28 * 9.0 + length(vec2f(q.z + 0.28, q.y - 0.55)) * -11.0; }
        if (pt == 1u) { u = dot(q, vec3f(0.0, 0.764, 0.645)) * 13.0; }
        if (pt == 2u) { u = dot(q, vec3f(0.0, -0.293, 0.956)) * 20.0; }
        if (pt >= 4u && pt <= 7u) { u = q.y * 15.0; }
        if (pt == 12u) { u = q.z * 7.0; }
        u += 0.35 * vnoise_d(q.xz * 6.0 + q.yy * 3.0, 21u).x;
        let sw = 0.10 + 0.25 * smoothstep(12.0, 40.0, length(i.rel));
        let st = smoothstep(-sw, sw, sin(u * 6.2831853));
        if (i.imp.z > 0.99) {
            m.albedo *= mix(1.0, mix(0.53, mix(1.0, 0.055, st), sharp), i.imp.z);
        } else {
            // (a wildebeest's bands: soft-edged, darker than the coat, strongest over the forehand and fading on the flank)
            let fore = smoothstep(-0.7, 0.1, q.z);
            let band = smoothstep(-0.6, 0.6, sin(u * 6.2831853));
            m.albedo *= 1.0 - i.imp.z * mix(0.45, band, sharp) * fore;
        }
    } else if (fauna && i.imp.w > 1.5 && i.imp.w < 35.0) {
        // a bison's wool: clumps a few centimetres across (on the animal's own frame), dark between them
        let q = i.opos * 32.0;
        let a = vnoise_d(q.zy, 11u);
        let b = vnoise_d(q.xz + vec2f(7.3, 1.9), 12u);
        let c = vnoise_d(q.xy * 1.7 + vec2f(3.1, 5.7), 13u);
        let w = (a.x + b.x + c.x * 0.6) * 0.45;
        m.albedo *= 1.0 + i.imp.z * (0.55 * w - 0.12) + (1.0 - i.imp.z) * 0.12 * w;
        m.normal = normalize(m.normal + i.imp.z * 0.10 * vec3f(b.y + c.y, a.z + b.z, a.y + c.z));
    } else if (fauna && i.imp.w > 0.5 && i.imp.w < 35.0) {
        // a gazelle's flank: white below, the dark band above it, the fawn back above that
        // (its edges soften with distance, and the band greys, before they read as painted on)
        let y = i.opos.y;
        let dd = length(i.rel);
        let e = 0.004 + 0.0011 * max(dd - 8.0, 0.0);
        let k = 1.0 - 0.55 * smoothstep(20.0, 45.0, dd);
        m.albedo = mix(m.albedo, vec3f(0.70, 0.67, 0.61), smoothstep(0.704 + e, 0.704 - e, y));
        m.albedo = mix(m.albedo, mix(m.albedo, vec3f(0.035, 0.02, 0.011), k), i.imp.z * smoothstep(0.707 - e, 0.707 + e, y) * (1.0 - smoothstep(0.772 - e, 0.772 + e, y)));
    }
    // an animal's own light (a firefly): added to what it reflects
    let glow = select(0.0, i.imp.x, fauna);
    return shade(m, i) + i.color * glow;
}

@fragment
fn fs(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    let g = veg_grad(i);
    let a = veg_alpha(i);
    // Most of a far tree's card is empty: it is not shaded. (Anything whose shading takes derivatives of its own, bark
    // and the low-poly style, is shaded first: its neighbours need this fragment's values.)
    let mat = i.mat & 0xffu;
    if (a < 0.5 && (mat == MAT_IMPOSTOR || mat == MAT_IMPOSTOR_TOP) && G.style.x < 1.5) { discard; }
    let col = veg_shaded(i, front, g);
    if (a < 0.5) { discard; }
    return FOut(vec4f(col, 1.0));
}

// Depth pre-pass: coverage only (colour writes are masked off by the pipeline).
@fragment
fn fs_depth(i: VOut) -> FOut {
    let a = veg_alpha(i);
    if (a < 0.5) { discard; }
    return FOut(vec4f(0.0, 0.0, 0.0, 1.0));
}

// Colour pass after the pre-pass: depth test is EQUAL, so coverage is already decided.
@fragment
fn fs_equal(i: VOut, @builtin(front_facing) front: bool) -> FOut {
    return FOut(vec4f(veg_shaded(i, front, veg_grad(i)), 1.0));
}

@fragment
fn fs_shadow(i: VOut) {
    // Cells in the plane facing the sun, counted from the plant's foot: noise that stays put on the ground
    // whether the camera or the cascade moves, and is the same for two shadows of one tree where they overlap.
    let lx = normalize(cross(G.sun_dir.xyz, vec3f(0.0, 1.0, 0.0)) + vec3f(1e-5, 0.0, 0.0));
    let ly = cross(G.sun_dir.xyz, lx);
    let cell = floor(vec2f(dot(i.opos, lx), dot(i.opos, ly)) / 0.16);
    let duv1 = dpdx(i.uv);
    let duv2 = dpdy(i.uv);
    let mat = i.mat & 0xffu;
    let layer = i32((i.mat >> 8u) & 0xffu);
    var a = 1.0;
    if (mat == MAT_LEAF) {
        let ta = textureSampleGrad(leaf_a, veg_samp, i.uv, layer, duv1, duv2).a;
        a = ta - 0.4;
        if (i.sea.w > 0.5) {
            // a bare spray where the shadow map is too coarse for its twigs: the shade of a haze of twigs, as it
            // is drawn from afar (veg_alpha), not of a cut-out that lost them or filled the card
            let coarse = smoothstep(1.5, 4.0, max(length(duv1), length(duv2)) * 1024.0);
            if (coarse > hashf(i32(cell.y), i32(cell.x), i.seed + 91u)) {
                a = smoothstep(BARE_HAZE.x, BARE_HAZE.y, ta) * BARE_HAZE.z - hashf(i32(cell.x), i32(cell.y), i.seed + 77u);
            }
        }
    } else if (mat == MAT_IMPOSTOR) {
        // (the nearer of the two frames: the outline of the tree as the sun sees it)
        let u0 = imp_uv(select(i.imp.x, i.imp.y, i.imp.z > 0.5), i.uv);
        // partly covered texels let part of the light through, as the leaves they stand for do
        a = textureSampleGrad(imp_a, veg_samp, u0, layer, duv1 * vec2f(0.25, 0.375), duv2 * vec2f(0.25, 0.375)).a - (0.14 + 0.52 * hashf(i32(cell.x), i32(cell.y), i.seed + 77u));
        // where the leaves are down only the twigs shade the ground: most of the light comes through
        if (i.sea.w > 0.0 && imp_patch(i) < i.sea.w) {
            a -= 0.42 * smoothstep(0.05, 0.4, textureSampleGrad(imp_b, veg_samp, u0, layer, duv1 * vec2f(0.25, 0.375), duv2 * vec2f(0.25, 0.375)).z);
        }
    } else if (mat == MAT_IMPOSTOR_TOP) {
        let cuv = clamp(i.uv, vec2f(0.012), vec2f(0.988));
        let u0 = vec2f(cuv.x * 0.25, 0.75 + cuv.y * 0.25);
        a = textureSampleGrad(imp_a, veg_samp, u0, layer, duv1 * 0.25, duv2 * 0.25).a - 0.3;
        if (i.sea.w > 0.0 && imp_patch(i) < i.sea.w) {
            a -= 0.6 * smoothstep(0.05, 0.4, textureSampleGrad(imp_b, veg_samp, u0, layer, duv1 * 0.25, duv2 * 0.25).z);
        }
    }
    if (a < 0.0 || i.fade < 0.5) { discard; }
    if (i.dither.x > 0.0 || i.dither.y < 0.9995) {
        // mesh and card shadow of one tree change over by a dither: no holes where they overlap, nothing twice
        let noise = hashf(i32(cell.x), i32(cell.y), i.seed);
        if (noise < i.dither.x || noise >= i.dither.y) { discard; }
    }
}
